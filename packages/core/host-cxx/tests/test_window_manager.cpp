// Live runtime-linked C++20 suite for `nv::host::WindowManagerHost`, `compute_flyout_rect`,
// `snap_rect_to_scale`, and `ToggleDebounce` (`nv/host/window_manager.hpp`).
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <vector>

#include "nv/host/window_manager.hpp"

#define CHECK(cond)                                                               \
  do {                                                                            \
    if (!(cond)) {                                                                \
      std::fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond);        \
      std::exit(1);                                                               \
    }                                                                             \
  } while (0)

namespace {

NvWmOpenDesc make_primary_desc(float w, float h) {
  NvWmOpenDesc d{};
  d.presentation_kind = NV_WM_PRES_PRIMARY;
  d.flags = 0x7u;  // RESIZABLE | DECORATED | CLOSABLE
  d.bounds = NvWmRect{100.0f, 100.0f, w, h};
  d.has_min_size = 1;
  d.has_max_size = 1;
  d.min_width = 200.0f;
  d.min_height = 150.0f;
  d.max_width = 1200.0f;
  d.max_height = 900.0f;
  return d;
}

void test_cascade_more_than_16_children_and_partial_drain() {
  nv::host::WindowManagerHost wm;
  CHECK(wm.valid());
  CHECK(wm.set_presence(3) == NV_WM_OK);  // Adaptive
  CHECK(wm.effective_presence() == 2);     // Accessory before any standard window
  CHECK(!wm.should_exit_on_last_window_closed());

  // Open primary window (surface 1) with min/max size constraints.
  const NvWmOpenDesc primary = make_primary_desc(600.0f, 400.0f);
  CHECK(wm.open_window(1, primary, "Main") == NV_WM_OK);
  CHECK(wm.primary_window() == 1);
  CHECK(wm.focused_window() == 1);
  CHECK(wm.effective_presence() == 1);  // Standard

  // Clamp bounds against min_size (200x150).
  CHECK(wm.set_bounds(1, NvWmRect{50.0f, 50.0f, 80.0f, 40.0f}, 2.0f) == NV_WM_OK);

  // Open 20 cascading sheet children (exceeding the old 16-entry cap!).
  for (uint32_t i = 0; i < 20; ++i) {
    NvWmOpenDesc child{};
    child.presentation_kind = NV_WM_PRES_SHEET;
    child.parent_surface_id = 1;
    child.flags = 0x7u;
    child.bounds = NvWmRect{120.0f + static_cast<float>(i), 120.0f, 300.0f, 200.0f};
    CHECK(wm.open_window(100u + i, child, "Child") == NV_WM_OK);
  }
  CHECK(wm.open_count() == 21);

  // Query pending event count without draining (`(NULL, 0)`).
  const size_t total_pending = wm.pending_event_count();
  CHECK(total_pending > 10);

  // Partial drain of 4 events must leave the rest queued!
  NvWmEvent partial[4]{};
  size_t drained = 0;
  CHECK(wm.drain_events(partial, drained) == NV_WM_OK);
  CHECK(drained == 4);
  CHECK(wm.pending_event_count() == total_pending - 4);

  // Drain all remaining events in chunks.
  size_t remaining = wm.pending_event_count();
  while (remaining > 0) {
    NvWmEvent chunk[8]{};
    size_t got = 0;
    CHECK(wm.drain_events(chunk, got) == NV_WM_OK);
    CHECK(got > 0 && got <= 8);
    remaining -= got;
    CHECK(wm.pending_event_count() == remaining);
  }

  // Closing parent 1 must return all 21 closed surface IDs (20 children + parent), zero truncation!
  std::vector<uint32_t> closed;
  CHECK(wm.close_window(1, closed) == NV_WM_OK);
  CHECK(closed.size() == 21);
  CHECK(closed.back() == 1);
  CHECK(wm.open_count() == 0);
  CHECK(wm.effective_presence() == 2);  // Back to Accessory
}

void test_hibernated_focus_and_flyout_snap_debounce() {
  nv::host::WindowManagerHost wm;
  NvWmOpenDesc flyout{};
  flyout.presentation_kind = NV_WM_PRES_ANCHORED_FLYOUT;
  flyout.anchor_kind = NV_WM_ANCHOR_STATUS_ITEM;
  flyout.anchor_id = 7;
  flyout.preferred_edge = 0;  // Auto
  flyout.chrome = 1;
  flyout.sizing = 2;
  flyout.dismiss = 1;
  flyout.material = 2;
  flyout.has_anchor_rect = 1;
  flyout.bounds = NvWmRect{0.0f, 0.0f, 340.0f, 480.0f};
  flyout.anchor_rect = NvWmRect{1380.0f, 0.0f, 28.0f, 25.0f};

  CHECK(wm.open_window(10, flyout, "Popover") == NV_WM_OK);
  // Flyout never becomes `primary_window`.
  CHECK(wm.primary_window() == 0);
  CHECK(wm.focused_window() == 10);

  // Hibernating releases focus and forbids re-focusing while hibernated.
  CHECK(wm.set_scene_state(10, 4) == NV_WM_OK);  // Hibernated
  CHECK(wm.focused_window() == 0);
  CHECK(wm.visible_count() == 0);
  CHECK(wm.focus_window(10) == NV_WM_INVALID_ARG);

  // `compute_flyout_rect` + `snap_rect_to_scale` on fractional scale 1.3.
  const NvWmRect work{0.0f, 25.0f, 100.3f, 100.3f};
  const auto placed = nv::host::compute_flyout_rect(
      NvWmRect{80.0f, 0.0f, 20.0f, 25.0f}, 90.0f, 90.0f, work, 0, 1, 6.0f, 8.0f);
  const NvWmRect snapped = nv::host::snap_rect_to_scale(placed.rect, work, 1.3f);
  CHECK(std::isfinite(snapped.x) && std::isfinite(snapped.y));
  CHECK(snapped.x >= work.x);
  CHECK(snapped.y >= work.y);
  CHECK(snapped.x + snapped.width <= work.x + work.width);
  CHECK(snapped.y + snapped.height <= work.y + work.height);

  // `ToggleDebounce` RAII wrapper.
  nv::host::ToggleDebounce td(0);
  CHECK(td.raw().window_ns == 200'000'000ULL);
  td.record_dismissal(1'000'000'000ULL, flyout.anchor_rect);
  CHECK(td.should_suppress_reopen(1'050'000'000ULL, std::make_pair(1390.0f, 12.0f), true));
  CHECK(!td.should_suppress_reopen(1'050'000'001ULL, std::make_pair(1390.0f, 12.0f), true));
}

}  // namespace

int main() {
  test_cascade_more_than_16_children_and_partial_drain();
  test_hibernated_focus_and_flyout_snap_debounce();
  return 0;
}
