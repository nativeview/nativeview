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
  if (!session_) return false;
  const auto alive = alive_;
  const float h = (std::isfinite(height_dp) && height_dp > 0.0f) ? height_dp : 0.0f;
  uint16_t clean_flags = static_cast<uint16_t>(flags & 0x0007u);
  if (h <= 0.0f) clean_flags = static_cast<uint16_t>(clean_flags & ~static_cast<uint16_t>(NV_KEYBOARD_INSET_FLAG_VISIBLE));
  if (has_keyboard_insets_ && last_keyboard_height_ == h && last_keyboard_flags_ == clean_flags &&
      last_keyboard_duration_ == animation_duration_ms) {
    return false;
  }
  NvKeyboardInsets rec{h, animation_duration_ms, clean_flags};
  if (session_->push_host_event(NV_SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS,
                                std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(&rec), sizeof(rec))) !=
      NV_RUNTIME_OK) {
    return false;
  }
  if (!alive->load(std::memory_order_acquire)) return true;
  has_keyboard_insets_ = true;
  last_keyboard_height_ = h;
  last_keyboard_duration_ = animation_duration_ms;
  last_keyboard_flags_ = clean_flags;
  if (!syncing_) (void)pump();
  if (!alive->load(std::memory_order_acquire)) return true;
  const bool visible = (clean_flags & NV_KEYBOARD_INSET_FLAG_VISIBLE) != 0u && h > 0.5f;
  const bool os_resize = (clean_flags & NV_KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE) != 0u;
  if (visible) (void)on_keyboard_reveal_requested(h, os_resize);
  else on_keyboard_reveal_restore();
  return true;
}

bool QtHost::reveal_focused_above_keyboard() {
  if (syncing_ || !keyboard_visible()) return false;
  return on_keyboard_reveal_requested(last_keyboard_height_, keyboard_os_adjusts_resize());
}

void QtHost::restore_keyboard_scroll_reveals() { on_keyboard_reveal_restore(); }

}  // namespace nv::qt
