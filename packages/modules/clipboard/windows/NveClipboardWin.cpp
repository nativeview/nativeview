#include "NveClipboardWin.hpp"

#include "nve_clipboard_win_core.h"

#include <exception>
#include <utility>

namespace nve::clipboard_win {

static_assert(NVE_CLIP_WIN_OK == NVE_MOD_OK, "Win32 clipboard OK status mismatch");
static_assert(NVE_CLIP_WIN_OK_NONE == NVE_MOD_OK_NONE, "Win32 clipboard OK_NONE mismatch");
static_assert(NVE_CLIP_WIN_UNSUPPORTED == NVE_MOD_UNSUPPORTED, "Win32 clipboard UNSUPPORTED mismatch");
static_assert(NVE_CLIP_WIN_INVALID_ARG == NVE_MOD_INVALID_ARG, "Win32 clipboard INVALID_ARG mismatch");
static_assert(NVE_CLIP_WIN_IO_ERROR == NVE_MOD_IO_ERROR, "Win32 clipboard IO_ERROR mismatch");
static_assert(NVE_CLIP_WIN_INTERNAL_ERROR == NVE_MOD_INTERNAL_ERROR, "Win32 clipboard INTERNAL mismatch");
static_assert(NVE_CLIP_WIN_CODEC == NVE_MOD_CODEC, "Win32 clipboard CODEC mismatch");
static_assert(sizeof(char16_t) == sizeof(uint16_t), "char16_t must match uint16_t");

using nve::clipboard_detail::collect_utf8_bytes;
using nve::clipboard_detail::throw_if_status_error;

std::vector<char16_t> encode_cf_unicodetext(std::string_view utf8) {
  const uint8_t* ptr = utf8.empty() ? nullptr : reinterpret_cast<const uint8_t*>(utf8.data());
  size_t needed = 0u;
  int32_t rc = nve_clip_win_encode_utf16(ptr, utf8.size(), nullptr, 0u, &needed);
  throw_if_status_error(rc, "clipboard text is not valid UTF-8 or contains NUL bytes");
  std::vector<char16_t> out(needed);
  size_t written = 0u;
  rc = nve_clip_win_encode_utf16(
      ptr, utf8.size(), reinterpret_cast<uint16_t*>(out.data()), out.size(), &written);
  throw_if_status_error(rc, "clipboard UTF-16 encode failed");
  out.resize(written);
  return out;
}

std::string decode_cf_unicodetext(std::span<const char16_t> wide) {
  const uint16_t* ptr = wide.empty() ? nullptr : reinterpret_cast<const uint16_t*>(wide.data());
  size_t needed = 0u;
  int32_t rc = nve_clip_win_decode_utf16(ptr, wide.size(), nullptr, 0u, &needed);
  throw_if_status_error(rc, "Win32 CF_UNICODETEXT contained unpaired surrogate");
  std::string out(needed, '\0');
  if (needed > 0u) {
    size_t written = 0u;
    rc = nve_clip_win_decode_utf16(
        ptr, wide.size(), reinterpret_cast<uint8_t*>(out.data()), out.size(), &written);
    throw_if_status_error(rc, "Win32 CF_UNICODETEXT decode failed");
    out.resize(written);
  }
  return out;
}

std::optional<std::string> WinClipboardHost::readText(NveSurfaceToken /*surface*/) {
  std::string out;
  const int32_t rc = nve_clip_win_read_text(
      owner_hwnd_.load(std::memory_order_acquire), &collect_utf8_bytes, &out);
  if (rc == NVE_CLIP_WIN_OK_NONE) return std::nullopt;
  throw_if_status_error(rc, "Win32 clipboard read_text failed");
  return out;
}

void WinClipboardHost::writeText(NveSurfaceToken /*surface*/, std::string_view text) {
  const uint8_t* ptr = text.empty() ? nullptr : reinterpret_cast<const uint8_t*>(text.data());
  const int32_t rc = nve_clip_win_write_text(
      owner_hwnd_.load(std::memory_order_acquire), ptr, text.size());
  throw_if_status_error(rc, "Win32 clipboard write_text failed");
}

bool WinClipboardHost::hasText(NveSurfaceToken /*surface*/) {
  uint8_t has = 0u;
  const int32_t rc = nve_clip_win_has_text(owner_hwnd_.load(std::memory_order_acquire), &has);
  throw_if_status_error(rc, "Win32 clipboard has_text failed");
  return has != 0u;
}

void WinClipboardHost::clear(NveSurfaceToken /*surface*/) {
  const int32_t rc = nve_clip_win_clear(owner_hwnd_.load(std::memory_order_acquire));
  throw_if_status_error(rc, "Win32 clipboard clear failed");
}

void WinClipboardHost::readTextAsync(
    NveSurfaceToken surface,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  nve::clipboard_detail::run_sync_read_async(*this, tombstones_, surface, request_id, on_done);
}

void WinClipboardHost::writeTextAsync(
    NveSurfaceToken surface,
    uint64_t request_id,
    std::string_view text,
    std::function<void(int32_t)> on_done) {
  nve::clipboard_detail::run_sync_write_async(
      *this, tombstones_, surface, request_id, text, on_done);
}

void WinClipboardHost::cancel(NveSurfaceToken /*surface*/, uint64_t request_id) {
  tombstones_.record(request_id);
}

}  // namespace nve::clipboard_win
