// Win32 Direct-FFI Clipboard host leaf (`OpenClipboard` / `CF_UNICODETEXT` / `EmptyClipboard`),
// delegating all Win32 & UTF-16LE codec logic to the canonical `nve_clipboard_win_core` C core.
// Portable UTF-8 <-> UTF-16LE `CF_UNICODETEXT` codecs compile and test on every OS.
#pragma once

#include <nve/clipboard/ClipboardHybridSpec.generated.hpp>
#include <nve/clipboard/clipboard_host_helpers.hpp>

#include <atomic>
#include <cstdint>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace nve::clipboard_win {

/// Encodes strict UTF-8 text (no embedded NUL) into NUL-terminated UTF-16LE for `CF_UNICODETEXT`.
/// Throws `DirectError(NVE_MOD_INVALID_ARG, ...)` on ill-formed UTF-8 or embedded NUL.
[[nodiscard]] std::vector<char16_t> encode_cf_unicodetext(std::string_view utf8);

/// Decodes a `CF_UNICODETEXT` UTF-16LE buffer (stopping at the first NUL within `wide`) into UTF-8.
/// Throws `DirectError(NVE_MOD_CODEC, ...)` on unpaired surrogates.
[[nodiscard]] std::string decode_cf_unicodetext(std::span<const char16_t> wide);

/// Win32 `HybridClipboardHost` backed by the canonical hardened `nve_clipboard_win_core` C core.
class WinClipboardHost final : public nve::hybrid::HybridClipboardHost {
 public:
  explicit WinClipboardHost(void* owner_hwnd = nullptr) noexcept : owner_hwnd_(owner_hwnd) {}
  ~WinClipboardHost() override = default;

  void set_owner_hwnd(void* hwnd) noexcept { owner_hwnd_.store(hwnd, std::memory_order_release); }

  std::optional<std::string> readText(NveSurfaceToken surface) override;
  void writeText(NveSurfaceToken surface, std::string_view text) override;
  bool hasText(NveSurfaceToken surface) override;
  void clear(NveSurfaceToken surface) override;
  void readTextAsync(
      NveSurfaceToken surface,
      uint64_t request_id,
      std::function<void(int32_t, std::optional<std::string>)> on_done) override;
  void writeTextAsync(
      NveSurfaceToken surface,
      uint64_t request_id,
      std::string_view text,
      std::function<void(int32_t)> on_done) override;
  void cancel(NveSurfaceToken surface, uint64_t request_id) override;

 private:
  std::atomic<void*> owner_hwnd_{nullptr};
  nve::clipboard_detail::CancelTombstones tombstones_;
};

}  // namespace nve::clipboard_win
