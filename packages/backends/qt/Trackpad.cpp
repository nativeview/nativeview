// `QtHost` trackpad gestures: `QNativeGestureEvent` (`Begin` / `Zoom` / `Rotate` / `EndNativeGesture`)
// as raw `Magnify` / `Rotate` samples through `host::TrackpadPinch`. Qt reports an additive zoom delta
// (step multiplier `1 + value`) and a clockwise rotation delta in degrees (the Cocoa plugin negates
// `NSEvent.rotation`; Wayland passes the protocol's clockwise delta).
#include <nv/qt/host.hpp>

#include <QNativeGestureEvent>

#include <algorithm>
#include <cmath>

namespace nv::qt {

bool is_trackpad_gesture(const QNativeGestureEvent& event) noexcept {
  switch (event.gestureType()) {
    case Qt::BeginNativeGesture:
    case Qt::ZoomNativeGesture:
    case Qt::RotateNativeGesture:
    case Qt::EndNativeGesture: return true;
    default: return false;
  }
}

uint32_t QtHost::dispatch_native_gesture(const QNativeGestureEvent& event, QPointF pos) {
  const Qt::NativeGestureType type = event.gestureType();
  if (syncing_ || !session_ || !session_->has_app()) {
    if (type == Qt::BeginNativeGesture || type == Qt::EndNativeGesture) native_pinch_.begin();  // never strand
    return 0u;
  }
  const float x = static_cast<float>(pos.x()), y = static_cast<float>(pos.y());
  const uint32_t flags = qt_modifier_flags(event.modifiers());
  const uint64_t ts = static_cast<uint64_t>(event.timestamp()) * 1000ULL;
  const auto alive = alive_;
  const auto is_alive = [&alive] { return alive->load(std::memory_order_acquire); };
  uint32_t outcome = 0u;
  switch (type) {
    case Qt::BeginNativeGesture:
      outcome = cancel_native_gesture();  // a stream whose end never arrived
      if (is_alive()) native_pinch_.begin();
      return outcome;
    case Qt::ZoomNativeGesture:
      outcome = native_pinch_.magnify(*session_, x, y, host::trackpad_scale_from_delta(event.value()), flags, ts);
      break;
    case Qt::RotateNativeGesture:
      outcome = native_pinch_.rotate(*session_, x, y, host::trackpad_rad_from_cw_degrees(event.value()), flags, ts);
      break;
    case Qt::EndNativeGesture: outcome = native_pinch_.end_at(*session_, x, y, false, flags, ts, is_alive); break;
    default: return 0u;
  }
  if (is_alive()) (void)sync();
  return outcome;
}

uint32_t QtHost::cancel_native_gesture() {
  if (!native_pinch_.active()) return 0u;
  if (syncing_ || !session_ || !session_->has_app()) {
    native_pinch_.begin();
    return 0u;
  }
  const auto alive = alive_;
  const auto is_alive = [&alive] { return alive->load(std::memory_order_acquire); };
  const uint32_t outcome = native_pinch_.end(*session_, true, 0u, 0u, is_alive);
  if (is_alive()) (void)sync();
  return outcome;
}

bool QtHost::push_keyboard_insets(float height_dp, uint16_t animation_duration_ms, uint16_t flags) {
  return host::HostDispatchAccess::push_keyboard_insets(
      *this, height_dp, animation_duration_ms, flags,
      [this] { (void)on_keyboard_reveal_requested(keyboard_insets_.height, keyboard_insets_.os_adjusts_resize()); },
      [this] { on_keyboard_reveal_restore(); });
}

bool QtHost::reveal_focused_above_keyboard() {
  if (syncing_ || !keyboard_visible()) return false;
  return on_keyboard_reveal_requested(keyboard_insets_.height, keyboard_insets_.os_adjusts_resize());
}

void QtHost::restore_keyboard_scroll_reveals() { on_keyboard_reveal_restore(); }

}  // namespace nv::qt
