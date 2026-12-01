#import "NveHapticsApple.h"

#include "nve_haptics_apple_core.h"

static_assert(NVE_HAPTICS_APPLE_OK == NVE_MOD_OK);
static_assert(NVE_HAPTICS_APPLE_UNSUPPORTED == NVE_MOD_UNSUPPORTED);
static_assert(NVE_HAPTICS_APPLE_INVALID_ARG == NVE_MOD_INVALID_ARG);
static_assert(static_cast<uint8_t>(nve::hybrid::ImpactStyle::Light) == NVE_HAPTICS_IMPACT_LIGHT);
static_assert(static_cast<uint8_t>(nve::hybrid::ImpactStyle::Medium) == NVE_HAPTICS_IMPACT_MEDIUM);
static_assert(static_cast<uint8_t>(nve::hybrid::ImpactStyle::Heavy) == NVE_HAPTICS_IMPACT_HEAVY);
static_assert(static_cast<uint8_t>(nve::hybrid::ImpactStyle::Soft) == NVE_HAPTICS_IMPACT_SOFT);
static_assert(static_cast<uint8_t>(nve::hybrid::ImpactStyle::Rigid) == NVE_HAPTICS_IMPACT_RIGID);
static_assert(static_cast<uint8_t>(nve::hybrid::NotificationHaptic::Success) == NVE_HAPTICS_NOTIFY_SUCCESS);
static_assert(static_cast<uint8_t>(nve::hybrid::NotificationHaptic::Warning) == NVE_HAPTICS_NOTIFY_WARNING);
static_assert(static_cast<uint8_t>(nve::hybrid::NotificationHaptic::Error) == NVE_HAPTICS_NOTIFY_ERROR);

namespace nve::haptics::apple {

namespace {

void throw_if_error(int32_t rc, const char *detail) {
  if (rc != NVE_HAPTICS_APPLE_OK) {
    throw nve::host::DirectError(rc < 0 ? rc : NVE_MOD_INTERNAL_ERROR, detail);
  }
}

}  // namespace

void AppleHapticsHost::impact(NveSurfaceToken /*surface*/, nve::hybrid::ImpactStyle style) {
  throw_if_error(nve_haptics_apple_impact(static_cast<uint8_t>(style)), "Apple haptics impact failed");
}

void AppleHapticsHost::notification(NveSurfaceToken /*surface*/, nve::hybrid::NotificationHaptic kind) {
  throw_if_error(nve_haptics_apple_notification(static_cast<uint8_t>(kind)), "Apple haptics notification failed");
}

void AppleHapticsHost::selection(NveSurfaceToken /*surface*/) {
  throw_if_error(nve_haptics_apple_selection(), "Apple haptics selection failed");
}

}  // namespace nve::haptics::apple
