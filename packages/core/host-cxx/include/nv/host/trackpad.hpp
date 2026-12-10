// OS trackpad pinch / rotation streams as the raw `Magnify` / `Rotate` samples of
// `OwnedEvents::push_trackpad_raw` and `HostSession::dispatch_{magnify,rotate}_raw`: a scale
// multiplier (`> 0`, `1` = no change) and clockwise radians, both per sample. Shared by the AppKit,
// GTK4, Qt 6 and Win32 hosts so every toolkit converts units and signs the same way.
#pragma once

#include <cmath>
#include <cstdint>
#include <limits>
#include <numbers>
#include <utility>

#include "../generated/nv_abi.generated.h"

namespace nv::host {

/// Smallest multiplier a `Magnify` sample carries: a pinch collapsing to (or past) zero stays a
/// valid sample instead of being refused at ingress.
inline constexpr float kTrackpadMinScale = 1e-4f;

/// Multiplier of one Ctrl+wheel notch (`WHEEL_DELTA`) read as a pinch: `e^0.1` (about 10.5 %).
inline constexpr double kTrackpadWheelNotchLog = 0.1;

/// `v` as a finite `float`, or NaN (refused by `push_trackpad_raw`) when `v` is not finite or does not
/// fit a `float` (a plain cast of such a value is undefined behavior).
[[nodiscard]] inline float trackpad_f32(double v) noexcept {
  return std::isfinite(v) && std::abs(v) <= static_cast<double>(std::numeric_limits<float>::max())
             ? static_cast<float>(v)
             : std::numeric_limits<float>::quiet_NaN();
}

/// `scale` clamped to `>= kTrackpadMinScale`; a non-finite or out-of-`float`-range scale becomes NaN.
[[nodiscard]] inline float trackpad_scale(double scale) noexcept {
  const float s = trackpad_f32(scale);
  return std::isnan(s) || s >= kTrackpadMinScale ? s : kTrackpadMinScale;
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
  return trackpad_f32(degrees * (std::numbers::pi / 180.0));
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
/// pure pinch never emits `Rotate`. A sample with a non-finite focal point or delta changes no state.
/// Every method returns the OR of the dispatched `NV_POINTER_OUTCOME_*` bits.
///
/// A dispatch may destroy the owner of this object (an app closing its window from an event): each
/// method finishes its own state changes before it dispatches and touches no member afterwards, and
/// `end` asks `is_alive` before its second dispatch.
class TrackpadPinch {
 public:
  /// Starts a new stream: every kind is idle again and the cumulative scale baseline returns to `1`
  /// (end a still-`active()` stream first to report it).
  void begin() noexcept {
    magnifying_ = rotating_ = false;
    cumulative_scale_ = 1.0;
  }

  /// A `Magnify` sample of per-sample multiplier `scale`; a non-finite or non-positive one is
  /// dropped without starting the kind.
  template <class Sink>
  uint32_t magnify(Sink& sink, float x, float y, float scale, uint32_t flags = 0u, uint64_t timestamp_us = 0u) {
    if (!finite_point(x, y) || !std::isfinite(scale) || !(scale > 0.0f) || (!magnifying_ && scale == 1.0f)) return 0u;
    const NvTrackpadPhase phase = std::exchange(magnifying_, true) ? NV_TRACKPAD_PHASE_CHANGED : NV_TRACKPAD_PHASE_BEGAN;
    last_x_ = x;
    last_y_ = y;
    return sink.dispatch_magnify_raw(x, y, scale, phase, flags, timestamp_us);
  }

  /// [`magnify`] of a cumulative scale since [`begin`] (GDK `gdk_touchpad_event_get_pinch_scale`):
  /// the multiplier is its ratio to the previous one. An invalid sample keeps the baseline.
  template <class Sink>
  uint32_t magnify_cumulative(Sink& sink, float x, float y, double cumulative, uint32_t flags = 0u,
                              uint64_t timestamp_us = 0u) {
    if (!finite_point(x, y) || !std::isfinite(cumulative) || !(cumulative > 0.0)) return 0u;
    const float ratio = trackpad_scale(cumulative / cumulative_scale_);
    if (std::isnan(ratio)) return 0u;
    cumulative_scale_ = cumulative;
    return magnify(sink, x, y, ratio, flags, timestamp_us);
  }

  /// A `Rotate` sample of `radians` (clockwise, per sample); a non-finite one is dropped.
  template <class Sink>
  uint32_t rotate(Sink& sink, float x, float y, float radians, uint32_t flags = 0u, uint64_t timestamp_us = 0u) {
    if (!finite_point(x, y) || !std::isfinite(radians) || (!rotating_ && radians == 0.0f)) return 0u;
    const NvTrackpadPhase phase = std::exchange(rotating_, true) ? NV_TRACKPAD_PHASE_CHANGED : NV_TRACKPAD_PHASE_BEGAN;
    last_x_ = x;
    last_y_ = y;
    return sink.dispatch_rotate_raw(x, y, radians, phase, flags, timestamp_us);
  }

  /// Ends every begun kind at `(x, y)` (the last focal point when it is not finite), `Cancelled`
  /// when the gesture was cut short, and resets. `is_alive()` is checked between the two dispatches.
  template <class Sink, class Alive = bool (*)()>
  uint32_t end_at(Sink& sink, float x, float y, bool cancelled = false, uint32_t flags = 0u,
                  uint64_t timestamp_us = 0u, Alive is_alive = [] { return true; }) {
    const bool magnifying = magnifying_, rotating = rotating_;
    if (!finite_point(x, y)) {
      x = last_x_;
      y = last_y_;
    }
    begin();  // every member is final before the first dispatch
    const NvTrackpadPhase phase = cancelled ? NV_TRACKPAD_PHASE_CANCELLED : NV_TRACKPAD_PHASE_ENDED;
    uint32_t outcome = 0u;
    if (magnifying) outcome |= sink.dispatch_magnify_raw(x, y, 1.0f, phase, flags, timestamp_us);
    if (rotating && (!magnifying || is_alive())) outcome |= sink.dispatch_rotate_raw(x, y, 0.0f, phase, flags, timestamp_us);
    return outcome;
  }

  /// [`end_at`] the last focal point (a stream ended by a timer, a blur or a teardown).
  template <class Sink, class Alive = bool (*)()>
  uint32_t end(Sink& sink, bool cancelled = false, uint32_t flags = 0u, uint64_t timestamp_us = 0u,
               Alive is_alive = [] { return true; }) {
    const float nan = std::numeric_limits<float>::quiet_NaN();
    return end_at(sink, nan, nan, cancelled, flags, timestamp_us, is_alive);
  }

  /// A kind began and has not ended.
  [[nodiscard]] bool active() const noexcept { return magnifying_ || rotating_; }

 private:
  [[nodiscard]] static bool finite_point(float x, float y) noexcept { return std::isfinite(x) && std::isfinite(y); }

  double cumulative_scale_ = 1.0;
  float last_x_ = 0.0f, last_y_ = 0.0f;
  bool magnifying_ = false;
  bool rotating_ = false;
};

}  // namespace nv::host
