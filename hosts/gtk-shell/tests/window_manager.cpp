#include "../DirectModules.hpp"
#include <nv/gtk/window_manager.hpp>
#include "nv_host_modules.generated.h"

#include <nv/app_scene/linux/shell_core.h>
#include <nv/os_modules/app_scene_wm_wiring.hpp>
#if NV_MOD_IMAGE
#include <nv/host/testing/scripted_app.hpp>
#include <nv/image/source.hpp>
#endif

#include <cmath>
#include <cstdlib>
#include <iostream>
#include <string>
#include <vector>

#define NV_GTK_WM_CHECK(expr)                                                                     \
  do {                                                                                             \
    if (!(expr)) {                                                                                 \
      std::cerr << "NV_GTK_WM_CHECK failed at " << __FILE__ << ":" << __LINE__ << ": " #expr "\n"; \
      std::abort();                                                                                \
    }                                                                                              \
  } while (0)

namespace {

struct CapturedAppSceneEvent {
  uint32_t event_id = 0u;
  uint32_t surface_id = 0u;
  uint8_t lifecycle_kind = 0u;
  nv::hybrid::SurfaceBoundsUpdate bounds{};
};

int32_t capture_app_scene_event(void* ctx, NvSurfaceToken, NvHostServiceId service_id,
                                uint32_t event_id, uint32_t, const uint8_t* ptr,
                                size_t len) noexcept {
  if (ctx == nullptr || service_id != NV_MOD_APP_SCENE_SERVICE_ID) return NV_MOD_OK;
  auto* events = static_cast<std::vector<CapturedAppSceneEvent>*>(ctx);
  CapturedAppSceneEvent ev{};
  ev.event_id = event_id;
  if (ptr != nullptr && len >= 5u && event_id == NV_MOD_APP_SCENE_EVENT_SURFACE_LIFECYCLE) {
    nv::host::WireReader r(std::span<const uint8_t>(ptr, len));
    ev.surface_id = r.read_u32();
    ev.lifecycle_kind = r.read_u8();
  } else if (ptr != nullptr && len >= 24u &&
             event_id == NV_MOD_APP_SCENE_EVENT_SURFACE_BOUNDS_CHANGED) {
    nv::host::WireReader r(std::span<const uint8_t>(ptr, len));
    (void)ev.bounds.decode_wire(r);
    ev.surface_id = ev.bounds.surfaceId;
  }
  events->push_back(ev);
  return NV_MOD_OK;
}

}  // namespace

void nv_test_gtk_window_manager() {
  nv::gtk::NvGtkWindowManager mgr;
  bool allow_primary = false;
  std::vector<uint32_t> closed_order;
  int all_closed_calls = 0;

  mgr.set_should_close_callback([&](uint32_t sid) { return sid == 1u ? allow_primary : true; });
  mgr.set_on_window_closed_callback([&](uint32_t sid) { closed_order.push_back(sid); });
  mgr.set_on_all_windows_closed_callback([&]() { ++all_closed_calls; });

  auto* h1 = mgr.open_window({.surface_id = 1u, .title = "GTK Primary", .width = 640, .height = 420});
  auto* h2 = mgr.open_window({.surface_id = 2u, .title = "GTK Inspector", .width = 360, .height = 300});
  NV_GTK_WM_CHECK(h1 != nullptr && h2 != nullptr && h1 != h2);
  NV_GTK_WM_CHECK(h1->surface_id() == 1u && h2->surface_id() == 2u);
  NV_GTK_WM_CHECK(h1->session().surface_id() == 1u && h2->session().surface_id() == 2u);
  NV_GTK_WM_CHECK(mgr.window_count() == 2u);
  NV_GTK_WM_CHECK(mgr.focused_surface_id() == 2u);
  NV_GTK_WM_CHECK(mgr.wm().pending_event_count() == 0u);  // M2: drained on every mutation
  NV_GTK_WM_CHECK(mgr.open_window({.surface_id = 1u, .title = "Dup"}) == nullptr);

  NV_GTK_WM_CHECK(mgr.set_title(1u, "GTK Primary Updated"));
  NV_GTK_WM_CHECK(std::string(gtk_window_get_title(mgr.window_for_surface(1u))) == "GTK Primary Updated");
  NV_GTK_WM_CHECK(mgr.set_bounds(1u, 50, 60, 800, 520));
  int w = 0, h = 0;
  gtk_window_get_default_size(mgr.window_for_surface(1u), &w, &h);
  NV_GTK_WM_CHECK(w == 800 && h == 520);
  NV_GTK_WM_CHECK(mgr.spec_for_surface(1u)->x == 50 && mgr.spec_for_surface(1u)->y == 60);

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
  NV_GTK_WM_CHECK(h3 != nullptr && h4 != nullptr);
  NV_GTK_WM_CHECK(mgr.active_modal_blocker(1u) == 3u);
  NV_GTK_WM_CHECK(!mgr.focus_window(1u));
  NV_GTK_WM_CHECK(mgr.focus_window(2u));

  // Vetoed close on primary preserves all 4 windows.
  NV_GTK_WM_CHECK(!mgr.request_close(1u));
  NV_GTK_WM_CHECK(mgr.window_count() == 4u && all_closed_calls == 0);

  // Allowed close on primary cascades 4 -> 3 -> 1, leaving independent window 2 open.
  allow_primary = true;
  NV_GTK_WM_CHECK(mgr.request_close(1u));
  NV_GTK_WM_CHECK(mgr.window_count() == 1u && all_closed_calls == 0);
  NV_GTK_WM_CHECK((closed_order == std::vector<uint32_t>{4u, 3u, 1u}));

  // Closing last window triggers all-closed callback.
  NV_GTK_WM_CHECK(mgr.request_close(2u));
  NV_GTK_WM_CHECK(mgr.window_count() == 0u && all_closed_calls == 1);

  // M4: unmap hibernates and map resumes rendering ticks cleanly (no permanent tick death).
  nv::gtk::NvGtkWindowManager resident;
  resident.set_host_initializer([](nv::gtk::NvGtkHost& h) {
    nv::host_modules::register_component_plugins(h);
  });
  resident.set_presence(2u /* Accessory */);
  auto* ctrl = resident.open_headless_controller(1u);
  NV_GTK_WM_CHECK(ctrl != nullptr && ctrl->is_hibernated() && resident.visible_window_count() == 0u);
  NV_GTK_WM_CHECK(!resident.should_exit_on_last_window_closed());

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
  NV_GTK_WM_CHECK(fly != nullptr && !fly->is_hibernated());
#if NV_MOD_IMAGE
  nv::host::testing::ScriptedApp fly_app;
  fly_app.w.create(1u);
  fly_app.w.create(2u);
  constexpr std::string_view kPng1x1 =
      "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=";
  fly_app.w.define_resource(10u, nv::image::kImageSrcKind, nv::image::encode_image_url(kPng1x1));
  fly_app.w.set(2u, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_SRC, 10u);
  const uint32_t fly_kids[] = {2u};
  fly_app.w.set_children(1u, fly_kids);
  NV_GTK_WM_CHECK(fly->attach_interface(&nv::host::testing::ScriptedApp::get_interface));
  auto* fly_img = dynamic_cast<const nv::image_gtk::GtkImageComponent*>(
      fly->components().find_native_by_key(NV_TABLE_IMAGE_KEY));
  NV_GTK_WM_CHECK(fly_img != nullptr && fly_img->cache().size() == 1u);
#endif
  NV_GTK_WM_CHECK(gtk_window_get_decorated(resident.window_for_surface(2u)) == FALSE);
  NV_GTK_WM_CHECK(resident.measure_and_resize_flyout(2u, NvWmRect{0.0f, 0.0f, 1920.0f, 1080.0f}));
  // Real map / unmap (an OS hide), not synthetic signal emissions: emitting "unmap" on a window
  // without a surface runs GTK's default handler on a null surface (a Gdk-CRITICAL).
  GtkWindow* fly_window = resident.window_for_surface(2u);
  GtkWidget* fly_win = GTK_WIDGET(fly_window);
  const auto set_visible = [fly_window, fly_win](bool visible) {
    if (visible) {
      gtk_widget_set_visible(fly_win, TRUE);
    } else {
      nv::gtk::hide_toplevel(fly_window);
    }
    while (g_main_context_iteration(nullptr, FALSE)) {}  // let the backend settle the surface
  };
  set_visible(true);
  NV_GTK_WM_CHECK(gtk_widget_get_mapped(fly_win) && !fly->is_hibernated());
  set_visible(false);
  NV_GTK_WM_CHECK(fly->is_hibernated());
  set_visible(true);
  NV_GTK_WM_CHECK(!fly->is_hibernated());
  NV_GTK_WM_CHECK(resident.hibernate_window(2u) && fly->is_hibernated() && resident.visible_window_count() == 0u);
#if NV_MOD_IMAGE
  NV_GTK_WM_CHECK(fly_img->cache().size() == 0u);
#endif
  NV_GTK_WM_CHECK(resident.show_window(2u) && !fly->is_hibernated() && resident.visible_window_count() == 1u);
  resident.close_all();

  // M4: gtk4-layer-shell EDGE_BOTTOM monitor-relative margins on secondary monitor.
  {
    const auto m = nv::app_scene::GtkAppSceneHost::compute_layer_shell_margins(
        nv::hybrid::ScreenRect{2100.0f, 600.0f, 300.0f, 400.0f},
        1920, 0, 1920, 1080, nv::hybrid::FlyoutEdge::Top);
    NV_GTK_WM_CHECK(m.left == 180 && m.vertical_edge == 3 && m.vertical_margin == 80);
    const auto m_top = nv::app_scene::GtkAppSceneHost::compute_layer_shell_margins(
        nv::hybrid::ScreenRect{2100.0f, 50.0f, 300.0f, 400.0f},
        1920, 0, 1920, 1080, nv::hybrid::FlyoutEdge::Bottom);
    NV_GTK_WM_CHECK(m_top.left == 180 && m_top.vertical_edge == 2 && m_top.vertical_margin == 50);
  }

  // m4: Linux numeric badge parser clamps >999999 without mid-string truncation and rejects alpha.
  {
    int64_t val = 0;
    const std::string big = "10000009";
    NV_GTK_WM_CHECK(nv_as_linux_parse_badge_count(
        reinterpret_cast<const uint8_t*>(big.data()), big.size(), &val) == 1u);
    NV_GTK_WM_CHECK(val == 999999);
    const std::string mixed = "1000000a";
    NV_GTK_WM_CHECK(nv_as_linux_parse_badge_count(
        reinterpret_cast<const uint8_t*>(mixed.data()), mixed.size(), &val) == 0u);
    const std::string ok = "42";
    NV_GTK_WM_CHECK(nv_as_linux_parse_badge_count(
        reinterpret_cast<const uint8_t*>(ok.data()), ok.size(), &val) == 1u && val == 42);
  }

  // M4: GtkAppSceneHost is the single g_application_hold owner and honors presence set before
  // `set_application(app)`!
  {
    GtkApplication* gapp = gtk_application_new(
        "io.github.nativeview.GtkShellHoldTest", G_APPLICATION_NON_UNIQUE);
    g_application_register(G_APPLICATION(gapp), nullptr, nullptr);
    nv::app_scene::GtkAppSceneHost host;
    const NvSurfaceToken tok{1u, 1u};
    host.setAppPresence(tok, nv::hybrid::AppPresence::Accessory);
    NV_GTK_WM_CHECK(!host.holds_application());  // no GtkApplication yet
    host.set_application(gapp);
    NV_GTK_WM_CHECK(host.holds_application());  // hold applied retroactively!
    host.setAppPresence(tok, nv::hybrid::AppPresence::Standard);
    NV_GTK_WM_CHECK(!host.holds_application());
    host.set_application(nullptr);
    g_object_unref(gapp);
  }

  // M1, M2, M8: Unified GtkAppSceneHost + NvGtkWindowManager toggleSurface, ToggleDebounce,
  // DismissedOutside ordering, duplicate-dismiss guard, and OS close-veto (`CloseRequested`).
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  nv::gtk::NvGtkDirectModules mods;
  NV_GTK_WM_CHECK(mods.register_all(api));
  NV_GTK_WM_CHECK(api->get_host_ops(NV_MOD_APP_SCENE_SERVICE_ID, NV_MOD_APP_SCENE_SCHEMA_HASH,
                                     sizeof(NvModAppSceneHostOps)) != nullptr);
  std::vector<CapturedAppSceneEvent> events;
  mods.app_scene().set_event_sink(NvDirectEventSink{&events, &capture_app_scene_event});
  mods.app_scene().set_target_surface(NvSurfaceToken{1u, 1u});

  nv::gtk::NvGtkWindowManager bound_wm;
  mods.app_scene().bind_window_manager(&bound_wm.wm(), &bound_wm.toggle_debounce());
  nv::app_scene::SceneHostCallbacks cbs{};
  cbs.on_realize_surface = [&](uint32_t sid, const nv::hybrid::SurfaceOpenSpec& spec,
                               const nv::hybrid::ScreenRect& b) {
    const auto p = nv::app_scene::to_shell_params(sid, spec, b, "GTK");
    auto gs = nv::app_scene::convert_shell_params<nv::gtk::GtkWindowSpec>(
        p, [](const std::string& t) { return t; });
    (void)bound_wm.open_window(gs, nullptr, false, /*sync_wm=*/false);
  };
  cbs.on_show_surface = [&](uint32_t sid, const nv::hybrid::ScreenRect& b) {
    (void)bound_wm.show_window(sid, NvWmRect{b.x, b.y, b.width, b.height}, /*sync_wm=*/false);
  };
  cbs.on_hibernate_surface = [&](uint32_t sid) { (void)bound_wm.hibernate_window(sid, false); };
  cbs.on_close_surface = [&](uint32_t sid) { bound_wm.teardown_managed_surface(sid); };
  cbs.on_set_bounds = [&](uint32_t sid, const nv::hybrid::ScreenRect& b) {
    (void)bound_wm.set_bounds(sid, static_cast<int>(std::lround(b.x)),
                              static_cast<int>(std::lround(b.y)),
                              std::max(1, static_cast<int>(std::lround(b.width))),
                              std::max(1, static_cast<int>(std::lround(b.height))), false);
  };
  mods.app_scene().set_callbacks(std::move(cbs));
  bound_wm.set_os_close_handler([&](uint32_t sid) {
    return mods.app_scene().handle_os_close_request(sid);
  });

  const NvSurfaceToken tok{1u, 1u};
  const auto caps = mods.app_scene().capabilities(tok);
  NV_GTK_WM_CHECK(caps.supportsMultiSurface && caps.supportsAccessoryMode && caps.supportsAnchoredFlyout);
  NV_GTK_WM_CHECK(!mods.app_scene().listDisplays(tok).empty());
  mods.app_scene().setAppPresence(tok, nv::hybrid::AppPresence::Adaptive);
  NV_GTK_WM_CHECK(!mods.app_scene().should_exit_on_last_window_closed());

  // Toggle hibernated flyout + debounce suppression + duplicate-dismiss guard.
  mods.app_scene().set_clock_override_ns(1'000'000'000ull);
  nv::hybrid::SurfaceOpenSpec fly_spec{};
  fly_spec.surfaceKey = "popover";
  fly_spec.singleton = true;
  fly_spec.role = nv::hybrid::SurfaceRole::AnchoredFlyout;
  fly_spec.initialBounds = nv::hybrid::ScreenRect{0.0f, 0.0f, 280.0f, 320.0f};
  fly_spec.anchorKind = nv::hybrid::FlyoutAnchorKind::StatusItem;
  fly_spec.anchorId = 1u;
  fly_spec.anchorRect = nv::hybrid::ScreenRect{100.0f, 0.0f, 24.0f, 24.0f};
  fly_spec.chrome = nv::hybrid::FlyoutChrome::FloatingPanel;
  fly_spec.sizing = nv::hybrid::FlyoutSizing::Fixed;
  fly_spec.dismiss = nv::hybrid::DismissPolicy::Transient;
  fly_spec.hibernateOnDismiss = true;
  const auto fid = mods.app_scene().toggleSurface(tok, fly_spec);
  NV_GTK_WM_CHECK(fid.has_value() && bound_wm.window_count() == 1u);
  NV_GTK_WM_CHECK(mods.app_scene().pending_wm_event_count() == 0u);

  events.clear();
  mods.app_scene().notify_flyout_dismissed(*fid, nv::hybrid::SurfaceLifecycleKind::DismissedOutside,
                                           std::nullopt, 1'000'000'000ull);
  // Second dismiss on already-hibernated flyout must emit zero duplicate events!
  const size_t after_first_dismiss = events.size();
  mods.app_scene().notify_flyout_dismissed(*fid, nv::hybrid::SurfaceLifecycleKind::DismissedOutside,
                                           std::nullopt, 1'010'000'000ull);
  NV_GTK_WM_CHECK(events.size() == after_first_dismiss);
  NV_GTK_WM_CHECK(!events.empty() &&
                   events[0].lifecycle_kind ==
                       static_cast<uint8_t>(nv::hybrid::SurfaceLifecycleKind::DismissedOutside));

  // Toggle within 200ms debounce window is suppressed; after 250ms reopens the same singleton ID.
  mods.app_scene().set_clock_override_ns(1'050'000'000ull);
  NV_GTK_WM_CHECK(!mods.app_scene().toggleSurface(tok, fly_spec).has_value());
  mods.app_scene().set_clock_override_ns(1'250'000'000ull);
  const auto reopened = mods.app_scene().toggleSurface(tok, fly_spec);
  NV_GTK_WM_CHECK(reopened.has_value() && *reopened == *fid);

  // Non-hibernated secondary window honors OS close-veto (`CloseRequested` -> `respondCloseRequest`).
  nv::hybrid::SurfaceOpenSpec win_spec{};
  win_spec.surfaceKey = "settings";
  win_spec.role = nv::hybrid::SurfaceRole::Secondary;
  win_spec.title = "Settings";
  win_spec.initialBounds = nv::hybrid::ScreenRect{40.0f, 40.0f, 400.0f, 300.0f};
  const uint32_t sid = mods.app_scene().openSurface(tok, win_spec);
  NV_GTK_WM_CHECK(bound_wm.window_for_surface(sid) != nullptr);
  events.clear();
  NV_GTK_WM_CHECK(!bound_wm.request_close(sid));  // vetoed until app responds!
  NV_GTK_WM_CHECK(bound_wm.window_for_surface(sid) != nullptr);
  NV_GTK_WM_CHECK(!events.empty() &&
                   events.back().lifecycle_kind ==
                       static_cast<uint8_t>(nv::hybrid::SurfaceLifecycleKind::CloseRequested));
  mods.app_scene().respondCloseRequest(tok, sid, true);
  NV_GTK_WM_CHECK(bound_wm.window_for_surface(sid) == nullptr);
  NV_GTK_WM_CHECK(mods.app_scene().pending_wm_event_count() == 0u);

  mods.app_scene().set_callbacks({});
  bound_wm.close_all();
  mods.app_scene().bind_window_manager(nullptr, nullptr);
  mods.unregister_all();

  // Verify shared `wire_snake_wm_to_app_scene` + `GtkFlyoutHooks` wiring end-to-end.
  {
    nv::gtk::NvGtkDirectModules wired_mods;
    NV_GTK_WM_CHECK(wired_mods.register_all(api));
    nv::gtk::NvGtkWindowManager wired_wm;
    int configure_calls = 0;
    int reposition_calls = 0;
    uint32_t detached_sid = 0u;
    wired_wm.set_flyout_hooks(nv::gtk::GtkFlyoutHooks{
        .configure_flyout = [&](GtkWindow* win, NvWmRect r, uint8_t) {
          if (win != nullptr && r.width > 0.0f) ++configure_calls;
          return true;
        },
        .update_flyout_position = [&](GtkWindow* win, NvWmRect r, uint8_t) {
          if (win != nullptr && r.width > 0.0f) ++reposition_calls;
          return true;
        },
    });
    nv::os_modules::wire_snake_wm_to_app_scene(
        wired_mods.app_scene(), wired_mods.desktop_menu(), wired_wm,
        []() {},
        [&](uint32_t sid, const nv::hybrid::SurfaceOpenSpec& spec, const nv::hybrid::ScreenRect& b) {
          const auto p = nv::app_scene::to_shell_params(sid, spec, b, "GTK Wired");
          auto gs = nv::app_scene::convert_shell_params<nv::gtk::GtkWindowSpec>(
              p, [](const std::string& t) { return t; });
          gs.preferred_edge = p.preferred_edge;
          (void)wired_wm.open_window(gs, nullptr, false, /*sync_wm=*/false);
        },
        [&](uint32_t sid) { detached_sid = sid; });
    nv::hybrid::SurfaceOpenSpec fspec{};
    fspec.surfaceKey = "wired-flyout";
    fspec.role = nv::hybrid::SurfaceRole::AnchoredFlyout;
    fspec.initialBounds = nv::hybrid::ScreenRect{10.0f, 20.0f, 220.0f, 180.0f};
    fspec.anchorKind = nv::hybrid::FlyoutAnchorKind::ScreenRect;
    fspec.anchorRect = nv::hybrid::ScreenRect{100.0f, 0.0f, 24.0f, 24.0f};
    fspec.chrome = nv::hybrid::FlyoutChrome::FloatingPanel;
    fspec.sizing = nv::hybrid::FlyoutSizing::Fixed;
    fspec.dismiss = nv::hybrid::DismissPolicy::Transient;
    const uint32_t fsid = wired_mods.app_scene().openSurface(tok, fspec);
    NV_GTK_WM_CHECK(fsid != 0u && configure_calls == 1);
    NV_GTK_WM_CHECK(wired_wm.set_bounds(fsid, 30, 40, 260, 200));
    NV_GTK_WM_CHECK(reposition_calls == 1);
    wired_mods.app_scene().closeSurface(tok, fsid, true);
    NV_GTK_WM_CHECK(detached_sid == fsid);
    wired_mods.app_scene().set_callbacks({});
    wired_wm.close_all();
    wired_mods.app_scene().bind_window_manager(nullptr, nullptr);
    wired_mods.unregister_all();
  }
}
