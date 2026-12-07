// Win32 Direct-FFI Clipboard host leaf (`OpenClipboard` / `CF_UNICODETEXT` / `EmptyClipboard`),
// delegating all Win32 & UTF-16LE codec logic to the canonical `nv_clipboard_win_core` C core.
// Portable UTF-8 <-> UTF-16LE `CF_UNICODETEXT` codecs compile and test on every OS.
#pragma once

#include <nv/clipboard/ClipboardHybridSpec.generated.hpp>
#include <nv/clipboard/host_helpers.hpp>

#include <atomic>
#include <cstdint>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace nv::clipboard_win {

/// Encodes strict UTF-8 text (no embedded NUL) into NUL-terminated UTF-16LE for `CF_UNICODETEXT`.
/// Throws `DirectError(NV_MOD_INVALID_ARG, ...)` on ill-formed UTF-8 or embedded NUL.
[[nodiscard]] std::vector<char16_t> encode_cf_unicodetext(std::string_view utf8);

/// Decodes a `CF_UNICODETEXT` UTF-16LE buffer (stopping at the first NUL within `wide`) into UTF-8.
/// Throws `DirectError(NV_MOD_CODEC, ...)` on unpaired surrogates.
[[nodiscard]] std::string decode_cf_unicodetext(std::span<const char16_t> wide);

/// Win32 `HybridClipboardHost` backed by the canonical hardened `nv_clipboard_win_core` C core.
class WinClipboardHost final : public nv::hybrid::HybridClipboardHost {
 public:
  explicit WinClipboardHost(void* owner_hwnd = nullptr) noexcept : owner_hwnd_(owner_hwnd) {}
  ~WinClipboardHost() override = default;

  void set_owner_hwnd(void* hwnd) noexcept { owner_hwnd_.store(hwnd, std::memory_order_release); }

  std::optional<std::string> readText(NvSurfaceToken surface) override;
  void writeText(NvSurfaceToken surface, std::string_view text) override;
  bool hasText(NvSurfaceToken surface) override;
  void clear(NvSurfaceToken surface) override;
  void readTextAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::function<void(int32_t, std::optional<std::string>)> on_done) override;
  void writeTextAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::string_view text,
      std::function<void(int32_t)> on_done) override;
  std::optional<nv::hybrid::RichClipboardPayload> readRich(NvSurfaceToken surface) override;
  void writeRich(NvSurfaceToken surface, const nv::hybrid::RichClipboardPayload& payload) override;
  bool hasFormat(NvSurfaceToken surface, nv::hybrid::ClipboardFormat format) override;
  void readRichAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::function<void(int32_t, std::optional<nv::hybrid::RichClipboardPayload>)> on_done) override;
  void writeRichAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      const nv::hybrid::RichClipboardPayload& payload,
      std::function<void(int32_t)> on_done) override;
  void cancel(NvSurfaceToken surface, uint64_t request_id) override;

 private:
  std::atomic<void*> owner_hwnd_{nullptr};
  nv::clipboard_detail::CancelTombstones tombstones_;
};

}  // namespace nv::clipboard_win
