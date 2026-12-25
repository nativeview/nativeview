#import "Screenshot.h"
#import "Modules.h"

#import <AppKit/AppKit.h>
#import <dispatch/dispatch.h>
#import <nv/apple/component_host.h>
#import <nv/apple/offscreen_capture.h>
#import <nv/apple/text_layout.h>
#import <nv/macos_shell/component_view.h>

#include <nv/apple/demo_app.hpp>
#include <nv/host/runtime_session.hpp>
#include <nv/system_env/theme_helpers_c.h>
#if defined(NV_STATIC_APP) && NV_STATIC_APP
extern "C" const void *nv_get_interface(uint32_t interface_id);
#endif

#include <chrono>
#include <cstdio>
#include <future>
#include <memory>
#include <optional>
#include <string>

namespace nv::macos_shell {

NSMutableDictionary<NSString *, id> *prepare_launch_props_and_transport(
    nv::host::LaunchOptions &opts) {
  if (opts.pair_transport.empty()) {
    if (const char *env = std::getenv("NV_PAIR_TRANSPORT"); env != nullptr && env[0] != '\0') {
      const auto canonical = nv::host::canonical_pair_transport(env);
      if (!canonical.has_value()) {
        std::fprintf(stderr, "error: invalid --pair-transport '%s'\n", env);
        return nil;
      }
      opts.pair_transport.assign(*canonical);
      if (!opts.pair_uri.empty()) {
        const auto rewritten = nv::host::apply_pair_transport(opts.pair_uri, opts.pair_transport);
        if (!rewritten.has_value()) {
          std::fprintf(stderr, "error: invalid --pair URI for NV_PAIR_TRANSPORT='%s'\n", env);
          return nil;
        }
        opts.pair_uri = *rewritten;
      }
    }
  }
  NSMutableDictionary<NSString *, id> *launchProps = [NSMutableDictionary dictionary];
  for (const auto &[k, v] : opts.props) {
    NSString *key = [[NSString alloc] initWithBytes:k.data() length:k.size() encoding:NSUTF8StringEncoding];
    NSString *val = [[NSString alloc] initWithBytes:v.data() length:v.size() encoding:NSUTF8StringEncoding];
    if (key == nil || val == nil) {
      std::fprintf(stderr, "error: --prop requires a UTF-8 key=value\n");
      return nil;
    }
    launchProps[key] = val;
  }
  return launchProps;
}

void apply_launch_appearance(const nv::host::LaunchOptions &opts) {
  NSAppearanceName name = nil;
  if (!opts.theme.empty()) {
    name = (opts.theme == "dark") ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua;
  } else if (const uint8_t env_scheme = nv_sysenv_c_env_color_scheme_override(); env_scheme != 0u) {
    name = env_scheme == 2u ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua;
  }
  if (name != nil) {
    [[NSApplication sharedApplication] setAppearance:[NSAppearance appearanceNamed:name]];
  }
}

int run_headless_screenshot(const nv::host::LaunchOptions &opts,
                            NSDictionary<NSString *, id> *launchProps) {
  uint32_t px_w = 0u;
  uint32_t px_h = 0u;
  if (!nv::host::resolve_screenshot_px(opts.width, opts.height, opts.scale, px_w, px_h)) {
    std::fprintf(stderr, "[nv-macos-shell] screenshot size must be 1..16384 px\n");
    return 2;
  }

  nv::apple::prewarm_text_stack_async();
  const NvRuntimeApi *api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  std::future<std::optional<nv::host::AppModule>> pendingModule;
  if (!opts.dylib_path.empty() && opts.pair_uri.empty()) {
    std::string dylibCopy = opts.dylib_path;
    auto promise = std::make_shared<std::promise<std::optional<nv::host::AppModule>>>();
    pendingModule = promise->get_future();
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
      promise->set_value(nv::host::AppModule::load(api, dylibCopy));
    });
  }

  NSApplication *app = [NSApplication sharedApplication];
  [app setActivationPolicy:NSApplicationActivationPolicyProhibited];
  apply_launch_appearance(opts);

  auto osModules = std::make_unique<nv::macos::DirectOsModules>();
  if (!opts.launch_url.empty()) (void)osModules->linking().handleIncomingUrl(opts.launch_url.c_str());
  (void)osModules->registerAll(api);

  nv::host::AppModule sharedModule;
  if (pendingModule.valid()) {
    if (auto mod = pendingModule.get()) {
      sharedModule = std::move(*mod);
    } else {
      std::fprintf(stderr, "[nv-macos-shell] failed to load dylib '%s'\n", opts.dylib_path.c_str());
      osModules.reset();
      return 1;
    }
  }
#if defined(NV_STATIC_APP) && NV_STATIC_APP
  else if (opts.pair_uri.empty()) {
    if (auto mod = nv::host::AppModule::from_interface(api, &nv_get_interface)) {
      sharedModule = std::move(*mod);
    } else {
      std::fprintf(stderr, "[nv-macos-shell] failed to initialize static app module\n");
      osModules.reset();
      return 1;
    }
  }
#endif

  int rc = 0;
  @autoreleasepool {
    RCTNvMacComponentView *rootView = [[RCTNvMacComponentView alloc]
        initWithFrame:NSMakeRect(0.0, 0.0, static_cast<CGFloat>(opts.width),
                                 static_cast<CGFloat>(opts.height))];
#if defined(NV_MOD_IMAGE) && NV_MOD_IMAGE
    // A one-shot capture has no later frame for embedded image callbacks.
    nv::image::apple::ScopedEmbeddedImageDecode decodeImages;
#endif
    nv::host_modules::register_view_plugins(rootView, osModules->optionalModules());
    NvAppleComponentHost *host = [NvAppleComponentHost hostForRootView:rootView];
    if (host != nil) {
      [host updateSurfaceWidth:static_cast<float>(opts.width)
                        height:static_cast<float>(opts.height)
                   scaleFactor:opts.scale];
    }

    BOOL propsAppliedAtAttach = NO;
    if (!opts.pair_uri.empty()) {
      NSString *uri = [NSString stringWithUTF8String:opts.pair_uri.c_str()] ?: @"";
      NSString *tok = [NSString stringWithUTF8String:opts.pair_token.c_str()] ?: @"";
      NSError *err = nil;
      if (host == nil || ![host connectPairedEndpoint:uri token:tok surfaceId:1u error:&err]) {
        std::fprintf(stderr, "[nv-macos-shell] pairing failed: %s\n",
                     err.localizedDescription.UTF8String ?: "unknown error");
        rc = 1;
      } else {
        const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(2);
        while (host.nodeCount == 0u && std::chrono::steady_clock::now() < deadline) {
          [[NSRunLoop currentRunLoop] runMode:NSDefaultRunLoopMode
                                   beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
          [host renderFrame];
        }
      }
    } else {
      NSString *staticSymbol = nil;
      NvGetInterfaceFn fallbackIface = nullptr;
      if (!sharedModule.valid()) {
#if defined(NV_STATIC_APP_LINKED) && NV_STATIC_APP_LINKED
        staticSymbol = @"nv_get_interface";
#else
        fallbackIface = &nv::apple::DemoApp::get_interface;
#endif
      }
      BOOL propsRejected = NO;
      NSError *err = nil;
      if (!nv::macos::attach_surface_with_props(
              rootView, api, sharedModule.valid() ? sharedModule.handle() : nullptr, 1u, @"main",
              nil, launchProps, staticSymbol, fallbackIface, &propsRejected, &err)) {
        std::fprintf(stderr, "[nv-macos-shell] attaching app failed: %s\n",
                     err.localizedDescription.UTF8String ?: "unknown error");
        rc = 1;
      } else {
        propsAppliedAtAttach = YES;
        if (propsRejected) std::fprintf(stderr, "[nv-macos-shell] app rejected --prop values\n");
      }
    }

    if (rc == 0) {
      if (!propsAppliedAtAttach && launchProps.count > 0 && ![rootView applyPropsDictionary:launchProps]) {
        std::fprintf(stderr, "[nv-macos-shell] dylib rejected --prop values\n");
      }
      if (host != nil) [host renderFrame];
      [[NSRunLoop currentRunLoop] runMode:NSDefaultRunLoopMode
                               beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
      if (host != nil) [host renderFrame];

      std::string capErr;
      if (!nv::apple::capture_view_to_png(rootView, opts.width, opts.height, opts.scale,
                                          opts.screenshot_path, &capErr)) {
        std::fprintf(stderr, "[nv-macos-shell] screenshot '%s' failed: %s\n",
                     opts.screenshot_path.c_str(), capErr.c_str());
        rc = 1;
      } else {
        std::printf("Rendered %ux%u to %s\n", px_w, px_h, opts.screenshot_path.c_str());
      }
    }
    [rootView teardownNvSession];
  }
  sharedModule.reset();
  osModules.reset();
  return rc;
}

std::unique_ptr<nv::host::HotReloadClient> make_hot_reload_client(
    NSString *wsUrl,
    NvMacWindowManager *windowManager,
    uint32_t primarySurfaceId,
    nv::host::AppModule *sharedModule,
    std::optional<nv::host::RuntimeSession> *headlessSession,
    NSDictionary<NSString *, id> *launchProps,
    std::shared_ptr<std::atomic<bool>> alive,
    std::unique_ptr<nv::host::HotReloadClient> *ownerSlot) {
  if (wsUrl.length == 0) return nullptr;
  __weak NvMacWindowManager *weakWm = windowManager;
  NSDictionary<NSString *, id> *propsCopy = [launchProps copy];
  nv::host::HotReloadCallbacks cbs;
  cbs.on_wake = [alive, ownerSlot]() {
    dispatch_async(dispatch_get_main_queue(), ^{
      if (alive && alive->load(std::memory_order_acquire) && ownerSlot != nullptr && *ownerSlot != nullptr) {
        (void)(*ownerSlot)->drain_on_main_thread();
      }
    });
  };
  cbs.apply_tier1 = [weakWm, headlessSession](
                        uint64_t, std::span<const uint8_t> raw) -> nv::host::HotReloadApplyResult {
    NvMacWindowManager *wm = weakWm;
    NSData *data = [NSData dataWithBytes:raw.data() length:raw.size()];
    bool applied = false;
    for (NSNumber *num in [wm activeSurfaceIds]) {
      if (NvAppKitSurfaceView *v = [wm componentViewForSurfaceId:num.unsignedIntValue]) {
        if ([v.nvHost applyHotPatch:data]) applied = true;
      }
    }
    if (headlessSession != nullptr && headlessSession->has_value()) {
      bool ch = false;
      if ((*headlessSession)->apply_hot_patch(raw, &ch) == NV_RUNTIME_OK) {
        (void)(*headlessSession)->tick(0.0f);
        if (ch) applied = true;
      }
    }
    return {true, applied, ""};
  };
  cbs.reload_tier2 = [weakWm, primarySurfaceId, sharedModule, headlessSession, propsCopy](
                         uint64_t, std::string_view path, uint64_t, std::span<const uint8_t> place_remap) -> nv::host::HotReloadApplyResult {
    if (sharedModule == nullptr || !sharedModule->valid()) {
      return {false, false, "no shared app module loaded"};
    }
    if (sharedModule->reload(path, true, place_remap) != NV_RUNTIME_OK) {
      return {false, false, "module reload failed"};
    }
    NvMacWindowManager *wm = weakWm;
    for (NSNumber *num in [wm activeSurfaceIds]) {
      const uint32_t sid = num.unsignedIntValue;
      if (NvAppKitSurfaceView *v = [wm componentViewForSurfaceId:sid]) {
        if (sid == primarySurfaceId && propsCopy.count > 0) (void)[v applyPropsDictionary:propsCopy];
        [v.nvHost renderFrame];
      }
    }
    if (headlessSession != nullptr && headlessSession->has_value()) (void)(*headlessSession)->tick(0.0f);
    return {true, true, ""};
  };
  return std::make_unique<nv::host::HotReloadClient>(
      wsUrl.UTF8String ?: "", "macos", std::move(cbs));
}

}  // namespace nv::macos_shell
