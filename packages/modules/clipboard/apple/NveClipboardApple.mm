#include "NveClipboardApple.h"

#include <nve_clipboard_apple_core.h>

#include <exception>
#include <utility>

namespace nve::clipboard::apple {

static_assert(NVE_CLIP_APPLE_OK == NVE_MOD_OK, "Apple clipboard OK status mismatch");
static_assert(NVE_CLIP_APPLE_OK_NONE == NVE_MOD_OK_NONE, "Apple clipboard OK_NONE status mismatch");
static_assert(NVE_CLIP_APPLE_UNSUPPORTED == NVE_MOD_UNSUPPORTED, "Apple clipboard UNSUPPORTED mismatch");
static_assert(NVE_CLIP_APPLE_INVALID_ARG == NVE_MOD_INVALID_ARG, "Apple clipboard INVALID_ARG mismatch");
static_assert(NVE_CLIP_APPLE_IO_ERROR == NVE_MOD_IO_ERROR, "Apple clipboard IO_ERROR mismatch");
static_assert(NVE_CLIP_APPLE_INTERNAL_ERROR == NVE_MOD_INTERNAL_ERROR, "Apple clipboard INTERNAL mismatch");
static_assert(NVE_CLIP_APPLE_CODEC == NVE_MOD_CODEC, "Apple clipboard CODEC mismatch");

namespace {

using nve::clipboard_detail::collect_utf8_bytes;
using nve::clipboard_detail::throw_if_status_error;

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
    nve_clip_apple_release_named(pb.ptr, pb.len);
  }
}

std::optional<std::string> AppleClipboardHost::readText(NveSurfaceToken /*surface*/) {
  const PasteboardSlice pb = name_slice(pasteboard_name_);
  std::string out;
  const int32_t rc = nve_clip_apple_read_text(pb.ptr, pb.len, &collect_utf8_bytes, &out);
  if (rc == NVE_CLIP_APPLE_OK_NONE) return std::nullopt;
  throw_if_status_error(rc, "Apple clipboard read_text failed");
  return out;
}

void AppleClipboardHost::writeText(NveSurfaceToken /*surface*/, std::string_view text) {
  const PasteboardSlice pb = name_slice(pasteboard_name_);
  const uint8_t* ptr = text.empty() ? nullptr : reinterpret_cast<const uint8_t*>(text.data());
  const int32_t rc = nve_clip_apple_write_text(pb.ptr, pb.len, ptr, text.size());
  throw_if_status_error(rc, "Apple clipboard write_text failed");
}

bool AppleClipboardHost::hasText(NveSurfaceToken /*surface*/) {
  const PasteboardSlice pb = name_slice(pasteboard_name_);
  uint8_t has = 0u;
  const int32_t rc = nve_clip_apple_has_text(pb.ptr, pb.len, &has);
  throw_if_status_error(rc, "Apple clipboard has_text failed");
  return has != 0u;
}

void AppleClipboardHost::clear(NveSurfaceToken /*surface*/) {
  const PasteboardSlice pb = name_slice(pasteboard_name_);
  const int32_t rc = nve_clip_apple_clear(pb.ptr, pb.len);
  throw_if_status_error(rc, "Apple clipboard clear failed");
}

void AppleClipboardHost::readTextAsync(
    NveSurfaceToken surface,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  nve::clipboard_detail::run_sync_read_async(*this, tombstones_, surface, request_id, on_done);
}

void AppleClipboardHost::writeTextAsync(
    NveSurfaceToken surface,
    uint64_t request_id,
    std::string_view text,
    std::function<void(int32_t)> on_done) {
  nve::clipboard_detail::run_sync_write_async(
      *this, tombstones_, surface, request_id, text, on_done);
}

void AppleClipboardHost::cancel(NveSurfaceToken /*surface*/, uint64_t request_id) {
  tombstones_.record(request_id);
}

}  // namespace nve::clipboard::apple
