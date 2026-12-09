#include "session.h"
#include "receiver_job.hpp"
#include "repair_job.hpp"
#include <cmath>
namespace pbh { RepairBackend& systemRepair(); }
#include "driver_install.hpp"
#include "telemetry_client.hpp"
#include "lh/telemetry.hpp"
#include <algorithm>
#include <bit>
#include <fstream>
#include <map>
#include <nlohmann/json.hpp>
#include <set>
#include "workspace5.hpp"
#include "headless5.hpp"
#ifdef PBH_FIRMWARE5
#include "firmware5.hpp"
#endif

#ifdef PBH_TUNING
#include "tuning_session.hpp"
#endif

namespace dongle = openhouse::dongle;
namespace installer = openhouse::installer;
using openhouse::viewer::TelemetryClient;
using json = nlohmann::json;

namespace {
using pbh::Known;
template <class Device>
void pair(Device& device, int slot, dongle::Dongle::Done done) {
  if constexpr (requires { device.Pair(60, slot, done, false, true); })
    device.Pair(60, slot, std::move(done), false, true);
  else device.Pair(60, slot, std::move(done));
}
template <class Device>
void forget(Device& device, int slot, const std::string& pair, dongle::Dongle::Done done) {
  if constexpr (requires { device.Forget(slot, done, pair); }) device.Forget(slot, std::move(done), pair);
  else device.Forget(slot, std::move(done)); // Legacy API, target checked against the current snapshot.
}
template <class Device>
void slotCommand(Device& device, const std::string& op, int slot, const std::string& pair,
                 const std::string& value, dongle::Dongle::Done done) {
  if (op == "start") return ::pair(device,slot,std::move(done));
  if (op == "stop") return device.StopPairing(std::move(done));
  if (op == "unpair") return forget(device,slot,pair,std::move(done));
  // Historical upstream checkouts offer the original read APIs but cannot
  // revalidate these commands on the HID worker immediately before a write.
  using Ids = std::vector<std::string>;
  if constexpr (requires { device.Forget(-1, done, "", Ids{}, Ids{}); }) {
    if (op == "forget-all") {
      const auto signature = json::parse(pair);
      return device.Forget(-1,std::move(done),{},signature.is_array() ? signature.get<Ids>() : signature.at("slots").get<Ids>(),
                           signature.is_array() ? Ids{} : signature.at("paired").get<Ids>());
    }
    if (op == "replace") return device.Pair(60,slot,std::move(done),false,false,pair);
    if (op == "identify") return device.Identify(slot,std::move(done),pair);
    if (op == "power-off") return device.PowerOff(slot,std::move(done),pair);
    if (op == "alias") return device.SetName(slot,value,std::move(done),pair);
  }
  done(false,"unsupported");
}

template<class Device>
void requestPairedList(Device& device, int firmware) {
  if constexpr (requires { device.WantPairedList(); }) {
    if (firmware >= 0x003B) device.WantPairedList();
  }
}

bool saveLocalAlias(const std::string& pair, const std::string& value, std::map<std::string,std::string>& names) {
  try {
    const auto path = installer::ConfigDirectory() / "dongle.json";
    auto read = [&] {
      if (!std::filesystem::exists(path)) return json::object();
      std::ifstream file(path);
      return json::parse(file);
    };
    auto config = read();
    if (!config.is_object()) return false;
    config["devices"][pair]["nickname"] = value;
    std::filesystem::create_directories(path.parent_path());
    if (!installer::WriteFileAtomic(path,config.dump(2)+"\n") || read().at("devices").at(pair).at("nickname") != value)
      return false;
    names[pair] = value;
    return true;
  } catch (const std::exception&) { return false; }
}
Known remembered(std::map<std::string, std::string>& nicknames) {
  Known known;
  std::ifstream file(installer::ConfigDirectory() / "dongle.json");
  if (file) {
    auto config = json::parse(file, nullptr, false);
    if (config.contains("devices") && config["devices"].is_object()) {
      for (const auto& [pair, entry] : config["devices"].items()) {
        if (entry.is_object() && entry.contains("nickname") && entry["nickname"].is_string())
          nicknames[pair] = entry["nickname"].get<std::string>();
        if (entry.is_object() && entry.contains("serial") && entry["serial"].is_string())
          known[pair] = {entry["serial"].get<std::string>(),
              entry.contains("model") && entry["model"].is_string() ? entry["model"].get<std::string>() : "", "remembered"};
      }
    }
  }
  return known;
}

json maintenance() {
  json m = {{"path",""},{"installed","unknown"},{"version",""},{"processes",json::array()},{"error",""}};
  try {
    m["processes"] = installer::RunningRuntimes();
    auto vr = installer::FindSteamVR();
    m["path"] = installer::Utf8(vr.root);
    if (!vr.root.empty()) {
      const auto st = installer::ReadStatus(vr.root);
      m["installed"] = st.openhouse ? "openhouse" : st.driverFound ? "lighthouse" : "missing";
      m["version"] = st.version;
    }
  } catch (const std::exception& e) { m["error"] = e.what(); }
  return m;
}


}

struct PbhSession {
  std::unique_ptr<dongle::DongleManager> manager;
  pbh::Workspace5 workspace;
#ifdef PBH_FIRMWARE5
  pbh::Firmware5 firmware;
#endif
  TelemetryClient driver{lh::telemetry::PortFromEnvironment()};
  std::map<std::string, std::string> nicknames;
  Known known = remembered(nicknames);
  using Instance = std::pair<std::weak_ptr<dongle::Dongle>, uint64_t>;
  std::map<std::string, Instance> instances;
#ifdef PBH_TUNING
  pbh::TuningSession tuning;
  ~PbhSession() { tuning.release(instances); }
#endif
  uint64_t next = 0, lastCommand = 0;
  pbh::RepairJob repair{pbh::systemRepair()};
  std::map<std::string, pbh::ReceiverJob> jobs;
#ifdef PBH_FIRMWARE5
  bool usbBusy() const {
    if(repair.busy() || pbh::headless5Active()) return true;
    for(const auto& [serial,job]:jobs) if(job.busy()) return true;
#ifdef PBH_TUNING
    if(tuning.pending()) return true;
#endif
    if(manager) for(auto& d:manager->Dongles()){
      auto s=d->Snapshot(); if(s.pairing) return true;
#ifdef PBH_TUNING
      if(s.diag.active || s.scanTotal>0) return true;
#endif
    }
    return false;
  }
  void relinquish() {
#ifdef PBH_TUNING
    tuning.release(instances);
#endif
    manager.reset(); dongle::DongleManager::AwaitHidRelease(); instances.clear();
  }
#endif
  void command(const json& cmd) {
    const uint64_t id = cmd.at("id");
    if (id <= lastCommand) return;
    lastCommand = id;
    const std::string action = cmd.at("action");
    if(cmd.at("kind")=="workspace"){
#ifdef PBH_FIRMWARE5
      if(action.starts_with("fw.")){
        firmware.submit(cmd,usbBusy(),driver.Connected(),[&]{relinquish();}); return;
      }
#endif
      workspace.submit(cmd,driver,dongle::Now()); return;
    }
#ifdef PBH_FIRMWARE5
    if(firmware.busy() || pbh::headless5Active()) return;
#endif
    if (cmd.at("kind") == "repair") {
      repair.submit(action, cmd.value("path",std::string()), cmd.value("removing",false));
      nextInstall = 0;
      return;
    }
#ifdef PBH_TUNING
    if (cmd.at("kind") == "tuning") {
      if (action!="watch") {
        const auto running=installer::RunningRuntimes();
        const bool vr=std::any_of(running.begin(),running.end(),[](const auto& n){return n=="vrserver" || n=="vrserver.exe";});
        tuning.refresh(driver.Connected() || vr);
      }
      tuning.command(cmd,instances);return;
    }
#endif
    if (cmd.at("kind") != "receiver") return;
    const auto serial = cmd.at("serial").get<std::string>();
    const auto it = instances.find(serial);
    if (it == instances.end()) return;
    if (auto d = it->second.first.lock(); d && d->Alive()) {
      const auto state = d->Snapshot();
      jobs[serial].submit(cmd, it->second.second, state, [&](const std::string& op, int slot, dongle::Dongle::Done done) {
        const auto pairId = cmd.value("pair",std::string());
        const auto value = cmd.value("value",std::string());
        if (op == "alias" && state.firmware < 0x0025) {
          done(saveLocalAlias(pairId,value,nicknames),"");
          return;
        }
        slotCommand(*d,op,slot,pairId,value,std::move(done));
      });
    }
  }
  std::string buffer;
  json install;
  double nextInstall = 0;
  json poll() {
    const double now = dongle::Now();
#ifdef PBH_FIRMWARE5
    firmware.poll();
    bool headless=pbh::headless5Active();
    if(headless && manager){
#ifdef PBH_TUNING
      tuning.release(instances);
#endif
      manager.reset(); dongle::DongleManager::AwaitHidRelease();instances.clear();firmware.beginInventory();
    }
    if(!manager && !firmware.busy() && !headless) {dongle::DongleManager::AwaitHidRelease();manager=std::make_unique<dongle::DongleManager>();}
    if(manager) firmware.beginInventory();
#else
    if(!manager) manager=std::make_unique<dongle::DongleManager>();
#endif
    if(manager) manager->Poll(now);
    if (driver.Port() > 0) driver.Poll(now);
    const bool fresh = driver.FreshState(now);
    Known live;
    if (fresh) {
      std::map<std::string, std::string> models;
      for (const auto& d : driver.Current().devices) models[d.serial] = d.model;
      for (const auto& r : driver.Current().receivers)
        if (!r.connected.empty()) live[r.serial] = {r.connected, models[r.connected], "driver"};
    }
    workspace.poll(driver,now);
    driver.ClearLogs();
    if (now >= nextInstall || install.is_null()) {
      install = maintenance(); nextInstall = now + 3;
#ifdef PBH_TUNING
      bool vr = driver.Connected();
      for(const auto& name: install["processes"]) if(name=="vrserver.exe" || name=="vrserver") vr=true;
      tuning.refresh(vr);
#endif
    }
    json units = json::array();
    std::set<std::string> seen;
    if(manager) for (const auto& d : manager->Dongles()) {
      auto& [object, generation] = instances[d->Serial()];
      if (object.lock() != d) { object = d; generation = ++next; }
      seen.insert(d->Serial());
      const auto state = d->Snapshot();
#ifdef PBH_FIRMWARE5
      firmware.observe(state,generation);
#endif
      auto unit = pbh::receiver(state, generation, live, known, nicknames);
      requestPairedList(*d,state.firmware);
      unit["pairing"] = state.pairing;
      unit["pair_target"] = state.pairTarget;
      unit["pair_seconds"] = std::max(0, int(std::ceil(state.pairUntil - now)));
      if (auto job = jobs.find(d->Serial()); job != jobs.end())
        unit["job"] = job->second.poll(generation, state, std::chrono::steady_clock::now(), nicknames);
#ifdef PBH_TUNING
      auto status=tuning.poll(d,generation,state,instances);
      if(!tuning.page.empty() && state.open) {
        auto data=pbh::tuningSnapshot(state,tuning.page);
        data["job"]=std::move(status);
        data["policy"]=tuning.config();
        unit["tuning"]=std::move(data);
      }
#endif
      units.push_back(std::move(unit));
    }
    std::erase_if(jobs, [&](const auto& x) { return !seen.count(x.first); });
    std::erase_if(instances, [&](const auto& x) { return !seen.count(x.first); });
    auto space=workspace.state();
#ifdef PBH_FIRMWARE5
    if(manager && fresh) for(const auto& r:driver.Current().receivers)
      firmware.observeDriverRadio(r.serial,r.connected,r.radio,r.linked);
    if(manager && firmware.pending()) firmware.advance(usbBusy(),driver.Connected(),[&]{relinquish();});
    space["firmware"]=firmware.state();
    space["firmware"]["driver"]=driver.Connected();
    if(headless && !firmware.busy()) {space["firmware"]["busy"]=true;space["firmware"]["owner"]="headless";}
#endif
    return {{"schema",1},{"workspace",std::move(space)},{"radio_clock_ms",static_cast<uint64_t>(now*1000)},{"operations",true},{"last_command",lastCommand},{"repair",repair.state()},{"driver",fresh ? "live" : driver.Connected() ? "stale" : "offline"},
            {"receivers",std::move(units)},{"maintenance",install}};
  }
};

PbhSession* pbh_open_v1() { try { return new PbhSession; } catch (...) { return nullptr; } }
void pbh_close_v1(PbhSession* s) { delete s; }
int pbh_command_v1(PbhSession* s, const char* data, size_t length) {
  if (!s || !data || length > 16384) return 1;
  try { s->command(json::parse(data,data+length)); return 0; } catch (...) { return 2; }
}
int pbh_poll_v1(PbhSession* s, const char** bytes, size_t* length) {
  if (!s || !bytes || !length) return 1;
  try {
    s->buffer = s->poll().dump(-1, ' ', false, json::error_handler_t::replace);
    *bytes = s->buffer.data();
    *length = s->buffer.size();
    return 0;
  } catch (...) { return 2; }
}
