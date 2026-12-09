#include "firmware-guides.hpp"
#include "common/dongle_firmware.hpp"
#include "common/nordic_dfu.hpp"
#include "common/slimevr_flash.hpp"
#include "driver_install.hpp"
#include "drives.hpp"
#include "radio.hpp"
#include <hidapi/hidapi.h>
#include <charconv>
#include <chrono>
#include <memory>
#include <optional>
#include <set>
#include <thread>

// The same storage identity is used by the upstream UF2 detector.
namespace openhouse::installer { std::string UsbSerialForDrive(const Drive&); }

namespace pbh::firmware_guides {
namespace {
namespace ins = openhouse::installer;
namespace boards = lh::doorman_boards;
namespace fs = std::filesystem;
using Json = nlohmann::json;
using namespace std::chrono_literals;

void require(bool ok, const std::string& reason) { if (!ok) throw std::runtime_error(reason); }
bool regular(const fs::path& path) {
  std::error_code ec;
  return fs::is_regular_file(path, ec);
}

fs::path baseImage(const fs::path& package, const fs::path& vr, bool restore) {
  if (restore && vr.empty()) return {};
  const fs::path dir = restore ? vr / "tools/lighthouse/firmware/lighthouse_tx/archive/htc_2.0"
                                : package / "firmwares/basestation";
  fs::path result;
  int version = -1;
  std::error_code ec;
  for (fs::directory_iterator it(dir, ec), end; !ec && it != end; it.increment(ec)) {
    const auto path = it->path();
    if (!regular(path) || path.extension() != ".bin") continue;
    const auto name = path.stem().string();
    if (restore) {
      constexpr std::string_view prefix = "lighthouse_tx_htc_2_0-";
      if (!name.starts_with(prefix)) continue;
      int candidate = -1;
      const auto [last, error] = std::from_chars(name.data() + prefix.size(), name.data() + name.size(), candidate);
      if (error == std::errc{} && last == name.data() + name.size() && candidate > version) {
        result = path;
        version = candidate;
      }
    } else if (name.starts_with("lhbs-") || name == "lhbs") {
      if (!result.empty()) return {}; // installing from an ambiguous package needs an explicit choice
      result = path;
    }
  }
  return result;
}

Json target(std::string group, std::string kind, std::string id, std::string model) {
  return {{"group",group},{"kind",kind},{"key",kind+"/"+id},{"parent",id},{"identifier",id},
          {"model",model},{"online",true},{"install",""},{"restore",""},{"note",""}};
}

std::string baseIdentity(const ins::Drive& d) {
  auto serial = ins::UsbSerialForDrive(d);
  return serial.empty() ? ins::Utf8(d.mount) : serial;
}

void listBase(Json& out, const fs::path& package, const fs::path& vr) {
  const auto install = baseImage(package, vr, false), restore = baseImage(package, vr, true);
  for (const auto& d : ins::FindBaseStations()) {
    std::string current;
    auto t = target("base","base",baseIdentity(d),"Lighthouse 1.0");
    t["mount"] = ins::Utf8(d.mount);
    t["identifier"] = d.name;
    t["key"] = "base/" + ins::Utf8(d.mount);
    if (ins::ReadBaseStation(d,&current)) {
      t["before"] = std::hash<std::string>{}(current);
      if (!install.empty()) t["install"] = "base-install";
      if (!restore.empty()) t["restore"] = "base-restore";
      if (install.empty()) t["installNote"] = "Packaged base station image not found.";
      if (restore.empty()) t["restoreNote"] = "SteamVR's base station firmware not found";
    } else t["note"] = "Could not read the selected bootloader.";
    out.push_back(std::move(t));
  }
}

std::string runBase(bool restore, const Json& t, const fs::path& package, const Report& report) {
  const auto path = baseImage(package,ins::FindSteamVR().root,restore);
  std::string image,error,current;
  require(!path.empty() && ins::ReadFile(path,&image),"Firmware image not found.");
  error = ins::CheckBaseStationImage(image);
  require(error.empty(),error);
  auto selected = [&]() -> std::optional<ins::Drive> {
    for (const auto& d : ins::FindBaseStations())
      if (ins::Utf8(d.mount) == t.value("mount","") && baseIdentity(d) == t.value("parent","")) return d;
    return {};
  };
  auto drive = selected();
  require(drive && ins::ReadBaseStation(*drive,&current),"The selected device is no longer connected.");
  require(t.at("before").get<size_t>() == std::hash<std::string>{}(current),"The target changed. Detect devices again.");
  if (current.compare(0,image.size(),image) == 0) {
    ins::Eject(*drive);
    return "This firmware is already installed";
  }
  report("writing",0,ins::Utf8(path.filename()));
  const bool written = ins::WriteBaseStation(*drive,image,&error,[&](float f){report("writing",f,"");});
  require(written,error);
  const auto original = *drive;
  ins::Eject(*drive);
  report("verifying",1,"Unplug the base station power. Hold its rear button and reconnect power to verify.");
  bool unplugged = false;
  const auto end = std::chrono::steady_clock::now() + 90s;
  while (std::chrono::steady_clock::now() < end) {
    std::this_thread::sleep_for(600ms);
    drive = selected();
    if (!drive) {
      std::error_code ec;
      // On Linux an unmounted but still connected block device is not a power cycle.
      if (original.device.empty() || !fs::exists(original.device,ec)) unplugged = true;
      continue;
    }
    if (!unplugged) continue;
    const bool match = ins::ReadBaseStation(*drive,&current) && current.compare(0,image.size(),image) == 0;
    ins::Eject(*drive);
    require(match,"Firmware readback did not match the image.");
    return "Firmware verified. Disconnect USB and power cycle the base station.";
  }
  throw std::runtime_error("Image written. Reconnect in bootloader mode and run the same operation to verify it.");
}

fs::path radioImage(const fs::path& package, ins::RadioFamily family) {
  if (family == ins::RadioFamily::Unsupported) return {};
  return package / "firmwares/radio" / (family == ins::RadioFamily::Newer ? "doorman-radio-wm3.fw" : "doorman-radio-neo.bin");
}

// A Doorman wireless radio reports a slot label instead of its device serial.
// Bind writes to the paired eight-byte identity, including after a re-pair in the same slot.
std::string pairIdentity(const ins::WirelessDevice& d) {
  if (d.route == ins::Route::Watchman) return d.serial;
  if (d.slot < 0 || d.slot >= 32) return {};
  std::unique_ptr<hid_device, decltype(&hid_close)> dev(hid_open_path(d.donglePath.c_str()),hid_close);
  if (!dev) return {};
  const uint8_t offset = uint8_t(d.slot/6*6), sequence = 0xfe;
  unsigned char request[65] = {0,0x25,sequence,offset};
  if (hid_write(dev.get(),request,sizeof(request)) < 0) return {};
  const auto end = std::chrono::steady_clock::now()+500ms;
  const int at = 3+(d.slot-offset)*10;
  while (std::chrono::steady_clock::now()<end) {
    uint8_t reply[65]{};
    const int n = hid_read_timeout(dev.get(),reply,sizeof(reply),30);
    if (n < 0) break;
    if (n < at+10 || reply[0]!=0x25 || reply[1]!=sequence || reply[2]!=0) continue;
    if (!reply[at] || !reply[at+1]) break;
    constexpr char digits[] = "0123456789ABCDEF";
    std::string id;
    for (int i=0;i<8;++i) {
      const auto v = reply[at+2+i];
      id.push_back(digits[v>>4]); id.push_back(digits[v&15]);
    }
    return id;
  }
  return {};
}

void listWireless(Json& out, const fs::path& package, const fs::path& vr) {
  auto devices = ins::FindWirelessDevices();
  auto models = vr.empty() ? std::vector<ins::StockModel>{} : ins::StockModels(vr);
  for (const auto& d : devices) {
    auto t = target("wireless","wireless",d.Key(),d.model.name);
    const auto identity = pairIdentity(d);
    t["serial"] = identity;
    t["identifier"] = d.dongle + " · " + (identity.empty() ? d.serial : identity);
    t["hwid"] = d.model.hwid;
    t["firmware"] = d.radioVersion;
    if (identity.empty() || !d.model.known || d.model.family == ins::RadioFamily::Unsupported) {
      t["note"] = "The device identity or radio family could not be verified.";
    } else {
      ins::RadioImage image;
      std::string error;
      if (!ins::LoadRadioImage(radioImage(package,d.model.family),&image,&error) || image.family!=d.model.family)
        t["installNote"]="No compatible firmware image is available.";
      else if (ins::IsDoormanRadio(d.radioVersion) && image.version<d.radioVersion)
        t["installNote"]="The packaged firmware is older than the device.";
      else t["install"]="wireless-install";
      const auto stock = vr.empty()?fs::path{}:ins::StockRadioImage(vr,d.model.hwid);
      if (regular(stock)) { t["restore"]="wireless-restore"; t["stockHwid"]=d.model.hwid; }
      else if (d.route == ins::Route::Doorman && ins::IsDoormanRadio(d.model.hwid)) {
        bool haveVariants=false;
        for (const auto& m : models) if (m.family == d.model.family && regular(m.image)) {
          auto variant = t;
          variant["key"]=t.at("key").get<std::string>()+"/stock/"+std::to_string(m.hwid);
          variant["install"]=""; variant["only"]="restore"; variant["restore"]="wireless-restore";
          variant["choice"]=m.name; variant["stockHwid"]=m.hwid; out.push_back(std::move(variant));
          haveVariants=true;
        }
        if (haveVariants) t["only"]="flash";
        else t["restoreNote"]="No matching stock firmware found.";
      } else t["restoreNote"]="No matching stock firmware found.";
    }
    out.push_back(std::move(t));
  }
}

std::string runWireless(bool restore, const Json& t, const fs::path& package, const Report& report) {
  auto devices = ins::FindWirelessDevices();
  for (const auto& d : devices) if (d.Key() == t.value("parent","")) {
    const auto id = pairIdentity(d);
    require(!id.empty() && id==t.value("serial","") && d.model.known && d.model.hwid==t.at("hwid").get<uint32_t>() &&
            d.radioVersion==t.at("firmware").get<uint32_t>(),"The target changed. Detect devices again.");
    fs::path file = radioImage(package,d.model.family);
    if (restore) {
      const auto vr = ins::FindSteamVR().root;
      require(!vr.empty(),"SteamVR was not found.");
      const auto hw = t.at("stockHwid").get<uint32_t>();
      require(hw==d.model.hwid || (d.route==ins::Route::Doorman && ins::IsDoormanRadio(d.model.hwid) &&
              ins::ModelFor(hw).family==d.model.family),"The selected radio model is incompatible.");
      file = ins::StockRadioImage(vr,hw);
    }
    ins::RadioImage image;
    std::string error;
    const bool loaded = regular(file) && ins::LoadRadioImage(file,&image,&error);
    require(loaded && image.family==d.model.family && image.version!=0,"Firmware package does not match the device.");
    require(restore != ins::IsDoormanRadio(image.version),"The firmware source does not match this operation.");
    if (!restore && ins::IsDoormanRadio(d.radioVersion))
      require(image.version>=d.radioVersion,"The packaged firmware is older than the device.");
    if (image.version==d.radioVersion) return "This firmware is already installed";
    require(pairIdentity(d)==id,"The target changed. Detect devices again.");
    const bool sent=ins::FlashWireless(d,image,[&](float f,const std::string& s){report("writing",f,s);},&error);
    require(sent,error);
    return restore ? "Radio accepted the image. Turn the device back on and pair it to its original receiver."
                   : "Radio accepted the image. Turn the device back on to finish installation.";
  }
  throw std::runtime_error("The selected device is no longer connected.");
}

void listOpen(Json& out,const fs::path& package) {
  auto variants = [&](Json t, const ins::Uf2Drive* disk) {
    bool found=false;
    for (const auto& b: boards::kBoards) {
      if (std::string_view(b.bootloader)!=(disk?"uf2":"nordic_dfu") ||
          !regular(lh::dongle_firmware::Zip(package/"firmwares/dongle",b))) continue;
      if (disk) {
        const boards::Board* checked=nullptr;
        const auto* identified=boards::BySlimeVrBoard(disk->board,disk->model);
        if ((identified && identified->id != b.id) || disk->usbSerial.empty() || (disk->is52833 && std::string_view(b.soc)!="nrf52833") ||
            (disk->is52840 && std::string_view(b.soc)!="nrf52840") ||
            !lh::slimevr_flash::ValidateUf2Layout(b.id,disk->softDevice,&checked,nullptr) || checked!=&b) continue;
      } else if (t.at("serial")=="" && t.at("location")=="") continue;
      auto v=t;
      v["variant"]=b.name;
      v["choice"]=std::string(b.display)+(disk?(b.softdevice?" · SoftDevice":" · No SoftDevice"):"");
      v["key"]=t.at("key").get<std::string>()+"/"+b.name;
      v["install"]="open-guide";
      out.push_back(std::move(v)); found=true;
    }
    if(!found) {t["note"]="No compatible package or verifiable USB identity.";out.push_back(std::move(t));}
  };
  for (const auto& p:lh::dfu::FindBootloaderPortsWithIdentity()) {
    auto t=target("receiver","dfu-port",p.port,"Nordic DFU");
    t["serial"]=p.serial;t["location"]=p.location;t["port"]=p.port;t["only"]="flash";
    variants(std::move(t),nullptr);
  }
  for (const auto& disk:ins::FindUf2Drives()) {
    auto t=target("receiver","uf2-drive",ins::Utf8(disk.mount),disk.model.empty()?"UF2":disk.model);
    t["serial"]=disk.usbSerial;t["mount"]=ins::Utf8(disk.mount);t["location"]="";
    t["boardId"]=disk.board;t["softDevice"]=disk.softDevice;t["only"]="flash";
    variants(std::move(t),&disk);
  }
}

void listSpecial(Json& out,const fs::path& vr) {
  auto stock=ins::FindIndexRadios();
  std::vector<std::string> boot;
  for(const auto& p:lh::dfu::FindValveBootloaders()) boot.push_back(p.serial);
  std::set<std::string> neko;
  for(const auto& r:ins::FindNekoVrRadios(stock,boot,ins::FindDoormanDongles())) {
    neko.insert(r.serial);
    auto t=target("receiver","neko",r.serial,"NekoVR");
    t["identifier"]=r.hub+" · "+std::to_string(r.port)+" · "+r.serial;
    if(r.state==ins::NekoVrRadio::State::Doorman && r.dongle.Banked()) {
      t["install"]="host-page";t["host"]=r.dongle.serial;
    } else t["installNote"]="No compatible firmware image is available.";
    t["restoreNote"]="A matching signed NekoVR factory image is required for restoration.";
    out.push_back(std::move(t));
  }
  auto add=[&](const std::string& serial,bool isBoot) {
    if(neko.count(serial) || !serial.ends_with("-RYB")) return;
    auto t=target("receiver",isBoot?"index-boot":"index-stock",serial,"Valve Index");
    t["serial"]=serial;
    if(!indexHeadsetRadio(serial,isBoot)) {
      t["model"]="Unidentified radio";
      t["restoreNote"]="Connect the Index headset and its companion radio to verify the target.";
    }
    else if(!vr.empty() && !ins::IndexRadioPackage(ins::Utf8(vr)).empty()) t["restore"]="special-restore";
    else t["restoreNote"]="No matching stock firmware found.";
    t["installNote"]="Use the original signed SteamVR package to restore the Index radio.";
    out.push_back(std::move(t));
  };
  for(const auto& serial:stock) add(serial,false);
  for(const auto& serial:boot) add(serial,true);
}
} // namespace

bool indexHeadsetRadio(const std::string& serial, bool bootloader) {
  if (!serial.ends_with("-RYB")) return false;
  const auto hub = [](uint16_t pid, const std::string& serialNumber) -> std::string {
    const auto location = lh::dfu::UsbDeviceLocation(0x28de,pid,serialNumber);
    if (location.empty()) return {};
#ifdef _WIN32
    const auto last = location.rfind("#USB(");
    return last==std::string::npos ? std::string{} : location.substr(0,last);
#else
    return fs::path(location).parent_path().string();
#endif
  };
  const auto parent=hub(bootloader?0x2104:0x2102,serial);
  if (parent.empty()) return false;
  for (const auto& other:ins::FindIndexRadios())
    if (other.ends_with("-LYM") && hub(0x2102,other)==parent) return true;
  return false;
}

nlohmann::json scan(const fs::path& package) {
  Json out=Json::array();
  auto vr=ins::FindSteamVR().root;
  listBase(out,package,vr);
  listOpen(out,package);
  listWireless(out,package,vr);
  listSpecial(out,vr);
  return out;
}

std::string run(const std::string& action,const Json& t,const fs::path& package,const Report& report) {
  if ((action=="base-install"||action=="base-restore") && t.at("kind")=="base")
    return runBase(action=="base-restore",t,package,report);
  if ((action=="wireless-install"||action=="wireless-restore") && t.at("kind")=="wireless")
    return runWireless(action=="wireless-restore",t,package,report);
  throw std::runtime_error("Unsupported operation.");
}
} // namespace pbh::firmware_guides
