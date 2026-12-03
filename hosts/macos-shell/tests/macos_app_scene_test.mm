#import <AppKit/AppKit.h>
#import "NveAppleComponentHost.h"
#import "NveAppleSceneNodes.h"
#import "NveMacOsModules.h"
#import "NveMacWindowManager.h"
#import "RCTNveMacComponentView.h"

#include "NveAppleDemoApp.hpp"

#include <nve/host/runtime_session.hpp>

#include <cmath>
#include <cstdint>
#include <cstdlib>
#include <iostream>
#include <string>
#include <vector>

#define NVE_CHECK(expr)                                                                         \
  do {                                                                                          \
    if (!(expr)) {                                                                              \
      std::cerr << "NVE_CHECK failed at " << __FILE__ << ":" << __LINE__ << ": " #expr << "\n"; \
      std::abort();                                                                             \
    }                                                                                           \
  } while (0)

namespace {

struct CapturedDirectEvent {
  uint32_t service_id = 0u;
  uint32_t event_id = 0u;
  std::vector<uint8_t> payload;
};

int32_t capture_direct_event(void *ctx, NveSurfaceToken, uint32_t service_id, uint32_t event_id,
                             uint32_t, const uint8_t *ptr, size_t len) {
  auto *out = static_cast<std::vector<CapturedDirectEvent> *>(ctx);
  if (out == nullptr) return NVE_MOD_INVALID_ARG;
  CapturedDirectEvent ev;
  ev.service_id = service_id;
  ev.event_id = event_id;
  if (ptr != nullptr && len > 0u) ev.payload.assign(ptr, ptr + len);
  out->push_back(std::move(ev));
  return NVE_MOD_OK;
}

// Minimal app interface that also exports `NVE_IFACE_LAYOUT = 2` (`measure` / `hit_test`)
// so we verify the live `measure_surface` + `onIntrinsicSizeInvalidated` flyout path.
struct IntrinsicLayoutApp {
  static inline float g_width = 280.0f;
  static inline float g_height = 190.0f;

  static NveIntrinsicSize measure(NveAppHandle, NveSizeConstraints c) {
    const float w = (c.max_w > 0.0f && std::isfinite(c.max_w)) ? std::fmin(g_width, c.max_w) : g_width;
    const float h = (c.max_h > 0.0f && std::isfinite(c.max_h)) ? std::fmin(g_height, c.max_h) : g_height;
    return NveIntrinsicSize{w, h};
  }

  static uint8_t hit_test(NveAppHandle, float, float, uint8_t) { return 1u; }

  static const void *get_interface(uint32_t interface_id) {
    if (interface_id == NVE_IFACE_LAYOUT) {
      static const NveLayoutApi kLayout = {&measure, &hit_test};
      return &kLayout;
    }
    return nve::apple::DemoApp::get_interface(interface_id);
  }
};

nve::hybrid::SurfaceOpenSpec make_flyout_spec(nve::hybrid::FlyoutChrome chrome,
                                              nve::hybrid::FlyoutAnchorKind anchor_kind,
                                              uint32_t tray_id = 0u) {
  nve::hybrid::SurfaceOpenSpec spec;
  spec.surfaceKey = "popover";
  spec.role = nve::hybrid::SurfaceRole::AnchoredFlyout;
  spec.singleton = true;
  spec.title = "Monitor Popover";
  spec.initialBounds = {0.0f, 0.0f, 300.0f, 220.0f};
  spec.minSize = nve::hybrid::Size2f{200.0f, 120.0f};
  spec.maxSize = nve::hybrid::Size2f{440.0f, 520.0f};
  spec.flags = (1u << 3u);  // ALWAYS_ON_TOP
  spec.material = nve::hybrid::SurfaceMaterial::PopoverVibrancy;
  spec.chrome = chrome;
  spec.dismiss = nve::hybrid::DismissPolicy::Transient;
  spec.hibernateOnDismiss = true;
  spec.followActiveSpace = true;
  spec.sizing = nve::hybrid::FlyoutSizing::Intrinsic;
  spec.anchorKind = anchor_kind;
  spec.anchorId = tray_id;
  spec.anchorRect = nve::hybrid::ScreenRect{420.0f, 24.0f, 28.0f, 22.0f};
  spec.preferredEdge = nve::hybrid::FlyoutEdge::Bottom;
  return spec;
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    const NveSurfaceToken zeroSurface{0u, 0u};

    std::vector<CapturedDirectEvent> events;
    NveDirectEventSink sink{&events, &capture_direct_event};

    nve::macos::DirectOsModules modules(std::nullopt, false);
    const NveRuntimeApi *api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
    NVE_CHECK(api != nullptr);
    NVE_CHECK(modules.registerAll(api));
    modules.appScene().set_event_sink(sink);

    // 1. Capabilities check.
    const auto caps = modules.appScene().capabilities(zeroSurface);
    NVE_CHECK(caps.supportsMultiSurface);
    NVE_CHECK(caps.supportsAccessoryMode);
    NVE_CHECK(caps.supportsAnchoredFlyout);
    NVE_CHECK(caps.supportsStatusItemAnchor);
    NVE_CHECK(caps.supportsGlobalPositioning);
    NVE_CHECK(caps.supportsSheet);
    NVE_CHECK(caps.supportsBackdropMaterial);
    NVE_CHECK(caps.supportsAppBadge);

    // 2. 0-window accessory/adaptive boot (Headless controller surface 1).
    NVE_CHECK(modules.appScene().register_initial_surface(
        1u, "controller", NVE_WM_PRES_HEADLESS, nve::hybrid::AppPresence::Adaptive));
    NVE_CHECK(modules.appScene().open_surface_count() == 1u);
    NVE_CHECK(modules.appScene().visible_surface_count() == 0u);
    NVE_CHECK(!modules.appScene().should_exit_on_last_window_closed());
    NVE_CHECK(modules.appScene().activation_policy() ==
              static_cast<uint8_t>(NSApplicationActivationPolicyAccessory));

    // 3. Adaptive activationPolicy promotion on Secondary open & demotion on close.
    nve::hybrid::SurfaceOpenSpec settings;
    settings.surfaceKey = "settings";
    settings.role = nve::hybrid::SurfaceRole::Secondary;
    settings.singleton = true;
    settings.title = "Settings";
    settings.initialBounds = {120.0f, 120.0f, 420.0f, 300.0f};
    const uint32_t settingsId = modules.appScene().openSurface(zeroSurface, settings);
    NVE_CHECK(settingsId >= 2u);
    NVE_CHECK(modules.appScene().activation_policy() ==
              static_cast<uint8_t>(NSApplicationActivationPolicyRegular));
    modules.appScene().closeSurface(zeroSurface, settingsId, true);
    NVE_CHECK(modules.appScene().activation_policy() ==
              static_cast<uint8_t>(NSApplicationActivationPolicyAccessory));

    // 4. Dock tile badge set & clear.
    modules.appScene().setAppBadge(zeroSurface, std::string("7"));
    NVE_CHECK(modules.appScene().badge_label() == std::optional<std::string>("7"));
    modules.appScene().setAppBadge(zeroSurface, std::nullopt);
    NVE_CHECK(!modules.appScene().badge_label().has_value());

    // 5. listDisplays (top-left logical coords) + retained displays_changed event.
    const auto displays = modules.appScene().listDisplays(zeroSurface);
    for (const auto &d : displays) {
      NVE_CHECK(d.boundsWidth > 0.0f && d.boundsHeight > 0.0f);
      NVE_CHECK(d.scaleFactor >= 1.0f);
    }
    events.clear();
    modules.appScene().notify_screen_parameters_changed_for_test();
    bool sawDisplaysChanged = false;
    for (const auto &ev : events) {
      if (ev.service_id == NVE_MOD_APP_SCENE_SERVICE_ID &&
          ev.event_id == NVE_MOD_APP_SCENE_EVENT_DISPLAYS_CHANGED) {
        sawDisplaysChanged = true;
      }
    }
    NVE_CHECK(sawDisplaysChanged);

    // 6. Real end-to-end delegate wiring between AppleAppSceneHost and NveMacWindowManager (B10, M8).
    NveMacWindowManager *wm = [[NveMacWindowManager alloc] initWithAppScene:&modules.appScene()];
    NVE_CHECK([wm openHeadlessSurfaceId:1u]);
    NVE_CHECK(![wm shouldExitOnLastWindowClosed]);

    nve::app_scene::HostDelegate del;
    del.resolve_status_item = [&modules](uint32_t tray_id) {
      return modules.resolveStatusItemAnchor(tray_id);
    };
    del.on_open_surface = [wm, &modules](uint32_t sid, const nve::hybrid::SurfaceOpenSpec &spec,
                                         const nve::hybrid::ScreenRect &bounds, void *nsStatusItem) {
      if (spec.role == nve::hybrid::SurfaceRole::AnchoredFlyout) {
        (void)[wm openFlyoutWithSurfaceId:sid
                             rawAppleCore:modules.appScene().raw_apple_core()
                                     spec:spec
                                   bounds:bounds
                               statusItem:nsStatusItem
                                  present:YES];
      } else {
        NSString *title = [NSString stringWithUTF8String:spec.title.c_str()] ?: @"Window";
        const auto cocoa = nve::app_scene::AppleFlyoutWindow::top_left_to_cocoa_frame(bounds);
        (void)[wm openWindowWithSurfaceId:sid
                                    title:title
                                    frame:NSMakeRect(cocoa.x, cocoa.y, cocoa.width, cocoa.height)
                                  present:NO];
      }
    };
    del.on_show_surface = [wm](uint32_t sid, const nve::hybrid::SurfaceOpenSpec &spec,
                               const nve::hybrid::ScreenRect &bounds, void *nsStatusItem) {
      if (spec.role == nve::hybrid::SurfaceRole::AnchoredFlyout) {
        (void)[wm showFlyoutSurfaceId:sid
                               bounds:bounds
                           statusItem:nsStatusItem
                        preferredEdge:static_cast<uint8_t>(spec.preferredEdge)];
      } else {
        (void)[wm focusWindowWithSurfaceId:sid];
      }
    };
    del.on_hibernate_surface = [wm](uint32_t sid) { (void)[wm hibernateSurfaceId:sid]; };
    del.on_close_surfaces = [wm](const std::vector<uint32_t> &ids) { [wm teardownSurfaceIds:ids]; };
    modules.appScene().set_delegate(std::move(del));

    // Real NSStatusItem in desktopMenu so status-item anchor & ignored window are real AppKit objects.
    nve::hybrid::TrayIconSpec traySpec;
    traySpec.trayId = 1u;
    traySpec.title = "CPU";
    traySpec.tooltip = "Monitor";
    traySpec.accessibleLabel = "Monitor";
    traySpec.visible = true;
    traySpec.menuOnLeftClick = false;
    modules.desktopMenu().setTrayIcon(zeroSurface, traySpec);
    void *statusItem = modules.desktopMenu().tray_item_handle(1u);
    void *statusButtonWin = nve::app_scene::AppleFlyoutWindow::status_item_button_window(statusItem);

    const auto flyoutSpec =
        make_flyout_spec(nve::hybrid::FlyoutChrome::FloatingPanel, nve::hybrid::FlyoutAnchorKind::StatusItem, 1u);
    modules.appScene().set_synthetic_clock_ns(1'000'000'000ULL);
    const auto openedFlyoutId = modules.appScene().toggleSurface(zeroSurface, flyoutSpec);
    NVE_CHECK(openedFlyoutId.has_value());
    const uint32_t flyoutId = *openedFlyoutId;

    RCTNveMacComponentView *flyoutView = [wm componentViewForSurfaceId:flyoutId];
    NVE_CHECK(flyoutView != nil);
    auto *flyoutWin = [wm flyoutForSurfaceId:flyoutId];
    NVE_CHECK(flyoutWin != nullptr && flyoutWin->valid());

    NSWindow *panel = (__bridge NSWindow *)flyoutWin->nswindow();
    NVE_CHECK(panel != nil);
    NVE_CHECK((panel.styleMask & NSWindowStyleMaskNonactivatingPanel) != 0);
    NVE_CHECK(panel.canBecomeKeyWindow);
    NVE_CHECK(!panel.canBecomeMainWindow);
    NVE_CHECK(panel.level == NSPopUpMenuWindowLevel);
    NSVisualEffectView *vfx = (__bridge NSVisualEffectView *)flyoutWin->visual_effect_view();
    NVE_CHECK(vfx != nil);
    NVE_CHECK(vfx.material == NSVisualEffectMaterialPopover);

    // Attach shared AppModule implementing NVE_IFACE_LAYOUT -> verify exact 280x190 + invalidation!
    auto sharedMod = nve::host::AppModule::from_interface(api, &IntrinsicLayoutApp::get_interface);
    NVE_CHECK(sharedMod.has_value());
    NveAppleComponentHost *flyoutHost = [NveAppleComponentHost hostForRootView:flyoutView];
    NVE_CHECK(flyoutHost != nil);
    NSError *attachErr = nil;
    NVE_CHECK([flyoutHost attachModule:sharedMod->handle()
                             surfaceId:flyoutId
                            surfaceKey:@"popover"
                          initialProps:nil
                                 error:&attachErr]);
    CGSize measured = CGSizeZero;
    NVE_CHECK([flyoutHost measureSurfaceWithMaxWidth:440.0f maxHeight:520.0f outSize:&measured]);
    NVE_CHECK(std::fabs(measured.width - 280.0) < 1.0 && std::fabs(measured.height - 190.0) < 1.0);

    __block int invalidationCount = 0;
    flyoutHost.onIntrinsicSizeInvalidated = ^{
      ++invalidationCount;
    };
    [flyoutView simulatePressOnNodeId:nve::apple::DemoApp::kButton atPoint:NSMakePoint(4, 4)];
    [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
    NVE_CHECK(invalidationCount >= 1);

    // Outside-click ignoring status-item button window.
    NVE_CHECK(flyoutWin->is_visible());
    if (statusButtonWin != nullptr) {
      NVE_CHECK(!flyoutWin->simulate_outside_click_for_test(0.0f, 0.0f, statusButtonWin));
      NVE_CHECK(flyoutWin->is_visible());
    }

    // M2: Unrelated outside click at (10, 500) dismisses WITHOUT arming ToggleDebounce!
    NVE_CHECK(flyoutWin->simulate_outside_click_for_test(10.0f, 500.0f, nullptr));
    NVE_CHECK(!flyoutWin->is_visible());
    modules.appScene().set_synthetic_clock_ns(1'050'000'000ULL);
    const auto immediateReopen = modules.appScene().toggleSurface(zeroSurface, flyoutSpec);
    NVE_CHECK(immediateReopen.has_value() && *immediateReopen == flyoutId);
    NVE_CHECK(flyoutWin->is_visible());

    // M2: Outside click INSIDE the anchor rect (or resign-key) arms ToggleDebounce -> suppresses within 200ms!
    modules.appScene().set_synthetic_clock_ns(2'000'000'000ULL);
    NVE_CHECK(flyoutWin->simulate_resign_key_for_test());
    NVE_CHECK(!flyoutWin->is_visible());
    modules.appScene().set_synthetic_clock_ns(2'050'000'000ULL);
    NVE_CHECK(!modules.appScene().toggleSurface(zeroSurface, flyoutSpec).has_value());
    modules.appScene().set_synthetic_clock_ns(2'250'000'000ULL);
    const auto reopenedId = modules.appScene().toggleSurface(zeroSurface, flyoutSpec);
    NVE_CHECK(reopenedId.has_value() && *reopenedId == flyoutId);
    NVE_CHECK(flyoutWin->is_visible());

    // M1: Escape dismissal hibernates via delegate and does NOT arm debounce.
    modules.appScene().set_synthetic_clock_ns(3'000'000'000ULL);
    modules.appScene().handle_transient_dismiss(flyoutId, true);
    NVE_CHECK(!flyoutWin->is_visible());
    NVE_CHECK(wm.visibleWindowCount == 0u);
    modules.appScene().set_synthetic_clock_ns(3'020'000'000ULL);
    const auto escReopen = modules.appScene().toggleSurface(zeroSurface, flyoutSpec);
    NVE_CHECK(escReopen.has_value() && *escReopen == flyoutId);
    modules.appScene().handle_transient_dismiss(flyoutId, true);

    // M1: OS windowShouldClose: emits CloseRequested -> veto keeps open -> allow closes via delegate!
    nve::hybrid::SurfaceOpenSpec vetoSpec;
    vetoSpec.surfaceKey = "veto_win";
    vetoSpec.role = nve::hybrid::SurfaceRole::Secondary;
    vetoSpec.title = "Vetoable";
    vetoSpec.initialBounds = {100.0f, 100.0f, 360.0f, 240.0f};
    const uint32_t vetoId = modules.appScene().openSurface(zeroSurface, vetoSpec);
    NSWindow *vetoWin = [wm windowForSurfaceId:vetoId];
    NVE_CHECK(vetoWin != nil);
    events.clear();
    NVE_CHECK(![wm windowShouldClose:vetoWin]);
    NVE_CHECK([wm windowForSurfaceId:vetoId] != nil);
    bool sawCloseRequested = false;
    for (const auto &ev : events) {
      if (ev.service_id == NVE_MOD_APP_SCENE_SERVICE_ID &&
          ev.event_id == NVE_MOD_APP_SCENE_EVENT_SURFACE_LIFECYCLE) {
        sawCloseRequested = true;
      }
    }
    NVE_CHECK(sawCloseRequested);
    modules.appScene().respondCloseRequest(zeroSurface, vetoId, false);
    NVE_CHECK([wm windowForSurfaceId:vetoId] != nil);
    NVE_CHECK(![wm windowShouldClose:vetoWin]);
    modules.appScene().respondCloseRequest(zeroSurface, vetoId, true);
    NVE_CHECK([wm windowForSurfaceId:vetoId] == nil);

    // 7. M3: AttachedPopover (NSPopover) anchored to a real parent NSView* (SurfaceRect) without crash.
    nve::hybrid::SurfaceOpenSpec parentSpec;
    parentSpec.surfaceKey = "popover_parent";
    parentSpec.role = nve::hybrid::SurfaceRole::Secondary;
    parentSpec.title = "Parent";
    parentSpec.initialBounds = {120.0f, 120.0f, 400.0f, 300.0f};
    const uint32_t parentId = modules.appScene().openSurface(zeroSurface, parentSpec);
    NVE_CHECK([wm componentViewForSurfaceId:parentId] != nil);

    auto popSpec =
        make_flyout_spec(nve::hybrid::FlyoutChrome::AttachedPopover, nve::hybrid::FlyoutAnchorKind::SurfaceRect);
    popSpec.surfaceKey = "attached_pop";
    popSpec.parentSurfaceId = parentId;
    popSpec.anchorRect = nve::hybrid::ScreenRect{20.0f, 20.0f, 60.0f, 24.0f};
    const uint32_t popId = modules.appScene().openSurface(zeroSurface, popSpec);
    auto *popWin = [wm flyoutForSurfaceId:popId];
    NVE_CHECK(popWin != nullptr && popWin->nspopover() != nullptr);

    // Clean teardown order: windows -> module -> tray -> OS modules.
    [wm closeAllWindows];
    sharedMod.reset();
    modules.desktopMenu().removeTrayIcon(zeroSurface, 1u);
    modules.appScene().setAppPresence(zeroSurface, nve::hybrid::AppPresence::Standard);
    modules.unregisterAll();

    // 8. Canonical Apple A11yRole precedence: TextInput > Link > Image > Scroll > TextContent.
    {
      const nve::apple::ModuleRows noMods{};
      for (uint32_t mask = 0u; mask < 32u; ++mask) {
        nve::host::NodeData n;
        n.has_text_input = (mask & 1u) != 0u;
        n.has_link = (mask & 2u) != 0u;
        n.has_image = (mask & 4u) != 0u;
        n.has_scroll = (mask & 8u) != 0u;
        n.has_text = (mask & 16u) != 0u;
        n.text_style.font_size = 14.0f;
        if (n.has_image) n.kind = nve::host::NodeKind::Image;
        else if (n.has_text_input) n.kind = nve::host::NodeKind::TextInput;
        else if (n.has_text) n.kind = nve::host::NodeKind::Text;
        else if (n.has_scroll) n.kind = nve::host::NodeKind::Scroll;
        else if (n.has_link) n.kind = nve::host::NodeKind::Link;
        const nve::apple::NodeView v = nve::apple::node_view(n, noMods);
        nve::apple::A11yRole expected = nve::apple::A11yRole::Group;
        if (n.has_text_input) expected = nve::apple::A11yRole::TextBox;
        else if (n.has_link) expected = nve::apple::A11yRole::Link;
        else if (n.has_image) expected = nve::apple::A11yRole::Image;
        else if (n.has_scroll) expected = nve::apple::A11yRole::ScrollArea;
        else if (n.has_text) expected = nve::apple::A11yRole::Text;
        NVE_CHECK(v.semantics.role == expected);
      }
    }

    std::cout << "nve_macos_app_scene_test passed\n";
  }
  return 0;
}
