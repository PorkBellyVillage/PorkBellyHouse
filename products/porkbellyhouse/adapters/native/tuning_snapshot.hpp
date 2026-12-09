#pragma once
#include "dongle.hpp"
#include "common/doorman_channel_settings.hpp"
#include "doorman_homes.hpp"
#include <nlohmann/json.hpp>
#include <algorithm>
#include <cmath>

namespace pbh {
namespace radio = openhouse::dongle;
using Json = nlohmann::json;

inline int minimumHome(int fw) {
#ifdef PBH_MIN_HOME_BY_FIRMWARE
  return lh::usb::DoormanMinHomeChannels(fw);
#else
  return fw<0x30?8:lh::usb::kDoormanMinHomeChannels;
#endif
}
template<class Policy> constexpr bool fourWay() {return requires(Policy p){p.fourWaySplit;};}
template<class Slot> inline void radioHistory(Json& row, const Slot& slot) {
  if constexpr (requires { slot.radioSampleAt; slot.sampleFlags; }) {
    // Timestamped intervals travel once through the normal receiver snapshot.
    // The inspector only needs the validity of its current counter interval.
    row["sampleFlags"]=Json::array();
    if (!slot.sampleFlags.empty()) row["sampleFlags"].push_back(slot.sampleFlags.back());
  } else {
    row["lossHistory"]=slot.lossHistory; row["rateHistory"]=slot.kbpsHistory;
    row["signalHistory"]=slot.rssiHistory;
    if constexpr (requires { slot.sampleFlags; }) row["sampleFlags"]=slot.sampleFlags;
  }
}
inline Json thresholds(const lh::DoormanChannelPolicy::HopTuning& t) {
  return {{"bad", t.badPct}, {"min", t.minOn}, {"every", t.everywherePct},
          {"low", t.lowerQuartile}, {"lock", t.lockManual}};
}
template<class State> int scanRetry(const State& s) {
  if constexpr (requires { s.scanRetry; }) return s.scanRetry;
  else return 0;
}
template<class State> double hopLossAt(const State& s) {
  if constexpr (requires { s.hopLossAt; }) return s.hopLossAt;
  else return 0;  // Older readers can still supply timestamped RF measurements.
}
inline Json tuningSnapshot(const radio::DongleState& s, const std::string& page) {
  Json j = {{"fw", s.firmware}, {"minHome",minimumHome(s.firmware)}, {"fourWay",fourWay<lh::DoormanChannelPolicy>()}, {"timing", s.haveTiming}, {"extras", s.extras}, {"home", s.homeMask},
    {"haveHome", s.haveHome}, {"active", s.channelMask}, {"freq", 2400+s.currentChannel},
    {"role",s.role},{"running",s.roleRunning},{"haveRole",s.haveRole},{"autoRep",s.autoRepeater},
    {"base",s.netBase},{"main",s.mainBase},{"socket",s.satId},{"mask",s.satMask},
    {"autoMask",s.autoMask},{"enabled",s.repeaterEnabled},{"joined",s.joined},{"paired",s.paired}};
  if(page.find("channels")!=std::string::npos) {
    j.update(Json{{"tunable",s.haveHopTuning},{"thresholds",thresholds(s.hopTuning)},
      {"loss",s.hopLoss},{"lossAt",hopLossAt(s)},{"mean",s.hopLossAvg},{"peak",s.hopLossPeak},{"samples",s.hopLossCount},{"lossWindow",s.hopLossSamples},
      {"drops",s.hopAutoDropCount},{"seconds",s.hopAutoDropSec},{"events",s.hopAutoDropTotalEvents},
      {"paused",s.hopAutoDropNow},{"scan",s.scan},{"avg",s.scanAvg},{"busy",s.scanBusyPct},
      {"scanAt",s.scanTime},{"now",radio::Now()},{"passes",s.scanPasses},{"progress",s.scanProgress},{"total",s.scanTotal},{"scanRetry",scanRetry(s)}});
    const auto& d=s.diag;
    j["diag"]={{"active",d.active},{"report",d.hasReport},{"mode",int(d.mode)},{"elapsed",d.elapsedSec},
      {"ticks",d.lossTicks},{"passes",d.rfPasses},{"avg",d.lossAvg},{"peak",d.lossPeak},{"count",d.lossCount},
      {"drops",d.autoDropCount},{"sec",d.autoDropSec},{"rf",d.rfPeak},{"rfAvg",d.rfAvg},{"busy",d.rfBusyPct}};
    for(int k=0;k<16;++k) {
      if (d.hasReport || d.active) {
        const auto signal = lh::doorman_channels::EvaluateHopRf(k, d.rfPeak, d.rfAvg, d.rfBusyPct);
        lh::doorman_channels::ChannelDiagInput in{};
        in.rf = signal;
        in.avgLossPct = d.lossAvg[k];
        in.peakLossPct = d.lossPeak[k];
        in.lossSamples = d.lossCount[k];
        in.autoDropEvents = d.autoDropCount[k];
        in.autoDropSec = d.autoDropSec[k];
        in.sessionSec = std::max(1, static_cast<int>(std::lround(d.elapsedSec)));
        const auto score = lh::doorman_channels::EvaluateChannelDiag(in);
        j["diag"]["assessments"].push_back({{"valid",score.valid},{"score",score.score},{"grade",score.grade},
          {"recommendBlock",score.recommendBlock},{"rf",{{"valid",signal.valid},{"peak",signal.peakDbm},
          {"avg",signal.avgDbm},{"busy",signal.busyPct},{"grade",signal.grade}}}});
      }
      const auto rf=lh::doorman_channels::EvaluateHopRf(k,s.scan,s.scanAvg,s.scanBusyPct);
      j["rf"].push_back({{"valid",rf.valid},{"score",rf.score},{"grade",rf.grade},{"peak",rf.peakDbm},{"avg",rf.avgDbm},{"busy",rf.busyPct}});
    }
  }
  if(page.starts_with("timing") || page.starts_with("radio"))
    j.update(Json{{"cycle",s.cycleUs},{"slotUs",s.slotUs},{"answer",s.answerBytes},{"normal",s.normalAnswerBytes},
      {"sat",s.saturationPercent},{"large",s.largeAnswers},{"requested",s.modeRequested},{"mode",s.modeNow},
      {"target",s.modeTarget},{"exchange",s.exAvgUs},{"maxExchange",s.exMaxUs},{"timingAt",s.timingTime},{"reserve",s.reserveUs}});
  if(page.starts_with("repeater")) {
    j.update(Json{{"reserve",s.reserveUs},{"relaying",s.relaying},{"cooldown",s.uselessFor},{"seen",s.autoSeen},
      {"state",s.satState},{"synced",s.satSynced},{"channel",s.satChannel},{"rssi",s.satMainRssi},
      {"cycles",s.satCyclesPerSec},{"needs",s.satNeedsPerSec},{"replies",s.satSrepsPerSec}});
    for(int i=0;i<radio::kSlots;++i)
      j["heardSlots"].push_back({{"rate",s.satHeardPerSec[i]},{"rssi",s.satHeardRssi[i]}});
    for(int i=0;i<radio::kMaxRepeaters;++i) {
      const auto &r=s.relaySats[i]; const auto &a=s.autoReps[i];
      j["sockets"].push_back({{"ask",r.asksPerSec},{"reply",r.srepsPerSec},{"accepted",r.acceptedPerSec},
        {"age",r.msSinceSrep},{"serial",a.serial},{"board",a.board},{"fw",a.firmware},{"state",a.state},{"in",a.hearsMainRssi},{"out",a.heardRssi}});
    }
  }
  if(page!="channels") for(int i=0;i<std::clamp(s.slotCount,0,radio::kSlots);++i) {
    const auto &v=s.slots[i];
    if(!v.used) continue;
    Json row={{"slot",i},{"pair",v.pairId},{"on",v.active},{"polls",v.pollsPerSec},{"fps",v.framesPerSec},
      {"loss",v.lossPercent},{"rate",v.kBytesPerSec},{"air",v.airKBytesPerSec},{"rssi",v.rssiDongle},{"reverse",v.rssiDevice},
      {"crc",v.crcPerSec},{"timeout",v.timeoutsPerSec},{"dup",v.dupPerSec},{"resends",v.resendsPerSec},{"imu",v.imuHz},
      {"light",v.lightPerSec},{"input",v.inputPerSec},{"missed",v.deviceMissed},{"devCrc",v.deviceCrc},{"sat",v.saturationPercent},
      {"dropped",v.dropsPerSec},{"devDrop",v.deviceDropsPerSec},{"replyDrop",v.deviceReplyDropsPerSec},
      {"frames",v.frames},{"drops",v.drops},{"min",v.rssiMin},{"max",v.rssiMax},
      {"relayed",s.relayRelayedPerSec[i]},{"accepted",s.relayAcceptedPerSec[i]},{"heard",s.satHeardPerSec[i]},
      {"repRssi",s.relaySatRssi[i]},{"heardRssi",s.satHeardRssi[i]}};
    if(page.starts_with("radio")) radioHistory(row,v);
    j["slots"].push_back(std::move(row));
  }
  return j;
}
}
