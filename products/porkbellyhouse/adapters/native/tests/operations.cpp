#include "../receiver_job.hpp"
#include "../repair_job.hpp"
#include <condition_variable>
#include <iostream>
#include <stdexcept>

namespace {
void check(bool value, const char* error) { if (!value) throw std::runtime_error(error); }
using pbh::json;
using pbh::ReceiverJob;
using pbh::dongle::DongleState;
json command(const char* action, int slot, std::string pair = {}, int generation = 1) {
  return {{"action",action},{"slot",slot},{"pair",pair},{"generation",generation}};
}

void receiverCases() {
  DongleState a;
  a.open = true; a.firmware = 56; a.slotCount = 8;
  a.slots[0].used = true; a.slots[0].pairId = "original";
  auto b = a;
  ReceiverJob ja, jb;
  int sent = 0;
  auto send = [&](const std::string&, int, auto ack) { ++sent; ack(true,""); };
  ja.submit(command("start",0),1,a,send);
  ja.submit(command("start",9),1,a,send);
  ja.submit(command("unpair",-1),1,a,send);
  ja.submit(command("unpair",0,"different"),1,a,send);
  ja.submit(command("start",3,"",2),1,a,send);
  check(sent==0,"invalid or stale command reached HID");
  ja.submit(command("start",3),1,a,send);
  ja.submit(command("start",2),1,a,send);
  a.pairing = true;
  check(ja.poll(1,a)["phase"]=="waiting" && sent==1,"duplicate start");
  b.slots[3].used = true;
  check(jb.poll(1,b).is_null() && ja.poll(1,a)["phase"]=="waiting","cross-receiver completion");
  a.slots[3].used = true; a.slots[3].pairId = "paired-A"; a.pairing = false;
  check(ja.poll(1,a)["phase"]=="complete","missing paired readback");
  ja.submit(command("unpair",3,"paired-A"),1,a,send);
  check(ja.poll(1,a)["phase"]=="waiting","ACK alone completed unpair");
  a.slots[3].used = false; a.slots[3].pairId.clear();
  check(ja.poll(1,a)["phase"]=="unpaired" && b.slots[3].used,"incorrect unpair target");
  ja.submit(command("start",-1),1,a,send);
  a.pairing = true;
  ja.poll(1,a);
  ja.submit(command("stop",-1),1,a,send);
  a.pairing = false;
  check(ja.poll(1,a)["phase"]=="stopped","stop was not observed");
  ja.submit(command("start",1),1,a,[](const auto&,int,auto ack){ack(false,"");});
  check(ja.poll(1,a)["phase"]=="failed","negative HID acknowledgement");
  ja.submit(command("start",1),1,a,[](const auto&,int,auto ack){ack(false,"slot changed");});
  check(ja.poll(1,a)["reason"]=="changed","target changed on the HID worker");
  ja.submit(command("start",1),1,a,send);
  check(ja.poll(2,a)["reason"]=="disconnected","reconnected USB session inherited an operation");
  ReceiverJob timed;
  timed.submit(command("start",2),1,a,send);
  auto now = std::chrono::steady_clock::now();
  check(timed.poll(1,a,now)["phase"]=="waiting","pairing wait");
  check(timed.poll(1,a,now+std::chrono::seconds(63))["phase"]=="timeout","pairing expiry");
  check(timed.poll(1,a,now+std::chrono::seconds(70)).is_null(),"notice lingered past five seconds");
  a.firmware=3;
  const auto before=sent;
  ja.submit(command("start",3),2,a,send);
  check(sent==before,"legacy firmware accepted a forced slot");
}
void slotCases() {
  DongleState state;
  state.open = true; state.firmware = 56; state.slotCount = 3;
  auto& target = state.slots[1];
  target.used = true; target.pairId = "A";
  ReceiverJob job;
  int sends = 0;
  auto send = [&](const auto&, int, auto ack) { ++sends; ack(true,""); };
  auto submit = [&](const char* action, int slot, std::string expected, std::string value = {}) {
    auto cmd = command(action,slot,std::move(expected));
    cmd["value"] = std::move(value);
    job.submit(cmd,1,state,send);
  };
  submit("identify",1,"A"); submit("power-off",1,"A"); submit("replace",1,"B");
  submit("alias",1,"A",std::string(60,'a')); submit("forget-all",-1,R"(["A","",""])");
  check(sends == 0,"invalid slot action reached the worker");
  submit("replace",1,"A");
  check(job.poll(1,state)["phase"]=="waiting","replace completed before identity changed");
  state.slots[2].used=true; state.slots[2].pairId="C";
  check(job.poll(1,state)["phase"]=="waiting","replacement matched a different slot");
  target.pairId="B";
  check(job.poll(1,state)["phase"]=="complete","replacement never completed");

  target.active=true;
  submit("identify",1,"B");
  check(job.poll(1,state)["phase"]=="waiting","identify completed without config");
  target.id={"LHR-X","tracker","config"};
  check(job.poll(1,state)["phase"]=="identified","config identity missing");
  submit("power-off",1,"B");
  check(job.poll(1,state)["phase"]=="waiting","power-off completed while online");
  target.active=false;
  check(job.poll(1,state)["phase"]=="powered-off" && target.pairId=="B","power-off lost pairing");
  submit("alias",1,"B","new");
  target.nickname="new"; target.nameRead=false;
  check(job.poll(1,state)["phase"]=="waiting","alias completed before firmware readback");
  target.nameRead=true;
  check(job.poll(1,state)["phase"]=="alias-saved","firmware alias readback missing");
  state.firmware=59;
  submit("alias",1,"B",std::string(44,'x'));
  check(job.poll(1,state)["reason"]=="invalid_alias","pairing-list firmware accepted an oversized alias");
  state.firmware=3;
  submit("replace",1,"B"); check(job.poll(1,state)["reason"]=="unsupported","legacy forced replacement");
  submit("alias",1,"B","");
  check(job.poll(1,state)["phase"]=="waiting","legacy alias used firmware readback");
  check(job.poll(1,state,std::chrono::steady_clock::now(),{{"B",""}})["phase"]=="alias-cleared","cleared local alias not observed");
  submit("forget-all",-1,R"(["","B","C"])");
  check(job.poll(1,state)["phase"]=="waiting","bulk unpair completed before readback");
  target.used=false; target.pairId.clear();
  check(job.poll(1,state)["phase"]=="waiting","partial bulk readback counted as complete");
  state.slots[2].used=false; state.slots[2].pairId.clear();
  check(job.poll(1,state)["phase"]=="unpaired-all","all confirmed pairings still marked pending");
}
template<class State>
void pairingListCases() {
  if constexpr (requires(State s) { s.pairList; s.pairedList; }) {
    State a, b;
    a.open = true; a.firmware = 59; a.slotCount = 2;
    a.pairedList.emplace_back().pairId = "spare";
    check(pbh::bulkIdentity(a).signature.empty(),"incomplete pairing list exposed a confirmation");
    a.pairList = true;
    const auto spareOnly = pbh::bulkIdentity(a);
    check(spareOnly.count == 1 && !spareOnly.signature.empty(),"spare-only dongle cannot be cleared");
    b = a;
    a.pairedList.emplace_back().pairId = "second";
    int writes = 0;
    auto send = [&](const auto&,int,auto ack) { ++writes; ack(true,""); };
    ReceiverJob ja, jb;
    ja.submit(command("forget-all",-1,spareOnly.signature),1,a,send);
    check(writes == 0 && ja.poll(1,a)["reason"]=="changed","changed spare list reached HID");
    a.slots[0].used = true; a.slots[0].pairId = "second";
    a.pairedList[1].slot = 0;
    const auto both = pbh::bulkIdentity(a);
    check(both.count == 2,"occupied slot counted twice");
    ja.submit(command("forget-all",-1,both.signature),1,a,send);
    auto now = std::chrono::steady_clock::now();
    check(writes == 1 && ja.poll(1,a,now)["phase"]=="waiting","bulk receipt completed before readback");
    a.slots[0].used=false; a.slots[0].pairId.clear();
    a.pairedList.pop_back();
    check(ja.poll(1,a,now+std::chrono::seconds(9))["reason"]=="no_reply","partial deletion reported success");
    ja.submit(command("forget-all",-1,spareOnly.signature),1,a,send);
    a.pairedList.clear(); a.pairList=false;
    check(ja.poll(1,a)["phase"]=="waiting","missing paired-list readback reported success");
    a.pairList=true;
    check(ja.poll(1,a)["phase"]=="unpaired-all" && jb.poll(1,b).is_null() &&
          pbh::bulkIdentity(b).count == 1,"receiver-wide erase crossed USB sessions");
  }
}
class FakeRepair final : public pbh::RepairBackend {
public:
  pbh::Inspection record{"C:/fixture/SteamVR",{},{"steam.exe"},{}};
  int writes=0;
  bool keepBusy=false, valid=true;
  std::mutex gate;
  std::condition_variable wake;
  bool entered=false, release=false;
  pbh::Inspection inspect(bool removing) override {auto result = record; result.removing = removing; return result;}
  bool close() override {if(!keepBusy) record.processes.clear(); return !keepBusy;}
  void apply(const pbh::Inspection&,const std::function<void(const std::string&)>& update) override {
    ++writes; update("writing");
    std::unique_lock lock(gate); entered=true; wake.notify_all(); wake.wait(lock,[&]{return release;});
  }
  bool verify(const pbh::Inspection&) override {return valid;}
};
void waitFor(pbh::RepairJob& job, const std::string& phase) {
  for(int n=0;n<300;++n) {
    if(job.state()["phase"]==phase) return;
    std::this_thread::sleep_for(std::chrono::milliseconds(3));
  }
  throw std::runtime_error("Expected "+phase+", got "+job.state().dump());
}
void repairCases() {
  FakeRepair backend; pbh::RepairJob job(backend);
  auto cmd=[&](const char* name){job.submit(name,backend.record.path);};
  cmd("install"); check(backend.writes==0,"installation before preflight");
  cmd("check"); waitFor(job,"blocked");
  backend.keepBusy=true; cmd("close"); waitFor(job,"blocked");
  backend.keepBusy=false; cmd("close"); waitFor(job,"closed");
  cmd("check"); waitFor(job,"ready");
  backend.record.processes={"steam.exe"};
  cmd("install"); waitFor(job,"blocked"); check(backend.writes==0,"process reopened before confirmation");
  backend.record.processes.clear();
  cmd("check"); waitFor(job,"ready");
  job.submit("install","C:/stale"); waitFor(job,"failed");
  cmd("check"); waitFor(job,"ready");
  backend.valid=false;
  cmd("install"); waitFor(job,"writing");
  cmd("install");
  {std::lock_guard lock(backend.gate); backend.release=true;}
  backend.wake.notify_all();
  waitFor(job,"failed"); check(backend.writes==1,"duplicate install");
  backend.valid=true;
  cmd("check"); waitFor(job,"ready"); cmd("install"); waitFor(job,"complete");
  check(backend.writes==2,"retry did not install exactly once");
  cmd("check"); waitFor(job,"ready");
  job.submit("uninstall",backend.record.path,true);
  check(backend.writes==2 && job.state()["phase"]=="ready","install preflight authorized uninstall");
  job.submit("check",backend.record.path,true); waitFor(job,"ready");
  backend.valid=false;
  job.submit("uninstall",backend.record.path,true); waitFor(job,"failed");
  check(job.state()["reason"]=="verify","unverified uninstall reported success");
  backend.record.alreadyStock=true;
  job.submit("check",backend.record.path,true); waitFor(job,"complete");
  check(backend.writes==3 && job.state()["reason"]=="already_stock","already-stock driver was modified");
}
}
int main() {
  try {receiverCases();slotCases();pairingListCases<DongleState>();repairCases();std::cout<<"Receiver targeting and repair transitions passed.\n";}
  catch(const std::exception& e){std::cerr<<e.what()<<'\n';return 1;}
}

