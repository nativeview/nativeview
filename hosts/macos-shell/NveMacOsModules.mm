#import "NveMacOsModules.h"

extern "C" int32_t nve_runtime_register_wire_bridge(
    NveInterfaceId interface_id, uint64_t schema_hash, NveDirectWireBridgeFn bridge_fn);

namespace nve::macos {

DirectOsModules::DirectOsModules(std::optional<std::string> clipboard_pasteboard,
                                 bool apply_menu_to_nsapp)
    : clipboard_(std::move(clipboard_pasteboard)),
      desktop_menu_(NveDirectEventSink{nullptr, nullptr}, apply_menu_to_nsapp),
      app_scene_(NveDirectEventSink{nullptr, nullptr}) {
  nve::app_scene::HostDelegate del{};
  del.resolve_status_item = [this](uint32_t tray_id) {
    return resolveStatusItemAnchor(tray_id);
  };
  app_scene_.set_delegate(std::move(del));
}

DirectOsModules::~DirectOsModules() { unregisterAll(); }

std::optional<nve::app_scene::StatusItemAnchor> DirectOsModules::resolveStatusItemAnchor(
    uint32_t tray_id) {
  const auto rect = desktop_menu_.getTrayAnchorRect(NveSurfaceToken{0u, 0u}, tray_id);
  if (!rect.has_value()) return std::nullopt;
  return nve::app_scene::StatusItemAnchor{
      .rect = nve::hybrid::ScreenRect{rect->x, rect->y, rect->width, rect->height},
      .bar_edge = static_cast<uint8_t>(rect->barEdge),
      .display_id = rect->displayId,
      .ns_status_item = desktop_menu_.tray_item_handle(tray_id),
  };
}

bool DirectOsModules::registerAll(const NveRuntimeApi *api) noexcept {
  try {
    if (!api || !api->register_host_ops || !api->unregister_host_ops) return false;
    const NveDirectEventSink sink{nullptr, api->direct_event_emit};
    desktop_menu_.set_event_sink(sink);
    app_scene_.set_event_sink(sink);
    optional_modules_.set_event_sink(sink);
    auto reg_all = [&](auto &...r) {
      return ((r.register_with(api->register_host_ops, api->unregister_host_ops,
                               &nve_runtime_register_wire_bridge) >= 0) && ...);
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
    constexpr NveDirectEventSink kNullSink{nullptr, nullptr};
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

void apply_bundle_defaults(nve::host::LaunchOptions &opts,
                           NSDictionary<NSString *, id> *info,
                           NSString *frameworks_dir,
                           bool is_app_bundle,
                           NSString * __strong *out_title) {
  if (opts.dylib_path.empty() && opts.pair_uri.empty() && frameworks_dir.length > 0) {
    NSString *bundled = [frameworks_dir stringByAppendingPathComponent:@"libnve_app.dylib"];
    if ([[NSFileManager defaultManager] fileExistsAtPath:bundled]) {
      opts.dylib_path = bundled.UTF8String ?: "";
    }
  }
  if (![info isKindOfClass:[NSDictionary class]]) return;
  if (is_app_bundle && out_title != nullptr) {
    id displayName = info[@"CFBundleDisplayName"];
    id bundleName = info[@"CFBundleName"];
    if ([displayName isKindOfClass:[NSString class]] && ((NSString *)displayName).length > 0) {
      *out_title = (NSString *)displayName;
    } else if ([bundleName isKindOfClass:[NSString class]] && ((NSString *)bundleName).length > 0) {
      *out_title = (NSString *)bundleName;
    }
  }
  if (!opts.has_presence) {
    id rawPresence = info[@"NvePresence"];
    if ([rawPresence isKindOfClass:[NSString class]]) {
      if (const auto parsed = nve::app_scene::parse_presence_flag(((NSString *)rawPresence).UTF8String)) {
        opts.presence = static_cast<uint8_t>(*parsed);
      }
    }
  }
  if (!opts.has_width) {
    id rawW = info[@"NveWindowWidth"];
    if ([rawW isKindOfClass:[NSNumber class]] && [(NSNumber *)rawW doubleValue] >= 1.0) {
      opts.width = [(NSNumber *)rawW intValue];
    }
  }
  if (!opts.has_height) {
    id rawH = info[@"NveWindowHeight"];
    if ([rawH isKindOfClass:[NSNumber class]] && [(NSNumber *)rawH doubleValue] >= 1.0) {
      opts.height = [(NSNumber *)rawH intValue];
    }
  }
}

void apply_main_bundle_defaults(nve::host::LaunchOptions &opts, NSString * __strong *out_title) {
  NSBundle *bundle = [NSBundle mainBundle];
  if (bundle == nil) return;
  const bool isAppBundle =
      [bundle.bundlePath.pathExtension caseInsensitiveCompare:@"app"] == NSOrderedSame;
  apply_bundle_defaults(opts, bundle.infoDictionary, bundle.privateFrameworksPath, isAppBundle, out_title);
}

}  // namespace nve::macos
