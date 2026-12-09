#include "firmware_boot.hpp"
#include "firmware-guides.hpp"
#include "common/dongle_firmware.hpp"
#include "common/slimevr_flash.hpp"
#include "driver_install.hpp"
#include <chrono>
#include <fstream>
#include <sstream>
#include <span>
#include <thread>
#include <zlib.h>

namespace pbh::firmware_boot {
namespace dfu=lh::dfu;
namespace identity=lh::slimevr_flash;
namespace fw=lh::dongle_firmware;
using namespace std::chrono_literals;
namespace {
void check(bool ok,const std::string& reason){if(!ok) throw std::runtime_error(reason);}
uint32_t word(const uint8_t* p){
  return uint32_t(p[0]) | uint32_t(p[1])<<8 | uint32_t(p[2])<<16 | uint32_t(p[3])<<24;
}
template<class T,class F> T unique(const std::vector<T>& list,F predicate,const char* none){
  const T* selected=nullptr;
  for(const auto& item:list) if(predicate(item)){
    check(!selected,"More than one USB device matches the selected target.");
    selected=&item;
  }
  check(selected,none);return *selected;
}
template<class T,class F> auto mapItems(const std::vector<T>& list,F f){
  std::vector<decltype(f(std::declval<T>()))> out;
  for(const auto& item:list) out.push_back(f(item));
  return out;
}
auto driveId(const ins::Uf2Drive& d){return identity::Uf2Candidate{ins::Utf8(d.mount),d.usbSerial,d.is52833,d.is52840};}
auto portId(const dfu::BootloaderPort& p){return identity::SerialCandidate{p.port,p.serial,p.location};}
ins::DoormanDongleInfo currentHost(const Target& t,const Bus& bus){
  const auto current=unique(bus.devices(),[&](const auto& d){return d.serial==t.value("parent",std::string());},
                            "The selected device is no longer connected.");
  check(current.firmware>0 && current.board==t.at("board") && current.softDeviceBuild==t.at("soft") &&
        current.bank==t.at("bank") && current.firmware==t.at("firmware"),"The selected device changed. Refresh and retry.");
  return current;
}
struct Application {
  std::vector<uint8_t> bytes;
  dfu::Image hex;
  int version=0;
};
Application prepare(const Target& t,const Board& b,const Path& package){
  const auto folder=package/"firmwares"/"dongle";
  const auto entry=lh::doorman_boards::InstallEntry(b);
  Application result;
  if(t.value("source",std::string("package"))=="package"){
    result.version=fw::Version(folder,b);
    check(result.version>0 && fw::Read(folder,b,entry,&result.bytes),"No compatible firmware image is available.");
    if(t.value("kind",std::string())=="host")
      check(result.version==t.value("latest",0),"The selected device changed. Refresh and retry.");
  }else{
    check(t.value("source",std::string())=="file","Unsupported operation.");
    const auto path=lh::platform::FsPath(t.value("file",std::string()));
    check(path.is_absolute() && identity::Upper(path.extension().string())==identity::Upper(Path(entry).extension().string()),
          "The file type does not match the selected update method.");
    std::error_code ec;
    const auto size=std::filesystem::file_size(path,ec);
    check(!ec && size>0 && size<=8*1024*1024 && size==t.value("size",uint64_t(0)),
          "The selected firmware file changed. Select it again.");
    std::ifstream input(path,std::ios::binary);
    result.bytes.resize(size_t(size));
    check(bool(input.read(reinterpret_cast<char*>(result.bytes.data()),static_cast<std::streamsize>(size))) &&
          input.peek()==std::char_traits<char>::eof() && t.contains("crc32") &&
          crc32(0,result.bytes.data(),uInt(size))==t.at("crc32").get<uint32_t>(),
          "The selected firmware file changed. Select it again.");
    std::vector<uint8_t> packaged;
    if(fw::Read(folder,b,entry,&packaged) && packaged==result.bytes) result.version=fw::Version(folder,b);
  }
  if(std::string(b.bootloader)=="uf2") validateUf2(result.bytes,b);
  else {
    std::istringstream input(std::string(result.bytes.begin(),result.bytes.end()));
    std::string error;
    const auto max=std::string(b.soc)=="nrf52833"?0x79000u:0xda000u;
    if(!dfu::ReadHex(input,0x1000,max,&result.hex,&error)) throw std::runtime_error(error);
    check(result.hex.base==0x1000 && result.hex.data.size()>=256,"This image does not match the bootloader layout.");
  }
  return result;
}
}
namespace {
// Read the conventional Nordic application packet. Accept one signed command,
// one init message and exactly the named image. The bootloader verifies its signature.
class Fields {
 public:
  explicit Fields(std::span<const uint8_t> data):data_(data){}
  uint32_t number(uint32_t field){tag(field,0);return next();}
  std::span<const uint8_t> bytes(uint32_t field){
    tag(field,2);const size_t size=next();check(size<=data_.size(),"Invalid signed firmware package.");
    auto out=data_.first(size);data_=data_.subspan(size);return out;
  }
  bool empty()const{return data_.empty();}
  void end(){check(empty(),"Invalid signed firmware package.");}
 private:
  void tag(uint32_t field,uint32_t wire){check(next()==field*8+wire,"Invalid signed firmware package.");}
  uint32_t next(){
    uint32_t result=0;
    for(unsigned shift=0;shift<=28;shift+=7){
      check(!data_.empty(),"Invalid signed firmware package.");
      const auto n=data_.front();data_=data_.subspan(1);
      check(shift!=28 || n<16,"Invalid signed firmware package.");
      result|=uint32_t(n&127)<<shift;
      if(n<128){check(!shift || n!=0,"Invalid signed firmware package.");return result;}
    }
    throw std::runtime_error("Invalid signed firmware package.");
  }
  std::span<const uint8_t> data_;
};
struct SignedApplication { dfu::Image image; std::vector<uint8_t> signature; uint32_t version=0; };
SignedApplication readSignedPackage(const Path& path){
  SignedApplication app;
  std::error_code ec;
  const auto size=std::filesystem::file_size(path,ec);
  check(!ec && size>0 && size<=8*1024*1024,"The manufacturer's signed firmware package is unavailable.");
  std::vector<uint8_t> manifest;
  const auto zip=ins::Utf8(path);
  check(dfu::ReadZipEntry(zip,"manifest.json",&manifest),"Invalid signed firmware package.");
  const auto data=Target::parse(manifest.begin(),manifest.end(),nullptr,false);
  check(!data.is_discarded() && data.is_object() && data.contains("manifest") &&
        data.at("manifest").contains("application"),"Invalid signed firmware package.");
  const auto& entry=data.at("manifest").at("application");
  auto read=[&](const char* key,const char* extension,std::vector<uint8_t>& bytes){
    const auto name=entry.value(key,std::string());
    check(!name.empty() && name.ends_with(extension) && name.find("..")==std::string::npos &&
          dfu::ReadZipEntry(zip,name,&bytes) && !bytes.empty(),"Invalid signed firmware package.");
  };
  read("dat_file",".dat",app.signature);read("bin_file",".bin",app.image.data);
  check(app.signature.size()>=64 && app.signature.size()<4096 &&
        app.image.data.size()>=1024 && app.image.data.size()<=0xb0000 && app.image.data.size()%4==0,
        "Invalid signed firmware package.");
  Fields envelope(app.signature);
  Fields signedCommand(envelope.bytes(2));envelope.end();
  Fields command(signedCommand.bytes(1));
  check(signedCommand.number(2)==0 && signedCommand.bytes(3).size()==64,"Invalid signed firmware package.");signedCommand.end();
  check(command.number(1)==1,"Invalid signed firmware package.");Fields init(command.bytes(2));command.end();
  app.version=init.number(1);
  check(init.number(2)==0x2102 && !init.bytes(3).empty() && init.number(4)==0 && init.number(5)==0 &&
        init.number(6)==0 && init.number(7)==app.image.data.size(),"This firmware is only for a Valve Index headset radio.");
  Fields hash(init.bytes(8));check(hash.number(1)==3 && hash.bytes(2).size()==32,"Invalid signed firmware package.");hash.end();
  if(!init.empty())check(init.number(9)==0,"Invalid signed firmware package.");
  init.end();
  app.image.base=0x26000;
  return app;
}
bool receiverHub(uint16_t pid,const std::string& serial){
  std::string hub;
  return dfu::NekoVrHubPort(0x28de,pid,serial,&hub)!=0;
}
}
bool signedPackageAvailable(const Path& package){
  try {readSignedPackage(package);return true;}catch(const std::exception&){return false;}
}
uint32_t flashSignedIndex(const Target& t,const Path& package,const Report& report){
  check(t.value("confirm_index",false),"Confirm that the selected device is a Valve Index radio.");
  const auto kind=t.value("kind",std::string());
  const auto serial=t.value(kind=="host"?"parent":"serial",std::string());
  check(!serial.empty() && (kind=="host" || kind=="index-stock" || kind=="index-boot"),
        "The selected device changed. Refresh and retry.");
  const bool restore=t.value("restore",true);
  const auto standard=ins::IndexRadioPackage(ins::Utf8(ins::FindSteamVR().root));
  auto app=readSignedPackage(restore?lh::platform::FsPath(standard):package/"firmwares"/"dongle"/"idx-signed.zip");
  std::string location;
  if(kind=="host"){
    const auto current=currentHost(t,systemBus());
    check(current.board==4 && current.IndexRadio() && !current.NekoRadio() && current.hubPort==0,
          "This firmware is only for a Valve Index headset radio.");
    location=dfu::DoormanUsbLocation(serial);
  }else{
    const auto pid=kind=="index-boot"?0x2104:0x2102;
    check(!receiverHub(pid,serial) && firmware_guides::indexHeadsetRadio(serial,kind=="index-boot"),
          "This firmware is only for a Valve Index headset radio.");
    location=dfu::UsbDeviceLocation(0x28de,pid,serial);
  }
  check(!location.empty(),"USB identity is unavailable. Reconnect and retry.");
  report("bootloader",0,"");
  if(kind=="host") check(ins::RebootToBootloader(currentHost(t,systemBus())),"The receiver did not enter its bootloader.");
  else if(kind=="index-stock"){
    const auto stock=ins::FindIndexRadios();
    check(std::find(stock.begin(),stock.end(),serial)!=stock.end(),"The selected device is no longer connected.");
    check(ins::TriggerIndexRadioDfu(serial),"The receiver did not enter its bootloader.");
  }
  report("waiting-port",0,"");
  dfu::ValvePort target;
  for(int attempt=0;attempt<100 && target.port.empty();++attempt){
    std::this_thread::sleep_for(200ms);
    for(const auto& port:dfu::FindValveBootloaders()){
      if(dfu::UsbDeviceLocation(0x28de,0x2104,port.serial)!=location || receiverHub(0x2104,port.serial)) continue;
      if(kind!="host" && ins::Chip(serial)!=ins::Chip(port.serial)) continue;
      check(target.port.empty(),"More than one USB device matches the selected target.");target=port;
    }
  }
  check(!target.port.empty(),"The matching DFU port did not appear.");
  check(firmware_guides::indexHeadsetRadio(target.serial,true),"This firmware is only for a Valve Index headset radio.");
  uint32_t version=0,base=0;std::string error;
  if(!dfu::ValveBootloaderInfo(target.port,&version,&base,&error)) throw std::runtime_error(error);
  check(base==app.image.base,"This firmware is only for a Valve Index headset radio.");
  check(app.version>=version,"The packaged firmware is older than the installed version.");
  report("writing",0,"");
  // Pass the manufacturer's application and signed init packet verbatim to its standard DFU verifier.
  if(!dfu::Flash(target.port,app.image,[&](float p){report("writing",p,"");},&error,&app.signature)) throw std::runtime_error(error);
  report("verifying",1,"");
  const auto latest=fw::Version(package/"firmwares"/"dongle",*lh::doorman_boards::FindExact(4,true));
  for(int attempt=0;attempt<100;++attempt){
    std::this_thread::sleep_for(200ms);
    if(restore){
      for(const auto& stock:ins::FindIndexRadios())
        if(ins::Chip(stock)==ins::Chip(target.serial) && dfu::UsbDeviceLocation(0x28de,0x2102,stock)==location &&
           !receiverHub(0x2102,stock)) return 0;
    }else{
      for(const auto& d:ins::FindDoormanDongles()) if(d.board==4 && d.IndexRadio() && !d.hubPort && d.firmware &&
          dfu::DoormanUsbLocation(d.serial)==location && latest>0 && d.firmware==latest) return d.firmware;
    }
  }
  throw std::runtime_error("The command was sent but readback timed out.");
}

void validateUf2(const std::vector<uint8_t>& bytes,const Board& board){
  check(!bytes.empty() && bytes.size()%512==0 && bytes.size()<=8*1024*1024,"Invalid UF2 image.");
  const bool small=std::string(board.soc)=="nrf52833";
  const uint32_t base=board.softdevice?(small?0x27000:0x26000):0x1000;
  const uint32_t limit=small?0x60000:0xec000;
  std::map<uint32_t,uint32_t> spans;
  std::set<uint32_t> numbers;
  for(size_t offset=0;offset<bytes.size();offset+=512){
    const auto p=bytes.data()+offset;
    const auto address=word(p+12),length=word(p+16);
    check(word(p)==0x0a324655 && word(p+4)==0x9e5d5157 && word(p+508)==0x0ab16f30 &&
          word(p+8)==0x2000 && word(p+28)==(small?0x621e937au:0xada52840u) &&
          length>0 && length<=476 && address>=base && uint64_t(address)+length<=limit &&
          word(p+24)==bytes.size()/512 && word(p+20)<word(p+24) && numbers.insert(word(p+20)).second &&
          spans.emplace(address,address+length).second,"Invalid UF2 image or incompatible board layout.");
  }
  uint32_t previous=base;
  check(spans.begin()->first==base,"This image does not match the bootloader layout.");
  for(const auto& [start,end]:spans){check(start>=previous,"UF2 blocks overlap.");previous=end;}
}
Bus systemBus(){
  return {ins::FindDoormanDongles,ins::FindUf2Drives,dfu::FindBootloaderPortsWithIdentity,dfu::DoormanUsbLocation,
    ins::RebootToBootloader,
    [](const auto& drive,const auto& bytes,const Report& report){
      std::string error;
      if(!ins::WriteUf2Image(drive,bytes,&error,[&](float p){report("writing",p,"");})) throw std::runtime_error(error);
      ins::Eject(drive);
    },
    [](const auto& port,const auto& image,const Report& report){
      std::string error;
      if(!dfu::Flash(port,image,[&](float p){report("writing",p,"");},&error)) throw std::runtime_error(error);
    },[]{std::this_thread::sleep_for(200ms);}};
}
uint32_t flashOpenBoard(const Target& t,const Path& package,const Report& report,const Bus& bus){
  const auto kind=t.value("kind",std::string());
  const bool host=kind=="host";
  const Board* board=host?lh::doorman_boards::FindExact(t.value("board",-1),t.value("soft",false)):
                          lh::doorman_boards::Named(t.value("variant",std::string()));
  check(board && (std::string(board->bootloader)=="uf2" || std::string(board->bootloader)=="nordic_dfu"),
        "No compatible firmware image is available.");
  const bool uf2=std::string(board->bootloader)=="uf2";
  check(host || kind==(uf2?"uf2-drive":"dfu-port"),"The file type does not match the selected update method.");
  check(!host || t.value("bank",-1)==0,"The selected device changed. Refresh and retry.");
  auto application=prepare(t,*board,package);
  const auto serial=t.value(host?"parent":"serial",std::string());
  const auto location=host?bus.location(serial):t.value("location",std::string());
  check(!serial.empty() || (!uf2 && !location.empty()),"USB identity is unavailable. Reconnect and retry.");
  const auto beforeDrives=host && uf2?mapItems(bus.drives(),driveId):std::vector<identity::Uf2Candidate>{};
  const auto beforePorts=host && !uf2?mapItems(bus.ports(),portId):std::vector<identity::SerialCandidate>{};
  if(host){
    const auto current=currentHost(t,bus);
    report("bootloader",0,"");
    check(bus.reboot(current),"The receiver did not enter its bootloader.");
  }
  report(uf2?"waiting-drive":"waiting-port",0,"");
  bool sent=false;
  for(int attempt=0;attempt<(host?100:1) && !sent;++attempt){
    if(attempt) bus.tick();
    std::string error;
    size_t index=0;
    if(uf2){
      const auto drives=bus.drives();
      auto status=identity::SelectNewUf2Drive(beforeDrives,mapItems(drives,driveId),serial,board->soc,&index,&error);
      if(status==identity::PickStatus::Error) throw std::runtime_error(error);
      if(status!=identity::PickStatus::Matched) continue;
      const auto& drive=drives[index];
      check(host || ins::Utf8(drive.mount)==t.value("mount",std::string()),"The selected device changed. Refresh and retry.");
      const Board* actual=nullptr;
      if(!identity::ValidateUf2Layout(board->id,drive.softDevice,&actual,&error)) throw std::runtime_error(error);
      check(actual==board,"The bootloader reported a different SoftDevice layout.");
      if(!host) check((drive.is52840 && std::string(board->soc)=="nrf52840") || (drive.is52833 && std::string(board->soc)=="nrf52833"),
                       "The bootloader does not identify this processor.");
      report("writing",0,"");bus.writeUf2(drive,application.bytes,report);
    }else{
      const auto ports=bus.ports();
      auto status=identity::SelectNewNordicDfuPort(beforePorts,mapItems(ports,portId),serial,location,&index,&error);
      if(status==identity::PickStatus::Error) throw std::runtime_error(error);
      if(status!=identity::PickStatus::Matched) continue;
      check(host || ports[index].port==t.value("port",std::string()),"The selected device changed. Refresh and retry.");
      report("writing",0,"");bus.writeHex(ports[index].port,application.hex,report);
    }
    sent=true;
  }
  check(sent,uf2?"The matching UF2 drive did not appear.":"The matching DFU port did not appear.");
  report("verifying",1,"");
  for(int i=0;i<100;++i){
    bus.tick();
    for(const auto& d:bus.devices()){
      if(!location.empty() && bus.location(d.serial)!=location) continue;
      if(!identity::SerialMatches(serial,d.serial) && (host || location.empty() || uf2)) continue;
      if(d.board==board->id && d.softDeviceBuild==board->softdevice && d.firmware &&
         (!application.version || application.version==d.firmware)) return d.firmware;
    }
  }
  throw std::runtime_error("The command was sent but readback timed out.");
}
}
