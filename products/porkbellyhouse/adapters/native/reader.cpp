#include "session.h"
#include <iostream>
#include <memory>
#include <string>

int main() {
  std::unique_ptr<PbhSession, decltype(&pbh_close_v1)> session(pbh_open_v1(), pbh_close_v1);
  if (!session) return 1;
  // Request/response gives the parent backpressure. EOF releases both HID and TCP.
  for (std::string request; std::getline(std::cin, request);) {
    if (request != "snapshot" && pbh_command_v1(session.get(), request.data(), request.size())) return 2;
    const char* bytes = nullptr;
    size_t length = 0;
    if (pbh_poll_v1(session.get(), &bytes, &length)) return 3;
    std::cout.write(bytes, length) << std::endl;
    if (!std::cout) break;
  }
}
