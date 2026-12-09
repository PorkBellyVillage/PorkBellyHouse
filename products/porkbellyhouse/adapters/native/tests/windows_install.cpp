#include "../repair_job.hpp"
#include "shortcuts.hpp"
#include <iostream>
#include <fstream>
#include <windows.h>
namespace pbh { RepairBackend& systemRepair(); }
namespace fs = std::filesystem;
namespace i = openhouse::installer;
namespace openhouse::installer {extern std::vector<Shortcut> recordedShortcuts; extern fs::path recordedHandler;}
void require(bool ok,const char* message){if(!ok)throw std::runtime_error(message);}
int main(int argc, char** argv) {
  // Create a fresh directory first. No writes to a pre-existing Steam library or profile.
  auto root=fs::temp_directory_path()/("pbh-repair-test-"+std::to_string(GetCurrentProcessId())+"-"+std::to_string(GetTickCount64()));
  if(!fs::create_directory(root)) return 2;
  try {
    const auto profile=root/"profile";
    require(SetEnvironmentVariableW(L"APPDATA",profile.c_str()) && SetEnvironmentVariableW(L"LOCALAPPDATA",profile.c_str()),"isolated profile");
    const auto cache=profile/"openhouse/package";
    const auto vr=root/"Steam/steamapps/common/SteamVR", bin=vr/"drivers/lighthouse/bin/win64";
    require(i::DataDirectory()==profile/"openhouse" && i::ConfigDirectory()==profile/"lh","unexpected profile paths");
    const bool unified=i::ExeDirectory().parent_path().filename()=="versions";
    const auto config=root/"Steam/config";
    fs::create_directories(config);
    std::ofstream(config/"appconfig.json") << R"({"manifest_paths":["other-app.vrmanifest"]})";
    const std::string stock="original fixture driver";
    std::string payload="liblh session started;openhouse-version:" LH_VERSION_BASE ";offline fixture";
    fs::create_directories(cache/"apps"); fs::create_directories(bin);
    std::ofstream(bin/"driver_lighthouse.dll")<<stock;
    if (argc == 2) {
      fs::copy(fs::absolute(argv[1]),cache,fs::copy_options::recursive | fs::copy_options::overwrite_existing);
      require(i::ReadFile(cache/"driver_lighthouse.dll",&payload),"offline payload");
    } else {
      std::ofstream(cache/"driver_lighthouse.dll")<<payload;
      std::ofstream(cache/"VERSION.txt")<<LH_VERSION_BASE;
      std::ofstream(cache/"openhouse-installer.exe")<<"fixture";
      std::ofstream(cache/"apps/openhouse-overlay.exe")<<"fixture";
    }
    i::RememberSteamVR(vr);
    auto& native=pbh::systemRepair(); auto inspect=native.inspect();
    const auto source = unified ? i::ExeDirectory()/"payload" : cache;
    require(inspect.reason.empty() && i::Path(inspect.path)==vr && inspect.package==source,"isolated install target");
    bool injected = false;
    try {
      native.apply(inspect,[&](const std::string& phase) {
        if (phase == "verifying") { injected = true; throw std::runtime_error("injected failure after writing"); }
      });
    } catch (const std::exception&) { if (!injected) throw; }
    std::string bytes;
    require(injected && i::ReadFile(bin/"driver_lighthouse.dll",&bytes) && bytes==stock,"failed installation did not restore previous bytes");
    native.apply(inspect,[](const std::string&){});
    require(native.verify(inspect),"installed version readback");
    require(i::ReadFile(bin/"driver_lighthouse.dll.stock",&bytes) && bytes==stock,"stock backup");
    if(unified){
      const auto entry=i::ExeDirectory().parent_path().parent_path()/"PorkBellyHouse.exe";
      require(i::recordedShortcuts.size()==1 && i::recordedShortcuts.front().exe==entry && i::recordedHandler==entry,"unified menu and URI registration");
      const auto data=i::DataDirectory();
      std::string manifest;
      require(i::ReadFile(data/"openhouse-overlay.vrmanifest",&manifest) && manifest.find("--overlay --driver")!=std::string::npos,"SteamVR overlay arguments");
      require(i::ReadFile(config/"vrappconfig/openhouse.overlay.vrappconfig",&manifest) && nlohmann::json::parse(manifest).at("autolaunch")==true,"SteamVR autolaunch");
      require(i::ReadFile(config/"appconfig.json",&manifest) && nlohmann::json::parse(manifest).at("manifest_paths").size()==2,"existing SteamVR registration");
      require(fs::is_regular_file(data/"pbh-vr-overlay.exe") && fs::is_regular_file(data/"openhouse-basestations.exe") && fs::is_regular_file(data/"lighthouse.dll"),"overlay / BLE handoff");
      require(i::ReadFile(cache/"pbh-workbench-path.txt",&bytes) && i::Path(bytes)==entry,"cached installer handoff");
      std::ofstream(bin/"driver_lighthouse.dll",std::ios::binary|std::ios::trunc)<<"liblh session started;openhouse-version:0.9.0;";
      fs::rename(source,i::ExeDirectory()/"detached-payload");
      auto upgrade=native.inspect();
      require(upgrade.intent=="update" && upgrade.package==cache,"older driver upgrade from offline cache");
      native.apply(upgrade,[](const std::string&){});
      require(native.verify(upgrade),"older driver upgraded");
      fs::rename(i::ExeDirectory()/"detached-payload",source);
    }
    native.apply(inspect,[](const std::string&){});
    require(i::ReadFile(bin/"driver_lighthouse.dll.stock",&bytes) && bytes==stock,"repair overwrote backup");
    require(i::ReadFile(bin/"driver_lighthouse.dll",&bytes) && bytes==payload,"installed bytes");
    fs::remove(bin/"driver_lighthouse.dll.stock");
    require(native.inspect().reason=="no_backup","missing backup accepted");
    auto stockPath = bin/"driver_lighthouse.dll.stock";
    require(native.inspect(true).reason=="no_backup","uninstall accepted missing backup");
    fs::remove(cache/"VERSION.txt");
    std::ofstream(stockPath,std::ios::binary)<<payload;
    auto removal = native.inspect(true);
    require(removal.reason.empty() && removal.removing && !removal.alreadyStock,"uninstall requires a package");
    bool rejected=false;
    try { native.apply(removal,[](const std::string&){}); } catch(const std::exception&) {rejected=true;}
    require(rejected && fs::exists(stockPath),"invalid backup was consumed");
    std::ofstream(stockPath,std::ios::binary|std::ios::trunc)<<stock;
    native.apply(removal,[](const std::string&){});
    require(native.verify(removal) && i::ReadFile(bin/"driver_lighthouse.dll",&bytes) && bytes==stock,"stock readback failed");
    require(native.inspect(true).alreadyStock,"original driver not recognized after uninstall");
    if(unified)require(i::recordedHandler.empty() && i::recordedShortcuts.empty() &&
        !fs::exists(i::DataDirectory()/"openhouse-overlay.vrmanifest") && !fs::exists(i::DataDirectory()/"pbh-vr-overlay.exe") &&
        !fs::exists(config/"vrappconfig/openhouse.overlay.vrappconfig") && i::ReadFile(config/"appconfig.json",&bytes) &&
        nlohmann::json::parse(bytes).at("manifest_paths")==nlohmann::json::array({"other-app.vrmanifest"}),"uninstall integrations");
    std::ofstream(stockPath,std::ios::binary)<< "older stock from before SteamVR updated";
    auto cleanup=native.inspect(true);
    require(!cleanup.alreadyStock && cleanup.intent=="cleanup","leftover integration not recognized");
    native.apply(cleanup,[](const std::string&){});
    require(native.verify(cleanup) && i::ReadFile(bin/"driver_lighthouse.dll",&bytes) && bytes==stock,"cleanup replaced SteamVR's newer driver");
    std::cout<<"Uninstall, stock readback and invalid backup checks passed.\n";
    std::cout<<"Isolated SteamVR install, rollback, repeat repair, byte/version readback and missing-backup checks passed.\n";
    fs::remove_all(root);
  } catch(const std::exception& e){std::cerr<<e.what()<<'\n';return 1;}
}

