#pragma once
#include "driver_install.hpp"
#include "lh/version.hpp"
#include <nlohmann/json.hpp>
#include <mutex>
#include <thread>

namespace pbh {
namespace installer = openhouse::installer;
using json = nlohmann::json;
struct Inspection {
  std::string path, reason;
  std::vector<std::string> processes;
  installer::fs::path package;
  bool removing = false, alreadyStock = false;
  std::string intent, version;
};
// The test backend substitutes process control and the installation target.
struct RepairBackend {
  virtual ~RepairBackend() = default;
  virtual Inspection inspect(bool removing = false) = 0;
  virtual bool close() = 0;
  virtual void apply(const Inspection&, const std::function<void(const std::string&)>&) = 0;
  virtual bool verify(const Inspection&) = 0;
};
class RepairJob {
  RepairBackend& backend_;
  mutable std::mutex mutex_;
  std::thread worker_;
  bool busy_ = false, removing_ = false;
  std::string phase_ = "idle", reason_, detail_, path_, intent_, version_;
  std::vector<std::string> processes_;
  void publish(std::string phase, std::string reason = {}, std::string detail = {}) {
    std::lock_guard lock(mutex_);
    if (phase == "ready" || phase == "closed" || phase == "blocked" || phase == "failed" || phase == "complete")
      busy_ = false;
    phase_ = std::move(phase); reason_ = std::move(reason); detail_ = std::move(detail);
  }
  void run(const std::string& op, const std::string& expected, bool removing) {
    auto result = backend_.inspect(removing);
    bool changed = false;
    {
      std::lock_guard lock(mutex_);
      changed = op != "check" && (result.intent != intent_ || result.version != version_);
      path_ = result.path; processes_ = result.processes;
      intent_ = result.intent; version_ = result.version;
    }
    if (!result.reason.empty()) return publish("failed", result.reason);
    if (changed || (op != "check" && expected != result.path)) return publish("failed","changed");
    if (result.alreadyStock) return publish("complete", "already_stock");
    if (op == "close") {
      if (!result.processes.empty()) backend_.close();
      result = backend_.inspect(removing);
      {
        std::lock_guard lock(mutex_);
        processes_ = result.processes;
      }
      if (!result.reason.empty()) return publish("failed",result.reason);
      if (result.path != expected) return publish("failed","changed");
      return publish(result.processes.empty() ? "closed" : "blocked");
    }
    if (!result.processes.empty()) return publish("blocked");
    if (op == "check") return publish("ready");
    publish("backing_up");
    backend_.apply(result, [this](const std::string& phase) { publish(phase); });
    publish("verifying");
    if (!backend_.verify(result)) return publish("failed","verify");
    publish("complete");
  }
public:
  explicit RepairJob(RepairBackend& backend) : backend_(backend) {}
  ~RepairJob() { if (worker_.joinable()) worker_.join(); }
  bool busy() const { std::lock_guard lock(mutex_); return busy_; }
  json state() const {
    std::lock_guard lock(mutex_);
    return {{"removing",removing_},{"intent",intent_},{"version",version_},{"phase",phase_},{"reason",reason_},{"detail",detail_},{"path",path_},{"processes",processes_}};
  }
  // Called from the pipe owner only. State transitions are reserved synchronously.
  void submit(const std::string& op, const std::string& path, bool removing = false) {
    {
      std::lock_guard lock(mutex_);
      if (busy_ || (op != "check" && removing != removing_)) return;
      const bool write = op == (removing ? "uninstall" : "install");
      if (write && phase_ != "ready") return;
      if (op == "close" && phase_ != "blocked") return;
      if (op != "check" && !write && op != "close") return;
      if (op != "check" && path != path_) { phase_ = "failed"; reason_ = "changed"; return; }
      removing_ = removing;
      busy_ = true; reason_.clear(); detail_.clear();
      phase_ = write ? "backing_up" : op == "close" ? "closing" : phase_ == "closed" ? "rechecking" : "detecting";
    }
    if (worker_.joinable()) worker_.join();
    worker_ = std::thread([this,op,path,removing] {
      try { run(op,path,removing); }
      catch (const std::exception& e) { publish("failed","operation",e.what()); }
    });
  }
};
}

