// Shared dynamic-library path resolution helpers for standalone C++ module examples.
#pragma once

#include <cstdlib>
#include <filesystem>
#include <string>

namespace nv::host::example {

[[nodiscard]] inline std::filesystem::path find_repo_root() {
  std::error_code ec;
  auto cur = std::filesystem::current_path(ec);
  while (!cur.empty() && cur.has_parent_path()) {
    if (std::filesystem::is_regular_file(cur / "Cargo.lock", ec)) return cur;
    cur = cur.parent_path();
  }
  return {};
}

[[nodiscard]] inline std::string dylib_name(const char* stem) {
#if defined(_WIN32)
  return std::string(stem) + ".dll";
#elif defined(__APPLE__)
  return std::string("lib") + stem + ".dylib";
#else
  return std::string("lib") + stem + ".so";
#endif
}

[[nodiscard]] inline std::string resolve_lib(const char* env_var, const char* stem) {
  if (const char* v = std::getenv(env_var); v != nullptr && v[0] != '\0') return std::string(v);
  const auto root = find_repo_root();
  if (root.empty()) return {};
  const auto p = root / "target" / "debug" / dylib_name(stem);
  std::error_code ec;
  return std::filesystem::is_regular_file(p, ec) ? p.string() : std::string{};
}

}  // namespace nv::host::example
