#pragma once
#ifdef _WIN32
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#else
#include <cerrno>
#include <cstdlib>
#include <fcntl.h>
#include <sys/file.h>
#include <unistd.h>
#include <string>
#endif
namespace pbh {
inline bool headless5Active() {
#ifdef _WIN32
  const auto session=OpenMutexW(SYNCHRONIZE,FALSE,L"Local\\PorkBellyHouse.Headless.Session.v1");
  if(session) CloseHandle(session);
  return session!=nullptr;
#else
  const auto* base=std::getenv("XDG_RUNTIME_DIR");
  const auto* home=std::getenv("HOME");
  if(!base && !home) return false;
  const auto dir=base ? std::string(base) : std::string(home)+"/.local/share";
  const int fd=open((dir+"/PorkBellyHouse/headless.lock").c_str(),O_RDONLY|O_CLOEXEC);
  if(fd<0) return false;
  const bool active=flock(fd,LOCK_EX|LOCK_NB)!=0 && (errno==EWOULDBLOCK || errno==EAGAIN);
  close(fd);
  return active;
#endif
}
}

