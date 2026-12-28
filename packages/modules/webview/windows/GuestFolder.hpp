#pragma once

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>

#include <cwchar>
#include <filesystem>
#include <mutex>
#include <string>
#include <system_error>

namespace nv::webview_windows::proxy {

// Never sweep ordinary partitions or another live process's data. Only a
// directory bearing our private marker is eligible for stale-profile cleanup.
inline constexpr wchar_t marker[] = L".nv-guest-webview";

inline bool plain_directory(const std::filesystem::path& path) {
  const auto attrs = ::GetFileAttributesW(path.c_str());
  return attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_DIRECTORY) &&
         !(attrs & FILE_ATTRIBUTE_REPARSE_POINT);
}

inline bool plain_regular_file(const std::filesystem::path& path) {
  const auto attrs = ::GetFileAttributesW(path.c_str());
  if (attrs == INVALID_FILE_ATTRIBUTES || (attrs & FILE_ATTRIBUTE_DIRECTORY) ||
      (attrs & FILE_ATTRIBUTE_REPARSE_POINT)) {
    return false;
  }
  std::error_code error;
  const auto status = std::filesystem::symlink_status(path, error);
  return !error && std::filesystem::is_regular_file(status);
}

inline void discard(const std::filesystem::path& folder) {
  if (folder.empty() || !plain_directory(folder)) return;
  if (!plain_regular_file(folder / marker)) return;
  std::error_code error;
  std::filesystem::remove_all(folder, error);
}

inline void sweep(const std::filesystem::path& parent) {
  std::error_code error;
  std::filesystem::directory_iterator it(parent, error), end;
  for (; !error && it != end; it.increment(error)) {
    const auto name = it->path().filename().wstring();
    if (!name.starts_with(L"nv_eph_") || !plain_directory(it->path())) continue;
    wchar_t* tail = nullptr;
    const auto pid = ::wcstoul(name.c_str() + 7, &tail, 10);
    if (!pid || !tail || *tail != L'_' || pid == ::GetCurrentProcessId()) continue;
    HANDLE owner = ::OpenProcess(SYNCHRONIZE, FALSE, pid);
    const bool exited = owner ? ::WaitForSingleObject(owner, 0) == WAIT_OBJECT_0
                              : ::GetLastError() == ERROR_INVALID_PARAMETER;
    if (owner) ::CloseHandle(owner);
    if (exited) discard(it->path());
  }
}

inline bool mark(const std::filesystem::path& folder) {
  if (!plain_directory(folder) || !plain_directory(folder.parent_path())) return false;
  static std::once_flag once;
  std::call_once(once, [&] { sweep(folder.parent_path()); });
  HANDLE file = ::CreateFileW((folder / marker).c_str(), GENERIC_WRITE, 0, nullptr, CREATE_NEW,
                              FILE_ATTRIBUTE_HIDDEN | FILE_FLAG_OPEN_REPARSE_POINT, nullptr);
  if (file == INVALID_HANDLE_VALUE) return false;
  ::CloseHandle(file);
  return true;
}

}  // namespace nv::webview_windows::proxy
