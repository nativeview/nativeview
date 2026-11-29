#include "NveHapticsQt.hpp"

#if defined(__APPLE__)
namespace nve::haptics_qt::detail {
bool perform_macos_haptic_pattern(int pattern_id) noexcept;
}
#endif

namespace nve::haptics_qt {

void QtHapticsHost::impact(NveSurfaceToken /*surface*/, nve::hybrid::ImpactStyle style) {
#if defined(__APPLE__)
  // 0 = Generic, 1 = Alignment, 2 = LevelChange
  const int pattern = (style == nve::hybrid::ImpactStyle::Light ||
                       style == nve::hybrid::ImpactStyle::Soft)
                          ? 2
                          : 1;
  if (!detail::perform_macos_haptic_pattern(pattern)) {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "NSHapticFeedbackManager unavailable");
  }
#else
  (void)style;
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "haptics unsupported on this platform");
#endif
}

void QtHapticsHost::notification(NveSurfaceToken /*surface*/, nve::hybrid::NotificationHaptic kind) {
#if defined(__APPLE__)
  (void)kind;
  if (!detail::perform_macos_haptic_pattern(0)) {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "NSHapticFeedbackManager unavailable");
  }
#else
  (void)kind;
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "haptics unsupported on this platform");
#endif
}

void QtHapticsHost::selection(NveSurfaceToken /*surface*/) {
#if defined(__APPLE__)
  if (!detail::perform_macos_haptic_pattern(2)) {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "NSHapticFeedbackManager unavailable");
  }
#else
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "haptics unsupported on this platform");
#endif
}

}  // namespace nve::haptics_qt
