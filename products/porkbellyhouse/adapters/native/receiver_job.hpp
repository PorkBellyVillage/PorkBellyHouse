#pragma once
#include "snapshot.hpp"
#include <chrono>
#include <future>
#include <memory>
#include <vector>

namespace pbh {
// One command at a time per USB session. HID acknowledgements arrive on the
// dongle worker; completion is decided on the sampling thread from slot readback.
class ReceiverJob {
  using Clock = std::chrono::steady_clock;
  enum class Reply { accepted, changed, unsupported, failed };
  std::future<Reply> ack_;
  Clock::time_point deadline_{}, noticeUntil_{}, lastPairing_{};
  std::vector<bool> occupied_;
  std::string phase_, action_, pair_, reason_, value_;
  int target_ = -1;
  uint64_t generation_ = 0;
  bool awaiting() const { return phase_ == "queued" || phase_ == "waiting"; }
  bool pairingJob() const { return action_ == "start" || action_ == "replace"; }
  void finish(std::string phase, std::string reason = {}, Clock::time_point now = Clock::now()) {
    phase_ = std::move(phase);
    reason_ = std::move(reason);
    noticeUntil_ = now + std::chrono::seconds(5);
  }
 public:
  bool busy() const { return awaiting(); }
  void submit(const json& cmd, uint64_t generation, const dongle::DongleState& s,
              const std::function<void(const std::string&, int, dongle::Dongle::Done)>& send) {
    const auto action = cmd.at("action").get<std::string>();
    if (awaiting() && generation_ == generation &&
        (cmd.at("generation") != generation || !(phase_ == "waiting" && pairingJob() && action == "stop"))) return;
    action_ = action;
    target_ = cmd.value("slot", -1);
    pair_ = cmd.value("pair", std::string());
    value_ = cmd.value("value",std::string());
    generation_ = generation;
    const auto count = std::clamp(s.slotCount, 0, dongle::kSlots);
    if (cmd.at("generation") != generation || !s.open || s.firmware <= 0) return finish("failed","disconnected");
    if (action_ == "stop") {
      if (!s.pairing && phase_ != "waiting") return finish("failed","changed");
    } else {
      if (s.pairing || target_ < -1 || target_ >= count) return finish("failed","changed");
      if (action_ == "forget-all") {
        const auto bulk = bulkIdentity(s);
        if (target_ != -1 || !bulk.count || bulk.signature != pair_) return finish("failed","changed");
      } else if (action_ == "unpair" || action_ == "replace" || action_ == "alias" || action_ == "identify" || action_ == "power-off") {
        if (target_ < 0 || pair_.empty() || !s.slots[target_].used || s.slots[target_].pairId != pair_)
          return finish("failed","changed");
        if ((action_ == "identify" || action_ == "power-off") && !s.slots[target_].active)
          return finish("failed","changed");
        if (action_ == "replace" && s.firmware < 4) return finish("failed","unsupported");
        if (action_ == "alias" && (value_.size() > aliasByteLimit(s.firmware) || value_.find('\0') != std::string::npos))
          return finish("failed","invalid_alias");
      } else if (action_ == "start") {
        occupied_.clear();
        for (int i = 0; i < count; ++i) occupied_.push_back(s.slots[i].used);
        if (std::find(occupied_.begin(), occupied_.end(), false) == occupied_.end() ||
            (target_ >= 0 && (occupied_[target_] || s.firmware < 4))) return finish("failed","changed");
      } else return finish("failed","unsupported");
    }
    auto result = std::make_shared<std::promise<Reply>>();
    ack_ = result->get_future();
    lastPairing_ = {};
    reason_.clear();
    phase_ = "queued";
    deadline_ = Clock::now() + std::chrono::seconds(10);
    send(action_, target_, [result](bool ok, const std::string& message) {
      result->set_value(ok ? Reply::accepted : message == "slot changed" ? Reply::changed :
                        message == "unsupported" ? Reply::unsupported : Reply::failed);
    });
  }

  json poll(uint64_t generation, const dongle::DongleState& s, Clock::time_point now = Clock::now(),
            const std::map<std::string, std::string>& localNames = {}) {
    if (awaiting() && (generation_ != generation || !s.open)) finish("failed","disconnected",now);
    if (phase_ == "queued" && ack_.valid() && ack_.wait_for(std::chrono::seconds(0)) == std::future_status::ready) {
      Reply reply = Reply::failed;
      try { reply = ack_.get(); } catch (const std::future_error&) {}
      if (reply != Reply::accepted) finish("failed",reply == Reply::changed ? "changed" :
                                                    reply == Reply::unsupported ? "unsupported" : "no_reply",now);
      else {
        phase_ = "waiting";
        deadline_ = now + std::chrono::seconds(pairingJob() ? 62 : 8);
      }
    }
    if (phase_ == "waiting") {
      if (action_ == "stop" && !s.pairing) finish("stopped",{},now);
      if (action_ == "forget-all") {
        const auto bulk = bulkIdentity(s);
        if (!bulk.signature.empty() && !bulk.count) finish("unpaired-all",{},now);
      }
      if (target_ >= 0 && target_ < s.slotCount) {
        const auto& slot = s.slots[target_];
        if (action_ == "unpair" && !slot.used && slot.pairId.empty()) finish("unpaired",{},now);
        if (action_ == "replace" && slot.used && !slot.pairId.empty() && slot.pairId != pair_) finish("complete",{},now);
        if (action_ == "alias" || action_ == "identify" || action_ == "power-off") {
          if (!slot.used || slot.pairId != pair_) finish("failed","changed",now);
          else if (action_ == "identify" && slot.id.source == "config" && !slot.id.serial.empty()) finish("identified",{},now);
          else if (action_ == "power-off" && !slot.active) finish("powered-off",{},now);
          else if (action_ == "alias") {
            const auto local = localNames.find(pair_);
            if (s.firmware >= 0x0025 ? slot.nameRead && slot.nickname == value_
                                    : local != localNames.end() && local->second == value_)
              finish(value_.empty() ? "alias-cleared" : "alias-saved",{},now);
          }
        }
      }
      if (pairingJob() && phase_ == "waiting") {
        if (s.pairing) lastPairing_ = now;
        for (int i = 0; action_ == "start" && i < int(occupied_.size()) && i < s.slotCount; ++i) {
          if ((target_ < 0 || target_ == i) && !occupied_[i] && s.slots[i].used && !s.slots[i].pairId.empty()) {
            target_ = i;
            finish("complete",{},now);
            break;
          }
        }
        // Occupancy and pair identity arrive on different upstream polling cycles.
        if (phase_ == "waiting" && !s.pairing && lastPairing_ != Clock::time_point{} &&
            now - lastPairing_ > std::chrono::seconds(3))
          finish(now + std::chrono::seconds(3) >= deadline_ ? "timeout" : "stopped",{},now);
      }
    }
    if (awaiting() && now >= deadline_) {
      if (pairingJob() && phase_ == "waiting") finish("timeout",{},now); else finish("failed","no_reply",now);
    }
    if (!awaiting() && now >= noticeUntil_) return nullptr;
    return {{"phase",phase_},{"action",action_},{"slot",target_},{"reason",reason_}};
  }
};
}

