#pragma once

#include <nv/drag_out/DragOutHybridSpec.generated.hpp>
#include <nv/os_modules/direct_module_bundle.hpp>

#include <atomic>
#include <cstdint>
#include <limits>
#include <memory>
#include <optional>
#include <string>
#include <string_view>

namespace nv::drag_out {

constexpr uint8_t kAllowCopy = 1u << 0;
constexpr uint8_t kAllowMove = 1u << 1;
constexpr uint8_t kAllowLink = 1u << 2;

/// Overflow-checked RGBA8888 preview byte length (`width * height * 4`).
inline std::optional<size_t> checked_rgba_bytes(uint32_t w, uint32_t h) noexcept {
  if (w == 0 || h == 0) return std::nullopt;
  const uint64_t px = static_cast<uint64_t>(w) * static_cast<uint64_t>(h);
  if (px > (static_cast<uint64_t>(std::numeric_limits<size_t>::max()) / 4u)) return std::nullopt;
  return static_cast<size_t>(px * 4u);
}

inline bool safe_filename(std::string_view name) noexcept {
  if (name.empty() || name.size() > 255 || name == "." || name == "..") return false;
  for (unsigned char b : name) if (b < 0x20 || b == 0x7F || b == '/' || b == '\\' || b == ':') return false;
  return true;
}

inline bool ascii_ieq_prefix(std::string_view s, std::string_view p) noexcept {
  if (s.size() < p.size()) return false;
  for (size_t i = 0; i < p.size(); ++i) {
    unsigned char a = static_cast<unsigned char>(s[i]), b = static_cast<unsigned char>(p[i]);
    if (a >= 'A' && a <= 'Z') a = static_cast<unsigned char>(a + 32);
    if (b >= 'A' && b <= 'Z') b = static_cast<unsigned char>(b + 32);
    if (a != b) return false;
  }
  return true;
}

inline bool allowed_drag_uri(std::string_view uri) noexcept {
  if (uri.size() < 8) return false;
  for (unsigned char b : uri) if (b < 0x20 || b == 0x7F) return false;
  return (ascii_ieq_prefix(uri, "https://") && uri.size() > 8) || (ascii_ieq_prefix(uri, "http://") && uri.size() > 7) ||
         (ascii_ieq_prefix(uri, "mailto:") && uri.size() > 7);
}

inline std::optional<std::string> local_file_path(std::string_view raw) {
  if (raw.empty() || raw.size() > 4096) return std::nullopt;
  std::string path(raw);
  if (ascii_ieq_prefix(path, "file:")) {
    if (!ascii_ieq_prefix(path, "file://")) return std::nullopt;
    path = path.substr(7);
    if (ascii_ieq_prefix(path, "localhost/")) path = path.substr(9);
    if (path.empty() || path[0] != '/') return std::nullopt;
    std::string decoded; decoded.reserve(path.size());
    for (size_t i = 0; i < path.size(); ++i) {
      if (path[i] == '%') {
        if (i + 2 >= path.size()) return std::nullopt;
        auto hex = [](char c) -> int { if (c >= '0' && c <= '9') return c - '0'; if (c >= 'a' && c <= 'f') return c - 'a' + 10; if (c >= 'A' && c <= 'F') return c - 'A' + 10; return -1; };
        const int hi = hex(path[i + 1]), lo = hex(path[i + 2]); if (hi < 0 || lo < 0) return std::nullopt;
        const char b = static_cast<char>((hi << 4) | lo); if (b == 0) return std::nullopt; decoded.push_back(b); i += 2;
      } else decoded.push_back(path[i]);
    }
    path.swap(decoded);
    if (path.size() >= 3 && path[0] == '/' && ((path[1] >= 'A' && path[1] <= 'Z') || (path[1] >= 'a' && path[1] <= 'z')) && path[2] == ':') path.erase(0, 1);
  }
  if (!(path[0] == '/' || (path.size() >= 3 && path[1] == ':' && (path[2] == '\\' || path[2] == '/')))) return std::nullopt;
  for (size_t i = 0, start = 0; i <= path.size(); ++i) {
    if (i == path.size() || path[i] == '/' || path[i] == '\\') {
      if (i - start == 2 && path[start] == '.' && path[start + 1] == '.') return std::nullopt;
      start = i + 1;
    } else if (static_cast<unsigned char>(path[i]) < 0x20) return std::nullopt;
  }
  return path;
}

class DragOutBase : public hybrid::DragOutProvider {
 public:
  explicit DragOutBase(NvDirectEventSink sink, hybrid::DragOutCapabilities caps)
      : sink_(sink), caps_(caps) {}

  hybrid::DragOutCapabilities capabilities(NvSurfaceToken) final { return caps_; }
  bool cancelDrag(NvSurfaceToken) override { return false; }

 protected:
  uint32_t allocate_session_id() noexcept {
    uint32_t id = next_session_id_.fetch_add(1, std::memory_order_relaxed);
    if (id == 0) id = next_session_id_.fetch_add(1, std::memory_order_relaxed);
    return id;
  }

  void emit_session(
      uint32_t session_id, hybrid::DragOutPhase phase, hybrid::DragOperation op, float x, float y) const noexcept {
    if (!sink_.emit_fn) return;
    hybrid::DragOutSessionEvent ev{session_id, phase, op, 0, 0, x, y};
    hybrid::DragOutHostRegistration::pushSessionChanged(sink_, {}, ev);
  }

  static hybrid::DragOutResult make_result(uint32_t sid, hybrid::DragOperation op, bool cancelled) noexcept {
    const auto final_op = cancelled ? hybrid::DragOperation::None : op;
    const bool accepted = !cancelled && final_op != hybrid::DragOperation::None;
    return hybrid::DragOutResult{sid, final_op, accepted, !accepted, 0};
  }

  NvDirectEventSink sink_{};
  hybrid::DragOutCapabilities caps_{};
  std::atomic<uint32_t> next_session_id_{1};
};

std::unique_ptr<hybrid::DragOutProvider> make_linux_host(NvDirectEventSink sink = {});
std::unique_ptr<hybrid::DragOutProvider> make_gtk_host(NvDirectEventSink sink = {});
std::unique_ptr<hybrid::DragOutProvider> make_qt_host(NvDirectEventSink sink = {});
std::unique_ptr<hybrid::DragOutProvider> make_windows_host(NvDirectEventSink sink = {});

}  // namespace nv::drag_out
