#import "Modules.h"
#import <nv/apple/appkit_surface_view.h>
#import <nv/apple/component_host.h>
#import <nv/apple/value_bridge.h>

#include <nv/host/runtime_session.hpp>
#include <nv/system_env/apple/host.h>

#include <climits>
#include <cmath>
#include <cstring>

extern "C" int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn);

namespace nv::macos {

DirectOsModules::DirectOsModules(std::optional<std::string> clipboard_pasteboard,
                                 bool apply_menu_to_nsapp)
    : clipboard_(std::move(clipboard_pasteboard)),
      desktop_menu_(NvDirectEventSink{nullptr, nullptr}, apply_menu_to_nsapp),
      app_scene_(NvDirectEventSink{nullptr, nullptr}) {
  nv::app_scene::HostDelegate del{};
  del.resolve_status_item = [this](uint32_t tray_id) {
    return resolveStatusItemAnchor(tray_id);
  };
  app_scene_.set_delegate(std::move(del));
}

DirectOsModules::~DirectOsModules() { unregisterAll(); }

std::optional<nv::app_scene::StatusItemAnchor> DirectOsModules::resolveStatusItemAnchor(
    uint32_t tray_id) {
  const auto rect = desktop_menu_.getTrayAnchorRect(NvSurfaceToken{0u, 0u}, tray_id);
  if (!rect.has_value()) return std::nullopt;
  return nv::app_scene::StatusItemAnchor{
      .rect = nv::hybrid::ScreenRect{rect->x, rect->y, rect->width, rect->height},
      .bar_edge = static_cast<uint8_t>(rect->barEdge),
      .display_id = rect->displayId,
      .ns_status_item = desktop_menu_.tray_item_handle(tray_id),
  };
}

bool DirectOsModules::registerAll(const NvRuntimeApi *api) noexcept {
  try {
    if (!api || !api->register_host_ops || !api->unregister_host_ops) return false;
    const NvDirectEventSink sink{nullptr, api->direct_event_emit};
    desktop_menu_.set_event_sink(sink);
    app_scene_.set_event_sink(sink);
    optional_modules_.set_event_sink(sink);
    auto reg_all = [&](auto &...r) {
      return ((r.register_with(api->register_host_ops, api->unregister_host_ops,
                               &nv_runtime_register_wire_bridge) >= 0) && ...);
    };
    const bool ok = reg_all(clipboard_reg_, filesystem_reg_, secure_store_reg_, linking_reg_,
                            system_env_reg_, haptics_reg_, desktop_menu_reg_, app_scene_reg_,
                            optional_modules_);
    if (!ok) { unregisterAll(); return false; }
    linking_.setEventSink(sink);
    system_env_.startObserving(sink);
    optional_modules_.activate_sinks(sink);
    return true;
  } catch (...) { unregisterAll(); return false; }
}

void DirectOsModules::unregisterAll() noexcept {
  try {
    constexpr NvDirectEventSink kNullSink{nullptr, nullptr};
    optional_modules_.unregister();
    linking_.setEventSink(kNullSink);
    system_env_.stopObserving();
    app_scene_.set_event_sink(kNullSink);
    desktop_menu_.set_event_sink(kNullSink);
    auto unreg_all = [](auto &...r) { (r.unregister(), ...); };
    unreg_all(app_scene_reg_, desktop_menu_reg_, haptics_reg_, system_env_reg_, linking_reg_,
              secure_store_reg_, filesystem_reg_, clipboard_reg_);
  } catch (...) {}
}

void attach_splash_window(void *window) noexcept {
#if defined(NV_MOD_SPLASH) && NV_MOD_SPLASH
  nv::splash::apple::attach_window(window);
#else
  (void)window;
#endif
}

void notify_splash_first_frame() noexcept {
#if defined(NV_MOD_SPLASH) && NV_MOD_SPLASH
  nv::splash::apple::notify_first_frame();
#endif
}

static std::optional<int> parse_plist_pos_int(id raw) {
  if (![raw isKindOfClass:[NSNumber class]] || CFGetTypeID((__bridge CFTypeRef)raw) == CFBooleanGetTypeID()) return std::nullopt;
  const double d = [(NSNumber *)raw doubleValue];
  return (std::isfinite(d) && d >= 1.0 && d <= static_cast<double>(INT_MAX)) ? std::optional<int>(static_cast<int>(d)) : std::nullopt;
}

void apply_bundle_defaults(nv::host::LaunchOptions &opts, NSDictionary<NSString *, id> *info,
                           NSString *frameworks_dir, bool is_app_bundle, NSString * __strong *out_title) {
  if (!is_app_bundle) return;
  if (opts.dylib_path.empty() && opts.pair_uri.empty() && frameworks_dir.length > 0) {
    NSString *bundled = [frameworks_dir stringByAppendingPathComponent:@"libnv_app.dylib"];
    BOOL isDir = NO;
    if ([[NSFileManager defaultManager] fileExistsAtPath:bundled isDirectory:&isDir] && !isDir) opts.dylib_path = bundled.UTF8String ?: "";
  }
  if (![info isKindOfClass:[NSDictionary class]]) return;
  auto dict_str = [&](NSString *key) -> NSString * {
    id v = info[key];
    return ([v isKindOfClass:[NSString class]] && ((NSString *)v).length > 0) ? (NSString *)v : nil;
  };
  if (out_title != nullptr) {
    if (NSString *t = dict_str(@"CFBundleDisplayName") ?: dict_str(@"CFBundleName")) *out_title = t;
  }
  if (!opts.has_presence) {
    if (NSString *p = dict_str(@"NvPresence")) {
      if (const uint8_t parsed = p.UTF8String ? nv::host::parse_presence(p.UTF8String) : 0u; parsed != 0u) opts.presence = parsed;
    }
  }
  if (!opts.has_width) if (const auto w = parse_plist_pos_int(info[@"NvWindowWidth"])) opts.width = *w;
  if (!opts.has_height) if (const auto h = parse_plist_pos_int(info[@"NvWindowHeight"])) opts.height = *h;
  const bool hasBundledApp = !opts.dylib_path.empty()
#if (defined(NV_STATIC_APP_LINKED) && NV_STATIC_APP_LINKED) || (defined(NV_STATIC_APP) && NV_STATIC_APP)
                             || true
#endif
      ;
  if (opts.frame0_path.empty() && opts.pair_uri.empty() && opts.screenshot_path.empty() && hasBundledApp) {
    if (NSString *f0 = nv::apple::default_frame0_path(dict_str(@"CFBundleIdentifier"))) opts.frame0_path = f0.UTF8String ?: "";
  }
}

void apply_main_bundle_defaults(nv::host::LaunchOptions &opts, NSString * __strong *out_title) {
  NSBundle *bundle = [NSBundle mainBundle];
  if (bundle == nil) return;
  const bool isAppBundle = [bundle.bundlePath.pathExtension caseInsensitiveCompare:@"app"] == NSOrderedSame;
  apply_bundle_defaults(opts, bundle.infoDictionary, bundle.privateFrameworksPath, isAppBundle, out_title);
}

BOOL appearance_is_dark(NSAppearance *appearance) noexcept {
  NSAppearance *eff = appearance ?: NSApp.effectiveAppearance;
  if (eff == nil) return NO;
  NSAppearanceName best =
      [eff bestMatchFromAppearancesWithNames:@[ NSAppearanceNameAqua, NSAppearanceNameDarkAqua ]];
  return [best isEqualToString:NSAppearanceNameDarkAqua];
}

nv::apple::Frame0Look first_window_look(CGSize size, CGFloat scale, bool dark) noexcept {
  bool rtl = false;
  if (NSApp != nil) {
    rtl = NSApp.userInterfaceLayoutDirection == NSUserInterfaceLayoutDirectionRightToLeft;
  } else {
    NSUserDefaults *defaults = NSUserDefaults.standardUserDefaults;
    NSString *localization = NSBundle.mainBundle.preferredLocalizations.firstObject ?: @"en";
    rtl = ([defaults boolForKey:@"AppleTextDirection"] &&
           [defaults boolForKey:@"NSForceRightToLeftWritingDirection"]) ||
          [NSLocale characterDirectionForLanguage:localization] == NSLocaleLanguageDirectionRightToLeft;
  }
  return {.size = size,
          .scale = scale,
          .text_scale = nv::system_env::apple::text_scale_x1000() / 1000.0,
          .dark = dark,
          .right_to_left = rtl};
}

static NSError *make_runtime_attach_error(const NvRuntimeApi *api, NSString *what, NvRuntimeStatus status) {
  std::string detail;
  if (api != nullptr && api->last_error != nullptr) {
    const size_t needed = api->last_error(nullptr, 0u);
    if (needed > 0u) {
      detail.assign(needed + 1u, '\0');
      (void)api->last_error(reinterpret_cast<uint8_t *>(detail.data()), detail.size());
      const size_t nul = detail.find('\0');
      if (nul != std::string::npos) detail.resize(nul);
    }
  }
  NSString *desc = [NSString stringWithFormat:@"%@: %s", what,
                                              detail.empty() ? "runtime error" : detail.c_str()];
  return [NSError errorWithDomain:@"io.github.nativeview.macos"
                             code:static_cast<NSInteger>(status)
                         userInfo:@{
                           NSLocalizedDescriptionKey : desc,
                           NvAppleRuntimeStatusErrorKey : @(static_cast<NSInteger>(status)),
                         }];
}

BOOL attach_surface_with_props(NvAppKitSurfaceView *root_view,
                               const NvRuntimeApi *api,
                               NvModuleHandle module,
                               uint32_t surface_id,
                               NSString *surface_key,
                               NSData *initial_props,
                               NSDictionary<NSString *, id> *launch_props,
                               NSString *static_symbol,
                               NvGetInterfaceFn fallback_iface,
                               BOOL *out_props_rejected,
                               NSError **out_error) {
  if (out_props_rejected != nullptr) *out_props_rejected = NO;
  NvAppleComponentHost *host = [NvAppleComponentHost hostForRootView:root_view];
  if (host == nil) return NO;
  if (!host.hasReplayedFrame0) [root_view propagateBoundsToNvHost];

  if (launch_props.count > 0u && api != nullptr && host.runtimeHandle != nullptr) {
    NvRuntimeHandle rt = host.runtimeHandle;
    NvRuntimeStatus st = NV_RUNTIME_INVALID_ARG;
    if (module != nullptr && api->attach_module != nullptr) {
      const char *keyUtf8 = surface_key.UTF8String ?: "";
      const NvStrSlice keySlice{reinterpret_cast<const uint8_t *>(keyUtf8), std::strlen(keyUtf8)};
      const NvBufferSlice propsSlice{
          initial_props.length > 0u ? static_cast<const uint8_t *>(initial_props.bytes) : nullptr,
          static_cast<size_t>(initial_props.length)};
      st = static_cast<NvRuntimeStatus>(api->attach_module(rt, module, keySlice, propsSlice));
    } else if (static_symbol.length > 0u && api->load_app_module_symbol != nullptr) {
      NSData *symUtf8 = [static_symbol dataUsingEncoding:NSUTF8StringEncoding];
      if (symUtf8 != nil && symUtf8.length > 0u) {
        const NvStrSlice symSlice{static_cast<const uint8_t *>(symUtf8.bytes), static_cast<size_t>(symUtf8.length)};
        st = static_cast<NvRuntimeStatus>(api->load_app_module_symbol(rt, NvStrSlice{nullptr, 0u}, symSlice, 0u));
      }
    } else if (fallback_iface != nullptr && api->attach_app_interface != nullptr) {
      st = static_cast<NvRuntimeStatus>(api->attach_app_interface(rt, fallback_iface));
    }
    if (st != NV_RUNTIME_OK) {
      if (out_error != nullptr) *out_error = make_runtime_attach_error(api, @"Attaching NV app failed", st);
      return NO;
    }
    nv::apple::ValueArena arena;
    const std::vector<NvMapEntry> entries = nv::apple::map_entries_from_dictionary(launch_props, arena);
    uint32_t changed = 0u;
    const auto propSt = static_cast<NvRuntimeStatus>(
        api->set_props(rt, entries.empty() ? nullptr : entries.data(),
                       static_cast<uint32_t>(entries.size()), &changed));
    if (propSt != NV_RUNTIME_OK && out_props_rejected != nullptr) {
      *out_props_rejected = YES;
    }
    [host adoptExternalSurfaceId:surface_id attached:YES];
    return YES;
  }

  if (module != nullptr) {
    return [host attachModule:module surfaceId:surface_id surfaceKey:surface_key initialProps:initial_props error:out_error];
  }
  if (static_symbol.length > 0u) {
    return [host attachSymbol:static_symbol surfaceId:surface_id error:out_error];
  }
  if (fallback_iface != nullptr) {
    return [host attachInterface:fallback_iface surfaceId:surface_id];
  }
  return NO;
}

}  // namespace nv::macos
