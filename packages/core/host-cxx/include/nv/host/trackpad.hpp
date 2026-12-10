// OS trackpad pinch / rotation streams as the raw `Magnify` / `Rotate` samples of
// `OwnedEvents::push_trackpad_raw` and `HostSession::dispatch_{magnify,rotate}_raw`: a scale
// multiplier (`> 0`, `1` = no change) and clockwise radians, both per sample. Shared by the AppKit,
// GTK4, Qt 6 and Win32 hosts so every toolkit converts units and signs the same way.
#pragma once

#include <cmath>
#include <cstdint>
#include <numbers>
#include <utility>

#include "../generated/nv_abi.generated.h"

namespace nv::host {

/// Smallest multiplier a `Magnify` sample carries: a pinch collapsing to (or past) zero stays a
/// valid sample instead of being refused at ingress.
inline constexpr float kTrackpadMinScale = 1e-4f;

/// Multiplier of one Ctrl+wheel notch (`WHEEL_DELTA`) read as a pinch: `e^0.1` (about 10.5 %).
inline constexpr double kTrackpadWheelNotchLog = 0.1;

/// `scale` clamped to `>= kTrackpadMinScale`; NaN stays NaN (refused by `push_trackpad_raw`).
[[nodiscard]] inline float trackpad_scale(double scale) noexcept {
  return std::isnan(scale) || scale >= kTrackpadMinScale ? static_cast<float>(scale) : kTrackpadMinScale;
}

/// `Magnify` multiplier of an additive magnification delta (AppKit `NSEvent.magnification`, Qt
/// `ZoomNativeGesture` `value()`): `1 + delta`.
[[nodiscard]] inline float trackpad_scale_from_delta(double delta) noexcept { return trackpad_scale(1.0 + delta); }

/// `Magnify` multiplier of `notches` wheel notches (`WHEEL_DELTA` units, positive = away from the
/// user = zoom in) of a Ctrl+wheel pinch: `e^(0.1 * notches)`.
[[nodiscard]] inline float trackpad_scale_from_wheel(double notches) noexcept {
  return trackpad_scale(std::exp(kTrackpadWheelNotchLog * notches));
}

/// Clockwise radians of a clockwise-degree delta (Qt `RotateNativeGesture`, Wayland / libinput).
[[nodiscard]] inline float trackpad_rad_from_cw_degrees(double degrees) noexcept {
  return static_cast<float>(degrees * (std::numbers::pi / 180.0));
}

/// Clockwise radians of a counter-clockwise-degree delta (AppKit `NSEvent.rotation`, winit
/// `RotationGesture`).
[[nodiscard]] inline float trackpad_rad_from_ccw_degrees(double degrees) noexcept {
  return trackpad_rad_from_cw_degrees(-degrees);
}

/// One OS pinch stream whose begin / end markers span both kinds (Qt `Begin/EndNativeGesture`, GDK
/// touchpad pinch, a Win32 Ctrl+wheel burst), dispatched to `Sink` (`HostSession`, or anything with
/// its `dispatch_magnify_raw` / `dispatch_rotate_raw`). A kind begins on its first non-identity
/// sample (`Began` carries that delta) and continues with `Changed`; `end` closes every begun kind
/// with an identity `Ended` (or `Cancelled`) sample. A pure rotation never emits `Magnify` and a
/// pure pinch never emits `Rotate`. Every method returns the OR of the dispatched
/// `NV_POINTER_OUTCOME_*` bits.
class TrackpadPinch {
 public:
  /// Starts a new stream: the cumulative scale baseline returns to `1`.
  void begin() noexcept { cumulative_scale_ = 1.0; }

  /// A `Magnify` sample of per-sample multiplier `scale`; a non-finite or non-positive one is
  /// dropped without starting the kind.
  template <class Sink>
  uint32_t magnify(Sink& sink, float x, float y, float scale, uint32_t flags = 0u, uint64_t timestamp_us = 0u) {
    if (!std::isfinite(scale) || !(scale > 0.0f) || (!magnifying_ && scale == 1.0f)) return 0u;
    const NvTrackpadPhase phase = std::exchange(magnifying_, true) ? NV_TRACKPAD_PHASE_CHANGED : NV_TRACKPAD_PHASE_BEGAN;
    return sink.dispatch_magnify_raw(x, y, scale, phase, flags, timestamp_us);
  }

  /// [`magnify`] of a cumulative scale since [`begin`] (GDK `gdk_touchpad_event_get_pinch_scale`):
  /// the multiplier is its ratio to the previous one.
  template <class Sink>
  uint32_t magnify_cumulative(Sink& sink, float x, float y, double cumulative, uint32_t flags = 0u,
                              uint64_t timestamp_us = 0u) {
    if (!std::isfinite(cumulative) || !(cumulative > 0.0)) return 0u;
    const double prev = std::exchange(cumulative_scale_, cumulative);
    return magnify(sink, x, y, trackpad_scale(cumulative / prev), flags, timestamp_us);
  }

  /// A `Rotate` sample of `radians` (clockwise, per sample); a non-finite one is dropped.
  template <class Sink>
  uint32_t rotate(Sink& sink, float x, float y, float radians, uint32_t flags = 0u, uint64_t timestamp_us = 0u) {
    if (!std::isfinite(radians) || (!rotating_ && radians == 0.0f)) return 0u;
    const NvTrackpadPhase phase = std::exchange(rotating_, true) ? NV_TRACKPAD_PHASE_CHANGED : NV_TRACKPAD_PHASE_BEGAN;
    return sink.dispatch_rotate_raw(x, y, radians, phase, flags, timestamp_us);
  }

  /// Ends every begun kind at `(x, y)` (`Cancelled` when the OS cancelled the gesture) and resets.
  template <class Sink>
  uint32_t end(Sink& sink, float x, float y, bool cancelled = false, uint32_t flags = 0u, uint64_t timestamp_us = 0u) {
    const NvTrackpadPhase phase = cancelled ? NV_TRACKPAD_PHASE_CANCELLED : NV_TRACKPAD_PHASE_ENDED;
    uint32_t outcome = 0u;
    if (std::exchange(magnifying_, false)) outcome |= sink.dispatch_magnify_raw(x, y, 1.0f, phase, flags, timestamp_us);
    if (std::exchange(rotating_, false)) outcome |= sink.dispatch_rotate_raw(x, y, 0.0f, phase, flags, timestamp_us);
    begin();
    return outcome;
  }

  /// A kind began and has not ended.
  [[nodiscard]] bool active() const noexcept { return magnifying_ || rotating_; }

 private:
  double cumulative_scale_ = 1.0;
  bool magnifying_ = false;
  bool rotating_ = false;
};

}  // namespace nv::host
