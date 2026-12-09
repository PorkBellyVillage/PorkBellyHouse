#include "repair_job.hpp"
#include <fstream>
#include <iostream>
#ifdef _WIN32
#include <windows.h>
#include "shortcuts.hpp"
#else
#include <fcntl.h>
#include <sys/file.h>
#include <unistd.h>
#endif

namespace pbh {
namespace fs = installer::fs;
#ifdef _WIN32
constexpr auto driverFile = "driver_lighthouse.dll";
constexpr auto installerFile = "openhouse-installer.exe";
constexpr auto overlayFile = "openhouse-overlay.exe";
#else
constexpr auto driverFile = "driver_lighthouse.so";
constexpr auto installerFile = "openhouse-installer";
constexpr auto overlayFile = "openhouse-overlay";
#endif

// Both the standalone package and the installer's offline cache are valid inputs.
std::string packageVersion(const fs::path& dir) {
  std::string version;
  std::ifstream(dir / "VERSION.txt") >> version;
  return version == LH_VERSION_BASE || version == LH_VERSION_STRING ? version : "";
}
bool completePackage(const fs::path& dir) {
  const bool unified = installer::ExeDirectory().parent_path().filename() == "versions";
  if (unified && !fs::is_regular_file(dir / "apps" / ("pbh-vr-overlay" + fs::path(overlayFile).extension().string()))) return false;
  return !packageVersion(dir).empty() && fs::is_regular_file(dir / driverFile) &&
         fs::is_regular_file(dir / installerFile) && fs::is_regular_file(dir / "apps" / overlayFile);
}
template<typename Options>
void choosePackage(Options& options, const fs::path& package) {
  if constexpr (requires { options.packageRoot; }) options.packageRoot = package;
  if constexpr (requires { options.workbench; }) {
    const auto here = installer::ExeDirectory();
    const auto versions = here.parent_path();
    if (versions.filename() == "versions" && fs::is_regular_file(versions.parent_path() / "active-version")) {
      auto entry = versions.parent_path() / ("PorkBellyHouse" + fs::path(installerFile).extension().string());
      if (!fs::is_regular_file(entry)) throw std::runtime_error("Missing desktop launcher");
      options.workbench = entry;
    }
  }
}
template<typename Options>
fs::path repairPackage() {
  if constexpr (requires (Options options) { options.packageRoot; }) {
    auto bundled = installer::ExeDirectory() / "payload";
    if (completePackage(bundled)) return bundled;
    auto cached = installer::DataDirectory() / "package";
    if (completePackage(cached)) return cached;
  }
  auto bundled = installer::ExeDirectory();
  return completePackage(bundled) ? bundled : fs::path{};
}

class InstallLock {
#ifdef _WIN32
  HANDLE handle_ = nullptr;
public:
  InstallLock() {
    handle_ = CreateMutexW(nullptr, FALSE, L"Local\\PorkBellyHouse.DriverRepair");
    const DWORD result = handle_ ? WaitForSingleObject(handle_, 0) : WAIT_FAILED;
    if (result != WAIT_OBJECT_0 && result != WAIT_ABANDONED) {
      if (handle_) CloseHandle(handle_);
      throw std::runtime_error("Another driver installation is active or the installation lock is unavailable.");
    }
  }
  ~InstallLock() { ReleaseMutex(handle_); CloseHandle(handle_); }
#else
  int fd_ = -1;
public:
  InstallLock() {
    fs::create_directories(installer::DataDirectory());
    fd_ = ::open((installer::DataDirectory() / "driver-repair.lock").c_str(), O_CREAT | O_RDWR | O_CLOEXEC, 0600);
    if (fd_ < 0 || flock(fd_, LOCK_EX | LOCK_NB) != 0) {
      if (fd_ >= 0) ::close(fd_);
      throw std::runtime_error("Could not acquire the driver installation lock.");
    }
  }
  ~InstallLock() { ::close(fd_); }
#endif
};
class NativeRepair final : public RepairBackend {
public:
  Inspection inspect(bool removing) override {
    Inspection out;
    out.removing = removing;
    const auto root = installer::FindSteamVR().root;
    out.path = installer::Utf8(root);
    if (root.empty() || !installer::IsSteamVRFolder(root)) {out.reason = "no_path"; return out;}
    auto status = installer::ReadStatus(root);
    if (!status.driverFound) {out.reason = "no_driver"; return out;}
    if (status.openhouse && !status.backup) {out.reason = "no_backup"; return out;}
    out.version = status.version;
    if (removing) {
      out.alreadyStock = !status.openhouse && !status.backup;
      out.intent = status.openhouse ? "uninstall" : "cleanup";
    } else {
      out.intent = !status.openhouse ? "install" :
          status.version.empty() || lh::ParseVersion(status.version) < lh::ParseVersion(LH_VERSION_BASE) ? "update" : "reinstall";
      out.package = repairPackage<installer::InstallOptions>();
      if (out.package.empty()) {out.reason = "no_package"; return out;}
    }
    out.processes = installer::RunningRuntimes();
    return out;
  }
  bool close() override { return installer::CloseRuntimes(); }
  void apply(const Inspection& checked, const std::function<void(const std::string&)>& progress) override {
    InstallLock lock;
    const auto root = installer::Path(checked.path);
    if (checked.removing) {
      const auto now = inspect(true);
      if (now.path != checked.path || !now.reason.empty() || !now.processes.empty() || now.alreadyStock || now.intent != checked.intent || now.version != checked.version)
        throw std::runtime_error("The installed driver or running processes changed. Check again.");
      progress("writing");
      installer::UninstallDriver(root, [](const std::string& message) { std::clog << message << '\n'; });
      return;
    }
    std::string driver;
    const auto expected = packageVersion(checked.package);
    if (expected.empty() || !installer::ReadFile(checked.package / driverFile, &driver) ||
        driver.find("openhouse-version:" + expected + ";") == std::string::npos)
      throw std::runtime_error("The package driver does not match version " LH_VERSION_BASE ".");
    installer::InstallOptions options;
    choosePackage(options,checked.package);
    options.monadoCheck = installer::InstalledMonadoCheck();
    if (installer::FindSteamVR().root != root || !installer::RunningRuntimes().empty())
      throw std::runtime_error("The SteamVR path or running processes changed. Check again.");
    const auto target = root / "drivers/lighthouse/bin" /
#ifdef _WIN32
        "win64" /
#else
        "linux64" /
#endif
        fs::path(driverFile);
    std::string previous;
    if (!installer::ReadFile(target,&previous)) throw std::runtime_error("Cannot read the current driver.");
    progress("writing");
    try {
      installer::InstallDriver(root, options, [](const std::string&) {});
      progress("verifying");
      if (!verify(checked)) throw std::runtime_error("The installed driver failed version or backup verification.");
#ifdef _WIN32
      // The upstream installer registers its own saved copy first. Keep that working
      // fallback if the optional workbench link helper cannot be installed.
      const auto here = installer::ExeDirectory(), app = here / "PorkBellyHouse.exe";
      const auto link = here / "pbh-firmware-link.exe", cache = installer::DataDirectory() / "package";
      std::error_code ec;
      if (here.parent_path().filename() != "versions" && fs::is_regular_file(app, ec) && fs::is_regular_file(link, ec)) {
        try {
          installer::CopyOver(link, cache / link.filename());
          if (installer::WriteFileAtomic(cache / "pbh-workbench-path.txt", installer::Utf8(app)))
            installer::InstallUrlHandler(cache / link.filename());
        } catch (const std::exception& e) { std::clog << "Firmware URL fallback: " << e.what() << '\n'; }
      }
#endif
    } catch (...) {
      std::string current;
      if ((!installer::ReadFile(target,&current) || current != previous) && !installer::WriteFileAtomic(target,previous))
        throw std::runtime_error("Installation failed and the previous driver could not be restored: " + installer::Utf8(target));
      throw;
    }
  }
  bool verify(const Inspection& target) override {
    const auto status = installer::ReadStatus(installer::Path(target.path));
    if (target.removing) return status.driverFound && !status.openhouse && !status.backup;
    return status.driverFound && status.openhouse && status.backup && !status.version.empty() &&
           status.version == packageVersion(target.package);
  }
};
RepairBackend& systemRepair() { static NativeRepair backend; return backend; }
}

