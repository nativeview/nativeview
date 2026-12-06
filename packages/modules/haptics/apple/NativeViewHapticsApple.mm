#import "NativeViewHapticsApple.h"

#include "nv/haptics/apple/core.h"

static_assert(NV_HAPTICS_APPLE_OK == NV_MOD_OK);
static_assert(NV_HAPTICS_APPLE_UNSUPPORTED == NV_MOD_UNSUPPORTED);
static_assert(NV_HAPTICS_APPLE_INVALID_ARG == NV_MOD_INVALID_ARG);
static_assert(static_cast<uint8_t>(nv::hybrid::ImpactStyle::Light) == NV_HAPTICS_IMPACT_LIGHT);
static_assert(static_cast<uint8_t>(nv::hybrid::ImpactStyle::Medium) == NV_HAPTICS_IMPACT_MEDIUM);
static_assert(static_cast<uint8_t>(nv::hybrid::ImpactStyle::Heavy) == NV_HAPTICS_IMPACT_HEAVY);
static_assert(static_cast<uint8_t>(nv::hybrid::ImpactStyle::Soft) == NV_HAPTICS_IMPACT_SOFT);
static_assert(static_cast<uint8_t>(nv::hybrid::ImpactStyle::Rigid) == NV_HAPTICS_IMPACT_RIGID);
static_assert(static_cast<uint8_t>(nv::hybrid::NotificationHaptic::Success) == NV_HAPTICS_NOTIFY_SUCCESS);
static_assert(static_cast<uint8_t>(nv::hybrid::NotificationHaptic::Warning) == NV_HAPTICS_NOTIFY_WARNING);
static_assert(static_cast<uint8_t>(nv::hybrid::NotificationHaptic::Error) == NV_HAPTICS_NOTIFY_ERROR);

namespace nv::haptics::apple {

namespace {

void throw_if_error(int32_t rc, const char *detail) {
  if (rc != NV_HAPTICS_APPLE_OK) {
    throw nv::host::DirectError(rc < 0 ? rc : NV_MOD_INTERNAL_ERROR, detail);
  }
}

}  // namespace

void AppleHapticsHost::impact(NvSurfaceToken /*surface*/, nv::hybrid::ImpactStyle style) {
  throw_if_error(nv_haptics_apple_impact(static_cast<uint8_t>(style)), "Apple haptics impact failed");
}

void AppleHapticsHost::notification(NvSurfaceToken /*surface*/, nv::hybrid::NotificationHaptic kind) {
  throw_if_error(nv_haptics_apple_notification(static_cast<uint8_t>(kind)), "Apple haptics notification failed");
}

void AppleHapticsHost::selection(NvSurfaceToken /*surface*/) {
  throw_if_error(nv_haptics_apple_selection(), "Apple haptics selection failed");
}

}  // namespace nv::haptics::apple
