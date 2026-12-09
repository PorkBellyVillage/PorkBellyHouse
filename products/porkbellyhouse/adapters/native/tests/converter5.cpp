#include "device_type.hpp"
#include <fstream>
#include <iostream>

namespace ins=openhouse::installer;
namespace fs=std::filesystem;
int main(int argc,char** argv){
  if(argc==3 && std::string(argv[1])=="/serial"){
    // The test's imitation of lighthouse_console only recognizes this synthetic serial.
    if(std::string(argv[2])!="LHR-STAGE5-TEST") return 2;
    const auto model=fs::path(std::getenv("PBH_TEST_CONFIG"));
    std::cout<<"lh> "<<std::flush;
    for(std::string command;std::getline(std::cin,command);){
      if(command=="exit") break;
      if(command.starts_with("downloadconfig ")) fs::copy_file(model,command.substr(15),fs::copy_options::overwrite_existing);
      else if(command.starts_with("uploadconfig ")){
        if(!std::getenv("PBH_TEST_STALE_READBACK")) fs::copy_file(command.substr(13),model,fs::copy_options::overwrite_existing);
        std::cout<<"Wrote the contents of the config\n";
      } else return 3;
      std::cout<<"lh> "<<std::flush;
    }
    return 0;
  }
  if(argc!=3 || !std::getenv("PBH_TEST_CONFIG")) return 2;
  const auto target=std::string(argv[2])=="tracker"?ins::DeviceKind::Tracker:ins::DeviceKind::Controller;
  std::string error;
  bool ok=ins::SetDeviceKind(fs::u8path(argv[1]),"LHR-STAGE5-TEST",0x2012,target,[](auto&){},&error);
  if(!ok) std::cerr<<error;
  return ok?0:1;
}
