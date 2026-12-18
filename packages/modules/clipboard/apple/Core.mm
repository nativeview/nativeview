#include <nv/clipboard/apple/host.h>

#include <nv/clipboard/apple/core.h>

#include <exception>
#include <tuple>
#include <utility>

namespace nv::clipboard::apple {

static_assert(NV_CLIP_APPLE_OK == NV_MOD_OK, "Apple clipboard OK status mismatch");
static_assert(NV_CLIP_APPLE_OK_NONE == NV_MOD_OK_NONE, "Apple clipboard OK_NONE status mismatch");
static_assert(NV_CLIP_APPLE_UNSUPPORTED == NV_MOD_UNSUPPORTED, "Apple clipboard UNSUPPORTED mismatch");
static_assert(NV_CLIP_APPLE_INVALID_ARG == NV_MOD_INVALID_ARG, "Apple clipboard INVALID_ARG mismatch");
static_assert(NV_CLIP_APPLE_IO_ERROR == NV_MOD_IO_ERROR, "Apple clipboard IO_ERROR mismatch");
static_assert(NV_CLIP_APPLE_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR, "Apple clipboard INTERNAL mismatch");
static_assert(NV_CLIP_APPLE_CODEC == NV_MOD_CODEC, "Apple clipboard CODEC mismatch");

namespace {

using nv::clipboard_detail::collect_utf8_bytes;
using nv::host::throw_if_status_error;

struct PasteboardSlice {
  const uint8_t* ptr = nullptr;
  size_t len = 0u;
};

PasteboardSlice name_slice(const std::optional<std::string>& name) noexcept {
  if (!name.has_value() || name->empty()) return {};
  return {reinterpret_cast<const uint8_t*>(name->data()), name->size()};
}

}  // namespace

AppleClipboardHost::AppleClipboardHost(std::optional<std::string> pasteboard_name)
    : pasteboard_name_(std::move(pasteboard_name)) {}

AppleClipboardHost::~AppleClipboardHost() {
  const PasteboardSlice pb = name_slice(pasteboard_name_);
  if (pb.ptr != nullptr && pb.len > 0u) {
    nv_clip_apple_release_named(pb.ptr, pb.len);
  }
}

std::optional<std::string> AppleClipboardHost::readText(NvSurfaceToken /*surface*/) {
  const PasteboardSlice pb = name_slice(pasteboard_name_);
  std::string out;
  const int32_t rc = nv_clip_apple_read_text(pb.ptr, pb.len, &collect_utf8_bytes, &out);
  if (rc == NV_CLIP_APPLE_OK_NONE) return std::nullopt;
  throw_if_status_error(rc, "Apple clipboard read_text failed");
  return out;
}

void AppleClipboardHost::writeText(NvSurfaceToken /*surface*/, std::string_view text) {
  const PasteboardSlice pb = name_slice(pasteboard_name_);
  const uint8_t* ptr = text.empty() ? nullptr : reinterpret_cast<const uint8_t*>(text.data());
  const int32_t rc = nv_clip_apple_write_text(pb.ptr, pb.len, ptr, text.size());
  throw_if_status_error(rc, "Apple clipboard write_text failed");
}

bool AppleClipboardHost::hasText(NvSurfaceToken /*surface*/) {
  const PasteboardSlice pb = name_slice(pasteboard_name_);
  uint8_t has = 0u;
  const int32_t rc = nv_clip_apple_has_text(pb.ptr, pb.len, &has);
  throw_if_status_error(rc, "Apple clipboard has_text failed");
  return has != 0u;
}

void AppleClipboardHost::clear(NvSurfaceToken /*surface*/) {
  const PasteboardSlice pb = name_slice(pasteboard_name_);
  const int32_t rc = nv_clip_apple_clear(pb.ptr, pb.len);
  throw_if_status_error(rc, "Apple clipboard clear failed");
}

void AppleClipboardHost::readTextAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  nv::clipboard_detail::run_sync_read_async(*this, tombstones_, surface, request_id, on_done);
}

void AppleClipboardHost::writeTextAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    std::string_view text,
    std::function<void(int32_t)> on_done) {
  nv::clipboard_detail::run_sync_write_async(
      *this, tombstones_, surface, request_id, text, on_done);
}

std::optional<nv::hybrid::RichClipboardPayload> AppleClipboardHost::readRich(
    NvSurfaceToken /*surface*/) {
  const PasteboardSlice pb = name_slice(pasteboard_name_);
  auto read_fmt = [&](uint8_t fmt) -> std::optional<std::string> {
    std::string out;
    const int32_t rc = nv_clip_apple_read_format(pb.ptr, pb.len, fmt, &collect_utf8_bytes, &out);
    if (rc == NV_CLIP_APPLE_OK_NONE) return std::nullopt;
    throw_if_status_error(rc, "Apple clipboard read_format failed");
    return out;
  };
  nv::hybrid::RichClipboardPayload payload{};
  payload.plainText = read_fmt(NV_CLIP_APPLE_FMT_PLAIN_TEXT);
  payload.html = read_fmt(NV_CLIP_APPLE_FMT_HTML);
  payload.rtf = read_fmt(NV_CLIP_APPLE_FMT_RTF);
  if (!payload.plainText.has_value() && !payload.html.has_value() && !payload.rtf.has_value()) {
    return std::nullopt;
  }
  return payload;
}

void AppleClipboardHost::writeRich(
    NvSurfaceToken /*surface*/,
    const nv::hybrid::RichClipboardPayload& payload) {
  const PasteboardSlice pb = name_slice(pasteboard_name_);
  auto slice = [](const std::optional<std::string>& opt) -> std::tuple<const uint8_t*, size_t, uint8_t> {
    if (!opt.has_value()) return {nullptr, 0u, 0u};
    const uint8_t* ptr = opt->empty() ? nullptr : reinterpret_cast<const uint8_t*>(opt->data());
    return {ptr, opt->size(), 1u};
  };
  const auto [pp, pl, hp] = slice(payload.plainText);
  const auto [hp_ptr, hl, hh] = slice(payload.html);
  const auto [rp, rl, hr] = slice(payload.rtf);
  const int32_t rc =
      nv_clip_apple_write_rich(pb.ptr, pb.len, pp, pl, hp, hp_ptr, hl, hh, rp, rl, hr);
  throw_if_status_error(rc, "Apple clipboard write_rich failed");
}

bool AppleClipboardHost::hasFormat(NvSurfaceToken /*surface*/, nv::hybrid::ClipboardFormat format) {
  const PasteboardSlice pb = name_slice(pasteboard_name_);
  uint8_t has = 0u;
  const int32_t rc =
      nv_clip_apple_has_format(pb.ptr, pb.len, static_cast<uint8_t>(format), &has);
  throw_if_status_error(rc, "Apple clipboard has_format failed");
  return has != 0u;
}

void AppleClipboardHost::readRichAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<nv::hybrid::RichClipboardPayload>)> on_done) {
  nv::clipboard_detail::run_sync_read_rich_async(
      *this, tombstones_, surface, request_id, on_done);
}

void AppleClipboardHost::writeRichAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    const nv::hybrid::RichClipboardPayload& payload,
    std::function<void(int32_t)> on_done) {
  nv::clipboard_detail::run_sync_write_rich_async(
      *this, tombstones_, surface, request_id, payload, on_done);
}

std::optional<std::vector<uint8_t>> AppleClipboardHost::readImagePng(NvSurfaceToken /*surface*/) {
  const PasteboardSlice pb = name_slice(pasteboard_name_);
  std::vector<uint8_t> out;
  const int32_t rc = nv_clip_apple_read_image_png(
      pb.ptr, pb.len, &nv::clipboard_detail::collect_raw_bytes, &out);
  if (rc == NV_CLIP_APPLE_OK_NONE) return std::nullopt;
  throw_if_status_error(rc, "Apple clipboard read_image_png failed");
  return out;
}

void AppleClipboardHost::writeImagePng(NvSurfaceToken /*surface*/, std::span<const uint8_t> png) {
  const PasteboardSlice pb = name_slice(pasteboard_name_);
  const int32_t rc = nv_clip_apple_write_image_png(
      pb.ptr, pb.len, png.empty() ? nullptr : png.data(), png.size());
  throw_if_status_error(rc, "Apple clipboard write_image_png failed");
}

void AppleClipboardHost::readImagePngAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<std::vector<uint8_t>>)> on_done) {
  nv::clipboard_detail::run_sync_read_png_async(*this, tombstones_, surface, request_id, on_done);
}

void AppleClipboardHost::writeImagePngAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    std::span<const uint8_t> png,
    std::function<void(int32_t)> on_done) {
  nv::clipboard_detail::run_sync_write_png_async(*this, tombstones_, surface, request_id, png, on_done);
}

std::optional<std::vector<std::string>> AppleClipboardHost::readFiles(NvSurfaceToken /*surface*/) {
  const PasteboardSlice pb = name_slice(pasteboard_name_);
  std::vector<uint8_t> raw;
  const int32_t rc = nv_clip_apple_read_files(
      pb.ptr, pb.len, &nv::clipboard_detail::collect_raw_bytes, &raw);
  if (rc == NV_CLIP_APPLE_OK_NONE) return std::nullopt;
  throw_if_status_error(rc, "Apple clipboard read_files failed");
  return nv::clipboard_detail::decode_nul_paths(raw);
}

void AppleClipboardHost::writeFiles(
    NvSurfaceToken /*surface*/, const std::vector<std::string>& paths) {
  const auto nul_buf = nv::clipboard_detail::encode_nul_paths(paths);
  const PasteboardSlice pb = name_slice(pasteboard_name_);
  const int32_t rc =
      nv_clip_apple_write_files(pb.ptr, pb.len, nul_buf.data(), nul_buf.size());
  throw_if_status_error(rc, "Apple clipboard write_files failed");
}

void AppleClipboardHost::readFilesAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<std::vector<std::string>>)> on_done) {
  nv::clipboard_detail::run_sync_read_files_async(*this, tombstones_, surface, request_id, on_done);
}

void AppleClipboardHost::writeFilesAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    const std::vector<std::string>& paths,
    std::function<void(int32_t)> on_done) {
  nv::clipboard_detail::run_sync_write_files_async(
      *this, tombstones_, surface, request_id, paths, on_done);
}

void AppleClipboardHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  tombstones_.record(request_id);
}

namespace {
struct ClipboardAppleAutoRegister {
  ClipboardAppleAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::ClipboardProvider>(
        nv::hybrid::ClipboardClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::ClipboardProvider> {
          return std::make_shared<AppleClipboardHost>();
        });
  }
};
const ClipboardAppleAutoRegister g_clipboard_apple_autoregister{};
}  // namespace

}  // namespace nv::clipboard::apple

extern "C" void nv_clipboard_apple_autoregister_anchor() noexcept {}
