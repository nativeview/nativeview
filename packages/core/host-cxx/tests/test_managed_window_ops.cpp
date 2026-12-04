// Unit tests for `nve::host::ManagedWindowManagerBase` and `FlyoutPlacementHooks`
// (default placement vs injected multi-monitor hooks, hibernation/show, transient dismiss, close veto).
#include <cstdint>
#include <optional>
#include <string>
#include <vector>

#include "check.h"
#include "nve/host/managed_window_ops.hpp"

namespace {

using namespace nve::host;

struct FakeSession {
  float measured_w = 240.0f;
  float measured_h = 160.0f;
  NveRuntimeStatus measure_surface(NveSizeConstraints c, uint32_t, NveSurfaceMeasure* out) const noexcept {
    if (out == nullptr) return NVE_RUNTIME_INVALID_ARG;
    out->width = std::clamp(measured_w, c.min_w, c.max_w);
    out->height = std::clamp(measured_h, c.min_h, c.max_h);
    return NVE_RUNTIME_OK;
  }
};

using TestSpec = ManagedWindowSpec<std::string>;

struct TestEntry {
  TestSpec spec{};
  FakeSession session{};
  bool headless_controller = false;
  bool hibernated = false;
  int shown = 0;
  int hidden = 0;
  int focused = 0;
  std::string native_title;
};

class FakeWindowManager final : public ManagedWindowManagerBase<FakeWindowManager, TestEntry, TestSpec> {
  friend class ManagedWindowManagerBase<FakeWindowManager, TestEntry, TestSpec>;

 public:
  bool open_fake(const TestSpec& spec, bool sync_wm = true) {
    if (spec.surface_id == 0u || entries_.contains(spec.surface_id)) return false;
    if (sync_wm) {
      const NveWmOpenDesc d = build_wm_open_desc(spec, wm_.primary_window() == 0u);
      if (wm_.open_window(spec.surface_id, d, spec.title) != NVE_WM_OK) return false;
      wm_.drain_discard();
    }
    TestEntry e{};
    e.spec = spec;
    e.native_title = spec.title;
    entries_.emplace(spec.surface_id, std::move(e));
    return true;
  }

  bool set_bounds(uint32_t sid, int x, int y, int width, int height, bool sync_wm = true) {
    return set_bounds_managed(wm_, entries_, sid, x, y, width, height, sync_wm, [&](TestEntry& e) {
      bounds_log.push_back({sid, e.spec.x, e.spec.y, e.spec.width, e.spec.height, sync_wm});
    });
  }

  const TestEntry* entry(uint32_t sid) const noexcept {
    const auto it = entries_.find(sid);
    return it != entries_.end() ? &it->second : nullptr;
  }

  void trigger_deactivate(uint32_t sid) { handle_transient_deactivate(sid); }

  struct BoundsRecord {
    uint32_t sid;
    int x, y, w, h;
    bool sync_wm;
  };
  std::vector<BoundsRecord> bounds_log;
  std::vector<uint32_t> closed_log;

 protected:
  bool apply_managed_bounds(uint32_t sid, int x, int y, int w, int h, bool sync) {
    return set_bounds(sid, x, y, w, h, sync);
  }
  FakeSession* session_for_entry(TestEntry& e) noexcept { return &e.session; }
  void native_hibernate(TestEntry& e) { ++e.hidden; }
  void native_show(TestEntry& e) { ++e.shown; }
  void native_focus(TestEntry& e) { ++e.focused; }
  bool native_set_title(TestEntry& e, std::string_view title) {
    e.spec.title.assign(title);
    e.native_title.assign(title);
    return true;
  }
  void teardown_closed_ids(const std::vector<uint32_t>& ids, bool notify) {
    for (uint32_t sid : ids) {
      if (entries_.erase(sid) > 0u) closed_log.push_back(sid);
    }
    if (notify && on_window_closed_) {
      for (uint32_t sid : ids) on_window_closed_(sid);
    }
    if (entries_.empty() && wm_.should_exit_on_last_window_closed() && on_all_closed_) on_all_closed_();
  }
};

void test_default_vs_injected_flyout_hooks() {
  FakeWindowManager mgr;
  TestSpec fly{};
  fly.surface_id = 10u;
  fly.title = "flyout";
  fly.x = 100;
  fly.y = 100;
  fly.width = 200;
  fly.height = 120;
  fly.borderless_flyout = true;
  fly.intrinsic_sizing = true;
  fly.anchor_rect = NveWmRect{400.0f, 30.0f, 40.0f, 24.0f};
  fly.preferred_edge = 1u;  // bottom
  CHECK(mgr.open_fake(fly));

  // Default (no hooks): uses passed work_area and computes anchored rect via `compute_flyout_rect`.
  CHECK(mgr.measure_and_resize_flyout(10u, NveWmRect{0.0f, 0.0f, 1280.0f, 800.0f}));
  CHECK(mgr.bounds_log.size() == 1u);
  CHECK(mgr.bounds_log.back().w == 240 && mgr.bounds_log.back().h == 160 && mgr.bounds_log.back().sync_wm);
  CHECK(mgr.bounds_log.back().y >= 54);  // placed below anchor (30 + 24)

  // Injected `FlyoutPlacementHooks`: custom `work_area_for_surface` + `reposition_intrinsic_flyout`.
  bool saw_work_area = false;
  bool saw_reposition = false;
  mgr.set_flyout_placement_hooks(FlyoutPlacementHooks{
      .work_area_for_surface = [&](uint32_t sid) -> NveWmRect {
        saw_work_area = (sid == 10u);
        return NveWmRect{0.0f, 0.0f, 180.0f, 100.0f};  // clamps measured 240x160 -> 180x100
      },
      .reposition_intrinsic_flyout = [&](uint32_t sid, float w, float h) -> std::optional<NveWmRect> {
        saw_reposition = (sid == 10u && w == 180.0f && h == 100.0f);
        return NveWmRect{77.0f, 88.0f, w, h};
      },
      .anchor_gap_px = 6.0f,
      .screen_margin_px = 8.0f,
  });
  CHECK(mgr.measure_and_resize_flyout(10u, NveWmRect{0.0f, 0.0f, 1920.0f, 1080.0f}));
  CHECK(saw_work_area && saw_reposition);
  CHECK(mgr.bounds_log.size() == 2u);
  CHECK(mgr.bounds_log.back().x == 77 && mgr.bounds_log.back().y == 88 && mgr.bounds_log.back().w == 180 &&
        mgr.bounds_log.back().h == 100 && !mgr.bounds_log.back().sync_wm);
}

void test_lifecycle_hibernate_transient_and_close_veto() {
  FakeWindowManager mgr;
  TestSpec primary{};
  primary.surface_id = 1u;
  primary.title = "main";
  CHECK(mgr.open_fake(primary));

  TestSpec pop{};
  pop.surface_id = 2u;
  pop.title = "pop";
  pop.borderless_flyout = true;
  pop.transient_dismiss = true;
  pop.hibernate_on_dismiss = true;
  CHECK(mgr.open_fake(pop));

  CHECK(mgr.set_title(1u, "renamed"));
  CHECK(mgr.entry(1u)->native_title == "renamed");
  CHECK(mgr.focus_window(1u) && mgr.entry(1u)->focused == 1);

  uint32_t dismissed_sid = 0u;
  mgr.set_on_flyout_dismissed_callback([&](uint32_t sid) { dismissed_sid = sid; });
  mgr.trigger_deactivate(2u);
  CHECK(dismissed_sid == 2u && mgr.entry(2u)->hibernated && mgr.entry(2u)->hidden == 1);

  CHECK(mgr.show_window(2u));
  CHECK(!mgr.entry(2u)->hibernated && mgr.entry(2u)->shown == 1);

  // Close veto blocks close until cleared.
  mgr.set_should_close_callback([](uint32_t sid) { return sid != 1u; });
  CHECK(!mgr.request_close(1u) && mgr.entry(1u) != nullptr);
  mgr.set_should_close_callback({});
  CHECK(mgr.request_close(1u) && mgr.entry(1u) == nullptr);
  mgr.close_all();
  CHECK(mgr.window_count() == 0u);
}

}  // namespace

int main() {
  test_default_vs_injected_flyout_hooks();
  test_lifecycle_hibernate_transient_and_close_veto();
  return g_failures == 0 ? 0 : 1;
}
