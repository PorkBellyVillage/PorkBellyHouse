#include "snapshot.hpp"
#include <iostream>
int main() {
  using namespace pbh;
  dongle::DongleState a;
  a.serial = "OHDG-12345678A";
  Known cache, live;
  if (receiver(a, 1, live, cache)["ready"] != false) return 1;
  a.open = true; a.firmware = 56; a.board = 1; a.slotCount = 10;
  a.slots[0].used = a.slots[0].active = true;
  a.slots[0].pairId = "11";
  a.slots[0].lossPercent = 0;
  live[a.serial + "/0"] = {"LHR-A","Tracker","driver"};
  live["OHDG-12345678B/0"] = {"LHR-B","Controller","driver"};
  auto b = a;
  b.serial = "OHDG-12345678B"; b.slotCount = 8; b.slots[0].pairId = "22";
  auto first = receiver(a, 1, live, cache), second = receiver(b, 2, live, cache);
  if (first["slots"].size() != 10 || second["slots"].size() != 8 ||
      first["slots"][0]["serial"] != "LHR-A" || second["slots"][0]["serial"] != "LHR-B" ||
      first["slots"][0]["loss"] != 0 || first.contains("cycle_us") ||
      first["slots"][1].contains("loss") || first["board"] != "Holyiot 21017") return 2;
  a.slots[0].active = false;
  auto offline = receiver(a, 1, {}, cache)["slots"][0];
  if (offline["source"] != "remembered" || offline["serial"] != "LHR-A" || offline.contains("rate")) return 3;
  a.slots[0].pairId = "new";
  if (!receiver(a, 3, {}, cache)["slots"][0]["serial"].get<std::string>().empty()) return 4;
  a.open = false; a.error = "USB";
  if (!receiver(a, 3, {}, cache)["slots"].empty()) return 5;
  b.board = 255;
  const auto unknown = receiver(b, 2, {}, cache);
  if (unknown["board"] != "#255" || !unknown["ready"].get<bool>()) return 6;
  b.board = 9;
  const auto* board = lh::doorman_boards::Find(b.board, b.softdeviceVariant);
  const auto label = receiver(b, 2, {}, cache)["board"];
  if (label != (board ? "SK Cheesecake Receiver 33" : "#9")) return 7;
  b.slots[0].imuHz = 200;
  b.slots[0].lightPerSec = 90;
  b.slots[0].nickname = "Left foot";
  b.slots[0].nameRead = true;
  auto named = receiver(b,2,live,cache)["slots"][0];
  if (named["nickname"] != "Left foot" || named["model"] != "Controller" || named["device"] != "Left foot" ||
      named["imu_hz"] != 200 || named["light_hz"] != 90) return 8;
  b.slots[0].nickname.clear();
  std::map<std::string,std::string> localNames{{"22","Legacy nickname"}};
  if (receiver(b,2,live,cache,localNames)["slots"][0]["device"] != "Controller") return 9;
  b.firmware = 3;
  if (receiver(b,2,live,cache,localNames)["slots"][0]["device"] != "Legacy nickname") return 10;
  std::cout << "Two serials, capacities, identity, USB read error, board names, zero and missing readings verified.\n";
}
