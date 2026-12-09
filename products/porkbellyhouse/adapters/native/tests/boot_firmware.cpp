#include "../firmware_boot.hpp"
#include <fstream>
#include <iostream>

namespace boot=pbh::firmware_boot;
using json=boot::Target;
void expect(bool b){if(!b) throw std::runtime_error("Unexpected virtual USB state");}
int main(int argc,char** argv){
  try{
    if(argc==3 && std::string(argv[1])=="signed") return boot::signedPackageAvailable(argv[2])?0:1;
    expect(argc==3);
    auto fixtures=boot::Path(argv[1]);auto name=std::string(argv[2]);
    std::ifstream input(fixtures/"target.json");
    const auto t=json::parse(input);
    const bool uf2=t.value("route",std::string())=="uf2";
    bool entered=false,sent=false;
    const std::string serial="OHDG-A1B2C3D410203040";
    const std::string swapped="10203040A1B2C3D4";
    boot::Bus bus;
    bus.location=[&](auto s){return s==serial?std::string("usb-test-port-2"):std::string("usb-test-port-7");};
    bus.devices=[&]{
      boot::ins::DoormanDongleInfo d;
      d.serial=serial;d.board=uf2?0:1;d.firmware=sent?66:34;
      if(sent && name=="wrong-readback") d.serial="OHDG-OTHER-BOARD";
      return std::vector{d};
    };
    bus.reboot=[&](const auto& d){expect(!entered && d.serial==serial);entered=true;return true;};
    bus.ports=[&]{
      std::vector<lh::dfu::BootloaderPort> out{{"COM123","OLD","usb-test-port-1"}};
      if(entered){
        out.push_back({"COM124",swapped,"usb-test-port-7"});
        if(name!="wrong-port") out.push_back({"COM125","AABBCCDDEEFF","usb-test-port-2"});
        if(name=="ambiguous") out.push_back({"COM126",swapped,"usb-test-port-2"});
      }
      return out;
    };
    bus.drives=[&]{
      std::vector<boot::ins::Uf2Drive> out;
      if(entered){
        boot::ins::Uf2Drive d;d.mount=fixtures/"WRONG";d.usbSerial="OTHER";d.is52840=true;d.softDevice="none";out.push_back(d);
        d.mount=fixtures/"MATCH";d.usbSerial=swapped;
        if(name=="bad-layout") d.softDevice="S140 6.1.1";
        out.push_back(d);
      }
      return out;
    };
    bus.writeHex=[&](const auto& port,const auto& image,const auto&){
      expect(port=="COM125" && entered && image.base==0x1000 && image.data.size()==256);
      sent=true;
    };
    bus.writeUf2=[&](const auto& d,const auto& data,const auto&){
      expect(d.mount==fixtures/"MATCH" && entered && data.size()==512);
      sent=true;
    };
    bus.tick=[]{};
    std::vector<std::string> phases;
    try {
      const auto version=boot::flashOpenBoard(t,fixtures,[&](const auto& phase,float,const auto&){phases.push_back(phase);},bus);
      expect(name=="ok" && version==66 && entered && sent && phases.front()=="bootloader" && phases.back()=="verifying");
    }catch(const std::exception& e){
      if(name=="ok") throw;
      std::string message=e.what();
      if(name=="file-changed") expect(!entered && !sent && message.find("changed")!=std::string::npos);
      else if(name=="bad-image") expect(!entered && !sent && message.find("UF2")!=std::string::npos);
      else if(name=="wrong-readback") expect(entered && sent && message.find("readback")!=std::string::npos);
      else expect(entered && !sent && (message.find("DFU")!=std::string::npos || message.find("SoftDevice")!=std::string::npos || message.find("Nordic")!=std::string::npos));
    }
    return 0;
  }catch(const std::exception& e){std::cerr<<e.what()<<std::endl;return 1;}
}
