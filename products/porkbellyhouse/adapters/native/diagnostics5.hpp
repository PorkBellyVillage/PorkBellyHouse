#pragma once

#include <chrono>
#include <deque>
#include <map>
#include <nlohmann/json.hpp>
#include "telemetry_client.hpp"

namespace pbh {
class Diagnostics5 {
  using Json = nlohmann::json;
  using Client = openhouse::viewer::TelemetryClient;
  struct Pending { uint64_t request, generation; double until; };
  std::map<uint64_t,Pending> pending_;
  std::deque<Json> events_, replies_;
  uint64_t seq_ = 0;
  const uint64_t instance_ = std::chrono::steady_clock::now().time_since_epoch().count();
  Json settings_ = Json::object();
  bool fresh_ = false;
  void finish(uint64_t request, bool ok, const std::string& error) {
    replies_.push_back({{"id",request},{"ok",ok},{"error",error}});
    if(replies_.size()>32) replies_.pop_front();
  }
 public:
  void submit(const Json& request, Client& client, double now) {
    const auto id=request.at("id").get<uint64_t>();
    const auto action=request.at("action").get<std::string>();
    if(!client.FreshState(now)) return finish(id,false,"Driver telemetry is unavailable");
    Json message;
    if(action=="diag.report") message={{"cmd","saveReport"}};
    else if(action=="diag.recent") message={{"cmd","saveRecent"}};
    else if(action=="diag.record" || action=="diag.stop") message={{"cmd","record"},{"on",action=="diag.record"}};
    else return finish(id,false,"Unknown diagnostic command");
    if(!pending_.empty()) return finish(id,false,"Waiting for a driver reply");
    const auto driverId=client.SendCommand(message.dump());
    if(!driverId) return finish(id,false,"Driver telemetry is unavailable");
    pending_[driverId]={id,client.ConnectionGeneration(),now+10};
  }
  void poll(const Client& client, double now, const std::vector<openhouse::viewer::Reply>& replies) {
    fresh_=client.FreshState(now);
    // The bridge clears the source queue after distributing this poll to all consumers.
    const double wall=std::chrono::duration<double>(std::chrono::system_clock::now().time_since_epoch()).count();
    for(const auto& log:client.Logs()) {
      events_.push_back({{"seq",++seq_},{"time",wall-(now-log.time)},{"level",static_cast<int>(log.level)},
                         {"source",log.serial},{"text",log.text.substr(0,4096)}});
      if(events_.size()>160) events_.pop_front();
    }
    for(const auto& reply:replies) {
      auto it=pending_.find(reply.id);
      if(it!=pending_.end() && it->second.generation==client.ConnectionGeneration()) {
        finish(it->second.request,reply.ok,reply.error);
        pending_.erase(it);
      }
    }
    for(auto it=pending_.begin();it!=pending_.end();) {
      if(!client.Connected() || it->second.generation!=client.ConnectionGeneration() || now>=it->second.until) {
        finish(it->second.request,false,"Driver reply was lost; check the current recording state");
        it=pending_.erase(it);
      } else ++it;
    }
    settings_=Json::object();
    if(fresh_) {
      const auto data=Json::parse(client.Current().settingsJson,nullptr,false);
      if(data.is_object()) for(const auto* key:{"recording","recordingPath","reportBusy","report"})
        if(data.contains(key)) settings_[key]=data.at(key);
    }
  }
  Json state() const { return {{"instance",instance_},{"fresh",fresh_},{"settings",settings_},
                               {"events",events_},{"replies",replies_}}; }
};
}  // namespace pbh

