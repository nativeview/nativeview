// Windows host model (portable): `nve.canvas` draw lists (resource bytes, generation-driven
// redraws, table detach), scroll containers (wheel -> runtime `scroll_by` -> painted offset +
// Scroll event, edge chaining, programmatic `requested_scroll_*`, scroll-shifted hit testing,
// overflow views), paired thin-client lifecycle, and the headless window manager.
#include "windows_test_helpers.hpp"

#include "NveWinDirectModules.hpp"
#include "NveWinWindowManager.hpp"
#include <windows/nve_app_scene_win_core.h>

#include <nve/canvas/draw_list_encoder.hpp>
#if defined(NVE_RUNTIME_TEST_HAS_WIRE)
#include <nve/host/testing/loopback_pair_server.hpp>
#endif

#include <atomic>
#include <chrono>
#include <thread>
#include <vector>

namespace {

using namespace nve::win;
using namespace nve::win::test;
using namespace nve::canvas;
namespace h = nve::host;

std::vector<uint8_t> sparkline(float y) {
  const DrawPoint pts[] = {{0.0f, y}, {10.0f, 2.0f}, {20.0f, y}};
  DrawListEncoder e;
  e.clear(DrawColorRgba::rgb(250, 250, 250)).stroke_polyline(pts, 1.5f, DrawColorRgba::rgb(37, 99, 235));
  return e.finish();
}

void test_canvas_nodes() {
  constexpr uint32_t kCanvas = 2u;
  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.create(kCanvas);
  sized(w, kCanvas, 120.0f, 40.0f);
  const std::vector<uint8_t> first = sparkline(10.0f);
  w.define_resource(5u, kDrawListKind, first);
  w.set(kCanvas, NVE_TABLE_CANVAS_DESC, NVE_TABLE_CANVAS_DRAW_LIST, 5u);
  w.set(kCanvas, NVE_TABLE_CANVAS_DESC, NVE_TABLE_CANVAS_GENERATION, 1u);
  const uint32_t kids[] = {kCanvas};
  w.set_children(1u, kids);

  const auto host_owner = make_host();
  NveWinHost& host = *host_owner;
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NVE_CHECK(app.renders == 1u);
  const WinNodeVisual* view = host.visual_tree().find(kCanvas);
  NVE_CHECK(view != nullptr && view->canvas && view->draw_list == first && view->redraw_count == 1u);
  NVE_CHECK(approx(view->local.width, 120.0, 0.01) && approx(view->local.height, 40.0, 0.01));
  NVE_CHECK(validate_draw_list(view->draw_list).ok());

  // Unrelated change: no redraw.
  w.set(kCanvas, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BACKGROUND, h::rgba(1, 1, 1));
  flush(host);
  NVE_CHECK(host.visual_tree().find(kCanvas) == view && view->redraw_count == 1u);
  // Same bytes under a new generation: no redraw either.
  w.set(kCanvas, NVE_TABLE_CANVAS_DESC, NVE_TABLE_CANVAS_GENERATION, 2u);
  flush(host);
  NVE_CHECK(view->redraw_count == 1u);
  // New draw list: one redraw with the new bytes.
  const std::vector<uint8_t> second = sparkline(30.0f);
  w.define_resource(6u, kDrawListKind, second);
  w.set(kCanvas, NVE_TABLE_CANVAS_DESC, NVE_TABLE_CANVAS_DRAW_LIST, 6u);
  w.set(kCanvas, NVE_TABLE_CANVAS_DESC, NVE_TABLE_CANVAS_GENERATION, 3u);
  w.release_resource(5u);
  flush(host);
  NVE_CHECK(view->redraw_count == 2u && view->draw_list == second);
  // Detaching the canvas row turns the node back into a plain view.
  w.detach(kCanvas, NVE_TABLE_CANVAS_DESC);
  flush(host);
  const WinNodeVisual* plain = host.visual_tree().find(kCanvas);
  NVE_CHECK(plain != nullptr && !plain->canvas && plain->draw_list.empty());
}

void test_scroll_containers() {
  constexpr uint32_t kScroll = 2u, kTall = 3u, kButton = 4u, kOverflow = 5u, kWide = 6u, kOuter = 7u;
  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.create(kOuter);  // an outer scroll container the inner one chains to at its edges
  w.attach(kOuter, NVE_TABLE_SCROLL_DESC);
  sized(w, kOuter, 320.0f, 200.0f);
  w.create(kScroll);
  w.attach(kScroll, NVE_TABLE_SCROLL_DESC);
  sized(w, kScroll, 320.0f, 100.0f);
  events(w, kScroll, {NVE_SCROLL_EVENT_SCROLL});
  w.create(kTall);
  sized(w, kTall, 320.0f, 300.0f);
  w.create(kButton);  // inside the tall content, 150pt down
  w.set(kButton, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_MARGIN_TOP, h::length_points(150.0f));
  sized(w, kButton, 100.0f, 30.0f);
  events(w, kButton, {NVE_INTERACTION_EVENT_PRESS});
  const uint32_t tall_kids[] = {kButton};
  w.set_children(kTall, tall_kids);
  const uint32_t scroll_kids[] = {kTall};
  w.set_children(kScroll, scroll_kids);
  w.create(kOverflow);  // a plain view with horizontal overflow scroll
  w.set(kOverflow, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_OVERFLOW_X, NVE_OVERFLOW_SCROLL);
  sized(w, kOverflow, 320.0f, 40.0f);
  w.create(kWide);
  sized(w, kWide, 900.0f, 10.0f);
  const uint32_t wide[] = {kWide};
  w.set_children(kOverflow, wide);
  w.create(8u);  // filler: the outer container overflows by 100pt
  sized(w, 8u, 320.0f, 160.0f);
  const uint32_t outer_kids[] = {kScroll, kOverflow, 8u};
  w.set_children(kOuter, outer_kids);
  const uint32_t kids[] = {kOuter};
  w.set_children(1u, kids);

  const auto host_owner = make_host(WinHostConfig{.width = 320.0f, .height = 240.0f});
  NveWinHost& host = *host_owner;
  int changes = 0;
  host.set_on_change([&changes] { ++changes; });
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  const NveWinVisualTree& tree = host.visual_tree();
  NVE_CHECK(node(host, kScroll).scrollable() && node(host, kOverflow).scrollable() && !node(host, kTall).scrollable());
  const auto [cw, ch] = tree.content_size(node(host, kScroll));
  NVE_CHECK(approx(cw, 320.0, 0.5) && approx(ch, 300.0, 0.5));
  // The button is below the fold: clipped out, not hit.
  NVE_CHECK(host.press_at(50.0f, 160.0f).node_id == 0u);

  // Wheel -> the runtime offset, the painted shift, a Scroll event with the content size.
  const int before = changes;
  NVE_CHECK(host.wheel_at(50.0f, 50.0f, 0.0f, 120.0f));
  NVE_CHECK(changes > before && approx(node(host, kScroll).scroll_y, 120.0, 0.5));
  NVE_CHECK(app.count(NVE_SCROLL_EVENT_SCROLL, kScroll) == 1u);
  const auto* ev = app.last(NVE_SCROLL_EVENT_SCROLL);
  NVE_CHECK(approx(h::event_payload_f32(ev->ev, 1u), 120.0, 0.5) &&
            approx(h::event_payload_f32(ev->ev, 3u), 300.0, 1.0) &&
            approx(h::event_payload_f32(ev->ev, 2u), 320.0, 1.0));
  float rx = -1.0f, ry = -1.0f;
  NVE_CHECK(host.session().runtime().scroll_by(kScroll, 0.0f, 0.0f, &rx, &ry) == NVE_RUNTIME_OK);
  NVE_CHECK(approx(ry, 120.0, 0.5) && approx(rx, 0.0, 0.01));
  // The scrolled button is now on screen at its shifted position.
  NVE_CHECK(approx(abs_rect(host, kButton).y, 150.0 - 120.0, 0.5));
  NVE_CHECK(host.press_at(50.0f, 45.0f).node_id == kButton);
  NVE_CHECK(approx(h::event_payload_f32(app.last(NVE_INTERACTION_EVENT_PRESS)->ev, 1u), 15.0, 0.5));

  // Clamped at the end of the content (max 200); past it, the wheel chains to the outer container.
  NVE_CHECK(host.wheel_at(50.0f, 50.0f, 0.0f, 500.0f));
  NVE_CHECK(approx(node(host, kScroll).scroll_y, 200.0, 0.5) && app.count(NVE_SCROLL_EVENT_SCROLL, kScroll) == 2u);
  NVE_CHECK(host.wheel_at(50.0f, 50.0f, 0.0f, 40.0f));
  NVE_CHECK(approx(node(host, kScroll).scroll_y, 200.0, 0.5) && approx(node(host, kOuter).scroll_y, 40.0, 0.5));
  NVE_CHECK(app.count(NVE_SCROLL_EVENT_SCROLL, kScroll) == 2u);  // the outer one does not subscribe
  NVE_CHECK(host.wheel_at(50.0f, 50.0f, 0.0f, -1000.0f));  // back up: inner first
  NVE_CHECK(approx(node(host, kScroll).scroll_y, 0.0, 0.5) && approx(node(host, kOuter).scroll_y, 40.0, 0.5));
  NVE_CHECK(host.wheel_at(50.0f, 10.0f, 0.0f, -1000.0f));  // inner at top: chains outward
  NVE_CHECK(approx(node(host, kOuter).scroll_y, 0.0, 0.5));
  NVE_CHECK(!host.wheel_at(50.0f, 10.0f, 0.0f, -10.0f));   // nothing can move
  NVE_CHECK(!host.wheel_at(50.0f, 50.0f, NAN, 1.0f));

  // Horizontal overflow view.
  const auto [ox, oy] = center(host, kOverflow);
  NVE_CHECK(host.wheel_at(ox, oy, 100.0f, 0.0f) && approx(node(host, kOverflow).scroll_x, 100.0, 0.5));
  NVE_CHECK(approx(abs_rect(host, kWide).x, -100.0, 0.5));

  // Programmatic scroll (seq > 0) is applied by the runtime and not echoed as a user Scroll event.
  const size_t scrolls = app.count(NVE_SCROLL_EVENT_SCROLL, kScroll);
  w.set_f32(kScroll, NVE_TABLE_SCROLL_DESC, NVE_TABLE_SCROLL_REQUESTED_SCROLL_Y, 80.0f);
  w.set(kScroll, NVE_TABLE_SCROLL_DESC, NVE_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 1u);
  flush(host);
  NVE_CHECK(approx(node(host, kScroll).scroll_y, 80.0, 0.5) && app.count(NVE_SCROLL_EVENT_SCROLL, kScroll) == scrolls);
  NVE_CHECK(host.dispatch_scroll(kScroll, 0.0f, 10.0f));  // the user scrolls away; an unrelated frame keeps it
  w.set(kTall, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BACKGROUND, h::rgba(9, 9, 9));
  flush(host);
  NVE_CHECK(approx(node(host, kScroll).scroll_y, 10.0, 0.5) &&
            app.count(NVE_SCROLL_EVENT_SCROLL, kScroll) == scrolls + 1u);
  NVE_CHECK(!host.dispatch_scroll(99u, 0.0f, 0.0f));
  NVE_CHECK(!host.dispatch_scroll(kTall, 0.0f, 10.0f));  // not a scroll container

  // A growing child grows the scroll extent without touching the scroll node.
  w.set(kTall, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_HEIGHT, h::length_points(500.0f));
  flush(host);
  NVE_CHECK(approx(tree.content_size(node(host, kScroll)).second, 500.0, 0.5));
  NVE_CHECK(host.wheel_at(50.0f, 50.0f, 0.0f, 1000.0f) && approx(node(host, kScroll).scroll_y, 400.0, 0.5));
}

void test_paired_lifecycle() {
  const auto host_owner = make_host();
  NveWinHost& host = *host_owner;
  std::string error;
  NVE_CHECK(!host.connect_paired("not a uri", "token", &error) && !error.empty());
  NVE_CHECK(!host.is_paired() && !host.is_loaded());
  // A well-formed endpoint connects in the background; nothing listens, so it never pairs.
  error.clear();
  if (host.connect_paired("nve://127.0.0.1:9", "token", &error)) {
    NVE_CHECK(!host.is_paired());
    host.disconnect_paired();
  }
  NVE_CHECK(!host.is_paired());
  ScriptedApp app;
  app.w.create(1u);
  text_node(app.w, 2u, "local again");
  const uint32_t kids[] = {2u};
  app.w.set_children(1u, kids);
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NVE_CHECK(node(host, 2u).text == "local again");
}

#if defined(NVE_RUNTIME_TEST_HAS_WIRE)
/// Live paired thin client against an in-process `nve dev` server: frames arrive, the wake
/// poster fires (from the network thread), pumping mirrors them, and a later frame updates the
/// label in place.
void test_paired_round_trip() {
  h::testing::LoopbackPairServer server;
  NVE_CHECK(server.listening());
  const auto frame = [](uint64_t id, std::string_view label) {
    h::Nve2Writer w;  // a full keyframe each time
    w.create(1u);
    text_node(w, 2u, label);
    const uint32_t kids[] = {2u};
    w.set_children(1u, kids);
    const std::span<const uint8_t> bytes = w.finish(id);
    return std::vector<uint8_t>(bytes.begin(), bytes.end());
  };
  server.send_keyframe(frame(1u, "Paired 1"));

  const auto host_owner = make_host();
  NveWinHost& host = *host_owner;
  std::atomic<int> wakes{0};
  host.set_wake_poster([&wakes] { wakes.fetch_add(1, std::memory_order_relaxed); });
  std::string error;
  NVE_CHECK(host.connect_paired(server.uri(), "win-token", &error));
  const auto shows = [&host](std::string_view label) {
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(5);
    while (std::chrono::steady_clock::now() < deadline) {
      (void)host.pump();
      const WinNodeVisual* v = host.visual_tree().find(2u);
      if (v != nullptr && v->text == label) return true;
      std::this_thread::sleep_for(std::chrono::milliseconds(10));
    }
    return false;
  };
  NVE_CHECK(shows("Paired 1"));
  NVE_CHECK(server.paired() && host.is_paired() && host.is_loaded() && wakes.load() > 0);
  const int wakes_before = wakes.load();
  server.send_keyframe(frame(2u, "Paired 2"));
  NVE_CHECK(shows("Paired 2") && wakes.load() > wakes_before);
  host.set_wake_poster({});
  host.disconnect_paired();
  NVE_CHECK(!host.is_paired());
}
#endif

void test_window_manager() {
  NveWinWindowManager mgr;
  bool allow_primary = false;
  std::vector<uint32_t> closed_order;
  int all_closed_calls = 0;
  mgr.set_should_close_callback([&](uint32_t sid) { return sid == 1u ? allow_primary : true; });
  mgr.set_on_window_closed_callback([&](uint32_t sid) { closed_order.push_back(sid); });
  mgr.set_on_all_windows_closed_callback([&]() { ++all_closed_calls; });

  NveWinHost* h1 = mgr.open_headless_window({.surface_id = 1u, .title = "Primary", .width = 640, .height = 420});
  NveWinHost* h2 = mgr.open_headless_window({.surface_id = 2u, .title = "Inspector", .width = 360, .height = 300});
  NVE_CHECK(h1 != nullptr && h2 != nullptr && h1 != h2 && h2->surface_id() == 2u);
  NVE_CHECK(mgr.window_count() == 2u && mgr.focused_surface_id() == 2u && mgr.host_for_surface(1u) == h1);
  NVE_CHECK(mgr.open_headless_window({.surface_id = 1u, .title = "Dup"}) == nullptr);
  NVE_CHECK(mgr.open_headless_window({.surface_id = 0u}) == nullptr);
  NVE_CHECK(mgr.open_headless_window({.surface_id = 9u, .parent_surface_id = 42u}) == nullptr);

  NVE_CHECK(mgr.set_title(1u, "Primary — Renamed") && mgr.spec_for_surface(1u)->title == "Primary — Renamed");
  NVE_CHECK(mgr.set_bounds(1u, 40, 50, 800, 500) && !mgr.set_bounds(1u, 0, 0, 0, 10));
  NVE_CHECK(mgr.spec_for_surface(1u)->width == 800 && h1->config().width == 800.0f && h1->config().height == 500.0f);

  NveWinHost* h3 = mgr.open_headless_window(
      {.surface_id = 3u, .title = "Modal", .width = 320, .height = 180, .parent_surface_id = 1u, .modal = true});
  NveWinHost* h4 = mgr.open_headless_window({.surface_id = 4u,
                                             .title = "Popover",
                                             .width = 200,
                                             .height = 120,
                                             .parent_surface_id = 3u,
                                             .cascade_close = true});
  NVE_CHECK(h3 != nullptr && h4 != nullptr && mgr.active_modal_blocker(1u) == 3u);
  NVE_CHECK(!mgr.focus_window(1u) && mgr.focus_window(2u) && mgr.focused_surface_id() == 2u);

  NVE_CHECK(!mgr.request_close(1u) && mgr.window_count() == 4u && !mgr.quit_posted());
  allow_primary = true;
  NVE_CHECK(mgr.request_close(1u));
  NVE_CHECK(mgr.window_count() == 1u && !mgr.quit_posted() && all_closed_calls == 0);
  NVE_CHECK((closed_order == std::vector<uint32_t>{4u, 3u, 1u}));
  NVE_CHECK(mgr.request_close(2u) && mgr.window_count() == 0u && mgr.quit_posted() && all_closed_calls == 1);
  NVE_CHECK(!mgr.request_close(2u) && mgr.host_for_surface(2u) == nullptr);

  // Accessory/Adaptive residency + Headless controller + hibernation + ToggleDebounce + AppScene Direct-FFI.
  NveWinWindowManager resident;
  resident.set_presence(2u /* Accessory */);
  NveWinHost* ctrl = resident.open_headless_controller(1u);
  NVE_CHECK(ctrl != nullptr && resident.visible_window_count() == 0u);
  NVE_CHECK(!resident.should_exit_on_last_window_closed());
  NveWinHost* fly = resident.open_headless_window({
      .surface_id = 2u,
      .title = "Flyout",
      .width = 320,
      .height = 240,
      .borderless_flyout = true,
      .transient_dismiss = true,
      .hibernate_on_dismiss = true,
      .intrinsic_sizing = true,
  });
  NVE_CHECK(fly != nullptr && resident.visible_window_count() == 1u);
  NVE_CHECK(resident.measure_and_resize_flyout(2u, NveWmRect{0.0f, 0.0f, 1920.0f, 1040.0f}));
  NVE_CHECK(resident.hibernate_window(2u) && resident.visible_window_count() == 0u);
  NVE_CHECK(!resident.quit_posted());
  NVE_CHECK(resident.show_window(2u) && resident.visible_window_count() == 1u);
  NVE_CHECK(resident.close_window(2u) && !resident.quit_posted());

  // Win32 PMv2 DPI physical -> logical DIP monitor conversion (negative-origin 150% DPI secondary).
  NveAsWinDisplayInfo disp{};
  nve_as_win_convert_monitor_rect(-2880, 0, 0, 1620, -2880, 0, 0, 1560, 144u, 0u, 2u, &disp);
  NVE_CHECK(disp.display_id == 2u && disp.is_primary == 0u);
  NVE_CHECK(std::abs(disp.scale_factor - 1.5f) < 0.01f);
  NVE_CHECK(std::abs(disp.bounds_x - (-1920.0f)) < 0.5f && std::abs(disp.bounds_width - 1920.0f) < 0.5f);
  NVE_CHECK(std::abs(disp.work_height - 1040.0f) < 0.5f);

  // WinAppSceneHost Direct-FFI ops: presence, badge validation, singleton toggle + ToggleDebounce.
  const NveRuntimeApi* api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
  NveWinDirectModules mods;
  NVE_CHECK(mods.register_all(api));
  NVE_CHECK(api->get_host_ops(NVE_MOD_APP_SCENE_SERVICE_ID, NVE_MOD_APP_SCENE_SCHEMA_HASH,
                              sizeof(NveModAppSceneHostOps)) != nullptr);
  const NveSurfaceToken tok{1u, 1u};
  const auto caps = mods.app_scene().capabilities(tok);
  NVE_CHECK(caps.supportsMultiSurface && caps.supportsAccessoryMode && caps.supportsAnchoredFlyout &&
            caps.supportsBackdropMaterial);
  mods.app_scene().setAppPresence(tok, nve::hybrid::AppPresence::Adaptive);
  NVE_CHECK(!mods.app_scene().should_exit_on_last_window_closed());
  NVE_CHECK(!mods.app_scene().listDisplays(tok).empty());
  mods.app_scene().set_clock_override_ns(1'000'000'000ull);
  nve::hybrid::SurfaceOpenSpec fspec{};
  fspec.surfaceKey = "popover";
  fspec.singleton = true;
  fspec.role = nve::hybrid::SurfaceRole::AnchoredFlyout;
  fspec.initialBounds = nve::hybrid::ScreenRect{0.0f, 0.0f, 300.0f, 400.0f};
  fspec.anchorKind = nve::hybrid::FlyoutAnchorKind::StatusItem;
  fspec.anchorId = 1u;
  fspec.anchorRect = nve::hybrid::ScreenRect{1800.0f, 1044.0f, 24.0f, 36.0f};
  fspec.chrome = nve::hybrid::FlyoutChrome::FloatingPanel;
  fspec.sizing = nve::hybrid::FlyoutSizing::Intrinsic;
  fspec.dismiss = nve::hybrid::DismissPolicy::Transient;
  fspec.material = nve::hybrid::SurfaceMaterial::PopoverVibrancy;
  fspec.hibernateOnDismiss = true;
  const auto opened = mods.app_scene().toggleSurface(tok, fspec);
  NVE_CHECK(opened.has_value() && *opened >= 2u);
  // Dismissing records ToggleDebounce: clicking tray 50 ms later is suppressed, 250 ms later reopens!
  mods.app_scene().notify_flyout_dismissed(*opened, nve::hybrid::SurfaceLifecycleKind::DismissedOutside,
                                           fspec.anchorRect, 1'000'000'000ull);
  mods.app_scene().set_clock_override_ns(1'050'000'000ull);
  NVE_CHECK(!mods.app_scene().toggleSurface(tok, fspec).has_value());
  mods.app_scene().set_clock_override_ns(1'250'000'000ull);
  const auto reopened = mods.app_scene().toggleSurface(tok, fspec);
  NVE_CHECK(reopened.has_value() && *reopened == *opened);
  mods.unregister_all();
}

}  // namespace

void nve_test_win_canvas_scroll_and_windows() {
  test_canvas_nodes();
  test_scroll_containers();
  test_paired_lifecycle();
#if defined(NVE_RUNTIME_TEST_HAS_WIRE)
  test_paired_round_trip();
#endif
  test_window_manager();
}
