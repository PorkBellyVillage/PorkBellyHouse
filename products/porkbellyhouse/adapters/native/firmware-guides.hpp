#pragma once
#include <filesystem>
#include <functional>
#include <nlohmann/json.hpp>
#include <string>

namespace pbh::firmware_guides {
using Report = std::function<void(const std::string&, float, const std::string&)>;
nlohmann::json scan(const std::filesystem::path& package);
bool indexHeadsetRadio(const std::string& serial, bool bootloader);
std::string run(const std::string& action, const nlohmann::json& target,
                const std::filesystem::path& package, const Report& report);
}
