// Shared internal C++ helpers for clipboard host leaves (Apple, Win32, GTK4, Qt 6):
// bounded cancel-tombstone tracking, UTF-8 callback collector, and DirectError mapping.
#pragma once

#include <nv/host/direct_hybrid.hpp>
#include "nv_clipboard_policy.generated.h"

#include <algorithm>
#include <array>
#include <cstdint>
#include <cstring>
#include <deque>
#include <functional>
#include <mutex>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <unordered_set>
#include <vector>

namespace nv::clipboard_detail {

inline constexpr size_t kMaxImagePngBytes = static_cast<size_t>(NV_CLIPBOARD_MAX_IMAGE_PNG_BYTES);
inline constexpr size_t kMaxFileListCount = static_cast<size_t>(NV_CLIPBOARD_MAX_FILE_LIST_COUNT);

inline void collect_utf8_bytes(void* ctx, const uint8_t* ptr, size_t len) noexcept {
  auto* out = static_cast<std::string*>(ctx);
  if (out != nullptr && ptr != nullptr && len > 0u) {
    out->assign(reinterpret_cast<const char*>(ptr), len);
  }
}

inline void collect_raw_bytes(void* ctx, const uint8_t* ptr, size_t len) noexcept {
  auto* out = static_cast<std::vector<uint8_t>*>(ctx);
  if (out != nullptr && ptr != nullptr && len > 0u) {
    out->assign(ptr, ptr + len);
  }
}

inline void validate_png_bytes(std::span<const uint8_t> png) {
  if (png.size() < NV_CLIPBOARD_PNG_SIGNATURE_COUNT || png.size() > kMaxImagePngBytes ||
      std::memcmp(png.data(), NV_CLIPBOARD_PNG_SIGNATURE, NV_CLIPBOARD_PNG_SIGNATURE_COUNT) != 0) {
    throw nv::host::DirectError(
        NV_MOD_INVALID_ARG, "clipboard PNG must start with 8-byte PNG signature and be <= 64 MiB");
  }
}

inline void validate_file_list(const std::vector<std::string>& paths) {
  if (paths.empty() || paths.size() > kMaxFileListCount) {
    throw nv::host::DirectError(
        NV_MOD_INVALID_ARG, "clipboard file list must contain 1..=4096 non-empty paths");
  }
  for (const auto& p : paths) {
    if (p.empty() || p.find('\0') != std::string::npos) {
      throw nv::host::DirectError(
          NV_MOD_INVALID_ARG, "clipboard file path must be non-empty and contain no NUL bytes");
    }
  }
}

inline std::vector<uint8_t> encode_nul_paths(const std::vector<std::string>& paths) {
  validate_file_list(paths);
  size_t total = 0u;
  for (const auto& p : paths) total += p.size() + 1u;
  std::vector<uint8_t> out;
  out.reserve(total);
  for (const auto& p : paths) {
    out.insert(
        out.end(),
        reinterpret_cast<const uint8_t*>(p.data()),
        reinterpret_cast<const uint8_t*>(p.data()) + p.size());
    out.push_back(0u);
  }
  return out;
}

inline std::optional<std::vector<std::string>> decode_nul_paths(std::span<const uint8_t> raw) {
  std::vector<std::string> out;
  size_t i = 0u;
  while (i < raw.size()) {
    size_t end = i;
    while (end < raw.size() && raw[end] != 0u) ++end;
    if (end > i) {
      if (out.size() >= kMaxFileListCount) {
        throw nv::host::DirectError(NV_MOD_CODEC, "clipboard file list exceeded 4096 entries");
      }
      out.emplace_back(reinterpret_cast<const char*>(raw.data() + i), end - i);
    }
    i = (end < raw.size()) ? (end + 1u) : raw.size();
  }
  if (out.empty()) return std::nullopt;
  return out;
}

inline bool is_valid_utf8(std::string_view s) noexcept {
  size_t i = 0u;
  while (i < s.size()) {
    const unsigned char b0 = static_cast<unsigned char>(s[i]);
    if (b0 < 0x80u) {
      ++i;
      continue;
    }
    size_t need = 0u;
    unsigned char lo = 0x80u;
    unsigned char hi = 0xBFu;
    if (b0 >= 0xC2u && b0 <= 0xDFu) {
      need = 1u;
    } else if (b0 >= 0xE0u && b0 <= 0xEFu) {
      need = 2u;
      if (b0 == 0xE0u) lo = 0xA0u;
      if (b0 == 0xEDu) hi = 0x9Fu;
    } else if (b0 >= 0xF0u && b0 <= 0xF4u) {
      need = 3u;
      if (b0 == 0xF0u) lo = 0x90u;
      if (b0 == 0xF4u) hi = 0x8Fu;
    } else {
      return false;
    }
    if (need > s.size() - i - 1u) return false;
    const unsigned char b1 = static_cast<unsigned char>(s[i + 1u]);
    if (b1 < lo || b1 > hi) return false;
    for (size_t k = 2u; k <= need; ++k) {
      if ((static_cast<unsigned char>(s[i + k]) & 0xC0u) != 0x80u) return false;
    }
    i += need + 1u;
  }
  return true;
}

inline bool starts_with_icase(std::string_view s, std::string_view prefix) noexcept {
  if (s.size() < prefix.size()) return false;
  for (size_t i = 0u; i < prefix.size(); ++i) {
    unsigned char a = static_cast<unsigned char>(s[i]);
    unsigned char b = static_cast<unsigned char>(prefix[i]);
    if (a >= 'A' && a <= 'Z') a = static_cast<unsigned char>(a - 'A' + 'a');
    if (b >= 'A' && b <= 'Z') b = static_cast<unsigned char>(b - 'A' + 'a');
    if (a != b) return false;
  }
  return true;
}

inline std::optional<std::string_view> strip_local_file_uri_prefix(std::string_view uri) noexcept {
  if (!starts_with_icase(uri, "file://")) return std::nullopt;
  std::string_view rest = uri.substr(7u);
  if (starts_with_icase(rest, "localhost/")) return rest.substr(9u);
  if (!rest.empty() && rest.front() == '/') return rest;
  return std::nullopt;
}

inline std::string encode_uri_list_utf8(const std::vector<std::string>& paths) {
  validate_file_list(paths);
  static constexpr char kHex[] = "0123456789ABCDEF";
  std::string out;
  for (const auto& entry : paths) {
    if (starts_with_icase(entry, "file://")) {
      for (const unsigned char b : entry) {
        if (b == '\r' || b == '\n') {
          out.push_back('%');
          out.push_back(kHex[(b >> 4u) & 0x0Fu]);
          out.push_back(kHex[b & 0x0Fu]);
        } else {
          out.push_back(static_cast<char>(b));
        }
      }
    } else {
      out.append("file://");
      if (entry.front() != '/') out.push_back('/');
      for (const unsigned char b : entry) {
        const bool unreserved = (b >= 'A' && b <= 'Z') || (b >= 'a' && b <= 'z') ||
                                (b >= '0' && b <= '9') || b == '-' || b == '.' || b == '_' ||
                                b == '~' || b == '/' || b == ':';
        if (unreserved) {
          out.push_back(static_cast<char>(b));
        } else {
          out.push_back('%');
          out.push_back(kHex[(b >> 4u) & 0x0Fu]);
          out.push_back(kHex[b & 0x0Fu]);
        }
      }
    }
    out.append("\r\n");
  }
  return out;
}

inline std::optional<std::vector<std::string>> decode_uri_list_utf8(std::span<const uint8_t> raw) {
  auto hex_val = [](unsigned char c) noexcept -> int {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
  };
  std::string_view text(reinterpret_cast<const char*>(raw.data()), raw.size());
  if (!is_valid_utf8(text)) {
    throw nv::host::DirectError(NV_MOD_CODEC, "clipboard text/uri-list is not valid UTF-8");
  }
  std::vector<std::string> out;
  size_t pos = 0u;
  while (pos < text.size()) {
    size_t eol = text.find('\n', pos);
    if (eol == std::string_view::npos) eol = text.size();
    std::string_view line = text.substr(pos, eol - pos);
    pos = (eol < text.size()) ? (eol + 1u) : text.size();
    while (!line.empty() && (line.back() == '\r' || line.back() == ' ' || line.back() == '\t')) {
      line.remove_suffix(1u);
    }
    while (!line.empty() && (line.front() == ' ' || line.front() == '\t')) {
      line.remove_prefix(1u);
    }
    if (line.empty() || line.front() == '#') continue;
    if (out.size() >= kMaxFileListCount) {
      throw nv::host::DirectError(NV_MOD_CODEC, "clipboard uri-list exceeded 4096 entries");
    }
    if (const auto local_rest = strip_local_file_uri_prefix(line); local_rest.has_value()) {
      const std::string_view rest = *local_rest;
      std::string decoded;
      decoded.reserve(rest.size());
      for (size_t i = 0u; i < rest.size(); ++i) {
        if (rest[i] == '%') {
          if (i + 2u >= rest.size()) {
            throw nv::host::DirectError(NV_MOD_CODEC, "truncated percent-escape in file:// URI");
          }
          const int hi = hex_val(static_cast<unsigned char>(rest[i + 1u]));
          const int lo = hex_val(static_cast<unsigned char>(rest[i + 2u]));
          if (hi < 0 || lo < 0) {
            throw nv::host::DirectError(NV_MOD_CODEC, "invalid percent-escape in file:// URI");
          }
          const unsigned char byte = static_cast<unsigned char>((hi << 4) | lo);
          if (byte == 0u) {
            throw nv::host::DirectError(NV_MOD_CODEC, "NUL byte in file:// URI");
          }
          decoded.push_back(static_cast<char>(byte));
          i += 2u;
        } else {
          if (rest[i] == '\0') {
            throw nv::host::DirectError(NV_MOD_CODEC, "NUL byte in file:// URI");
          }
          decoded.push_back(rest[i]);
        }
      }
      if (!is_valid_utf8(decoded)) {
        throw nv::host::DirectError(NV_MOD_CODEC, "decoded file:// URI is not valid UTF-8");
      }
      if (!decoded.empty()) out.push_back(std::move(decoded));
    } else {
      if (line.find('\0') != std::string_view::npos) {
        throw nv::host::DirectError(NV_MOD_CODEC, "NUL byte in uri-list entry");
      }
      out.emplace_back(line);
    }
  }
  if (out.empty()) return std::nullopt;
  return out;
}

inline void throw_if_status_error(int32_t rc, const char* op) {
  if (rc != NV_MOD_OK) {
    throw nv::host::DirectError(rc < 0 ? rc : NV_MOD_INTERNAL_ERROR, op);
  }
}

/// Bounded FIFO set of pre-cancelled async `request_id` tombstones (max 256 entries).
class CancelTombstones final {
 public:
  static constexpr size_t kMaxEntries = 256u;

  [[nodiscard]] bool consume(uint64_t request_id) {
    std::lock_guard<std::mutex> lock(mu_);
    return consume_unlocked(request_id);
  }

  void record(uint64_t request_id) {
    std::lock_guard<std::mutex> lock(mu_);
    record_unlocked(request_id);
  }

  [[nodiscard]] bool consume_unlocked(uint64_t request_id) {
    return set_.erase(request_id) > 0u;
  }

  void record_unlocked(uint64_t request_id) {
    if (set_.insert(request_id).second) {
      order_.push_back(request_id);
      while (order_.size() > kMaxEntries) {
        const uint64_t oldest = order_.front();
        order_.pop_front();
        set_.erase(oldest);
      }
    }
  }

 private:
  std::mutex mu_;
  std::deque<uint64_t> order_;
  std::unordered_set<uint64_t> set_;
};

template <typename Map, typename Entry>
inline void erase_pending_if_match(
    std::mutex& mu, Map& pending, uint64_t request_id, const Entry& entry) {
  std::lock_guard<std::mutex> lock(mu);
  if (const auto it = pending.find(request_id); it != pending.end() && it->second == entry) {
    pending.erase(it);
  }
}

template <typename Entry>
inline void complete_pending_cancelled(Entry& entry) {
  if (!entry.completed.exchange(true, std::memory_order_acq_rel)) {
    if (auto cb = std::move(entry.on_read_done)) cb(NV_MOD_CANCELLED, std::nullopt);
    if (auto cb = std::move(entry.on_write_done)) cb(NV_MOD_CANCELLED);
  }
}

template <typename Host>
inline void run_sync_read_async(
    Host& host,
    CancelTombstones& tombstones,
    NvSurfaceToken surface,
    uint64_t request_id,
    const std::function<void(int32_t, std::optional<std::string>)>& on_done) {
  if (tombstones.consume(request_id)) return;
  try {
    on_done(NV_MOD_OK, host.readText(surface));
  } catch (const nv::host::DirectError& e) {
    on_done(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR, std::nullopt);
  } catch (...) {
    on_done(NV_MOD_INTERNAL_ERROR, std::nullopt);
  }
}

template <typename Host>
inline void run_sync_write_async(
    Host& host,
    CancelTombstones& tombstones,
    NvSurfaceToken surface,
    uint64_t request_id,
    std::string_view text,
    const std::function<void(int32_t)>& on_done) {
  if (tombstones.consume(request_id)) return;
  try {
    host.writeText(surface, text);
    on_done(NV_MOD_OK);
  } catch (const nv::host::DirectError& e) {
    on_done(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR);
  } catch (...) {
    on_done(NV_MOD_INTERNAL_ERROR);
  }
}

template <typename Host, typename Payload>
inline void run_sync_read_rich_async(
    Host& host,
    CancelTombstones& tombstones,
    NvSurfaceToken surface,
    uint64_t request_id,
    const std::function<void(int32_t, std::optional<Payload>)>& on_done) {
  if (tombstones.consume(request_id)) return;
  try {
    on_done(NV_MOD_OK, host.readRich(surface));
  } catch (const nv::host::DirectError& e) {
    on_done(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR, std::nullopt);
  } catch (...) {
    on_done(NV_MOD_INTERNAL_ERROR, std::nullopt);
  }
}

template <typename Host, typename Payload>
inline void run_sync_write_rich_async(
    Host& host,
    CancelTombstones& tombstones,
    NvSurfaceToken surface,
    uint64_t request_id,
    const Payload& payload,
    const std::function<void(int32_t)>& on_done) {
  if (tombstones.consume(request_id)) return;
  try {
    host.writeRich(surface, payload);
    on_done(NV_MOD_OK);
  } catch (const nv::host::DirectError& e) {
    on_done(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR);
  } catch (...) {
    on_done(NV_MOD_INTERNAL_ERROR);
  }
}

template <typename Result, typename Fn>
inline void run_sync_opt_async(
    CancelTombstones& tombstones,
    uint64_t request_id,
    Fn&& fn,
    const std::function<void(int32_t, std::optional<Result>)>& on_done) {
  if (tombstones.consume(request_id)) return;
  try {
    on_done(NV_MOD_OK, fn());
  } catch (const nv::host::DirectError& e) {
    on_done(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR, std::nullopt);
  } catch (...) {
    on_done(NV_MOD_INTERNAL_ERROR, std::nullopt);
  }
}

template <typename Fn>
inline void run_sync_void_async(
    CancelTombstones& tombstones,
    uint64_t request_id,
    Fn&& fn,
    const std::function<void(int32_t)>& on_done) {
  if (tombstones.consume(request_id)) return;
  try {
    fn();
    on_done(NV_MOD_OK);
  } catch (const nv::host::DirectError& e) {
    on_done(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR);
  } catch (...) {
    on_done(NV_MOD_INTERNAL_ERROR);
  }
}

template <typename Host>
inline void run_sync_read_png_async(
    Host& host,
    CancelTombstones& tombstones,
    NvSurfaceToken surface,
    uint64_t request_id,
    const std::function<void(int32_t, std::optional<std::vector<uint8_t>>)>& on_done) {
  run_sync_opt_async<std::vector<uint8_t>>(
      tombstones, request_id, [&]() { return host.readImagePng(surface); }, on_done);
}

template <typename Host>
inline void run_sync_write_png_async(
    Host& host,
    CancelTombstones& tombstones,
    NvSurfaceToken surface,
    uint64_t request_id,
    std::span<const uint8_t> png,
    const std::function<void(int32_t)>& on_done) {
  run_sync_void_async(tombstones, request_id, [&]() { host.writeImagePng(surface, png); }, on_done);
}

template <typename Host>
inline void run_sync_read_files_async(
    Host& host,
    CancelTombstones& tombstones,
    NvSurfaceToken surface,
    uint64_t request_id,
    const std::function<void(int32_t, std::optional<std::vector<std::string>>)>& on_done) {
  run_sync_opt_async<std::vector<std::string>>(
      tombstones, request_id, [&]() { return host.readFiles(surface); }, on_done);
}

template <typename Host>
inline void run_sync_write_files_async(
    Host& host,
    CancelTombstones& tombstones,
    NvSurfaceToken surface,
    uint64_t request_id,
    const std::vector<std::string>& paths,
    const std::function<void(int32_t)>& on_done) {
  run_sync_void_async(tombstones, request_id, [&]() { host.writeFiles(surface, paths); }, on_done);
}

}  // namespace nv::clipboard_detail
