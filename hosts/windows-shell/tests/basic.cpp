// Core Windows host suite (portable: runs on every OS against libnv_runtime): the built-in counter
// app mirrored into the retained visual tree, O(changed) reconciliation, surface-point presses,
// outbound events, props, resize, `cdylib` loading errors, state-preserving hot reload, app-state
// files, and the live kitchen-sink `cdylib` (`NV_TEST_KITCHEN_SINK_DYLIB`).
#include "helpers.hpp"

#include <nv/host/bin_codec.hpp>
#include <nv/host/demo_counter_app.hpp>

#include <cstdlib>
#include <filesystem>
#include <vector>

namespace {

using namespace nv::win;
using namespace nv::win::test;
using nv::host::demo::CounterApp;
namespace h = nv::host;

std::string text_of(const NvWinHost& host, uint32_t id) { return node(host, id).text; }

void test_counter_model_and_events() {
  const auto host_owner = make_host(WinHostConfig{.surface_id = 7u, .width = 480.0f, .height = 360.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(!host.is_loaded() && host.view_count() == 0u && host.surface_id() == 7u);

  std::vector<int64_t> counts;
  host.set_event_callback([&counts](NvEventBatch batch) {
    for (const NvEvent& ev : h::batch_events(batch)) {
      if (h::is_custom_event(ev) && h::event_custom_name(ev, batch) == CounterApp::kCountEventName) {
        h::BinReader r(h::event_custom_data(ev, batch));
        const int64_t val = r.read_i64();
        if (r.ok()) counts.push_back(val);
      }
    }
  });
  int changes = 0;
  host.set_on_change([&changes] { ++changes; });

  NV_CHECK(host.attach_interface(&CounterApp::get_interface));
  NV_CHECK(host.is_loaded() && host.view_count() == 5u && changes >= 1);
  const NvWinVisualTree& tree = host.visual_tree();
  NV_CHECK((std::vector<uint32_t>(tree.root_children().begin(), tree.root_children().end()) ==
             std::vector<uint32_t>{CounterApp::kColumn}));
  NV_CHECK((node(host, CounterApp::kColumn).children ==
             std::vector<uint32_t>{CounterApp::kTitle, CounterApp::kIncrement, CounterApp::kCount, CounterApp::kReset}));
  NV_CHECK((paint_order(host) == std::vector<uint32_t>{CounterApp::kColumn, CounterApp::kTitle, CounterApp::kIncrement,
                                                        CounterApp::kCount, CounterApp::kReset}));
  NV_CHECK(text_of(host, CounterApp::kTitle) == "NV native host" && text_of(host, CounterApp::kCount) == "Count: 0");
  NV_CHECK(tree.find(1u) == nullptr && tree.find(99u) == nullptr && tree.root_id() != 0u);

  // Layout: the column fills the surface, its padding offsets the first child.
  const Rect column = abs_rect(host, CounterApp::kColumn);
  NV_CHECK(approx(column.x, 0.0) && approx(column.width, 480.0, 0.5));
  const Rect title = abs_rect(host, CounterApp::kTitle);
  NV_CHECK(approx(title.x, 24.0, 0.5) && approx(title.y, 24.0, 0.5) && title.width > 40.0f);
  NV_CHECK(abs_rect(host, CounterApp::kCount).y > title.y + 40.0f);

  // Styles, typography, interaction.
  const WinNodeVisual& inc = node(host, CounterApp::kIncrement);
  NV_CHECK(inc.visual.background == h::rgba(37, 99, 235) && approx(inc.visual.border_radius, 8.0, 0.01));
  NV_CHECK(inc.text_style.color == h::rgba(255, 255, 255) && approx(inc.text_style.font_size, 16.0, 0.01));
  NV_CHECK(approx(node(host, CounterApp::kTitle).text_style.font_size, 22.0, 0.01));
  NV_CHECK(node(host, CounterApp::kColumn).visual.background == h::rgba(248, 250, 252));
  NV_CHECK(inc.wants(NV_INTERACTION_EVENT_PRESS) && inc.interaction.focusable &&
            !node(host, CounterApp::kTitle).wants(NV_INTERACTION_EVENT_PRESS));

  // Surface-point press -> app -> new frame: only the changed label is reconciled, views retained.
  const WinNodeVisual* count_view = tree.find(CounterApp::kCount);
  const uint64_t before = tree.updated_count();
  const int changes_before = changes;
  const auto [ix, iy] = center(host, CounterApp::kIncrement);
  NV_CHECK((click(host, ix, iy) & NV_POINTER_OUTCOME_TARGETED) != 0u);
  NV_CHECK(text_of(host, CounterApp::kCount) == "Count: 1" && tree.find(CounterApp::kCount) == count_view);
  const uint64_t delta = tree.updated_count() - before;
  NV_CHECK(delta >= 1u && delta <= 3u && changes > changes_before);
  const auto [tx, ty] = center(host, CounterApp::kTitle);
  (void)click(host, tx, ty);              // not pressable
  (void)click(host, 479.0f, 359.0f);      // column background
  (void)click(host, -5.0f, -5.0f);        // outside the surface
  NV_CHECK(text_of(host, CounterApp::kCount) == "Count: 1");
  NV_CHECK(host.simulate_press(CounterApp::kIncrement));
  NV_CHECK(!host.simulate_press(CounterApp::kTitle));
  NV_CHECK(text_of(host, CounterApp::kCount) == "Count: 2");
  NV_CHECK((counts == std::vector<int64_t>{1, 2}));
  NV_CHECK(host.pump() == 0u);  // idle frame: nothing to reconcile
  NV_CHECK(host.cursor_at(ix, iy) == NV_CURSOR_KIND_AUTO);

  // Component props; a hot patch the demo cannot apply is a no-op.
  const std::string retitle = "Retitled";
  NvMapEntry prop{};
  prop.key = NvStrSlice{reinterpret_cast<const uint8_t*>("title"), 5u};
  prop.value.tag = NV_VAL_STR;
  prop.value.data.str_val = NvStrSlice{reinterpret_cast<const uint8_t*>(retitle.data()), retitle.size()};
  NV_CHECK(host.apply_props(std::span<const NvMapEntry>(&prop, 1u)));
  NV_CHECK(text_of(host, CounterApp::kTitle) == "Retitled");
  const uint8_t bogus_patch[] = {1, 2, 3};
  NV_CHECK(!host.apply_hot_patch(bogus_patch));
  NV_CHECK(text_of(host, CounterApp::kCount) == "Count: 2");

  // Resize relayouts retained views in place; invalid sizes are ignored.
  const WinNodeVisual* column_view = tree.find(CounterApp::kColumn);
  host.set_surface_size(600.0f, 300.0f, 2.0f);
  NV_CHECK(approx(abs_rect(host, CounterApp::kColumn).width, 600.0, 0.5) && tree.find(CounterApp::kColumn) == column_view);
  NV_CHECK(host.config().scale_factor == 2.0f && approx(tree.root_rect().width, 600.0, 0.5));
  host.set_surface_size(-1.0f, NAN);
  NV_CHECK(host.config().width == 600.0f);
}

void test_modules_hot_reload_and_state() {
  const auto host_owner = make_host();
  NvWinHost& host = *host_owner;
  h::ModuleError err = h::ModuleError::None;
  std::string msg;
  NV_CHECK(!host.load_dylib("", &err, &msg) && err == h::ModuleError::Open);
  NV_CHECK(!host.load_dylib("/nonexistent/libnope.dll", &err, &msg) && err == h::ModuleError::Open);
  NV_CHECK(!host.load_dylib(NV_TEST_NO_ENTRY_MODULE, &err, &msg) && err == h::ModuleError::MissingEntry);
  NV_CHECK(!host.load_dylib(NV_TEST_NO_SURFACE_MODULE, &err, &msg) && err == h::ModuleError::MissingSurface);
  NV_CHECK(!host.load_dylib(NV_TEST_PARTIAL_SURFACE_MODULE, &err, &msg) && err == h::ModuleError::MissingSurface);
  NV_CHECK(!host.is_loaded() && host.view_count() == 0u);

  // The dev loop: one app path, rebuilt in place between reloads (the runtime loads a private
  // copy, so the rebuilt file is neither cached by the loader nor locked against the rebuild).
  const ScratchDir scratch("nv_win_app_files_test");
  const std::filesystem::path& dir = scratch.path();
  const std::string app_path =
      (dir / ("app" + std::filesystem::path(NV_TEST_COUNTER_MODULE).extension().string())).string();
  const auto build = [&](const char* fixture) {
    std::filesystem::copy_file(fixture, app_path, std::filesystem::copy_options::overwrite_existing);
  };
  build(NV_TEST_COUNTER_MODULE);
  NV_CHECK(host.load_dylib(app_path, &err, &msg));
  NV_CHECK(host.is_loaded() && host.view_count() == 5u);
  NV_CHECK(host.simulate_press(CounterApp::kIncrement));
  NV_CHECK(host.simulate_press(CounterApp::kIncrement));
  NV_CHECK(text_of(host, CounterApp::kCount) == "Count: 2");

  // A failed reload keeps the running app.
  NV_CHECK(!host.reload_dylib(NV_TEST_NO_SURFACE_MODULE, &err, &msg));
  NV_CHECK(host.simulate_press(CounterApp::kIncrement));
  NV_CHECK(text_of(host, CounterApp::kCount) == "Count: 3");
  // Reloading the rebuilt file runs its NEW code (a press counts 2) and carries the state.
  const WinNodeVisual* count_view = host.visual_tree().find(CounterApp::kCount);
  build(NV_TEST_COUNTER_DOUBLE_MODULE);
  NV_CHECK(host.reload_dylib(app_path, &err, &msg));
  NV_CHECK(text_of(host, CounterApp::kCount) == "Count: 3" && host.view_count() == 5u);
  NV_CHECK(host.visual_tree().find(CounterApp::kCount) == count_view);  // reconciled in place
  NV_CHECK(host.simulate_press(CounterApp::kIncrement));
  NV_CHECK(text_of(host, CounterApp::kCount) == "Count: 5");

  // App-state file (runtime `StateFile`): save, mutate, restore; other schema / missing refuse;
  // clearing is a cold start.
  const std::string path = (dir / "state.nvstate").string();
  NV_CHECK(host.save_state(path, 4u));
  NV_CHECK(host.simulate_press(CounterApp::kReset));
  NV_CHECK(text_of(host, CounterApp::kCount) == "Count: 0");
  NV_CHECK(!host.restore_state(path, 3u));  // newer file: kept
  NV_CHECK(!host.restore_state(path + ".missing", 4u));
  NV_CHECK(host.restore_state(path, 4u));
  NV_CHECK(text_of(host, CounterApp::kCount) == "Count: 5");
  NV_CHECK(host.clear_state(path) && !std::filesystem::exists(path) && !host.restore_state(path, 4u));

  // Switching apps drops the previous app's views.
  ScriptedApp app;
  app.w.create(1u);
  text_node(app.w, 2u, "scripted");
  const uint32_t kids[] = {2u};
  app.w.set_children(1u, kids);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(host.view_count() == 1u && text_of(host, 2u) == "scripted");
  NV_CHECK(host.visual_tree().find(CounterApp::kCount) == nullptr);
}

/// Live Rust kitchen-sink `cdylib` (`NV_TEST_KITCHEN_SINK_DYLIB`, required by check-all): its
/// texts are laid out (non-empty rects), surface-point presses on its buttons count, and the
/// count survives a hot reload.
void test_live_kitchen_sink_if_configured() {
  const std::string path_str = kitchen_sink_path();
  if (path_str.empty()) return;
  const char* path = path_str.c_str();
  const auto host_owner = make_host(WinHostConfig{.width = 1280.0f, .height = 800.0f});
  NvWinHost& host = *host_owner;
  h::ModuleError err = h::ModuleError::None;
  std::string msg;
  NV_CHECK(host.load_dylib(path, &err, &msg) && err == h::ModuleError::None);
  NV_CHECK(host.is_loaded() && host.view_count() > 10u);
  struct Scan {
    std::vector<const WinNodeVisual*> texts;
    size_t laid_out = 0u;
    bool enter(const WinNodeVisual& n, const PaintFrame& f) {
      if (!n.text.empty() && f.visible) {
        texts.push_back(&n);
        laid_out += f.rect.width > 0.0f && f.rect.height >= 10.0f ? 1u : 0u;
      }
      return true;
    }
    void leave(const WinNodeVisual&, const PaintFrame&, bool) {}
  };
  const auto find_text = [&host](std::string_view text) -> const WinNodeVisual* {
    Scan scan;
    host.visual_tree().walk(scan);
    for (const WinNodeVisual* t : scan.texts) {
      if (t->text == text) return t;
    }
    return nullptr;
  };
  Scan scan;
  host.visual_tree().walk(scan);
  NV_CHECK(scan.laid_out > 10u && scan.laid_out == scan.texts.size());  // measured layout everywhere
  NV_CHECK(find_text("NV Kitchen Sink") != nullptr && find_text("Count: 0") != nullptr);
  const auto button = [&](std::string_view label) {
    const WinNodeVisual* t = find_text(label);
    const WinNodeVisual* b = t != nullptr ? host.visual_tree().nearest(t, [](const WinNodeVisual& v) {
      return v.wants(NV_INTERACTION_EVENT_PRESS);
    }) : nullptr;
    return b != nullptr ? b->id : 0u;
  };
  const uint32_t inc = button("Increment +");
  const uint32_t reset = button("Reset");
  NV_CHECK(inc != 0u && reset != 0u && inc != reset);
  const auto tap = [&host](uint32_t id) {
    const auto [x, y] = center(host, id);
    return (click(host, x, y) & NV_POINTER_OUTCOME_TARGETED) != 0u;
  };
  NV_CHECK(tap(inc) && find_text("Count: 1") != nullptr);
  NV_CHECK(tap(inc) && find_text("Count: 2") != nullptr);
  NV_CHECK(tap(reset) && find_text("Count: 0") != nullptr);
  for (int i = 0; i < 3; ++i) NV_CHECK(tap(inc));
  NV_CHECK(find_text("Count: 3") != nullptr);
  const size_t views = host.view_count();
  NV_CHECK(host.reload_dylib(path, &err, &msg));
  NV_CHECK(find_text("Count: 3") != nullptr && host.view_count() == views);
}

/// Damage follows descendants: when a container moves (or scrolls), its children's painted
/// bounds move with it, so damage covers exactly their old and new areas (no full-surface
/// repaint), and a later change of a child damages where it is painted now, never its stale
/// pre-move area. A removed child damages its last painted area.
void test_damage_follows_moved_and_removed_children() {
  constexpr uint32_t kBox = 2u, kChild = 3u, kOther = 4u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_ROW);
  w.create(kBox);
  sized(w, kBox, 40.0f, 40.0f);
  w.create(kChild);
  sized(w, kChild, 20.0f, 60.0f);  // taller than the box: it scrolls later
  w.set(kChild, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 0, 0));
  w.create(kOther);
  sized(w, kOther, 10.0f, 10.0f);
  const uint32_t child[] = {kChild};
  w.set_children(kBox, child);
  const uint32_t top[] = {kBox, kOther};
  w.set_children(1u, top);
  const auto host_owner = make_host(WinHostConfig{.width = 400.0f, .height = 300.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  (void)host.take_damage();
  const Rect before = abs_rect(host, kChild);

  // The box moves 200px right (geometry only): damage = the child's old + new areas.
  w.set(kBox, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_MARGIN_LEFT, h::length_points(200.0f));
  flush(host);
  const Rect after = abs_rect(host, kChild);
  NV_CHECK(approx(after.x, before.x + 200.0f, 0.5));
  const Rect moved = host.take_damage();
  NV_CHECK(moved.x <= before.x && moved.right() >= after.right() && moved.bottom() < 300.0f);
  NV_CHECK(moved.height <= 61.0f);  // not the surface: the row only

  // A paint-only change of the child: only where it is painted now.
  w.set(kChild, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 0, 255));
  flush(host);
  const Rect repaint = host.take_damage();
  NV_CHECK(approx(repaint.x, after.x, 0.5) && approx(repaint.width, after.width, 0.5));

  // A runtime-driven scroll of the box shifts the child's painted bounds too.
  w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_SCROLL);
  flush(host);
  (void)host.take_damage();
  const auto [bx, by] = center(host, kBox);
  NV_CHECK(host.wheel_at(bx, by, 0.0f, 10.0f));
  NV_CHECK(approx(node(host, kBox).scroll_y, 10.0, 0.01) && approx(abs_rect(host, kChild).y, after.y - 10.0f, 0.5));
  (void)host.take_damage();
  w.set(kChild, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 255, 0));
  flush(host);
  const Rect scrolled_child = abs_rect(host, kChild);
  const Rect scrolled_repaint = host.take_damage();
  NV_CHECK(approx(scrolled_repaint.y, scrolled_child.y, 0.5) && approx(scrolled_repaint.height, scrolled_child.height, 0.5));

  // Removal: the child's last painted area.
  w.remove(kChild);
  w.set_children(kBox, std::span<const uint32_t>());
  flush(host);
  const Rect removed = host.take_damage();
  NV_CHECK(removed.x <= scrolled_child.x && removed.right() >= scrolled_child.right());
  NV_CHECK(removed.y <= scrolled_child.y && removed.bottom() >= scrolled_child.bottom());
}

/// A reparented container's descendants are painted under the new parent: their damage bounds
/// follow (old + new areas), even when the container's own parent-relative origin is unchanged
/// and a descendant overflows it.
void test_damage_follows_reparented_subtree() {
  constexpr uint32_t kA = 2u, kB = 3u, kMoved = 4u, kOverflow = 5u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_ROW);
  w.create(kA);
  sized(w, kA, 40.0f, 40.0f);
  w.create(kB);
  sized(w, kB, 40.0f, 40.0f);
  w.set(kB, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_MARGIN_LEFT, h::length_points(200.0f));
  w.create(kMoved);
  sized(w, kMoved, 10.0f, 10.0f);
  w.create(kOverflow);
  sized(w, kOverflow, 20.0f, 60.0f);  // overflows both its parent and the 40px boxes
  w.set(kOverflow, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 0, 0));
  const uint32_t overflow[] = {kOverflow};
  w.set_children(kMoved, overflow);
  const uint32_t moved[] = {kMoved};
  w.set_children(kA, moved);
  const uint32_t top[] = {kA, kB};
  w.set_children(1u, top);
  const auto host_owner = make_host(WinHostConfig{.width = 400.0f, .height = 300.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  (void)host.take_damage();
  const Rect before = abs_rect(host, kOverflow);

  w.set_children(kA, std::span<const uint32_t>());
  w.set_children(kB, moved);
  flush(host);
  NV_CHECK(node(host, kMoved).parent == kB);
  const Rect after = abs_rect(host, kOverflow);
  NV_CHECK(approx(after.x, before.x + 240.0f, 0.5) && approx(after.y, before.y, 0.5));
  const Rect damage = host.take_damage();
  NV_CHECK(damage.x <= before.x && damage.right() >= after.right());
  NV_CHECK(damage.bottom() >= after.bottom() && damage.bottom() < 300.0f);  // the overflowing child, not the surface

  // Its cached bounds moved too: a paint-only change damages only where it is painted now.
  w.set(kOverflow, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 0, 255));
  flush(host);
  const Rect repaint = host.take_damage();
  NV_CHECK(approx(repaint.x, after.x, 0.5) && approx(repaint.width, after.width, 0.5));
}

/// Descendants of a transformed container paint about its pivot, which moves when its box
/// resizes: their damage bounds follow on both the full-update and the geometry-only paths, and so
/// does a transform change alone.
void test_damage_follows_transformed_resize() {
  constexpr uint32_t kBox = 2u, kChild = 3u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_ROW);
  w.create(kBox);
  sized(w, kBox, 40.0f, 40.0f);
  w.set_f32(kBox, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 90.0f);
  w.create(kChild);
  sized(w, kChild, 20.0f, 10.0f);
  w.set(kChild, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 0, 0));
  const uint32_t child[] = {kChild};
  w.set_children(kBox, child);
  const uint32_t top[] = {kBox};
  w.set_children(1u, top);
  const auto host_owner = make_host(WinHostConfig{.width = 400.0f, .height = 300.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  (void)host.take_damage();
  const auto painted = [&] {
    const auto f = host.visual_tree().frame_of(kChild);
    NV_CHECK(f.has_value());
    return f->painted(f->rect);
  };
  // A paint-only change of the child damages exactly where it paints: its cached bounds are fresh.
  uint32_t shade = 0u;
  const auto expect_fresh_bounds = [&] {
    const Rect now = painted();
    w.set(kChild, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 0, static_cast<uint8_t>(++shade)));
    flush(host);
    const Rect repaint = host.take_damage();
    NV_CHECK(approx(repaint.x, now.x, 0.5) && approx(repaint.y, now.y, 0.5));
    NV_CHECK(approx(repaint.width, now.width, 0.5) && approx(repaint.height, now.height, 0.5));
  };
  const auto expect_covers = [](const Rect& damage, const Rect& r) {
    NV_CHECK(damage.x <= r.x + 0.5f && damage.y <= r.y + 0.5f);
    NV_CHECK(damage.right() >= r.right() - 0.5f && damage.bottom() >= r.bottom() - 0.5f);
  };
  const Rect before = painted();

  // Full update (a paint change in the same frame): the box grows to 120x40, its pivot moves.
  sized(w, kBox, 120.0f, 40.0f);
  w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 255, 0));
  flush(host);
  const Rect grown = painted();
  NV_CHECK(!approx(grown.x, before.x, 0.5) || !approx(grown.y, before.y, 0.5));
  const Rect resized = host.take_damage();
  expect_covers(resized, before);
  expect_covers(resized, grown);
  expect_fresh_bounds();

  // Geometry only: the box shrinks back.
  sized(w, kBox, 40.0f, 40.0f);
  flush(host);
  const Rect shrunk = painted();
  const Rect moved = host.take_damage();
  expect_covers(moved, grown);
  expect_covers(moved, shrunk);
  expect_fresh_bounds();

  // A transform change alone.
  w.set_f32(kBox, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 180.0f);
  flush(host);
  const Rect turned = painted();
  const Rect spun = host.take_damage();
  expect_covers(spun, shrunk);
  expect_covers(spun, turned);
  expect_fresh_bounds();
}

void test_a11y_action_epoch_validation_and_batch_drain() {
  const auto host_owner = make_host(WinHostConfig{.surface_id = 17u, .width = 480.0f, .height = 360.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(!host.visual_tree().scene_epoch().has_value());

  uint32_t live_provider_scene_epoch = 0u;
  uint32_t live_provider_store_epoch = 0u;
  host.set_on_scene_sync([&](const h::RuntimeSceneGuard& g) {
    const uint32_t se = g.reader().scene_epoch();
    if (live_provider_store_epoch == 0u) {
      live_provider_scene_epoch = se;
      live_provider_store_epoch = 1u;
    } else if (se != live_provider_scene_epoch) {
      live_provider_scene_epoch = se;
      ++live_provider_store_epoch;
    }
  });
  const auto provider_live = [&](uint32_t se, uint32_t st) noexcept {
    return st != 0u && st == live_provider_store_epoch && se == live_provider_scene_epoch;
  };

  NV_CHECK(host.attach_interface(&CounterApp::get_interface));
  const std::optional<uint32_t> epoch1_opt = host.visual_tree().scene_epoch();
  NV_CHECK(epoch1_opt.has_value());
  const uint32_t epoch1 = *epoch1_opt;
  const uint32_t store1 = live_provider_store_epoch;
  NV_CHECK(store1 == 1u);

  const auto make_click = [](uint32_t node_id, uint32_t scene_epoch, uint32_t store_epoch) {
    WinA11yAction act{};
    act.node_id = node_id;
    act.scene_epoch = scene_epoch;
    act.store_epoch = store_epoch;
    act.kind = WinA11yActionKind::Click;
    return act;
  };

  // 1. Queued action paused across a same-window scene replacement that reuses `CounterApp::kIncrement`.
  const WinA11yAction stale_click = make_click(CounterApp::kIncrement, epoch1, store1);
  NV_CHECK(is_a11y_action_live(host, stale_click, provider_live));

  // Replace the scene on the same host -> new `scene_epoch`, identical `NodeId`s, count reset to 0.
  NV_CHECK(host.attach_interface(&CounterApp::get_interface));
  const std::optional<uint32_t> epoch2_opt = host.visual_tree().scene_epoch();
  NV_CHECK(epoch2_opt.has_value() && *epoch2_opt != epoch1);
  const uint32_t epoch2 = *epoch2_opt;
  const uint32_t store2 = live_provider_store_epoch;
  NV_CHECK(store2 == 2u);
  NV_CHECK(!is_a11y_action_live(host, stale_click, provider_live));

  const WinA11yAction paused_batch[] = {stale_click};
  const size_t paused_ran = drain_a11y_action_batch(
      host, paused_batch, []() noexcept { return true; }, provider_live,
      [&](const WinA11yAction& a) { (void)host.simulate_press(a.node_id); });
  NV_CHECK(paused_ran == 0u && text_of(host, CounterApp::kCount) == "Count: 0");

  // 2. Two-item batch where item 1 triggers a scene replacement mid-drain: item 1 runs, item 2 drops.
  const WinA11yAction batch_two[] = {
      make_click(CounterApp::kIncrement, epoch2, store2),
      make_click(CounterApp::kIncrement, epoch2, store2),
  };
  size_t batch_invocations = 0u;
  const size_t batch_ran = drain_a11y_action_batch(
      host, batch_two, []() noexcept { return true; }, provider_live, [&](const WinA11yAction& a) {
        ++batch_invocations;
        NV_CHECK(host.simulate_press(a.node_id));
        NV_CHECK(text_of(host, CounterApp::kCount) == "Count: 1");
        // Item 1 swaps in a replacement scene mid-batch (reusing `CounterApp::kIncrement`).
        NV_CHECK(host.attach_interface(&CounterApp::get_interface));
      });
  NV_CHECK(batch_ran == 1u && batch_invocations == 1u);
  NV_CHECK(text_of(host, CounterApp::kCount) == "Count: 0");

  // 3. Fresh action stamped with the replacement epoch executes normally; zero `store_epoch` is rejected.
  const std::optional<uint32_t> epoch3_opt = host.visual_tree().scene_epoch();
  NV_CHECK(epoch3_opt.has_value() && *epoch3_opt != epoch2);
  const uint32_t epoch3 = *epoch3_opt;
  const uint32_t store3 = live_provider_store_epoch;
  NV_CHECK(store3 == 3u);

  const WinA11yAction zero_store = make_click(CounterApp::kIncrement, epoch3, 0u);
  NV_CHECK(!is_a11y_action_live(host, zero_store, [](uint32_t, uint32_t) noexcept { return true; }));

  const WinA11yAction fresh_batch[] = {
      make_click(CounterApp::kIncrement, epoch3, store3),
  };
  const size_t fresh_ran = drain_a11y_action_batch(
      host, fresh_batch, []() noexcept { return true; }, provider_live,
      [&](const WinA11yAction& a) { NV_CHECK(host.simulate_press(a.node_id)); });
  NV_CHECK(fresh_ran == 1u && text_of(host, CounterApp::kCount) == "Count: 1");

  // 4. Clearing the visual tree clears `scene_epoch()` and rejects actions immediately.
  host.visual_tree().clear();
  NV_CHECK(!host.visual_tree().scene_epoch().has_value());
  NV_CHECK(!is_a11y_action_live(host, fresh_batch[0], provider_live));
}

}  // namespace

void nv_test_win_media_and_input();
void nv_test_win_borders();
void nv_test_win_canvas_scroll_and_windows();
void nv_test_win_svg();
void nv_test_win_components();
void nv_test_win_toggle_progress();
void nv_test_win_checkbox_slider();
void nv_test_win_select_date_picker();
void nv_test_win_segmented_color_picker();
void nv_test_win_time_picker_stepper();
void nv_test_win_leaf_measure_pointer_parity();
void nv_test_win_keyboard_ime_and_frame0();
void nv_test_win_text_input_spans();
void nv_test_win_press_focus();
void nv_test_win_top_layer();
void nv_test_win_direct_modules();
void nv_test_win_webview_video();
void nv_test_win_desktop_menu();
#if defined(_WIN32)
void nv_test_win_conformance();
void nv_test_win_controls_hwnd();
void nv_test_win_text_input_selection();
void nv_test_win_direct2d();
void nv_test_win_d2d_parity();
void nv_test_win_direct2d_svg();
void nv_test_win_direct2d_transform();
void nv_test_win_direct2d_filters();
void nv_test_win_direct2d_corners();
void nv_test_win_direct2d_text_runs();
void nv_test_win_content_transition();
void nv_test_win_runtime_os_live();
void nv_test_win_window_hooks();
#endif

int main(int argc, char** argv) {
  nv::win::test::configure_test_process();
  struct Suite {
    std::string_view name;
    void (*run)();
    bool needs_app = false;
  };
#define NV_SUITE(name) {#name, nv_test_win_##name}
  static constexpr Suite suites[] = {
      {"counter_model_and_events", test_counter_model_and_events},
      {"modules_hot_reload_and_state", test_modules_hot_reload_and_state},
      {"live_kitchen_sink", test_live_kitchen_sink_if_configured, true},
#if defined(_WIN32)
      {"content_transition", nv_test_win_content_transition, true},
#endif
      {"damage_follows_moved_and_removed_children", test_damage_follows_moved_and_removed_children},
      {"damage_follows_reparented_subtree", test_damage_follows_reparented_subtree},
      {"damage_follows_transformed_resize", test_damage_follows_transformed_resize},
      {"a11y_action_epoch_validation_and_batch_drain", test_a11y_action_epoch_validation_and_batch_drain},
      NV_SUITE(media_and_input),
      NV_SUITE(borders),
      NV_SUITE(canvas_scroll_and_windows),
      NV_SUITE(svg),
      NV_SUITE(components),
      NV_SUITE(toggle_progress),
      NV_SUITE(checkbox_slider),
      NV_SUITE(select_date_picker),
      NV_SUITE(segmented_color_picker),
      NV_SUITE(time_picker_stepper),
      NV_SUITE(leaf_measure_pointer_parity),
      NV_SUITE(keyboard_ime_and_frame0),
      NV_SUITE(text_input_spans),
      NV_SUITE(press_focus),
      NV_SUITE(top_layer),
      NV_SUITE(direct_modules),
      NV_SUITE(webview_video),
      NV_SUITE(desktop_menu),
#if defined(_WIN32)
      NV_SUITE(conformance),
      NV_SUITE(controls_hwnd),
      NV_SUITE(text_input_selection),
      NV_SUITE(direct2d),
      NV_SUITE(d2d_parity),
      NV_SUITE(direct2d_svg),
      NV_SUITE(direct2d_transform),
      NV_SUITE(direct2d_filters),
      NV_SUITE(direct2d_corners),
      NV_SUITE(direct2d_text_runs),
      NV_SUITE(runtime_os_live),
      NV_SUITE(window_hooks),
#endif
  };
#undef NV_SUITE

  if (argc == 2 && std::string_view(argv[1]) == "--list") {
    for (const auto& suite : suites) std::cout << suite.name << '\n';
    return 0;
  }
  if (argc == 3 && std::string_view(argv[1]) == "--only") {
    const std::string_view only = argv[2];
    for (const auto& suite : suites) {
      if (suite.name != only) continue;
      if (suite.needs_app && nv::win::test::kitchen_sink_path().empty()) {
        std::cerr << only << " requires NV_TEST_KITCHEN_SINK_DYLIB\n";
        return 2;
      }
      suite.run();
      std::cout << "nv_windows_shell_test (--only " << only << "): ok\n";
      return 0;
    }
    std::cerr << "unknown suite '" << only << "' (see --list)\n";
    return 2;
  }
  if (argc != 1) {
    std::cerr << "usage: nv_windows_shell_test [--list | --only NAME]\n";
    return 2;
  }
  for (const auto& suite : suites) suite.run();
  std::cout << "nv_windows_shell_test: ok\n";
  return 0;
}
