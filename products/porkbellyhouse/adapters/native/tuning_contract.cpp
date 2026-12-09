#include <bit>
#include <chrono>
#include <filesystem>
#include <iostream>
#include <thread>
#include "tuning_session.hpp"

// The transport is replaced at the Dongle interface; policy parsing, allocation,
// command sequencing and readback use the production session.
namespace {
std::filesystem::path sandbox;
double clockSeconds=1;
void check(bool ok,const char* message) {if(!ok) throw std::runtime_error(message);}
struct Device {
  using Done=openhouse::dongle::Dongle::Done;
  openhouse::dongle::DongleState state;
  bool failNext{},wrongHome{};
  int homeWrites{},pin=-1;
  Done finishScan;
  explicit Device(std::string serial) {
    state.serial=std::move(serial);state.firmware=56;state.open=state.haveHome=state.haveHopTuning=state.extras=state.haveRole=true;
  }
  const auto& Serial() const{return state.serial;}
  bool Alive()const{return true;}
  auto Snapshot()const{return state;}
  bool accept(Done cb){const bool ok=!failNext;failNext=false;cb(ok,"");return ok;}
  void SetHome(uint16_t mask,Done cb){++homeWrites;if(accept(cb) && !wrongHome)state.homeMask=mask;}
  void SetHopTuning(const lh::DoormanChannelPolicy::HopTuning& t,Done cb){if(accept(cb))state.hopTuning=t;}
  void Scan(Done cb,int passes){state.scanProgress=0;state.scanTotal=passes;finishScan=std::move(cb);}
  void sweep(){
    ++state.scanProgress;state.scanPasses=state.scanProgress;state.scan.assign(81,70);
    if(state.scanProgress==state.scanTotal){state.scanProgress=state.scanTotal=0;accept(std::move(finishScan));}
  }
  void StartChannelDiag(openhouse::dongle::DiagMode m){state.diag.active=true;state.diag.mode=m;}
  void StopChannelDiag(){state.diag.active=false;state.diag.hasReport=state.diag.rfPasses>0 || state.diag.lossTicks>0;}
  void ClearChannelDiag(){state.diag={};}
  void ResetChannelStats(){state.hopLossSamples=0;state.hopAutoDropTotalEvents=0;}
  void SetKeepMode(int m){pin=m;}
  void SetTimingMode(int m,Done cb){if(accept(cb))state.modeNow=state.modeRequested=m;}
  void SetRepeaterMode(bool on,Done cb){if(accept(cb))state.repeaterEnabled=on;}
  void SetRole(int r,int i,uint32_t base,Done cb){if(accept(cb)){state.role=state.roleRunning=r;state.satId=i;state.mainBase=base;}}
  void SetRepeaters(uint8_t m,bool,Done cb){if(accept(cb))state.satMask=m;}
};
}
namespace openhouse::dongle {double Now(){return clockSeconds;}}
namespace openhouse::installer {
fs::path ConfigDirectory(){return sandbox;}
bool WriteFileAtomic(const fs::path& p,const std::string& s){std::ofstream out(p);out<<s;return bool(out);}
}
int main(){
  using pbh::Json;
  sandbox=std::filesystem::temp_directory_path()/("pbh-tuning-"+std::to_string(std::chrono::steady_clock::now().time_since_epoch().count()));
  std::filesystem::create_directories(sandbox);
  int status=0;
  try {
    pbh::BasicTuningSession<Device> app;auto a=std::make_shared<Device>("A"),b=std::make_shared<Device>("B");
    []<class State>(State& state) {
      if constexpr (requires { state.hopLossAt; }) {
        state.hopLossAt=12.5;
        check(pbh::tuningSnapshot(state,"channels")["lossAt"]==12.5,"export the acquisition time, not the publish time");
      } else {
        check(pbh::tuningSnapshot(state,"channels")["lossAt"]==0,"legacy loss has no acquisition time");
      }
    }(a->state);
    std::map<std::string,std::pair<std::weak_ptr<Device>,uint64_t>> all={{"A",{a,1}},{"B",{b,2}}};
    auto read=[&](auto d){return app.poll(d,all.at(d->Serial()).second,d->Snapshot(),all);};
    auto req=[&](int id,const std::string& op,Json args){args["id"]=id;args["action"]=op;app.command(args,all);};
    auto args=[&](auto d,int value){return Json{{"serial",d->Serial()},{"generation",all.at(d->Serial()).second},{"value",value}};};
    auto phase=[&](auto d){read(d);return read(d)["phase"].template get<std::string>();};
    const Json targets={{"A",1},{"B",2}};
    Json policy={{"dongles",{{"B",{{"mode","whitelist"},{"channels",{2444,2449,2454,2459,2464,2469,2474,2479}}}}}}};
    openhouse::installer::WriteFileAtomic(sandbox/"settings.json",R"({"otherField":42})");
    {
      Json invalid=policy;
      invalid["dongles"]["A"]=invalid["dongles"]["B"];
      invalid["blacklist"]={2424,2429,2434,2439,2444,2449,2454,2459,2464,2469,2474,2479};
      req(20,"policy",{{"targets",targets},{"policy",invalid},{"before",app.config()}});
      check(phase(a)=="failed" && read(b)["reason"]=="minimum","global floor applies with individual rules");
      check(a->homeWrites==0 && b->homeWrites==0 && !Json::parse(std::ifstream(sandbox/"settings.json")).contains("doormanChannels"),"global floor checked before persistence and USB writes");
    }
    b->failNext=true;req(1,"policy",{{"targets",targets},{"policy",policy},{"before",Json::object()}});
    check(phase(a)=="done" && phase(b)=="failed","independent readback");
    check(Json::parse(std::ifstream(sandbox/"settings.json"))["otherField"]==42,"other settings retained");
    const int issued=a->homeWrites;req(2,"retryPolicy",{{"targets",{{"B",2}}}});
    check(phase(b)=="done" && a->homeWrites==issued,"retry only failed unit");
    const auto base=b->state.homeMask;auto dynamic=args(b,base&(base-1));dynamic["expected"]=base;
    req(3,"adaptive",dynamic);check(phase(b)=="done" && b->state.homeMask!=base,"temporary mask");
    req(4,"restore",args(b,0));check(phase(b)=="done" && b->state.homeMask==base,"restore manual mask");
    req(40,"adaptive",dynamic);check(phase(b)=="done","second temporary exclusion");
    auto recovered=args(b,base);recovered["expected"]=b->state.homeMask;
    req(41,"adaptive",recovered);
    check(phase(b)=="done" && read(b)["temporary"]==false,"recovered all owned channels");
    b->state.hopTuning.lockManual=true;const int lockedWrites=b->homeWrites;
    req(42,"adaptive",dynamic);
    check(phase(b)=="failed" && b->homeWrites==lockedWrites,"lock rechecked at device dispatch");
    b->state.hopTuning.lockManual=false;
    req(5,"adaptive",dynamic);read(b);app.release(all);check(b->state.homeMask==base,"restore on shutdown");
    req(6,"timing",args(a,1));check(phase(a)=="done" && a->state.modeNow==1,"timing readback");
    req(7,"pin",args(a,1));check(phase(a)=="done" && a->pin==1,"pin saved");
    req(8,"defaultTiming",args(a,3));check(phase(a)=="done" && a->pin==-1,"reset and unpin");
    a->state.netBase=42;a->state.paired=2;
    auto link=args(b,0);link["peer"]="A";link["peerGeneration"]=1;
    a->failNext=true;req(9,"link",link);check(phase(b)=="failed" && read(b)["reason"]=="partial","failed second half");
    req(10,"link",link);check(phase(b)=="done" && b->state.mainBase==42 && a->state.satMask==1,"link retry");
    a->failNext=true;req(11,"unlink",link);check(phase(b)=="failed","partial unlink");
    req(12,"unlink",link);check(phase(b)=="done" && a->state.satMask==0 && b->state.role==0,"unlink retry");
    req(13,"scan",args(a,12));check(phase(a)=="reading" && a->state.scanTotal==12,"first deep sweep");
    for(int pass=1;pass<=12;++pass){
      a->sweep();
      const auto frame=pbh::tuningSnapshot(a->Snapshot(),"channels");
      check(frame["passes"]==pass && frame["scan"].size()==81,"each spectrum pass is published");
      check(phase(a)==(pass==12?"done":"reading"),"deep scan acknowledged early");
    }
    req(14,"diag",args(a,1));check(phase(a)=="done" && a->state.diag.active,"hybrid diagnostics");
    a->state.diag.rfPasses=1;req(15,"stopDiag",args(a,0));check(phase(a)=="done" && a->state.diag.hasReport,"diagnostic report");
    req(16,"clearDiag",args(a,0));check(phase(a)=="done" && !a->state.diag.hasReport,"clear report");
    req(30,"diag",args(a,2));check(phase(a)=="done" && int(a->state.diag.mode)==2,"continuous RF start");
    for(int i=1;i<=17;++i){a->state.diag.rfPasses=i;const auto frame=pbh::tuningSnapshot(a->Snapshot(),"channels");
      check(frame["diag"]["active"] && frame["diag"]["passes"]==i,"continuous RF snapshots beyond twelve");}
    req(31,"stopDiag",args(a,0));check(phase(a)=="done" && a->state.diag.hasReport,"continuous RF stop");
    req(32,"diag",args(a,0));a->state.diag.rfPasses=0;check(phase(a)=="done","passive session");
    req(33,"stopDiag",args(a,0));check(phase(a)=="done" && !a->state.diag.hasReport,"stop before first sample");
    b->wrongHome=true;req(17,"adaptive",dynamic);read(b);clockSeconds+=20;
    check(phase(b)=="failed" && read(b)["reason"]=="readback","positive callback is insufficient");
    Json changed={{"targets",targets},{"before",app.config()},{"policy",Json::object()}};
    changed["targets"]["B"]=22; auto original=app.config();req(18,"policy",changed);
    check(phase(a)=="failed" && original==app.config(),"topology changed before policy write");
    all["B"].second=3;int writes=b->homeWrites;req(18,"adaptive",dynamic);
    check(writes==b->homeWrites,"stale command ignored");
    app.refresh(true);auto guarded=args(b,255);guarded["expected"]=b->state.homeMask;req(19,"adaptive",guarded);
    check(writes==b->homeWrites && phase(b)=="failed","driver retains ownership");
  }catch(const std::exception& e){std::cerr<<e.what()<<"\n";status=1;}
  std::filesystem::remove_all(sandbox);return status;
}
