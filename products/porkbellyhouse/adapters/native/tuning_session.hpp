#pragma once
#include "tuning_snapshot.hpp"
#include "system.hpp"
#include <atomic>
#include <bit>
#include <chrono>
#include <map>
#include <thread>
#include <fstream>
#include <memory>
#include <set>

namespace pbh {
template<class DongleType = radio::Dongle>
class BasicTuningSession {
  using Device = std::shared_ptr<DongleType>;
  using Instances = std::map<std::string, std::pair<std::weak_ptr<DongleType>,uint64_t>>;
  struct Job {
    uint64_t id{}, generation{};
    std::string action, phase, reason, peer;
    uint64_t peerGeneration{};
    int value{}, stage{};
    uint32_t base{};
    double deadline{};
    std::shared_ptr<std::atomic_int> ack;
    lh::DoormanChannelPolicy::HopTuning tuning{};
  };
  std::map<std::string,Job> jobs_;
  lh::DoormanChannelPolicy policy_;
  struct Temporary {int manual,last;};
  std::map<std::string,Temporary> temporary_;
  std::map<std::string,int> pins_;
  std::map<std::string,uint64_t> pinGeneration_;
  bool owner_{};
  static auto pinPath() {return openhouse::installer::ConfigDirectory() / "dongle.json";}
  static Json pinFile() {
    if(!std::filesystem::exists(pinPath())) return Json::object();
    std::ifstream f(pinPath()); auto data=Json::parse(f);
    if(!data.is_object()) throw std::runtime_error("dongle.json");
    return data;
  }
  bool pin(const Device& d,int mode) {
    try {
      auto data=pinFile();auto& modes=data["timing_modes"];if(modes.is_null()) modes=Json::object();
      if(!modes.is_object()) return false;
      if(mode<0) modes.erase(d->Serial()); else modes[d->Serial()]=mode;
      std::filesystem::create_directories(pinPath().parent_path());
      if(!openhouse::installer::WriteFileAtomic(pinPath(),data.dump(2)+"\n")) return false;
      pins_[d->Serial()]=mode;d->SetKeepMode(mode);return true;
    } catch(const std::exception&) {return false;}
  }
  static auto path() {return openhouse::installer::ConfigDirectory() / "settings.json";}
  static Json settings() {
    if(!std::filesystem::exists(path())) return Json::object();
    std::ifstream in(path()); auto j=Json::parse(in);
    if(!j.is_object()) throw std::runtime_error("settings");
    return j;
  }
  static Device lookup(const Instances& all,const std::string& serial,uint64_t gen) {
    const auto it=all.find(serial);
    if(it==all.end() || it->second.second!=gen) return {};
    auto d=it->second.first.lock(); return d && d->Alive()?d:nullptr;
  }
  static auto done(Job& j) {
    j.ack=std::make_shared<std::atomic_int>(0);
    return [flag=j.ack](bool ok,const std::string&) {flag->store(ok?1:-1);};
  }
  static void fail(Job& j,std::string why) {j.phase="failed";j.reason=std::move(why);}
  static bool busy(const Job& j) {return j.phase=="reading";}
  static bool mainUnit(const radio::DongleState& s) {return s.role!=1 && s.roleRunning!=1 && !s.autoRepeater;}
  static auto policyJson(const lh::DoormanChannelPolicy& p) {
    Json j=Json::object();lh::doorman_channels::WritePolicy(j,p);return j.value("doormanChannels",Json::object());
  }
  void applyPolicy(const Json& cmd,const Instances& all,bool retry) {
    const uint64_t id=cmd.at("id"); const auto &targets=cmd.at("targets");
    if(!targets.is_object() || targets.empty()) return;
    auto reject=[&](const std::string& reason) {
      for(auto& [s,g]:targets.items()) if(!busy(jobs_[s])) {auto& j=jobs_[s];j={id,g.get<uint64_t>(),"policy","failed",reason};}
    };
    try {
      auto current=settings(); policy_=lh::doorman_channels::ParsePolicy(current);
      if(retry && cmd.contains("policy")) {
        Json expected=Json::object();expected["doormanChannels"]=cmd.at("policy");
        if(lh::doorman_channels::ParsePolicy(expected)!=policy_) {reject("conflict");return;}
      }
      if(!retry && policyJson(policy_)!=cmd.at("before")) {reject("conflict");return;}
      Json next=current;
      if(!retry) next["doormanChannels"]=cmd.at("policy");
      auto wanted=lh::doorman_channels::ParsePolicy(next);
      if(std::popcount(uint16_t(~wanted.globalBlacklist)) < 5) {reject("minimum");return;}
      std::vector<std::string> mains;
      for(const auto& [s,instance]:all) if(auto d=instance.first.lock(); d && mainUnit(d->Snapshot())) mains.push_back(s);
      if(!retry) {
        for(const auto& [s,g]:targets.items()) if(!lookup(all,s,g) || std::find(mains.begin(),mains.end(),s)==mains.end()) {reject("changed");return;}
        for(const auto& s:mains) if(!targets.contains(s)) {reject("changed");return;}
      }
      lh::usb::DoormanHomePlanner planner;planner.SetPolicy(wanted);
      auto homes=planner.Homes(mains,radio::Now());
      constexpr auto Auto=lh::DoormanChannelPolicy::Mode::Auto;
      for(const auto& [s,g]:targets.items()) {
        if(auto d=lookup(all,s,g)) {
          auto st=d->Snapshot();auto it=wanted.dongles.find(s);
          uint16_t allow=~wanted.globalBlacklist;
          if(it!=wanted.dongles.end() && it->second.mode!=Auto)
            allow=it->second.mode==lh::DoormanChannelPolicy::Mode::Whitelist?it->second.mask:uint16_t(~it->second.mask);
          if(mainUnit(st) && st.firmware>=0x2f && std::popcount(allow)<minimumHome(st.firmware)) {reject("minimum");return;}
          if(busy(jobs_[s])) {reject("busy");return;}
        }
      }
      if(!retry) {
        lh::doorman_channels::WritePolicy(current,wanted);
        std::filesystem::create_directories(path().parent_path());
        if(!openhouse::installer::WriteFileAtomic(path(),current.dump(2)+"\n")) {reject("save");return;}
        policy_=wanted;
      }
      for(size_t i=0;i<mains.size();++i) {
        const auto& s=mains[i]; if(retry && !targets.contains(s)) continue;
        // A changed global allocation also affects connected mains outside the edited rows.
        const auto gen=all.at(s).second;
        if(targets.contains(s) && targets.at(s)!=gen) {jobs_[s]={id,gen,"policy","failed","changed"};continue;}
        auto d=lookup(all,s,gen); if(!d) continue;
        const auto st=d->Snapshot();auto& j=jobs_[s];j={id,gen,"policy","reading"};
        if(st.firmware<0x2f || !st.open) {fail(j,"unsupported");continue;}
        j.value=std::popcount(homes[i])<minimumHome(st.firmware)?0xffff:homes[i];
        j.tuning=policy_.tuning;j.deadline=radio::Now()+12;
        temporary_.erase(s);
        if(!owner_) d->SetHome(uint16_t(j.value),done(j));
      }
      for(const auto& [s,g]:targets.items()) if(std::find(mains.begin(),mains.end(),s)==mains.end())
        jobs_[s]={id,g.get<uint64_t>(),"policy","failed","changed"};
    } catch(const std::exception&) {reject("save");}
  }
 public:
  std::string page;
  Json config() const {return policyJson(policy_);}
  void refresh(bool driver) {owner_=driver;try {policy_=lh::doorman_channels::ParsePolicy(settings());}catch(...){}}
  void command(const Json& cmd,const Instances& all) {
    const std::string op=cmd.at("action");
    if(op=="watch") {page=cmd.value("page",std::string{});return;}
    if(op=="policy" || op=="retryPolicy") {applyPolicy(cmd,all,op=="retryPolicy");return;}
    const std::string s=cmd.at("serial");const uint64_t gen=cmd.at("generation");
    auto d=lookup(all,s,gen);if(!d || busy(jobs_[s])) return;
    for(const auto& [other,job]:jobs_) if(other!=s && busy(job) && job.peer==s) return;
    auto st=d->Snapshot();const auto previous=jobs_[s];auto& j=jobs_[s];j={cmd.at("id").get<uint64_t>(),gen,op,"reading"};
    j.value=cmd.value("value",0);j.deadline=radio::Now()+12;
    if(!st.open || !st.error.empty() || !st.firmware || st.pairing) {fail(j,"busy");return;}
    if(op=="scan" && !st.diag.active && !st.scanTotal && (j.value==1 || j.value==12)) {
      j.deadline=radio::Now()+90;d->Scan(done(j),j.value);
    } else if(op=="diag" && j.value>=0 && j.value<=2 && !st.diag.active && !st.scanTotal)
      d->StartChannelDiag(static_cast<radio::DiagMode>(j.value));
    else if(op=="stopDiag" && st.diag.active) d->StopChannelDiag();
    else if(op=="clearDiag" && !st.diag.active) d->ClearChannelDiag();
    else if(op=="resetStats") d->ResetChannelStats();
    else if((op=="timing" || op=="defaultTiming") && st.extras && mainUnit(st) && radio::TimingModeOffered(j.value)) d->SetTimingMode(j.value,done(j));
    else if(op=="pin" && st.extras && mainUnit(st) && (j.value==-1 || radio::TimingModeOffered(j.value))) {
      if(pin(d,j.value)) j.phase="done"; else fail(j,"save");
    } else if(op=="enabled" && st.extras && st.haveRole && (j.value==0 || j.value==1)) d->SetRepeaterMode(j.value!=0,done(j));
    else if(op=="sockets" && st.haveRole && mainUnit(st) && j.value>=0 && j.value<=3 && !((j.value^st.satMask)&st.autoMask))
      d->SetRepeaters(uint8_t(j.value),false,done(j));
    else if(op=="adaptive" && !owner_ && mainUnit(st) && st.haveHome && !st.diag.active && !st.scanTotal &&
       !(st.haveHopTuning && st.hopTuning.lockManual) && j.value>0 && j.value<=65535 &&
       std::popcount(uint16_t(j.value))>=std::max(minimumHome(st.firmware), st.haveHopTuning?int(st.hopTuning.minOn):0)) {
      if(st.homeMask!=cmd.at("expected").get<int>()) {fail(j,"conflict");return;}
      const int manual=temporary_.contains(s)?temporary_.at(s).manual:st.homeMask;
      if(j.value & ~manual) {fail(j,"conflict");return;}
      auto [it,inserted]=temporary_.try_emplace(s,Temporary{st.homeMask,j.value});
      if(!inserted && st.homeMask!=it->second.last) {temporary_.erase(it);fail(j,"conflict");return;}
      it->second.last=j.value;d->SetHome(uint16_t(j.value),done(j));
    } else if(op=="restore" && temporary_.contains(s)) {
      const auto old=temporary_.at(s);j.value=old.manual;
      if(st.homeMask!=old.last && st.homeMask!=old.manual) {temporary_.erase(s);fail(j,"conflict");return;}
      if(!owner_) d->SetHome(uint16_t(j.value),done(j));
    } else if((op=="link" || op=="unlink") && st.extras && st.haveRole) {
      j.peer=cmd.value("peer",std::string{});j.peerGeneration=cmd.value("peerGeneration",uint64_t(0));
      auto main=lookup(all,j.peer,j.peerGeneration);
      if(op=="unlink" && !main && j.peer.empty() && st.role==1) {j.value=st.satId;d->SetRole(0,0,0,done(j));return;}
      if(!main || main==d || busy(jobs_[j.peer]) || j.value<0 || j.value>=2) {fail(j,"changed");return;}
      auto m=main->Snapshot();j.base=m.netBase;
      if(!m.haveRole || !mainUnit(m) || !m.netBase || !m.open || m.pairing) {fail(j,"changed");return;}
      if(op=="unlink" && st.role==0 && previous.action=="unlink" && previous.phase=="failed" &&
         previous.peer==j.peer && previous.peerGeneration==j.peerGeneration && previous.base==j.base && previous.value==j.value) {
        for(const auto& [key,entry]:all) if(key!=s) if(auto other=entry.first.lock()) {
          auto st=other->Snapshot();if(st.role==1 && st.mainBase==j.base && st.satId==j.value) {fail(j,"changed");return;}
        }
        if(m.autoMask&(1<<j.value)) {fail(j,"changed");return;}
        j.stage=1;main->SetRepeaters(uint8_t(m.satMask&~(1<<j.value)),true,done(j));return;
      }
      if(op=="link") {
        if(st.paired || !st.repeaterEnabled || st.role==1 && (st.mainBase!=m.netBase || st.satId!=j.value) ||
           (st.role!=1 && (m.satMask|m.autoMask)&(1<<j.value))) {fail(j,"changed");return;}
        for(const auto& [key,entry]:all) if(key!=s) if(auto other=entry.first.lock()) {
          auto r=other->Snapshot();if(r.role==1 && r.mainBase==m.netBase && r.satId==j.value) {fail(j,"changed");return;}
        }
        d->SetRole(1,j.value,m.netBase,done(j));
      } else if(st.role==1 && st.mainBase==m.netBase && st.satId==j.value) d->SetRole(0,0,0,done(j));
      else fail(j,"changed");
    } else fail(j,"unsupported");
  }
  Json poll(const Device& device,uint64_t gen,const radio::DongleState& s,const Instances& all) {
    if(s.extras && s.haveRole && mainUnit(s) && pinGeneration_[s.serial]!=gen) {
      pinGeneration_[s.serial]=gen;
      try {
        auto data=pinFile();const auto modes=data.value("timing_modes",Json::object());const int mode=modes.value(s.serial,-1);
        pins_[s.serial]=radio::TimingModeOffered(mode)?mode:-1;
        device->SetKeepMode(pins_[s.serial]);
      } catch(const std::exception&) {device->SetKeepMode(-1);}
    }
    auto& j=jobs_[s.serial];
    if(j.generation && j.generation!=gen) {temporary_.erase(s.serial);j={};}
    if(auto saved=temporary_.find(s.serial); saved!=temporary_.end() && j.phase=="done" &&
       s.haveHome && s.homeMask!=saved->second.last) temporary_.erase(saved);
    if(busy(j)) {
      const int ack=j.ack?j.ack->load():1;
      if(ack<0) fail(j,j.stage?"partial":"write");
      else if(radio::Now()>j.deadline) fail(j,j.stage?"partial":"readback");
      else if(ack>0) {
        bool verified=false;
        if(j.action=="policy") {
          if(s.haveHome && s.homeMask==j.value) {
            if(!owner_ && s.firmware>=0x34 && !j.stage) {j.stage=1;device->SetHopTuning(j.tuning,done(j));}
            else verified=s.firmware<0x34 || (s.haveHopTuning && s.hopTuning==j.tuning);
          }
        } else if(j.action=="adaptive" || j.action=="restore") {
          verified=s.haveHome && s.homeMask==j.value;
          if(verified && temporary_.contains(s.serial) && s.homeMask==temporary_.at(s.serial).manual)
            temporary_.erase(s.serial);
        } else if(j.action=="scan") verified=!s.scanTotal && s.scanPasses==j.value && !s.scan.empty();
        else if(j.action=="diag") verified=s.diag.active && int(s.diag.mode)==j.value;
        else if(j.action=="stopDiag") verified=!s.diag.active;
        else if(j.action=="clearDiag") verified=!s.diag.active && !s.diag.hasReport;
        else if(j.action=="resetStats") verified=s.hopAutoDropTotalEvents==0 && !s.hopLossSamples;
        else if(j.action=="timing" || j.action=="defaultTiming") {
          verified=s.modeNow==j.value && s.modeRequested==j.value;
          if(verified && pins_.contains(s.serial) && pins_.at(s.serial)>=0 &&
             !pin(device,j.action=="defaultTiming"?-1:j.value)) {verified=false;fail(j,"save");}
        }
        else if(j.action=="enabled") verified=s.repeaterEnabled==bool(j.value);
        else if(j.action=="sockets") verified=s.satMask==j.value;
        else if(j.action=="link" || j.action=="unlink") {
          const bool link=j.action=="link";
          const bool role=link?(s.role==1 && s.satId==j.value && s.mainBase==j.base):s.role==0;
          auto main=lookup(all,j.peer,j.peerGeneration);
          if(j.peer.empty()) verified=role;
          else if(!main) fail(j,"partial");
          else if(role) {
            auto m=main->Snapshot();int mask=link?m.satMask|(1<<j.value):m.satMask&~(1<<j.value);
            if(m.netBase!=j.base || !mainUnit(m)) fail(j,"partial");
            else if(m.satMask==mask) verified=true;
            else if(!j.stage) {j.stage=1;main->SetRepeaters(uint8_t(mask),true,done(j));}
          }
        }
        if(verified) j.phase="done";
      }
    }
    return {{"id",j.id},{"action",j.action},{"phase",j.phase},{"reason",j.reason},{"pin",pins_.contains(s.serial)?pins_[s.serial]:-1},
            {"temporary",temporary_.contains(s.serial)},{"driverOwner",owner_}};
  }
  bool pending() const {
    return std::any_of(jobs_.begin(), jobs_.end(), [](const auto& item){ return busy(item.second); });
  }
  void release(const Instances& all) {
    if(owner_) return;
    for(const auto& [s,home]:temporary_) if(auto it=all.find(s);it!=all.end()) if(auto d=it->second.first.lock()) {
      const int current=d->Snapshot().homeMask;
      const auto job=jobs_.find(s);
      const bool inFlight=job!=jobs_.end() && busy(job->second) && job->second.action=="adaptive";
      if(current!=home.last && !(inFlight && current==home.manual)) continue;
      auto ack=std::make_shared<std::atomic_bool>(false);
      d->SetHome(uint16_t(home.manual),[ack](bool,const std::string&){ack->store(true);});
      for(int n=0;n<30 && !ack->load();++n) std::this_thread::sleep_for(std::chrono::milliseconds(25));
    }
    temporary_.clear();
  }
};
using TuningSession=BasicTuningSession<>;
}
