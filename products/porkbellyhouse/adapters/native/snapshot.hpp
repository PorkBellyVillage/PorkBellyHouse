#pragma once
#include "dongle.hpp"
#include <algorithm>
#include <bit>
#include <map>
#include <nlohmann/json.hpp>

namespace pbh {
namespace dongle = openhouse::dongle;
using json = nlohmann::json;
using Id = dongle::Identity;
using Known = std::map<std::string, Id>;

inline size_t aliasByteLimit(int firmware) {
  return firmware >= 0x003B ? 43 : firmware >= 0x0025 ? 59 : 63;
}

struct BulkIdentity {
  std::string signature;
  size_t count{};
};

// The background reader already observes the one-second counter poll on every page.
// Send the last measured interval and its source clock, without another USB request.
template<class Slot> void radioSample(json& row, const Slot& s) {
  if constexpr (requires { s.radioSampleAt; s.sampleFlags; }) {
    if (s.radioSampleAt <= 0 || s.sampleFlags.empty()) return;
    auto& sample = row["radio"];
    sample["at_ms"] = static_cast<uint64_t>(s.radioSampleAt * 1000);
    const auto flags = s.sampleFlags.back();
    if (flags & 1) {
      if (flags & 2) sample["loss"] = s.lossHistory.back();
      if (s.rssiHistory.back() < 0) sample["signal"] = s.rssiHistory.back();
      sample["rate"] = s.kbpsHistory.back();
    }
  }
}

template<class State>
BulkIdentity bulkIdentity(const State& s) {
  if (!s.open || s.firmware <= 0 || s.slotCount < 1 || s.slotCount > dongle::kSlots) return {};
  std::vector<std::string> slots;
  size_t occupied = 0;
  for (int i = 0; i < s.slotCount; ++i) {
    const auto& slot = s.slots[i];
    if (slot.used != !slot.pairId.empty()) return {}; // The occupancy and ID polls are independent.
    slots.push_back(slot.pairId);
    occupied += slot.used;
  }
  if (s.firmware < 0x003B) return {json(slots).dump(),occupied};
  if constexpr (requires { s.pairList; s.pairedList; }) {
    if (!s.pairList) return {};
    std::vector<std::string> paired, assigned(slots.size());
    for (const auto& device : s.pairedList) {
      if (device.pairId.empty()) return {};
      paired.push_back(device.pairId);
      if (device.slot >= 0) {
        if (device.slot >= s.slotCount || !assigned[device.slot].empty()) return {};
        assigned[device.slot] = device.pairId;
      }
    }
    std::sort(paired.begin(),paired.end());
    if (assigned != slots || std::adjacent_find(paired.begin(),paired.end()) != paired.end()) return {};
    return {json{{"slots",slots},{"paired",paired}}.dump(),paired.size()};
  }
  return {}; // A historical reader source cannot enumerate firmware's spare entries.
}

inline json receiver(const dongle::DongleState& s, uint64_t generation, const Known& live, Known& cache,
                     const std::map<std::string, std::string>& nicknames = {}) {
  const bool ready = s.open && s.firmware > 0;
  json out = {{"serial",s.serial},{"generation",generation},{"error",s.error},{"ready",ready},{"slots",json::array()}};
  if (!ready) return out;
  const auto* board = lh::doorman_boards::Find(s.board, s.softdeviceVariant);
  out["board"] = board ? board->display : "#" + std::to_string(s.board);
  out["board_id"] = s.board;
  out["firmware"] = s.firmware;
  const auto bulk = bulkIdentity(s);
  out["bulk_signature"] = bulk.signature;
  out["bulk_count"] = bulk.count;
  out["uptime_ms"] = s.uptimeMs;
  out["rate"] = s.kBytesPerSec;
  if (s.channelMask) {
    out["channels"] = std::popcount(s.channelMask);
    out["frequency"] = 2400 + s.currentChannel;
  }
  if (s.haveTiming) {
    out["reply"] = s.answerBytes;
    out["cycle_us"] = s.cycleUs;
    if (s.saturationPercent >= 0) out["saturation"] = s.saturationPercent;
    if (s.extras && s.modeNow >= 0) out["timing"] = s.modeNow;
  }
  for (int i = 0; i < std::clamp(s.slotCount, 0, dongle::kSlots); ++i) {
    const auto& slot = s.slots[i];
    json row = {{"paired",slot.used},{"online",slot.active},{"pair",slot.pairId}};
    if (slot.used) {
      radioSample(row,slot);
      Id id = slot.id;
      const auto observed = live.find(s.serial + "/" + std::to_string(i));
      if (slot.active && id.source != "config" && observed != live.end() && (id.serial.empty() || id.serial == observed->second.serial)) {
        id.serial = observed->second.serial;
        if (!observed->second.model.empty()) id.model = observed->second.model;
        id.source = "driver";
      }
      if (!slot.pairId.empty()) {
        if (id.serial.empty()) {
          if (auto it = cache.find(slot.pairId); it != cache.end()) { id = it->second; id.source = "remembered"; }
        } else cache[slot.pairId] = id;
      }
      auto name = slot.nickname;
      if (name.empty() && (s.firmware < 0x0025 || !slot.nameRead)) {
        if (const auto it = nicknames.find(slot.pairId); it != nicknames.end()) name = it->second;
      }
      row.update(json{{"device",name.empty() ? id.model : name},{"model", id.model},{"nickname",name},{"serial",id.serial},{"source",id.source}});
    }
    if (slot.active) {
      if (slot.rssiDongle) row["signal"] = slot.rssiDongle;
      if (slot.rssiDevice) row["reverse_signal"] = slot.rssiDevice;
      if (slot.lossPercent >= 0) row["loss"] = slot.lossPercent;
      row["response_ms"] = slot.msSinceResponse;
      row["rate"] = slot.kBytesPerSec;
      row["imu_hz"] = slot.imuHz;
      row["light_hz"] = slot.lightPerSec;
    }
    out["slots"].push_back(std::move(row));
  }
  return out;
}
} // namespace pbh
