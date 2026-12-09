#pragma once
#include "telemetry_client.hpp"
#include "lh/telemetry.hpp"
#include <algorithm>
#include <nlohmann/json.hpp>
#include <stdexcept>

namespace pbh::spatial5 {
using openhouse::viewer::TelemetryClient;
using json = nlohmann::json;

inline json snapshot(const TelemetryClient& driver, bool fresh) {
  json out = {{"fresh", fresh}, {"generation", driver.ConnectionGeneration()},
              {"devices", json::array()}, {"bases", json::array()}};
  if (!fresh) return out;
  const auto& s = driver.Current();
  const auto settings = json::parse(s.settingsJson, nullptr, false);
  out["management"] = settings.is_object() ? settings.value("baseStations", json()) : json();
  out["calibration"] = settings.is_object() ? settings.value("calibration", json()) : json();
  out["steamvr"] = settings.is_object() && settings.value("steamvr",false);
  out["room"] = {{"id",s.room.id},{"epoch",s.room.epoch},{"learned",s.room.learned},{"seen",s.room.seen},
                 {"settled",s.room.settled},{"sigma",s.room.settleSigma},{"resets",s.room.resets}};
  for (const auto& d : s.devices) {
    json coverage = json::array();
    for (const auto& c : d.coverage)
      coverage.push_back({{"base",c.base},{"frames",c.frames},{"sensors",c.sensors}});
    out["devices"].push_back({{"serial",d.serial},{"name",d.name},{"role",d.role},{"hand",d.hand},
      {"model",d.model},{"state",d.state},{"connected",d.connected},{"enabled",d.enabled},
      {"valid",d.valid},{"imuDisabled",d.imuDisabled},{"charging",d.charging},
      {"battery",d.battery ? json(*d.battery) : json(nullptr)},{"p",d.p},{"q",d.q},{"v",d.v},
      {"primary",d.primary},{"coverage",coverage},{"bases",d.bases}});
  }
  for (const auto& b : s.bases) {
    bool lit = false;
    for (const auto& d : s.devices)
      for (const auto& c : d.coverage)
        if (c.base == b.serial && c.frames > 0) lit = true;
    out["bases"].push_back({{"serial",b.serial},{"channel",b.channel},{"lh2",b.lh2},{"p",b.p},{"q",b.q},
      {"seen",b.seen},{"lit",lit},{"placed",b.placed},{"learned",b.learned},{"faults",b.faults},
      {"observations",b.observations},{"sigma",b.sigma},{"origin",b.origin},{"locked",b.locked}});
  }
  return out;
}

// Build a new command from permitted fields. A confirmation belongs to one driver session,
// and a floor calibration or reset to exactly the room shown in that confirmation.
inline json validated(const json& s, const json& args) {
  auto require = [](bool condition, const char* message) {
    if (!condition) throw std::runtime_error(message);
  };
  require(s.at("fresh") && s.at("generation") == args.at("generation"), "Driver connection changed");
  const auto cmd = args.at("cmd").get<std::string>();
  const auto serial = args.value("serial",std::string{});
  const auto find = [&serial](const json& rows) {
    return std::find_if(rows.begin(),rows.end(),[&](const json& row){return row.at("serial") == serial;});
  };
  json request = {{"cmd",cmd}};
  if (cmd=="renameTracker" || cmd=="enable" || cmd=="imu" || cmd=="identify" || cmd=="powerOff") {
    const auto& devices=s.at("devices");
    const auto d=find(devices);
    require(d!=devices.end(),"Device is no longer available");
    request["serial"]=serial;
    if (cmd=="enable" || cmd=="imu") {
      require(cmd!="imu" || d->at("role")!="hmd","Unavailable for a headset");
      request["enabled"]=args.at("enabled").get<bool>();
    } else if (cmd=="renameTracker") {
      const auto name=args.at("name").get<std::string>();
      require(d->at("role")=="tracker","Only trackers can be renamed");
      require(name.size()<=lh::telemetry::kTrackerNameMaxBytes,"Tracker name is too long");
      request["name"]=name;
    } else require(d->at("connected") && d->at("role")!="hmd","Device is not connected");
  } else if (cmd=="baseStations" || cmd=="basePower" || cmd=="baseChannel" || cmd=="baseScan") {
    const auto& bm=s.at("management");
    require(bm.is_object(),"Bluetooth management unavailable");
    if (cmd=="baseStations" && args.contains("manage")) {
      const bool enable=args.at("manage").get<bool>();
      require(!enable || bm.value("adapter",false),"No Bluetooth adapter found");
      request["manage"]=enable;
      return request;
    }
    require(bm.value("adapter",false) && bm.value("manage",false),"Bluetooth management unavailable");
    if (cmd=="baseStations") {
      if (args.contains("autoPower")) request["autoPower"]=args.at("autoPower").get<bool>();
      else {
        const auto sleep=args.at("sleep").get<std::string>();
        require(sleep=="standby" || sleep=="off","Invalid sleep mode");request["sleep"]=sleep;
      }
    } else if (cmd!="baseScan") {
      const auto& bases=s.at("bases");
      const auto b=find(bases);
      require(b!=bases.end(),"Base station is no longer available");
      const auto& stations=bm.at("stations");
      const auto st=find(stations);
      require(st!=stations.end() && !st->value("busy",false),"Base station is busy or unreachable");
      request["serial"]=serial;
      if (cmd=="basePower") {
        const auto state=args.at("state").get<std::string>();
        require(state=="on" || state=="off" || (state=="standby" && b->at("lh2")),"Invalid power state");
        request["state"]=state;
      } else {
        const auto channel=args.at("channel").get<int>();
        require(b->at("lh2") && channel>=1 && channel<=16,"Invalid base station channel");
        request["channel"]=channel;
      }
    }
  } else if (cmd=="calibrate" || cmd=="resetRoom") {
    require(args.at("room")==s.at("room").at("id") && args.at("epoch")==s.at("room").at("epoch"),
            "The active room changed");
    if (cmd=="calibrate") {
      const auto& cal=s.at("calibration");
      require(cal.is_object() && cal.value("available",false),"The room isn't ready yet");
      request["action"]="floorControllers";
    }
  } else throw std::runtime_error("Unknown spatial command");
  return request;
}

inline uint64_t command(TelemetryClient& driver, bool fresh, const json& args) {
  const auto request=validated(snapshot(driver,fresh),args);
  const auto id=driver.SendCommand(request.dump());
  if (!id) throw std::runtime_error("Driver connection changed");
  return id;
}
}

