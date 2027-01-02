#pragma once

#include <nv/fonts/FontsHybridSpec.generated.hpp>
#include <nv/os_modules/direct_module_bundle.hpp>
#include <cstdint>
#include <cstring>
#include <memory>
#include <span>
#include <string>
#include <vector>

namespace nv::fonts {

inline bool has_valid_font_magic(std::span<const uint8_t> data) noexcept {
  if (data.size() < 12) return false;
  const uint8_t* p = data.data();
  const bool ttf = (p[0] == 0x00 && p[1] == 0x01 && p[2] == 0x00 && p[3] == 0x00) ||
                   std::memcmp(p, "true", 4) == 0 || std::memcmp(p, "typ1", 4) == 0;
  const bool otf = std::memcmp(p, "OTTO", 4) == 0;
  const bool ttc = std::memcmp(p, "ttcf", 4) == 0 && data.size() >= 16;
  const bool woff = (std::memcmp(p, "wOFF", 4) == 0 && data.size() >= 44) ||
                    (std::memcmp(p, "wOF2", 4) == 0 && data.size() >= 48);
  return ttf || otf || ttc || woff;
}

/// The registered fonts of a host's `entries` (handle to an entry with an `info`).
template <class Entries>
[[nodiscard]] std::vector<hybrid::RegisteredFont> registered_fonts(const Entries& entries) {
  std::vector<hybrid::RegisteredFont> out;
  out.reserve(entries.size());
  for (const auto& [_, e] : entries) out.push_back(e.info);
  return out;
}

std::unique_ptr<hybrid::FontsProvider> make_linux_host(NvDirectEventSink sink);
std::unique_ptr<hybrid::FontsProvider> make_windows_host(NvDirectEventSink sink);

}  // namespace nv::fonts
