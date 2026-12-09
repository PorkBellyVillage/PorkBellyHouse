#include "../spatial5.hpp"
#include <iostream>

using pbh::spatial5::json;
using pbh::spatial5::validated;
int main() {
  const json source={
    {"fresh",true},{"generation",3},{"room",{{"id","room-a"},{"epoch",9}}},
    {"calibration",{{"available",true}}},
    {"devices",{{{"serial","LHR-01"},{"role","tracker"},{"connected",true}},
                {{"serial","LHR-HMD"},{"role","hmd"},{"connected",true}}}},
    {"bases",{{{"serial","LHB-A"},{"lh2",true}},{{"serial","LHB-B"},{"lh2",false}}}},
    {"management",{{"manage",true},{"adapter",true},{"stations",{{{"serial","LHB-A"},{"busy",false}},{{"serial","LHB-B"},{"busy",false}}}}}}
  };
  auto rejects=[&](json cmd) {
    try{validated(source,cmd);}catch(const std::exception&){return true;}return false;
  };
  const json cal={{"cmd","calibrate"},{"room","room-a"},{"epoch",9},{"generation",3}};
  if (validated(source,cal)!=json{{"cmd","calibrate"},{"action","floorControllers"}}) return 1;
  auto changed=cal;changed["room"]="room-b";if(!rejects(changed))return 2;
  changed=cal;changed["epoch"]=99;if(!rejects(changed))return 3;
  changed=cal;changed["generation"]=1;if(!rejects(changed))return 4;
  if(!rejects({{"cmd","imu"},{"serial","LHR-HMD"},{"enabled",false},{"generation",3}}))return 5;
  if(!rejects({{"cmd","basePower"},{"serial","LHB-B"},{"state","standby"},{"generation",3}}))return 6;
  if(!rejects({{"cmd","baseChannel"},{"serial","LHB-A"},{"channel",17},{"generation",3}}))return 7;
  if(!rejects({{"cmd","record"},{"on",true},{"generation",3}}))return 8;
  auto cmd=json{{"cmd","identify"},{"serial","LHR-01"},{"id",42},{"generation",3},{"extra","foo"}};
  if(validated(source,cmd)!=json{{"cmd","identify"},{"serial","LHR-01"}})return 9;
  return 0;
}

