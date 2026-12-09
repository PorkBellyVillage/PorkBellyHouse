#pragma once

#include "diagnostics5.hpp"
#include "spatial5.hpp"
#include <map>
#include <deque>
#include <nlohmann/json.hpp>

namespace pbh {
class Workspace5 {
  using Json = nlohmann::json;
  using Client = openhouse::viewer::TelemetryClient;
  struct Pending { uint64_t request, generation; double expires; };

  Diagnostics5 diagnostics_;
  Json spatial_;
  std::map<uint64_t, Pending> pending_;
  std::deque<Json> results_;

  void finish(uint64_t request, bool ok, std::string error) {
    results_.push_back({{"id", request}, {"ok", ok}, {"error", std::move(error)}});
    if (results_.size() > 64) results_.pop_front();
  }

public:
  void submit(const Json& request, Client& client, double now) {
    const std::string action = request.value("action", std::string{});
    if (action.starts_with("diag.")) {
      diagnostics_.submit(request, client, now);
      return;
    }
    const auto id = request.at("id").get<uint64_t>();
    try {
      if (action != "spatial") throw std::runtime_error("Unknown workspace operation");
      if (pending_.size() >= 32) throw std::runtime_error("Too many pending commands");
      const auto sequence = spatial5::command(client, client.FreshState(now), request.at("args"));
      if (!sequence) throw std::runtime_error("Driver disconnected");
      pending_.emplace(sequence, Pending{id, client.ConnectionGeneration(), now + 15.0});
    } catch (const std::exception& e) { finish(id, false, e.what()); }
  }

  void poll(Client& client, double now) {
    const auto replies = client.TakeReplies();
    diagnostics_.poll(client, now, replies);
    for (const auto& reply : replies) {
      auto entry = pending_.find(reply.id);
      if (entry == pending_.end() || entry->second.generation != client.ConnectionGeneration()) continue;
      finish(entry->second.request, reply.ok, reply.error);
      pending_.erase(entry);
    }
    std::erase_if(pending_, [&](const auto& entry) {
      const auto& p = entry.second;
      const bool disconnected = !client.Connected() || client.ConnectionGeneration() != p.generation;
      if (!disconnected && now < p.expires) return false;
      finish(p.request, false, disconnected ? "Driver disconnected" : "Timed out waiting for the driver");
      return true;
    });
    spatial_ = spatial5::snapshot(client, client.FreshState(now));
  }

  Json state() const {
    return {{"spatial", spatial_}, {"spatial_results", results_}, {"diagnostics", diagnostics_.state()}};
  }
};
} // namespace pbh
