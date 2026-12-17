#pragma once

#include <nv/windows/host.hpp>

#include <nv/host/nv02_writer.hpp>
#include <nv/host/testing/scratch_dir.hpp>
#include <nv/host/testing/scripted_app.hpp>
#include <nv/text_input/hints.hpp>

#include <cmath>
#include <cstdlib>
#include <initializer_list>
#include <iostream>
#include <memory>
#include <source_location>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#define NV_CHECK(expr)                                                                         \
  do {                                                                                          \
    if (!(expr)) {                                                                              \
      std::cerr << "NV_CHECK failed at " << __FILE__ << ":" << __LINE__ << ": " #expr << "\n"; \
      std::abort();                                                                             \
    }                                                                                           \
  } while (0)

namespace nv::win::test {

using host::testing::ScratchDir;
using host::testing::ScriptedApp;

#if defined(_WIN32)
/// Dispatches up to 200 queued Win32 messages on this thread (bounded so a self-reposting
/// message cannot spin forever).
inline void pump_win_messages() {
  MSG msg{};
  for (int i = 0; i < 200 && ::PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE); ++i) {
    ::TranslateMessage(&msg);
    ::DispatchMessageW(&msg);
  }
}
#endif

inline bool approx(double a, double b, double eps = 1.5) { return std::fabs(a - b) <= eps; }

/// A host surface (the factory only fails without `libnv_runtime` / DirectWrite).
inline std::unique_ptr<NvWinHost> make_host(WinHostConfig config = {}) {
  std::string error;
  std::unique_ptr<NvWinHost> host = NvWinHost::create(config, &error);
  if (host == nullptr) {
    std::cerr << "NvWinHost::create failed: " << error << "\n";
    std::abort();
  }
  return host;
}

/// A primary mouse click at surface `(x, y)` (raw down + up through the core pointer stage);
/// returns the OR of both samples' `NV_POINTER_OUTCOME_*` bits.
inline uint32_t click(NvWinHost& host, float x, float y) {
  const uint32_t down = host.pointer(NV_INTERACTION_EVENT_POINTER_DOWN, x, y, 1u, NV_POINTER_TYPE_MOUSE, 0u, 1u);
  return down | host.pointer(NV_INTERACTION_EVENT_POINTER_UP, x, y, 1u, NV_POINTER_TYPE_MOUSE, 0u, 0u);
}

/// Renders the `ScriptedApp`'s pending ops and mirrors them into the visual tree.
inline void flush(NvWinHost& host) {
  (void)host.session().dispatch(ScriptedApp::flush_event(host.surface_id()));
  (void)host.pump();
}

/// Text node helper for scripted scenes.
inline void text_node(host::Nv02Writer& w, uint32_t id, std::string_view text) {
  w.create(id);
  (void)w.set_str(id, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, text);
}

/// Fixed-size box helper.
inline void sized(host::Nv02Writer& w, uint32_t id, float width, float height) {
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, host::length_points(width));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, host::length_points(height));
  w.set_f32(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_SHRINK, 0.0f);
}

inline void events(host::Nv02Writer& w, uint32_t id, std::initializer_list<NvInteractionEvent> kinds) {
  uint32_t mask = 0u;
  for (const NvInteractionEvent k : kinds) mask |= host::event_set_bit(k);
  (void)w.set_events(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD, mask);
}

inline void events(host::Nv02Writer& w, uint32_t id, std::initializer_list<NvTextInputEvent> kinds) {
  uint32_t mask = 0u;
  for (const NvTextInputEvent k : kinds) mask |= nv::text_input::event_set_bit(k);
  (void)w.set_events(id, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_EVENTS_WORD, mask);
}

inline void events(host::Nv02Writer& w, uint32_t id, std::initializer_list<NvScrollEvent> kinds) {
  uint32_t mask = 0u;
  for (const NvScrollEvent k : kinds) mask |= host::event_set_bit(k);
  (void)w.set_events(id, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_EVENTS_WORD, mask);
}

inline void events(host::Nv02Writer& w, uint32_t id, std::initializer_list<NvLayoutEvent> kinds) {
  uint32_t mask = 0u;
  for (const NvLayoutEvent k : kinds) mask |= host::event_set_bit(k);
  (void)w.set_events(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_EVENTS_WORD, mask);
}

inline const WinNodeVisual& node(const NvWinHost& host, uint32_t id,
                                 std::source_location at = std::source_location::current()) {
  const WinNodeVisual* v = host.visual_tree().find(id);
  if (v == nullptr) {
    std::cerr << "no view for node " << id << " at " << at.file_name() << ":" << at.line() << "\n";
    std::abort();
  }
  return *v;
}

inline Rect abs_rect(const NvWinHost& host, uint32_t id) {
  const auto f = host.visual_tree().frame_of(id);
  NV_CHECK(f.has_value());
  return f->rect;
}

inline std::pair<float, float> center(const NvWinHost& host, uint32_t id) {
  const Rect r = abs_rect(host, id);
  return {r.x + r.width * 0.5f, r.y + r.height * 0.5f};
}

/// Node ids in paint order.
inline std::vector<uint32_t> paint_order(const NvWinHost& host) {
  struct Order {
    std::vector<uint32_t> ids;
    bool enter(const WinNodeVisual& n, const PaintFrame&) {
      ids.push_back(n.id);
      return true;
    }
    void leave(const WinNodeVisual&, const PaintFrame&, bool) {}
  } order;
  host.visual_tree().walk(order);
  return order.ids;
}

}  // namespace nv::win::test
