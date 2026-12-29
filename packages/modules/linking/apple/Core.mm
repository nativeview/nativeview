#import <nv/linking/apple/host.h>
#include <nv/os_modules/auto_register.hpp>
#include "nv/linking/apple/core.h"

namespace nv::linking::apple {

void AppleLinkingHost::openUrl(NvSurfaceToken /*surface*/, std::string_view url) {
  const int32_t st = nv_linking_apple_open_url(
      reinterpret_cast<const uint8_t*>(url.data()), url.size());
  if (st != NV_LINKING_APPLE_OK) {
    throw nv::host::DirectError(st, "Apple linking openUrl failed");
  }
}

bool AppleLinkingHost::canOpenUrl(NvSurfaceToken /*surface*/, std::string_view url) {
  uint8_t can = 0u;
  const int32_t st = nv_linking_apple_can_open_url(
      reinterpret_cast<const uint8_t*>(url.data()), url.size(), &can);
  if (st != NV_LINKING_APPLE_OK) {
    throw nv::host::DirectError(st, "Apple linking canOpenUrl failed");
  }
  return can != 0u;
}

bool AppleLinkingHost::isAppClip(NvSurfaceToken /*surface*/) {
  return nv_linking_apple_is_app_clip() != 0u;
}

void AppleLinkingHost::presentAppClipOverlay(
    NvSurfaceToken /*surface*/, nv::hybrid::AppClipOverlayPosition position) {
  const int32_t st = nv_linking_apple_present_app_clip_overlay(static_cast<uint8_t>(position));
  if (st != NV_LINKING_APPLE_OK) {
    throw nv::host::DirectError(st, "Apple linking presentAppClipOverlay failed");
  }
}

void AppleLinkingHost::dismissAppClipOverlay(NvSurfaceToken /*surface*/) {
  const int32_t st = nv_linking_apple_dismiss_app_clip_overlay();
  if (st != NV_LINKING_APPLE_OK) {
    throw nv::host::DirectError(st, "Apple linking dismissAppClipOverlay failed");
  }
}

namespace {
const nv::os_modules::AutoRegisterOsModule<
    nv::hybrid::LinkingProvider, AppleLinkingHost, nv::hybrid::LinkingClient::kServiceId,
    nv::os_modules::AutoRegisterEventMode::BindSinkAfterCreate>
    g_linking_apple_autoregister{
        [](AppleLinkingHost& h, NvDirectEventSink s) { h.set_event_sink(s); }};
}  // namespace

}  // namespace nv::linking::apple

extern "C" void nv_linking_apple_autoregister_anchor() noexcept {}
