#import "Modules.h"

#include <climits>
#include <cmath>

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
}

void apply_main_bundle_defaults(nv::host::LaunchOptions &opts, NSString * __strong *out_title) {
  NSBundle *bundle = [NSBundle mainBundle];
  if (bundle == nil) return;
  const bool isAppBundle = [bundle.bundlePath.pathExtension caseInsensitiveCompare:@"app"] == NSOrderedSame;
  apply_bundle_defaults(opts, bundle.infoDictionary, bundle.privateFrameworksPath, isAppBundle, out_title);
}

}  // namespace nv::macos
