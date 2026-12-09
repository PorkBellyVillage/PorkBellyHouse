// Link the real installer against an isolated user profile. Only process closure,
// Start menu shortcuts and URL registration are substituted in this test binary.
#define RunningRuntimes OriginalRunningRuntimes
#define CloseRuntimes OriginalCloseRuntimes
#include "system.cpp"
#undef RunningRuntimes
#undef CloseRuntimes
#include "shortcuts.hpp"
namespace openhouse::installer {
std::vector<std::string> RunningRuntimes() {return {};}
bool CloseRuntimes() {return true;}
std::vector<Shortcut> recordedShortcuts;
fs::path recordedHandler;
std::string InstallShortcuts(const std::vector<Shortcut>& items) {recordedShortcuts=items;return {};}
bool InstallUrlHandler(const fs::path& handler) {recordedHandler=handler;return true;}
void RemoveUrlHandler() {recordedHandler.clear();}
void RemoveShortcuts() {recordedShortcuts.clear();}
fs::path ShortcutFile(const std::string&){return {};}
fs::path OldShortcutFile(const std::string&){return {};}
}

