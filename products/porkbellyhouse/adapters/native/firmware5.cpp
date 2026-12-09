#include "firmware5.hpp"
#include "firmware_boot.hpp"
#include "firmware-guides.hpp"
#include "common/dongle_firmware.hpp"
#include "device_type.hpp"
#include "driver_install.hpp"
#include "radio.hpp"
#include "telemetry_client.hpp"
#include "lh/telemetry.hpp"
#include <chrono>
#include <thread>
#ifdef _WIN32
#include <windows.h>
#else
#include <fcntl.h>
#include <sys/file.h>
#include <unistd.h>
#endif

namespace ins = openhouse::installer;
namespace usb = openhouse::dongle;
namespace fw = lh::dongle_firmware;
using Json = nlohmann::json;
using namespace std::chrono_literals;
namespace {
const auto package = [] { return ins::ExeDirectory() / "payload"; };
auto imageDirectory() { return package() / "firmwares" / "dongle"; }
std::pair<std::string,std::string> wiredRole(const std::filesystem::path& vr,const std::string& serial) {
  if(!serial.starts_with("LHR-")) return {"bootloader",""};
  if(vr.empty()) return {"unknown","SteamVR was not found."};
  std::string config,error;
  if(!ins::ReadDeviceConfig(vr,serial,&config,&error)) return {"unknown",error};
  auto role=ins::KindName(ins::KindOf(Json::parse(config,nullptr,false)));
  return {role,std::string(role)=="unknown"?"The device configuration has no recognized role.":""};
}
void require(bool ok, const std::string& reason) { if (!ok) throw std::runtime_error(reason); }
bool driverRunning() {
  const auto apps = ins::RunningRuntimes();
  return std::any_of(apps.begin(),apps.end(),[](auto& n){ return n=="vrserver.exe" || n=="vrserver" || n=="monado-service" || n=="wivrn-server"; });
}
bool updaterOpen() {
#ifdef _WIN32
  auto handle = OpenMutexW(SYNCHRONIZE,FALSE,L"Local\\openhouse-updater");
  if(handle) CloseHandle(handle);
  return handle || GetLastError()==ERROR_ACCESS_DENIED;
#else
  int lock = open((lh::platform::DataDirectory()+"/updater.lock").c_str(),O_RDONLY|O_CLOEXEC);
  if(lock<0) return false;
  bool busy = flock(lock,LOCK_EX|LOCK_NB)!=0;
  close(lock); return busy;
#endif
}
struct ReleasePools { ~ReleasePools(){ ins::ReleaseAllDeviceHandles(); } };
auto bankImage(int board,bool soft,int bank) {
  std::vector<uint8_t> image;
  auto b = lh::doorman_boards::FindExact(board,soft);
  if (b && (bank==1 || bank==2)) fw::Read(imageDirectory(),*b,lh::doorman_boards::BankEntry(bank),&image);
  return image;
}
template<class Range> auto bySerial(const Range& items, const std::string& serial) {
  auto it=std::find_if(items.begin(),items.end(),[&](const auto& d){ return d.serial==serial; });
  require(it!=items.end(),"The selected device is no longer connected.");
  return *it;
}
}

namespace pbh {
Firmware5::~Firmware5() { if (worker_.valid()) worker_.wait(); }
bool Firmware5::busy() const { return working_ || !lease_.empty(); }
void Firmware5::poll() {
  if(working_ && worker_.valid() && worker_.wait_for(0s)==std::future_status::ready) {
    worker_.get();
    working_=false;
  }
}
void Firmware5::beginInventory(){ hosts_ = Json::array(); }
uint32_t Firmware5::radioVersion(uint32_t current){
  const auto family=current>>24;
  if(family!=0x6a && family!=0x0a) return 0;
  if(!radios_.contains(family)){
    ins::RadioImage parsed; std::string error;
    auto file=package()/"firmwares"/"radio"/(family==0x6a?"doorman-radio-wm3.fw":"doorman-radio-neo.bin");
    radios_[family]=ins::LoadRadioImage(file,&parsed,&error)?parsed.version:0;
  }
  return radios_.at(family);
}
void Firmware5::observe(const usb::DongleState& s,uint64_t gen) {
  if(!s.open) return;
  auto b=s.FirmwareBoard();
  int key=s.board*2+int(s.softdeviceVariant);
  const bool reported=s.firmware>0 && s.board>=0;
  const std::string route=!reported?"wait":!b?"unsupported":s.bank==1 || s.bank==2?"bank":
    b->indexRadio && !s.hubPort?"index":s.NordicDfu()?"hex":std::string(b->bootloader)=="uf2"?"uf2":"unsupported";
  const std::string entry=b?(route=="bank"?lh::doorman_boards::BankEntry(s.bank):lh::doorman_boards::InstallEntry(*b)):"";
  bool packaged=false;
  if(b && reported){
    const auto zip=fw::Zip(imageDirectory(),*b);
    std::error_code ec;
    const auto stamp=std::filesystem::last_write_time(zip,ec);
    auto label=std::string(b->name)+"/"+entry;
    auto it=packages_.find(label);
    if(it==packages_.end() || it->second.first!=stamp){
      std::vector<uint8_t> bytes;
      const auto version=ec?0:fw::Version(imageDirectory(),*b);
      packages_[label]={stamp,version && fw::Read(imageDirectory(),*b,entry,&bytes)};
      versions_[key]=version;
    }
    packaged=packages_.at(label).second;
  }
  auto latest=versions_[key];
  hosts_.push_back({{"key",s.serial},{"parent",s.serial},{"kind","host"},{"model",b?b->display:"Unknown board"},
    {"generation",gen},{"firmware",s.firmware},{"latest",latest},{"board",s.board},{"soft",s.softdeviceVariant},
    {"route",route},{"variant",b?b->name:""},{"entry",entry},{"package_ready",packaged},{"index_stock_ready",false},{"index_update_ready",false},
    {"bank",s.bank},{"package",b?lh::doorman_boards::ZipName(*b):""},{"boot",b?b->bootloader:""},{"uptime",s.uptimeMs},{"reset",s.resetReason},
    {"watchdog",s.watchdog},{"joins",s.joinsHeard},{"crashes",s.crashCount},{"crash_type",s.crashType},{"crash_pc",s.crashPc},{"online",true}});
  if(b && b->indexRadio && !s.hubPort){
    const auto stock=ins::IndexRadioPackage(ins::Utf8(ins::FindSteamVR().root));
    for(auto [flag,path]:{std::pair{"index_stock_ready",lh::platform::FsPath(stock)},
                          std::pair{"index_update_ready",imageDirectory()/"idx-signed.zip"}}){
      std::error_code ec;const auto stamp=std::filesystem::last_write_time(path,ec);
      if(!packages_.contains(flag) || packages_[flag].first!=stamp)
        packages_[flag]={stamp,!ec && firmware_boot::signedPackageAvailable(path)};
      hosts_.back()[flag]=packages_[flag].second;
    }
  }
  for(int i=0;i<std::min(s.slotCount,int(s.slots.size()));++i) {
    const auto& slot=s.slots[i];
    if(!slot.used || slot.pairId.empty()) continue;
    auto id=s.serial+"/slot/"+std::to_string(i)+"/"+slot.pairId;
    const uint32_t version=slot.active?slot.radio:slot.storedRadio;
    hosts_.push_back({{"key",id},{"parent",s.serial},{"slot",i},{"generation",gen},{"pair",slot.pairId},{"kind","radio"},
      {"model",slot.id.model},{"serial",slot.id.serial},{"firmware",version},{"latest",radioVersion(version)},{"online",slot.active}});
  }
  for(size_t i=0;i<s.autoReps.size();++i) {
    const auto& rep=s.autoReps[i];
    if(rep.serial.empty() || !(s.autoMask & (1u<<i))) continue;
    int repeaterLatest=0;
    for(bool soft:{false,true}) if(const auto* variant=lh::doorman_boards::FindExact(rep.board,soft)){
      const auto variantKey=rep.board*2+int(soft);
      if(!versions_.contains(variantKey)) versions_[variantKey]=fw::Version(imageDirectory(),*variant);
      const auto version=versions_.at(variantKey);
      // The beacon identifies the board. The transfer handshake resolves the actual bootloader variant.
      if(repeaterLatest && repeaterLatest!=version){repeaterLatest=0;break;}
      repeaterLatest=version;
    }
    if(s.firmware<0x35 || rep.firmware<0x35) repeaterLatest=0;
    hosts_.push_back({{"key",s.serial+"/repeater/"+rep.serial},{"parent",s.serial},{"slot",int(i)},{"serial",rep.serial},
      {"kind","repeater"},{"model",""},{"firmware",rep.firmware},{"latest",repeaterLatest},{"generation",gen},{"online",s.relaySats[i].msSinceSrep<5000}});
  }
}
Firmware5::Json Firmware5::state() const {
  std::lock_guard lock(guard_);
  auto targets=hosts_;
  for(const auto& d:wired_) targets.push_back(d);
  return {{"busy",busy()},{"pending",queue_.size()},{"owner",working_?"firmware":!lease_.empty()?"diagnostics":""},
          {"targets",targets},{"guides",guides_},{"jobs",history_},{"lease",reply_}};
}
void Firmware5::observeDriverRadio(const std::string& path,const std::string& serial,uint32_t version,bool linked){
  for(auto& d:hosts_) if(d["kind"]=="radio" && d.value("parent",std::string())+"/"+std::to_string(d.value("slot",-1))==path) {
    if(!serial.empty()) d["serial"]=serial;
    if(version){d["firmware"]=version;d["latest"]=radioVersion(version);}
    d["telemetry"]=true;
    d["online"]=linked;
    return;
  }
}
void Firmware5::reserve(uint64_t id,const std::string& op,const std::string& key){
  std::lock_guard lock(guard_);
  while(history_.size()>=96) {
    auto old=std::find_if(history_.begin(),history_.end(),[](const auto& j){
      const auto p=j["phase"];return p=="done"||p=="failed"||p=="reconnected"||p=="power-cycle"||p=="dispatched"||p=="cancelled";
    });
    if(old==history_.end()) break;
    history_.erase(old);
  }
  history_.push_back({{"id",id},{"action",op},{"key",key},{"phase","queued"},{"progress",0},{"detail",""}});
}
void Firmware5::start(uint64_t id,const std::string& op,const Json& target,bool driver,const std::function<void()>& relinquish){
  relinquish();
  worker_=std::async(std::launch::async,[this,id,op,target,driver]{
    try {ReleasePools cleanup;run(id,op,target,driver);}
    catch(const std::exception& e){mark(id,"failed",0,e.what());}
  });
  working_=true;
}
void Firmware5::advance(bool conflict,bool driver,const std::function<void()>& relinquish){
  if(busy() || conflict || queue_.empty()) return;
  const bool external=updaterOpen(), runtime=driver || driverRunning();
  for(auto it=queue_.begin();it!=queue_.end();){
    auto d=std::find_if(hosts_.begin(),hosts_.end(),[&](const auto& live){return live["key"]==it->target["key"];});
    if(d==hosts_.end() || !d->value("online",false)){
      mark(it->id,"waiting",0,""); ++it;continue;
    }
    const bool viaDriver=driver && it->action=="radio" && d->value("telemetry",false);
    if(external || (runtime && !viaDriver)){
      mark(it->id,"waiting",0,external?"Close the firmware updater before using direct USB.":"Close the VR runtime before using direct USB.");
      ++it;continue;
    }
    // Revalidate the authorized identity and package, including after another target rebooted its USB host.
    bool changed=d->value("latest",0u)!=it->target.value("latest",0u);
    if(it->action=="bank") changed|=d->at("board")!=it->target.at("board") || d->at("soft")!=it->target.at("soft");
    const auto current=d->value("firmware",0u), desired=d->value("latest",0u);
    if(it->action=="radio" && !it->target.value("serial",std::string()).empty()) changed|=d->at("serial")!=it->target.at("serial");
    if(changed || !current || (current!=desired && current!=it->target.value("firmware",0u))){mark(it->id,"failed",0,"The selected device changed. Refresh and retry.");it=queue_.erase(it);continue;}
    if(current==desired){mark(it->id,"done",1,"");it=queue_.erase(it);continue;}
    auto id=it->id;auto op=it->action;auto target=*d;queue_.erase(it);
    try{start(id,op,target,viaDriver,relinquish);}catch(const std::exception& e){mark(id,"failed",0,e.what());}
    break;
  }
}
void Firmware5::mark(uint64_t id,const std::string& phase,float progress,const std::string& info){
  std::lock_guard lock(guard_);
  auto it=std::find_if(history_.begin(),history_.end(),[&](auto& j){return j["id"]==id;});
  if(it==history_.end()) return;
  (*it)["phase"]=phase; (*it)["progress"]=std::clamp(progress,0.f,1.f); (*it)["detail"]=info;
}
void Firmware5::submit(const Json& command,bool conflict,bool driver,const std::function<void()>& relinquish) {
  const auto id=++sequence_;
  const auto op=command.at("action").get<std::string>().substr(3);
  const Json args=command.value("args",Json::object());
  if(op=="cancel-pending"){
    for(const auto& item:queue_) mark(item.id,"cancelled",0,"");
    queue_.clear();return;
  }
  if(op=="batch"){
    if(pending()) return;
    if(busy() || conflict){
      reserve(id,op,""); mark(id,"failed",0,"USB is in use.");return;
    }
    // Transfer downstream first. Each job owns the host throughout its write and readback.
    // Admit only the known target/version pairs shown when the user confirms.
    auto selected=args.value("targets",Json::array());
    if(!selected.is_array() || selected.size()>96) {reserve(id,op,"");mark(id,"failed",0,"Unsupported operation.");return;}
    std::set<std::string> admitted;
    for(const auto kind:{"radio","repeater","host"}) for(const auto& t:hosts_){
      const auto current=t.value("firmware",0u),latest=t.value("latest",0u);
      if(t["kind"]!=kind || !current || latest<=current || (t["kind"]=="host" && !t.value("bank",0))) continue;
      if(std::none_of(selected.begin(),selected.end(),[&](const auto& a){return a.value("key",std::string())==t["key"].template get<std::string>()
          && a.value("generation",uint64_t(0))==t.value("generation",uint64_t(0)) && a.value("latest",0u)==latest && a.value("firmware",0u)==current;})) continue;
      auto op=t["kind"]=="host"?"bank":std::string(kind);
      const auto key=t["key"].get<std::string>();admitted.insert(key);
      auto entry=++sequence_;reserve(entry,op,key);queue_.push_back({entry,op,t});
    }
    for(const auto& entry:selected){
      const auto key=entry.value("key",std::string());
      if(!admitted.insert(key).second) continue;
      const auto failed=++sequence_;
      const auto kind=entry.value("kind",std::string());
      reserve(failed,kind=="host"?"bank":kind=="radio"||kind=="repeater"?kind:op,key);
      mark(failed,"failed",0,"The selected device changed. Refresh and retry.");
    }
    if(selected.empty()){reserve(id,op,"");mark(id,"done",1.f,"No matching firmware updates.");}
    return;
  }
  if(op=="release"){ if(!lease_.empty() && args.value("token",std::string())==lease_){lease_.clear();reply_=nullptr;} return; }
  if(op=="lease"){
    auto token=args.value("token",std::string());
    bool granted=!token.empty() && token.size()<=128 && (lease_==token || (!busy() && !conflict && !driver && !driverRunning() && !updaterOpen()));
    if(granted && lease_.empty()){relinquish();lease_=token;}
    reply_={{"token",token},{"granted",granted},{"error",granted?"":"USB is in use."}};
    return;
  }
  const std::set<std::string> operations{"inventory","bank","radio","repeater","boot","restart","clear","tracker","controller","wired-update","wired-restore",
    "hex","uf2","index","index-restore","guide-scan","base-install","base-restore","wireless-install","wireless-restore","special-restore","open-guide"};
  if(!operations.contains(op)) return;
  const auto key=args.value("key",std::string());
  Json target;
  {
    std::lock_guard lock(guard_);
    for(auto list:{&hosts_,&wired_,&guides_}) for(const auto& t:*list) if(t["key"]==key) target=t;
  }
  reserve(id,op,key);
  try {
    require(!busy() && !conflict,"USB is in use.");
    if(op!="inventory" && op!="guide-scan"){
      require(target.is_object(),"The selected device is no longer connected.");
      require(target.value("generation",uint64_t(0))==args.value("generation",uint64_t(0)),"The selected device changed. Refresh and retry.");
      require(target.value("online",false),"Turn on the device and retry.");
      for(const auto& [expected,field]:{std::pair{"expected_version","firmware"},std::pair{"expected_bank","bank"},std::pair{"expected_latest","latest"}})
        if(args.contains(expected)) require(target.contains(field) && args[expected]==target[field],"The selected device changed. Refresh and retry.");
      if(op=="bank" || op=="hex" || op=="uf2" || op=="index")
        require(target.value("route",std::string())==op,"Unsupported operation.");
      if(op=="open-guide"){
        require(target.value("variant",std::string())==args.value("variant",std::string()),"The selected device changed. Refresh and retry.");
      }
      if(op=="open-guide" || op=="special-restore" || op=="base-install" || op=="base-restore" ||
         op=="wireless-install" || op=="wireless-restore")
        require(target.value("install",std::string())==op || target.value("restore",std::string())==op,"Unsupported operation.");
      for(const char* item:{"source","file","size","crc32","confirm_index"}) if(args.contains(item)) target[item]=args[item];
      if(op=="index-restore" || op=="special-restore")target["restore"]=true;
      if(op=="index")target["restore"]=false;
    }
    if(!(op=="radio" && driver)) {
      require(!driver && !driverRunning(),"Close the VR runtime before using direct USB.");
      require(!updaterOpen(),"Close the firmware updater before using direct USB.");
    }
    start(id,op,target,driver,relinquish);
  } catch(const std::exception& e){mark(id,"failed",0,e.what());}
}
void Firmware5::run(uint64_t id,const std::string& op,const Json& t,bool driver) {
  auto report=[&](auto phase,float p,const std::string& detail={}){mark(id,phase,p,detail);};
  report("checking",0);
  if(driver && op=="radio"){
    using namespace openhouse::viewer;
    TelemetryClient client(lh::telemetry::PortFromEnvironment());
    const auto path=t.at("parent").get<std::string>()+"/"+std::to_string(t.at("slot").get<int>());
    const auto serial=t.value("serial",std::string());
    require(!serial.empty(),"The selected device changed. Refresh and retry.");
    uint64_t request=0;
    bool acknowledged=false;
    const auto start=std::chrono::steady_clock::now();
    do {
      auto now=usb::Now();client.Poll(now);client.ClearLogs();
      for(const auto& reply:client.TakeReplies()) if(request && reply.id==request){
        require(reply.ok,reply.error);acknowledged=true;
      }
      if(client.FreshState(usb::Now())){
        for(const auto& receiver:client.Current().receivers) if(receiver.serial==path){
          if(!request){
            require(receiver.linked && receiver.connected==serial && receiver.radio==t.value("firmware",0u),
                    "The selected device changed. Refresh and retry.");
            require(receiver.update!="sending" && receiver.update!="checking" && receiver.update!="restarting","USB is in use.");
            require(receiver.radioOld,"No matching firmware updates.");
            request=client.SendCommand(Json{{"cmd","updateRadio"},{"receiver",path}}.dump());
            require(request!=0,"Firmware service is unavailable.");
          }else if(acknowledged){
            require(receiver.connected.empty() || receiver.connected==serial,"The selected device changed. Refresh and retry.");
            if(receiver.update=="failed") throw std::runtime_error(receiver.updateError);
            if(receiver.update=="turnOn"){report("power-cycle",1);return;}
            if(receiver.linked && receiver.connected==serial && receiver.radio!=t.value("firmware",0u) && !receiver.radioOld){
              require(!t.value("latest",0u) || receiver.radio==t.value("latest",0u),"The selected device changed. Refresh and retry.");
              report("done",1);return;
            }
            if(receiver.update=="sending") report("writing",receiver.updateProgress);
            if(receiver.update=="checking" || receiver.update=="restarting" || receiver.update=="done") report("verifying",1);
          }
          break;
        }
      }
      if(!request && std::chrono::steady_clock::now()-start>5s){
        require(client.Connected(),"Firmware service is unavailable.");
        require(client.FreshState(usb::Now()),"Driver telemetry is stale.");
        throw std::runtime_error("The selected device is no longer connected.");
      }
      if(request && !client.Connected()) throw std::runtime_error("Driver disconnected. Check the update result before retrying.");
      std::this_thread::sleep_for(100ms);
    }while(std::chrono::steady_clock::now()-start<15min);
    throw std::runtime_error("The command was sent but readback timed out.");
  }
  require(!driverRunning() && !updaterOpen(),"USB is in use.");
  if(op=="guide-scan"){
    auto targets=firmware_guides::scan(package());
    for(auto& d:targets){d["generation"]=id;if(!d.contains("online")) d["online"]=true;}
    {std::lock_guard lock(guard_);guides_=std::move(targets);}
    report("done",1);return;
  }
  if(op=="base-install" || op=="base-restore" || op=="wireless-install" || op=="wireless-restore"){
    auto detail=firmware_guides::run(op,t,package(),report);
    report(op=="wireless-install" || op=="wireless-restore"?"power-cycle":"done",1,detail);return;
  }
  if(op=="hex" || op=="uf2" || op=="open-guide" || op=="index" || op=="index-restore" || op=="special-restore"){
    const bool index=op=="index" || op=="index-restore" || op=="special-restore";
    uint32_t version=index?firmware_boot::flashSignedIndex(t,package(),report):firmware_boot::flashOpenBoard(t,package(),report);
    {std::lock_guard lock(guard_);for(auto& j:history_) if(j["id"]==id) j["readback"]=version;}
    report(t.value("source",std::string("package"))=="file"?"reconnected":"done",1);
    return;
  }
  auto vr=ins::FindSteamVR().root;
  if(op=="inventory"){
    Json found=Json::array();
    for(const auto& d:ins::FindWiredDevices()) if(!d.serial.empty()) {
      auto [role,error]=wiredRole(vr,d.serial);
      found.push_back({{"key",d.serial},{"parent",d.serial},{"kind","wired"},{"pid",d.pid},{"model",d.model.name},
        {"role",role},{"role_error",error},{"online",true}});
    }
    {std::lock_guard lock(guard_);wired_=std::move(found);}
    report("done",1);
    return;
  }
  auto serial=t.at("parent").get<std::string>();
  if(t["kind"]=="wired"){
    require(op=="tracker"||op=="controller"||op=="wired-update"||op=="wired-restore","Unsupported operation.");
    require(!vr.empty(),"SteamVR was not found.");
    const auto d=bySerial(ins::FindWiredDevices(),serial);
    require(d.pid==t.at("pid"),"The selected device changed. Refresh and retry.");
    std::string error;
    if(op=="tracker"||op=="controller"){
      auto [role,why]=wiredRole(vr,serial);
      require((op=="tracker" && role=="controller") || (op=="controller" && role=="tracker"),
        why.empty()?"The device role changed. Detect USB devices again.":why);
      bool ok=ins::SetDeviceKind(vr,serial,d.pid,op=="tracker"?ins::DeviceKind::Tracker:ins::DeviceKind::Controller,
        [&](const std::string& line){report("writing",0,line);},&error);
      {std::lock_guard lock(guard_);for(auto& row:wired_) if(row["key"]==serial) {
          row["role"]=ok?op:"unknown";row["role_error"]=ok?"":error;
      }}
      require(ok,error); report("done",1); return;
    }
    const auto image=op=="wired-restore"?ins::StockRadioImage(vr,d.model.hwid):
      package()/"firmwares"/"radio"/(d.model.family==ins::RadioFamily::Tracker10?"doorman-radio-neo.bin":"doorman-radio-wm3.fw");
    ins::RadioImage parsed;
    require(std::filesystem::is_regular_file(image) && ins::LoadRadioImage(image,&parsed,&error) && parsed.family==d.model.family,
            "No compatible firmware image is available.");
    require(ins::FlashWired(vr,d,image,[&](float p,const std::string& s){report("writing",p,s);},&error),error);
    report("dispatched",1); return;
  }
  // The legacy manager can defer destruction of a USB worker. Wait before the
  // job relinquishes its lease, including errors or a timed-out acknowledgement.
  struct Drain { ~Drain(){usb::DongleManager::AwaitHidRelease();} } drain;
  usb::DongleManager manager;
  auto deadline=std::chrono::steady_clock::now()+12s;
  std::shared_ptr<usb::Dongle> device;
  usb::DongleState current;
  auto refresh=[&]{
    manager.Poll(usb::Now()); device.reset();
    for(const auto& d:manager.Dongles()) if(d->Serial()==serial && d->Alive()){
      current=d->Snapshot(); if(current.open && current.firmware) device=d;
    }
  };
  auto awaitState=[&](auto predicate,auto until){
    do {refresh(); if(device && predicate(current)) return true; std::this_thread::sleep_for(170ms);}
    while(std::chrono::steady_clock::now()<until); return false;
  };
  require(awaitState([](const auto&){return true;},deadline),"The selected device is no longer connected.");
  auto answer=std::make_shared<std::promise<std::pair<bool,std::string>>>();
  auto future=answer->get_future();
  auto done=[answer](bool ok,const std::string& msg){answer->set_value({ok,msg});};
  auto progress=[this,id](float p){mark(id,"writing",p,"");};
  int desired=0, bank=current.bank, position=t.value("slot",-1);
  uint32_t radioVersion=0;
  if(t["kind"]=="host"){
    require(t["board"]==current.board && t["bank"]==current.bank && t["soft"]==current.softdeviceVariant && t["firmware"]==current.firmware,
      "The selected device changed. Refresh and retry.");
    if(op=="bank"){
      const auto* board=current.FirmwareBoard();
      auto img=bankImage(current.board,current.softdeviceVariant,current.bank);
      desired=board?fw::Version(imageDirectory(),*board):0;
      require(current.Banked() && desired>0 && img.size()>=1024,"No compatible firmware image is available.");
      require(desired==t.value("latest",0),"The selected device changed. Refresh and retry.");
      require(desired>=current.firmware,"The packaged firmware is older than the installed version.");
      report("writing",0); device->BankUpdate(std::move(img),progress,done);
    } else if(op=="clear") device->ClearCrash(done);
    else if(op=="boot") device->EnterBootloader(done);
    else if(op=="restart") device->Reset(done);
    else throw std::runtime_error("Unsupported operation.");
  } else if(t["kind"]=="radio" && op=="radio"){
    require(position>=0 && position<int(current.slots.size()),"The selected device changed. Refresh and retry.");
    const auto slot=current.slots[position];
    require(slot.used && slot.active && slot.pairId==t.at("pair").get<std::string>() && slot.radio==t.value("firmware",0u),
            "The selected device changed. Refresh and retry.");
    const unsigned family=slot.radio>>24;
    require(family==0x6a || family==0x0a,"No compatible firmware image is available.");
    auto file=package()/"firmwares"/"radio"/(family==0x6a?"doorman-radio-wm3.fw":"doorman-radio-neo.bin");
    ins::RadioImage image; std::string error;
    require(ins::LoadRadioImage(file,&image,&error) && image.version>>24==family,"No compatible firmware image is available.");
    require(image.version==t.value("latest",0u),"The selected device changed. Refresh and retry.");
    require(image.version>=slot.radio,"The packaged firmware is older than the installed version.");
    radioVersion=image.version;
    report("writing",0);
    device->UpdateRadio(position,std::move(image.data),radioVersion,progress,done);
  } else if(t["kind"]=="repeater" && op=="repeater"){
    require(position>=0 && position<int(current.autoReps.size()) && current.autoReps[position].serial==t.at("serial").get<std::string>()
      && current.autoReps[position].firmware==t.value("firmware",0) && current.relaySats[position].msSinceSrep<5000,"The selected device changed. Refresh and retry.");
    const int installed=current.autoReps[position].firmware;
    require(current.firmware>=0x35 && installed>=0x35 && t.value("latest",0)>0,"No compatible firmware image is available.");
    const auto repSerial=current.autoReps[position].serial;
    require(std::none_of(manager.Dongles().begin(),manager.Dongles().end(),[&](const auto& other){return other->Serial().find(repSerial)!=std::string::npos;}),
            "The repeater is connected over USB. Open its receiver entry.");
    auto expected=std::make_shared<std::atomic<int>>(0);
    report("writing",0);
    device->RepeaterBankUpdate(position,[expected,installed,confirmed=t.value("latest",0)](int board,bool soft,int running){
      auto b=lh::doorman_boards::FindExact(board,soft);
      int version=b?fw::Version(imageDirectory(),*b):0;
      expected->store(version);
      return version==confirmed && version>=installed?bankImage(board,soft,running):std::vector<uint8_t>{};
    },progress,done);
    require(future.wait_for(15min)==std::future_status::ready,"The device did not acknowledge the transfer.");
    auto result=future.get(); require(result.first,result.second); desired=expected->load();
  } else throw std::runtime_error("Unsupported operation.");
  std::string message;
  if(future.valid()){
    require(future.wait_for(15min)==std::future_status::ready,"The device did not acknowledge the transfer.");
    auto result=future.get(); require(result.first,result.second); message=result.second;
  }
  if(op=="boot"){report("dispatched",1);return;}
  if(op=="radio" && message=="turnOn"){report("power-cycle",1);return;}
  report("verifying",1);
  const auto before=current.uptimeMs;
  const bool verified=awaitState([&](const auto& s){
    if(op=="bank") return s.bank!=bank && s.firmware==desired;
    if(op=="restart") return s.uptimeMs<before;
    if(op=="clear") return s.crashCount==0;
    if(op=="radio") return s.slots[position].active && s.slots[position].pairId==t.at("pair").get<std::string>() && s.slots[position].radio==radioVersion;
    return s.autoReps[position].serial==t.at("serial").get<std::string>() && s.autoReps[position].firmware==desired && s.relaySats[position].msSinceSrep<5000;
  },std::chrono::steady_clock::now()+35s);
  require(verified,"The command was sent but readback timed out.");
  report("done",1);
}
} // namespace pbh
