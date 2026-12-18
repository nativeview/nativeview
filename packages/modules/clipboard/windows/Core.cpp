#include <nv/clipboard/windows/host.hpp>

#include "core.h"

#include <exception>
#include <tuple>
#include <utility>

namespace nv::clipboard_win {

static_assert(NV_CLIP_WIN_OK == NV_MOD_OK, "Win32 clipboard OK status mismatch");
static_assert(NV_CLIP_WIN_OK_NONE == NV_MOD_OK_NONE, "Win32 clipboard OK_NONE mismatch");
static_assert(NV_CLIP_WIN_UNSUPPORTED == NV_MOD_UNSUPPORTED, "Win32 clipboard UNSUPPORTED mismatch");
static_assert(NV_CLIP_WIN_INVALID_ARG == NV_MOD_INVALID_ARG, "Win32 clipboard INVALID_ARG mismatch");
static_assert(NV_CLIP_WIN_IO_ERROR == NV_MOD_IO_ERROR, "Win32 clipboard IO_ERROR mismatch");
static_assert(NV_CLIP_WIN_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR, "Win32 clipboard INTERNAL mismatch");
static_assert(NV_CLIP_WIN_CODEC == NV_MOD_CODEC, "Win32 clipboard CODEC mismatch");
static_assert(sizeof(char16_t) == sizeof(uint16_t), "char16_t must match uint16_t");

using nv::clipboard_detail::collect_utf8_bytes;
using nv::host::throw_if_status_error;

std::vector<char16_t> encode_cf_unicodetext(std::string_view utf8) {
  const uint8_t* ptr = utf8.empty() ? nullptr : reinterpret_cast<const uint8_t*>(utf8.data());
  size_t needed = 0u;
  int32_t rc = nv_clip_win_encode_utf16(ptr, utf8.size(), nullptr, 0u, &needed);
  throw_if_status_error(rc, "clipboard text is not valid UTF-8 or contains NUL bytes");
  std::vector<char16_t> out(needed);
  size_t written = 0u;
  rc = nv_clip_win_encode_utf16(
      ptr, utf8.size(), reinterpret_cast<uint16_t*>(out.data()), out.size(), &written);
  throw_if_status_error(rc, "clipboard UTF-16 encode failed");
  out.resize(written);
  return out;
}

std::string decode_cf_unicodetext(std::span<const char16_t> wide) {
  const uint16_t* ptr = wide.empty() ? nullptr : reinterpret_cast<const uint16_t*>(wide.data());
  size_t needed = 0u;
  int32_t rc = nv_clip_win_decode_utf16(ptr, wide.size(), nullptr, 0u, &needed);
  throw_if_status_error(rc, "Win32 CF_UNICODETEXT contained unpaired surrogate");
  std::string out(needed, '\0');
  if (needed > 0u) {
    size_t written = 0u;
    rc = nv_clip_win_decode_utf16(
        ptr, wide.size(), reinterpret_cast<uint8_t*>(out.data()), out.size(), &written);
    throw_if_status_error(rc, "Win32 CF_UNICODETEXT decode failed");
    out.resize(written);
  }
  return out;
}

std::vector<uint8_t> encode_cf_hdrop(const std::vector<std::string>& paths) {
  const auto nul_buf = nv::clipboard_detail::encode_nul_paths(paths);
  size_t needed = 0u;
  int32_t rc = nv_clip_win_encode_hdrop(nul_buf.data(), nul_buf.size(), nullptr, 0u, &needed);
  throw_if_status_error(rc, "Win32 CF_HDROP encode sizing failed");
  std::vector<uint8_t> out(needed);
  size_t written = 0u;
  rc = nv_clip_win_encode_hdrop(nul_buf.data(), nul_buf.size(), out.data(), out.size(), &written);
  throw_if_status_error(rc, "Win32 CF_HDROP encode failed");
  out.resize(written);
  return out;
}

std::vector<std::string> decode_cf_hdrop(std::span<const uint8_t> hdrop) {
  const uint8_t* ptr = hdrop.empty() ? nullptr : hdrop.data();
  size_t needed = 0u;
  int32_t rc = nv_clip_win_decode_hdrop(ptr, hdrop.size(), nullptr, 0u, &needed);
  throw_if_status_error(rc, "Win32 CF_HDROP decode sizing failed");
  if (needed == 0u) return {};
  std::vector<uint8_t> raw(needed);
  size_t written = 0u;
  rc = nv_clip_win_decode_hdrop(ptr, hdrop.size(), raw.data(), raw.size(), &written);
  throw_if_status_error(rc, "Win32 CF_HDROP decode failed");
  raw.resize(written);
  auto decoded = nv::clipboard_detail::decode_nul_paths(raw);
  return decoded.has_value() ? std::move(*decoded) : std::vector<std::string>{};
}

void validate_png_bytes(std::span<const uint8_t> png) {
  const int32_t rc = nv_clip_win_validate_png(png.empty() ? nullptr : png.data(), png.size());
  throw_if_status_error(rc, "Win32 clipboard PNG validation failed");
}

std::optional<std::string> WinClipboardHost::readText(NvSurfaceToken /*surface*/) {
  std::string out;
  const int32_t rc = nv_clip_win_read_text(
      owner_hwnd_.load(std::memory_order_acquire), &collect_utf8_bytes, &out);
  if (rc == NV_CLIP_WIN_OK_NONE) return std::nullopt;
  throw_if_status_error(rc, "Win32 clipboard read_text failed");
  return out;
}

void WinClipboardHost::writeText(NvSurfaceToken /*surface*/, std::string_view text) {
  const uint8_t* ptr = text.empty() ? nullptr : reinterpret_cast<const uint8_t*>(text.data());
  const int32_t rc = nv_clip_win_write_text(
      owner_hwnd_.load(std::memory_order_acquire), ptr, text.size());
  throw_if_status_error(rc, "Win32 clipboard write_text failed");
}

bool WinClipboardHost::hasText(NvSurfaceToken /*surface*/) {
  uint8_t has = 0u;
  const int32_t rc = nv_clip_win_has_text(owner_hwnd_.load(std::memory_order_acquire), &has);
  throw_if_status_error(rc, "Win32 clipboard has_text failed");
  return has != 0u;
}

void WinClipboardHost::clear(NvSurfaceToken /*surface*/) {
  const int32_t rc = nv_clip_win_clear(owner_hwnd_.load(std::memory_order_acquire));
  throw_if_status_error(rc, "Win32 clipboard clear failed");
}

void WinClipboardHost::readTextAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  nv::clipboard_detail::run_sync_read_async(*this, tombstones_, surface, request_id, on_done);
}

void WinClipboardHost::writeTextAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    std::string_view text,
    std::function<void(int32_t)> on_done) {
  nv::clipboard_detail::run_sync_write_async(
      *this, tombstones_, surface, request_id, text, on_done);
}

std::optional<nv::hybrid::RichClipboardPayload> WinClipboardHost::readRich(
    NvSurfaceToken /*surface*/) {
  void* hwnd = owner_hwnd_.load(std::memory_order_acquire);
  auto read_fmt = [&](uint8_t fmt) -> std::optional<std::string> {
    std::string out;
    const int32_t rc = nv_clip_win_read_format(hwnd, fmt, &collect_utf8_bytes, &out);
    if (rc == NV_CLIP_WIN_OK_NONE) return std::nullopt;
    throw_if_status_error(rc, "Win32 clipboard read_format failed");
    return out;
  };
  nv::hybrid::RichClipboardPayload payload{};
  payload.plainText = read_fmt(NV_CLIP_WIN_FMT_PLAIN_TEXT);
  payload.html = read_fmt(NV_CLIP_WIN_FMT_HTML);
  payload.rtf = read_fmt(NV_CLIP_WIN_FMT_RTF);
  if (!payload.plainText.has_value() && !payload.html.has_value() && !payload.rtf.has_value()) {
    return std::nullopt;
  }
  return payload;
}

void WinClipboardHost::writeRich(
    NvSurfaceToken /*surface*/,
    const nv::hybrid::RichClipboardPayload& payload) {
  auto slice = [](const std::optional<std::string>& opt) -> std::tuple<const uint8_t*, size_t, uint8_t> {
    if (!opt.has_value()) return {nullptr, size_t{0u}, uint8_t{0u}};
    const uint8_t* ptr = opt->empty() ? nullptr : reinterpret_cast<const uint8_t*>(opt->data());
    return {ptr, opt->size(), uint8_t{1u}};
  };
  const auto [pp, pl, hp] = slice(payload.plainText);
  const auto [hp_ptr, hl, hh] = slice(payload.html);
  const auto [rp, rl, hr] = slice(payload.rtf);
  const int32_t rc = nv_clip_win_write_rich(
      owner_hwnd_.load(std::memory_order_acquire), pp, pl, hp, hp_ptr, hl, hh, rp, rl, hr);
  throw_if_status_error(rc, "Win32 clipboard write_rich failed");
}

bool WinClipboardHost::hasFormat(NvSurfaceToken /*surface*/, nv::hybrid::ClipboardFormat format) {
  uint8_t has = 0u;
  const int32_t rc = nv_clip_win_has_format(
      owner_hwnd_.load(std::memory_order_acquire), static_cast<uint8_t>(format), &has);
  throw_if_status_error(rc, "Win32 clipboard has_format failed");
  return has != 0u;
}

void WinClipboardHost::readRichAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<nv::hybrid::RichClipboardPayload>)> on_done) {
  nv::clipboard_detail::run_sync_read_rich_async(
      *this, tombstones_, surface, request_id, on_done);
}

void WinClipboardHost::writeRichAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    const nv::hybrid::RichClipboardPayload& payload,
    std::function<void(int32_t)> on_done) {
  nv::clipboard_detail::run_sync_write_rich_async(
      *this, tombstones_, surface, request_id, payload, on_done);
}

std::optional<std::vector<uint8_t>> WinClipboardHost::readImagePng(NvSurfaceToken /*surface*/) {
  std::vector<uint8_t> out;
  const int32_t rc = nv_clip_win_read_image_png(
      owner_hwnd_.load(std::memory_order_acquire), &nv::clipboard_detail::collect_raw_bytes, &out);
  if (rc == NV_CLIP_WIN_OK_NONE) return std::nullopt;
  throw_if_status_error(rc, "Win32 clipboard read_image_png failed");
  return out;
}

void WinClipboardHost::writeImagePng(NvSurfaceToken /*surface*/, std::span<const uint8_t> png) {
  const int32_t rc = nv_clip_win_write_image_png(
      owner_hwnd_.load(std::memory_order_acquire), png.empty() ? nullptr : png.data(), png.size());
  throw_if_status_error(rc, "Win32 clipboard write_image_png failed");
}

void WinClipboardHost::readImagePngAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<std::vector<uint8_t>>)> on_done) {
  nv::clipboard_detail::run_sync_read_png_async(*this, tombstones_, surface, request_id, on_done);
}

void WinClipboardHost::writeImagePngAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    std::span<const uint8_t> png,
    std::function<void(int32_t)> on_done) {
  nv::clipboard_detail::run_sync_write_png_async(*this, tombstones_, surface, request_id, png, on_done);
}

std::optional<std::vector<std::string>> WinClipboardHost::readFiles(NvSurfaceToken /*surface*/) {
  std::vector<uint8_t> raw;
  const int32_t rc = nv_clip_win_read_files(
      owner_hwnd_.load(std::memory_order_acquire), &nv::clipboard_detail::collect_raw_bytes, &raw);
  if (rc == NV_CLIP_WIN_OK_NONE) return std::nullopt;
  throw_if_status_error(rc, "Win32 clipboard read_files failed");
  return nv::clipboard_detail::decode_nul_paths(raw);
}

void WinClipboardHost::writeFiles(
    NvSurfaceToken /*surface*/, const std::vector<std::string>& paths) {
  const auto nul_buf = nv::clipboard_detail::encode_nul_paths(paths);
  const int32_t rc = nv_clip_win_write_files(
      owner_hwnd_.load(std::memory_order_acquire), nul_buf.data(), nul_buf.size());
  throw_if_status_error(rc, "Win32 clipboard write_files failed");
}

void WinClipboardHost::readFilesAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<std::vector<std::string>>)> on_done) {
  nv::clipboard_detail::run_sync_read_files_async(*this, tombstones_, surface, request_id, on_done);
}

void WinClipboardHost::writeFilesAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    const std::vector<std::string>& paths,
    std::function<void(int32_t)> on_done) {
  nv::clipboard_detail::run_sync_write_files_async(
      *this, tombstones_, surface, request_id, paths, on_done);
}

void WinClipboardHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  tombstones_.record(request_id);
}

namespace {
struct ClipboardWinAutoRegister {
  ClipboardWinAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::ClipboardProvider>(
        nv::hybrid::ClipboardClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::ClipboardProvider> {
          return std::make_shared<WinClipboardHost>();
        });
  }
};
const ClipboardWinAutoRegister g_clipboard_win_autoregister{};
}  // namespace

}  // namespace nv::clipboard_win

extern "C" void nv_clipboard_win_autoregister_anchor() noexcept {}
