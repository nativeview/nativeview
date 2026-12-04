#include "NveGtkDirectModules.hpp"
#include "NveGtkWindowManager.hpp"
#include "nve_host_modules.generated.h"

#include <linux/nve_app_scene_linux_core.h>
#include <nve/os_modules/app_scene_wm_wiring.hpp>
#if NVE_MOD_IMAGE
#include <nve/host/testing/scripted_app.hpp>
#include <nve/image/image_source.hpp>
#endif

#include <cmath>
#include <cstdlib>
#include <iostream>
#include <string>
#include <vector>

#define NVE_GTK_WM_CHECK(expr)                                                                     \
  do {                                                                                             \
    if (!(expr)) {                                                                                 \
      std::cerr << "NVE_GTK_WM_CHECK failed at " << __FILE__ << ":" << __LINE__ << ": " #expr "\n"; \
      std::abort();                                                                                \
    }                                                                                              \
  } while (0)

namespace {

struct CapturedAppSceneEvent {
  uint32_t event_id = 0u;
  uint32_t surface_id = 0u;
  uint8_t lifecycle_kind = 0u;
  nve::hybrid::SurfaceBoundsUpdate bounds{};
};

int32_t capture_app_scene_event(void* ctx, NveSurfaceToken, NveHostServiceId service_id,
                                uint32_t event_id, uint32_t, const uint8_t* ptr,
                                size_t len) noexcept {
  if (ctx == nullptr || service_id != NVE_MOD_APP_SCENE_SERVICE_ID) return NVE_MOD_OK;
  auto* events = static_cast<std::vector<CapturedAppSceneEvent>*>(ctx);
  CapturedAppSceneEvent ev{};
  ev.event_id = event_id;
  if (ptr != nullptr && len >= 5u && event_id == NVE_MOD_APP_SCENE_EVENT_SURFACE_LIFECYCLE) {
    nve::host::WireReader r(std::span<const uint8_t>(ptr, len));
    ev.surface_id = r.read_u32();
    ev.lifecycle_kind = r.read_u8();
  } else if (ptr != nullptr && len >= 24u &&
             event_id == NVE_MOD_APP_SCENE_EVENT_SURFACE_BOUNDS_CHANGED) {
    nve::host::WireReader r(std::span<const uint8_t>(ptr, len));
    (void)ev.bounds.decode_wire(r);
    ev.surface_id = ev.bounds.surfaceId;
  }
  events->push_back(ev);
  return NVE_MOD_OK;
}

}  // namespace

void nve_test_gtk_window_manager() {
  nve::gtk::NveGtkWindowManager mgr;
  bool allow_primary = false;
  std::vector<uint32_t> closed_order;
  int all_closed_calls = 0;

  mgr.set_should_close_callback([&](uint32_t sid) { return sid == 1u ? allow_primary : true; });
  mgr.set_on_window_closed_callback([&](uint32_t sid) { closed_order.push_back(sid); });
  mgr.set_on_all_windows_closed_callback([&]() { ++all_closed_calls; });

  auto* h1 = mgr.open_window({.surface_id = 1u, .title = "GTK Primary", .width = 640, .height = 420});
  auto* h2 = mgr.open_window({.surface_id = 2u, .title = "GTK Inspector", .width = 360, .height = 300});
  NVE_GTK_WM_CHECK(h1 != nullptr && h2 != nullptr && h1 != h2);
  NVE_GTK_WM_CHECK(h1->surface_id() == 1u && h2->surface_id() == 2u);
  NVE_GTK_WM_CHECK(h1->session().surface_id() == 1u && h2->session().surface_id() == 2u);
  NVE_GTK_WM_CHECK(mgr.window_count() == 2u);
  NVE_GTK_WM_CHECK(mgr.focused_surface_id() == 2u);
  NVE_GTK_WM_CHECK(mgr.wm().pending_event_count() == 0u);  // M2: drained on every mutation
  NVE_GTK_WM_CHECK(mgr.open_window({.surface_id = 1u, .title = "Dup"}) == nullptr);

  NVE_GTK_WM_CHECK(mgr.set_title(1u, "GTK Primary Updated"));
  NVE_GTK_WM_CHECK(std::string(gtk_window_get_title(mgr.window_for_surface(1u))) == "GTK Primary Updated");
  NVE_GTK_WM_CHECK(mgr.set_bounds(1u, 50, 60, 800, 520));
  int w = 0, h = 0;
  gtk_window_get_default_size(mgr.window_for_surface(1u), &w, &h);
  NVE_GTK_WM_CHECK(w == 800 && h == 520);
  NVE_GTK_WM_CHECK(mgr.spec_for_surface(1u)->x == 50 && mgr.spec_for_surface(1u)->y == 60);

  auto* h3 = mgr.open_window({
      .surface_id = 3u,
      .title = "GTK Modal",
      .width = 320,
      .height = 180,
      .parent_surface_id = 1u,
      .modal = true,
      .cascade_close = true,
  });
  auto* h4 = mgr.open_window({
      .surface_id = 4u,
      .title = "GTK Popover",
      .width = 200,
      .height = 120,
      .parent_surface_id = 3u,
      .cascade_close = true,
  });
  NVE_GTK_WM_CHECK(h3 != nullptr && h4 != nullptr);
  NVE_GTK_WM_CHECK(mgr.active_modal_blocker(1u) == 3u);
  NVE_GTK_WM_CHECK(!mgr.focus_window(1u));
  NVE_GTK_WM_CHECK(mgr.focus_window(2u));

  // Vetoed close on primary preserves all 4 windows.
  NVE_GTK_WM_CHECK(!mgr.request_close(1u));
  NVE_GTK_WM_CHECK(mgr.window_count() == 4u && all_closed_calls == 0);

  // Allowed close on primary cascades 4 -> 3 -> 1, leaving independent window 2 open.
  allow_primary = true;
  NVE_GTK_WM_CHECK(mgr.request_close(1u));
  NVE_GTK_WM_CHECK(mgr.window_count() == 1u && all_closed_calls == 0);
  NVE_GTK_WM_CHECK((closed_order == std::vector<uint32_t>{4u, 3u, 1u}));

  // Closing last window triggers all-closed callback.
  NVE_GTK_WM_CHECK(mgr.request_close(2u));
  NVE_GTK_WM_CHECK(mgr.window_count() == 0u && all_closed_calls == 1);

  // M4: unmap hibernates and map resumes rendering ticks cleanly (no permanent tick death).
  nve::gtk::NveGtkWindowManager resident;
  resident.set_host_initializer([](nve::gtk::NveGtkHost& h) {
    nve::host_modules::register_component_plugins(h);
  });
  resident.set_presence(2u /* Accessory */);
  auto* ctrl = resident.open_headless_controller(1u);
  NVE_GTK_WM_CHECK(ctrl != nullptr && ctrl->is_hibernated() && resident.visible_window_count() == 0u);
  NVE_GTK_WM_CHECK(!resident.should_exit_on_last_window_closed());

  auto* fly = resident.open_window({
      .surface_id = 2u,
      .title = "GTK Flyout",
      .width = 280,
      .height = 360,
      .borderless_flyout = true,
      .transient_dismiss = true,
      .hibernate_on_dismiss = true,
      .intrinsic_sizing = true,
  });
  NVE_GTK_WM_CHECK(fly != nullptr && !fly->is_hibernated());
#if NVE_MOD_IMAGE
  nve::host::testing::ScriptedApp fly_app;
  fly_app.w.create(1u);
  fly_app.w.create(2u);
  constexpr std::string_view kPng1x1 =
      "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=";
  fly_app.w.define_resource(10u, nve::image::kImageSrcKind, nve::image::encode_image_url(kPng1x1));
  fly_app.w.set(2u, NVE_TABLE_IMAGE_DESC, NVE_TABLE_IMAGE_SRC, 10u);
  const uint32_t fly_kids[] = {2u};
  fly_app.w.set_children(1u, fly_kids);
  NVE_GTK_WM_CHECK(fly->attach_interface(&nve::host::testing::ScriptedApp::get_interface));
  auto* fly_img = dynamic_cast<const nve::image_gtk::GtkImageComponent*>(
      fly->components().find_native_by_key(NVE_TABLE_IMAGE_KEY));
  NVE_GTK_WM_CHECK(fly_img != nullptr && fly_img->cache().size() == 1u);
#endif
  NVE_GTK_WM_CHECK(gtk_window_get_decorated(resident.window_for_surface(2u)) == FALSE);
  NVE_GTK_WM_CHECK(resident.measure_and_resize_flyout(2u, NveWmRect{0.0f, 0.0f, 1920.0f, 1080.0f}));
  g_signal_emit_by_name(resident.window_for_surface(2u), "unmap");
  NVE_GTK_WM_CHECK(fly->is_hibernated());
  g_signal_emit_by_name(resident.window_for_surface(2u), "map");
  NVE_GTK_WM_CHECK(!fly->is_hibernated());
  NVE_GTK_WM_CHECK(resident.hibernate_window(2u) && fly->is_hibernated() && resident.visible_window_count() == 0u);
#if NVE_MOD_IMAGE
  NVE_GTK_WM_CHECK(fly_img->cache().size() == 0u);
#endif
  NVE_GTK_WM_CHECK(resident.show_window(2u) && !fly->is_hibernated() && resident.visible_window_count() == 1u);
  resident.close_all();

  // M4: gtk4-layer-shell EDGE_BOTTOM monitor-relative margins on secondary monitor.
  {
    const auto m = nve::app_scene::GtkAppSceneHost::compute_layer_shell_margins(
        nve::hybrid::ScreenRect{2100.0f, 600.0f, 300.0f, 400.0f},
        1920, 0, 1920, 1080, nve::hybrid::FlyoutEdge::Top);
    NVE_GTK_WM_CHECK(m.left == 180 && m.vertical_edge == 3 && m.vertical_margin == 80);
    const auto m_top = nve::app_scene::GtkAppSceneHost::compute_layer_shell_margins(
        nve::hybrid::ScreenRect{2100.0f, 50.0f, 300.0f, 400.0f},
        1920, 0, 1920, 1080, nve::hybrid::FlyoutEdge::Bottom);
    NVE_GTK_WM_CHECK(m_top.left == 180 && m_top.vertical_edge == 2 && m_top.vertical_margin == 50);
  }

  // m4: Linux numeric badge parser clamps >999999 without mid-string truncation and rejects alpha.
  {
    int64_t val = 0;
    const std::string big = "10000009";
    NVE_GTK_WM_CHECK(nve_as_linux_parse_badge_count(
        reinterpret_cast<const uint8_t*>(big.data()), big.size(), &val) == 1u);
    NVE_GTK_WM_CHECK(val == 999999);
    const std::string mixed = "1000000a";
    NVE_GTK_WM_CHECK(nve_as_linux_parse_badge_count(
        reinterpret_cast<const uint8_t*>(mixed.data()), mixed.size(), &val) == 0u);
    const std::string ok = "42";
    NVE_GTK_WM_CHECK(nve_as_linux_parse_badge_count(
        reinterpret_cast<const uint8_t*>(ok.data()), ok.size(), &val) == 1u && val == 42);
  }

  // M4: GtkAppSceneHost is the single g_application_hold owner and honors presence set before
  // `set_application(app)`!
  {
    GtkApplication* gapp = gtk_application_new(
        "dev.nve.GtkShellHoldTest", G_APPLICATION_NON_UNIQUE);
    g_application_register(G_APPLICATION(gapp), nullptr, nullptr);
    nve::app_scene::GtkAppSceneHost host;
    const NveSurfaceToken tok{1u, 1u};
    host.setAppPresence(tok, nve::hybrid::AppPresence::Accessory);
    NVE_GTK_WM_CHECK(!host.holds_application());  // no GtkApplication yet
    host.set_application(gapp);
    NVE_GTK_WM_CHECK(host.holds_application());  // hold applied retroactively!
    host.setAppPresence(tok, nve::hybrid::AppPresence::Standard);
    NVE_GTK_WM_CHECK(!host.holds_application());
    host.set_application(nullptr);
    g_object_unref(gapp);
  }

  // M1, M2, M8: Unified GtkAppSceneHost + NveGtkWindowManager toggleSurface, ToggleDebounce,
  // DismissedOutside ordering, duplicate-dismiss guard, and OS close-veto (`CloseRequested`).
  const NveRuntimeApi* api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
  nve::gtk::NveGtkDirectModules mods;
  NVE_GTK_WM_CHECK(mods.register_all(api));
  NVE_GTK_WM_CHECK(api->get_host_ops(NVE_MOD_APP_SCENE_SERVICE_ID, NVE_MOD_APP_SCENE_SCHEMA_HASH,
                                     sizeof(NveModAppSceneHostOps)) != nullptr);
  std::vector<CapturedAppSceneEvent> events;
  mods.app_scene().set_event_sink(NveDirectEventSink{&events, &capture_app_scene_event});
  mods.app_scene().set_target_surface(NveSurfaceToken{1u, 1u});

  nve::gtk::NveGtkWindowManager bound_wm;
  mods.app_scene().bind_window_manager(&bound_wm.wm(), &bound_wm.toggle_debounce());
  nve::app_scene::SceneHostCallbacks cbs{};
  cbs.on_realize_surface = [&](uint32_t sid, const nve::hybrid::SurfaceOpenSpec& spec,
                               const nve::hybrid::ScreenRect& b) {
    const auto p = nve::app_scene::to_shell_params(sid, spec, b, "GTK");
    auto gs = nve::app_scene::convert_shell_params<nve::gtk::GtkWindowSpec>(
        p, [](const std::string& t) { return t; });
    (void)bound_wm.open_window(gs, nullptr, false, /*sync_wm=*/false);
  };
  cbs.on_show_surface = [&](uint32_t sid, const nve::hybrid::ScreenRect& b) {
    (void)bound_wm.show_window(sid, NveWmRect{b.x, b.y, b.width, b.height}, /*sync_wm=*/false);
  };
  cbs.on_hibernate_surface = [&](uint32_t sid) { (void)bound_wm.hibernate_window(sid, false); };
  cbs.on_close_surface = [&](uint32_t sid) { bound_wm.teardown_managed_surface(sid); };
  cbs.on_set_bounds = [&](uint32_t sid, const nve::hybrid::ScreenRect& b) {
    (void)bound_wm.set_bounds(sid, static_cast<int>(std::lround(b.x)),
                              static_cast<int>(std::lround(b.y)),
                              std::max(1, static_cast<int>(std::lround(b.width))),
                              std::max(1, static_cast<int>(std::lround(b.height))), false);
  };
  mods.app_scene().set_callbacks(std::move(cbs));
  bound_wm.set_os_close_handler([&](uint32_t sid) {
    return mods.app_scene().handle_os_close_request(sid);
  });

  const NveSurfaceToken tok{1u, 1u};
  const auto caps = mods.app_scene().capabilities(tok);
  NVE_GTK_WM_CHECK(caps.supportsMultiSurface && caps.supportsAccessoryMode && caps.supportsAnchoredFlyout);
  NVE_GTK_WM_CHECK(!mods.app_scene().listDisplays(tok).empty());
  mods.app_scene().setAppPresence(tok, nve::hybrid::AppPresence::Adaptive);
  NVE_GTK_WM_CHECK(!mods.app_scene().should_exit_on_last_window_closed());

  // Toggle hibernated flyout + debounce suppression + duplicate-dismiss guard.
  mods.app_scene().set_clock_override_ns(1'000'000'000ull);
  nve::hybrid::SurfaceOpenSpec fly_spec{};
  fly_spec.surfaceKey = "popover";
  fly_spec.singleton = true;
  fly_spec.role = nve::hybrid::SurfaceRole::AnchoredFlyout;
  fly_spec.initialBounds = nve::hybrid::ScreenRect{0.0f, 0.0f, 280.0f, 320.0f};
  fly_spec.anchorKind = nve::hybrid::FlyoutAnchorKind::StatusItem;
  fly_spec.anchorId = 1u;
  fly_spec.anchorRect = nve::hybrid::ScreenRect{100.0f, 0.0f, 24.0f, 24.0f};
  fly_spec.chrome = nve::hybrid::FlyoutChrome::FloatingPanel;
  fly_spec.sizing = nve::hybrid::FlyoutSizing::Fixed;
  fly_spec.dismiss = nve::hybrid::DismissPolicy::Transient;
  fly_spec.hibernateOnDismiss = true;
  const auto fid = mods.app_scene().toggleSurface(tok, fly_spec);
  NVE_GTK_WM_CHECK(fid.has_value() && bound_wm.window_count() == 1u);
  NVE_GTK_WM_CHECK(mods.app_scene().pending_wm_event_count() == 0u);

  events.clear();
  mods.app_scene().notify_flyout_dismissed(*fid, nve::hybrid::SurfaceLifecycleKind::DismissedOutside,
                                           std::nullopt, 1'000'000'000ull);
  // Second dismiss on already-hibernated flyout must emit zero duplicate events!
  const size_t after_first_dismiss = events.size();
  mods.app_scene().notify_flyout_dismissed(*fid, nve::hybrid::SurfaceLifecycleKind::DismissedOutside,
                                           std::nullopt, 1'010'000'000ull);
  NVE_GTK_WM_CHECK(events.size() == after_first_dismiss);
  NVE_GTK_WM_CHECK(!events.empty() &&
                   events[0].lifecycle_kind ==
                       static_cast<uint8_t>(nve::hybrid::SurfaceLifecycleKind::DismissedOutside));

  // Toggle within 200ms debounce window is suppressed; after 250ms reopens the same singleton ID.
  mods.app_scene().set_clock_override_ns(1'050'000'000ull);
  NVE_GTK_WM_CHECK(!mods.app_scene().toggleSurface(tok, fly_spec).has_value());
  mods.app_scene().set_clock_override_ns(1'250'000'000ull);
  const auto reopened = mods.app_scene().toggleSurface(tok, fly_spec);
  NVE_GTK_WM_CHECK(reopened.has_value() && *reopened == *fid);

  // Non-hibernated secondary window honors OS close-veto (`CloseRequested` -> `respondCloseRequest`).
  nve::hybrid::SurfaceOpenSpec win_spec{};
  win_spec.surfaceKey = "settings";
  win_spec.role = nve::hybrid::SurfaceRole::Secondary;
  win_spec.title = "Settings";
  win_spec.initialBounds = nve::hybrid::ScreenRect{40.0f, 40.0f, 400.0f, 300.0f};
  const uint32_t sid = mods.app_scene().openSurface(tok, win_spec);
  NVE_GTK_WM_CHECK(bound_wm.window_for_surface(sid) != nullptr);
  events.clear();
  NVE_GTK_WM_CHECK(!bound_wm.request_close(sid));  // vetoed until app responds!
  NVE_GTK_WM_CHECK(bound_wm.window_for_surface(sid) != nullptr);
  NVE_GTK_WM_CHECK(!events.empty() &&
                   events.back().lifecycle_kind ==
                       static_cast<uint8_t>(nve::hybrid::SurfaceLifecycleKind::CloseRequested));
  mods.app_scene().respondCloseRequest(tok, sid, true);
  NVE_GTK_WM_CHECK(bound_wm.window_for_surface(sid) == nullptr);
  NVE_GTK_WM_CHECK(mods.app_scene().pending_wm_event_count() == 0u);

  mods.app_scene().set_callbacks({});
  bound_wm.close_all();
  mods.app_scene().bind_window_manager(nullptr, nullptr);
  mods.unregister_all();

  // Verify shared `wire_snake_wm_to_app_scene` + `GtkFlyoutHooks` wiring end-to-end.
  {
    nve::gtk::NveGtkDirectModules wired_mods;
    NVE_GTK_WM_CHECK(wired_mods.register_all(api));
    nve::gtk::NveGtkWindowManager wired_wm;
    int configure_calls = 0;
    int reposition_calls = 0;
    uint32_t detached_sid = 0u;
    wired_wm.set_flyout_hooks(nve::gtk::GtkFlyoutHooks{
        .configure_flyout = [&](GtkWindow* win, NveWmRect r, uint8_t) {
          if (win != nullptr && r.width > 0.0f) ++configure_calls;
          return true;
        },
        .update_flyout_position = [&](GtkWindow* win, NveWmRect r, uint8_t) {
          if (win != nullptr && r.width > 0.0f) ++reposition_calls;
          return true;
        },
    });
    nve::os_modules::wire_snake_wm_to_app_scene(
        wired_mods.app_scene(), wired_mods.desktop_menu(), wired_wm,
        []() {},
        [&](uint32_t sid, const nve::hybrid::SurfaceOpenSpec& spec, const nve::hybrid::ScreenRect& b) {
          const auto p = nve::app_scene::to_shell_params(sid, spec, b, "GTK Wired");
          auto gs = nve::app_scene::convert_shell_params<nve::gtk::GtkWindowSpec>(
              p, [](const std::string& t) { return t; });
          gs.preferred_edge = p.preferred_edge;
          (void)wired_wm.open_window(gs, nullptr, false, /*sync_wm=*/false);
        },
        [&](uint32_t sid) { detached_sid = sid; });
    nve::hybrid::SurfaceOpenSpec fspec{};
    fspec.surfaceKey = "wired-flyout";
    fspec.role = nve::hybrid::SurfaceRole::AnchoredFlyout;
    fspec.initialBounds = nve::hybrid::ScreenRect{10.0f, 20.0f, 220.0f, 180.0f};
    fspec.anchorKind = nve::hybrid::FlyoutAnchorKind::ScreenRect;
    fspec.anchorRect = nve::hybrid::ScreenRect{100.0f, 0.0f, 24.0f, 24.0f};
    fspec.chrome = nve::hybrid::FlyoutChrome::FloatingPanel;
    fspec.sizing = nve::hybrid::FlyoutSizing::Fixed;
    fspec.dismiss = nve::hybrid::DismissPolicy::Transient;
    const uint32_t fsid = wired_mods.app_scene().openSurface(tok, fspec);
    NVE_GTK_WM_CHECK(fsid != 0u && configure_calls == 1);
    NVE_GTK_WM_CHECK(wired_wm.set_bounds(fsid, 30, 40, 260, 200));
    NVE_GTK_WM_CHECK(reposition_calls == 1);
    wired_mods.app_scene().closeSurface(tok, fsid, true);
    NVE_GTK_WM_CHECK(detached_sid == fsid);
    wired_mods.app_scene().set_callbacks({});
    wired_wm.close_all();
    wired_mods.app_scene().bind_window_manager(nullptr, nullptr);
    wired_mods.unregister_all();
  }
}
