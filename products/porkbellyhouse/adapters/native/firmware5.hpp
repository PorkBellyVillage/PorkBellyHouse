#pragma once
#include "dongle.hpp"
#include <functional>
#include <filesystem>
#include <future>
#include <mutex>
#include <map>
#include <set>
#include <nlohmann/json.hpp>

namespace pbh {
class Firmware5 {
 public:
  using Json = nlohmann::json;
  ~Firmware5();
  void observe(const openhouse::dongle::DongleState&, uint64_t generation);
  void observeDriverRadio(const std::string& path, const std::string& serial, uint32_t version, bool linked);
  void beginInventory();
  void poll();
  bool pending() const { return !queue_.empty(); }
  void advance(bool conflict, bool driver, const std::function<void()>& relinquish);
  void submit(const Json&, bool conflict, bool driver, const std::function<void()>& relinquish);
  bool busy() const;
  Json state() const;
 private:
  mutable std::mutex guard_;
  std::future<void> worker_;
  bool working_ = false;
  std::string lease_;
  Json reply_, hosts_ = Json::array(), wired_ = Json::array(), guides_=Json::array(), history_ = Json::array();
  struct Entry {uint64_t id; std::string action; Json target;};
  std::vector<Entry> queue_;
  uint64_t sequence_ = 0;
  std::map<int,int> versions_;
  std::map<std::string,std::pair<std::filesystem::file_time_type,bool>> packages_;
  std::map<int,uint32_t> radios_;
  uint32_t radioVersion(uint32_t current);
  void reserve(uint64_t,const std::string&,const std::string&);
  void start(uint64_t,const std::string&,const Json&,bool,const std::function<void()>&);
  void mark(uint64_t, const std::string&, float, const std::string&);
  void run(uint64_t, const std::string&, const Json&, bool);
};
}  // namespace pbh
