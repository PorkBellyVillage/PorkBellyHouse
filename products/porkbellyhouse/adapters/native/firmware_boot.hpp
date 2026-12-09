#pragma once
#include "common/nordic_dfu.hpp"
#include "common/doorman_boards.hpp"
#include "drives.hpp"
#include "radio.hpp"
#include <nlohmann/json.hpp>

namespace pbh::firmware_boot {
using Target = nlohmann::json;
using Report = std::function<void(const std::string&,float,const std::string&)>;
using Board = lh::doorman_boards::Board;
using Path = std::filesystem::path;
namespace ins = openhouse::installer;
struct Bus {
  std::function<std::vector<ins::DoormanDongleInfo>()> devices;
  std::function<std::vector<ins::Uf2Drive>()> drives;
  std::function<std::vector<lh::dfu::BootloaderPort>()> ports;
  std::function<std::string(const std::string&)> location;
  std::function<bool(const ins::DoormanDongleInfo&)> reboot;
  std::function<void(const ins::Uf2Drive&,const std::vector<uint8_t>&,const Report&)> writeUf2;
  std::function<void(const std::string&,const lh::dfu::Image&,const Report&)> writeHex;
  std::function<void()> tick;
};
Bus systemBus();
void validateUf2(const std::vector<uint8_t>& bytes,const Board& board);
uint32_t flashOpenBoard(const Target& target,const Path& package,const Report& report,const Bus& bus=systemBus());
bool signedPackageAvailable(const Path& package);
uint32_t flashSignedIndex(const Target& target,const Path& package,const Report& report);
}
