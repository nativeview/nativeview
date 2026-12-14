#import "OsModules.h"
#import <UIKit/UIKit.h>
#import <nv/apple/component_host.h>

#include <nv/host/xxh64.hpp>

#include <algorithm>
#include <cmath>
#include <sys/stat.h>

namespace nv::ios {

NSString *resolve_app_dylib_path() noexcept {
  @autoreleasepool {
    NSString *envOverride = NSProcessInfo.processInfo.environment[@"NV_APP_DYLIB"];
    if (envOverride.length > 0u) return envOverride;
    NSString *frameworksDir = NSBundle.mainBundle.privateFrameworksPath;
    if (frameworksDir.length > 0u) {
      NSString *fwBin = [frameworksDir stringByAppendingPathComponent:@"NvApp.framework/NvApp"];
      if ([NSFileManager.defaultManager fileExistsAtPath:fwBin]) return fwBin;
    }
    return [[NSBundle mainBundle] pathForResource:@"libnv_app" ofType:@"dylib"];
  }
}

NSString *default_frame0_path() noexcept {
  @autoreleasepool {
    NSString *cachesDir =
        NSSearchPathForDirectoriesInDomains(NSCachesDirectory, NSUserDomainMask, YES).firstObject;
    if (cachesDir.length == 0u) return nil;
    NSString *bundleId = NSBundle.mainBundle.bundleIdentifier;
    NSString *dir = bundleId.length > 0u
                        ? [cachesDir stringByAppendingPathComponent:bundleId]
                        : cachesDir;
    return [dir stringByAppendingPathComponent:@"frame0.nv02"];
  }
}

uint64_t compute_frame0_build_id(NSString *dylib_path) noexcept {
  @autoreleasepool {
    nv::host::Xxh64Hasher h(0x4E5646304255494CULL);
    NSBundle *bundle = NSBundle.mainBundle;
    NSString *binPath = dylib_path.length > 0u ? dylib_path : bundle.executablePath;
    if (binPath.length > 0u) {
      if (const char *utf8 = binPath.UTF8String; utf8 != nullptr) {
        h.update(utf8);
        struct stat st{};
        if (::stat(utf8, &st) == 0) {
          h.update_u64(static_cast<uint64_t>(st.st_size));
          h.update_u64(static_cast<uint64_t>(st.st_mtimespec.tv_sec));
          h.update_u64(static_cast<uint64_t>(st.st_mtimespec.tv_nsec));
        }
      }
    }
    NSDictionary<NSString *, id> *info = bundle.infoDictionary;
    for (NSString *key in @[ @"CFBundleIdentifier", @"CFBundleShortVersionString", @"CFBundleVersion" ]) {
      id val = info[key];
      if ([val isKindOfClass:[NSString class]]) {
        if (const char *u = ((NSString *)val).UTF8String; u != nullptr) h.update(u);
      }
      h.update_u32(0x1Fu);
    }
    return h.digest();
  }
}

uint64_t compute_frame0_env_hash(BOOL dark_mode,
                                 CGFloat display_scale,
                                 NSString *content_size_category) noexcept {
  nv::host::Xxh64Hasher h(0x4E564630454E5631ULL);
  h.update_u32(dark_mode ? 2u : 1u);
  const double raw = static_cast<double>(display_scale);
  const double clamped = std::isfinite(raw) ? std::clamp(raw, 0.25, 8.0) : 2.0;
  h.update_u32(static_cast<uint32_t>(std::lround(clamped * 100.0)));
  if (content_size_category.length > 0u) {
    if (const char *u = content_size_category.UTF8String; u != nullptr) h.update(u);
  }
  return h.digest();
}

BOOL ensure_parent_directory(NSString *file_path) noexcept {
  if (file_path.length == 0u) return NO;
  @autoreleasepool {
    NSString *dir = [file_path stringByDeletingLastPathComponent];
    if (dir.length == 0u) return YES;
    return [[NSFileManager defaultManager] createDirectoryAtPath:dir
                                     withIntermediateDirectories:YES
                                                      attributes:nil
                                                           error:nil];
  }
}

void boot_frame0_if_available(NvAppleComponentHost *host,
                              NSString *dylib_path,
                              BOOL dark_mode,
                              CGFloat display_scale,
                              NSString *content_size_category) noexcept {
  if (host == nil) return;
  NSString *f0Path = default_frame0_path();
  if (f0Path.length == 0u) return;
  (void)[host bootFrame0FromPath:f0Path
                      appBuildId:compute_frame0_build_id(dylib_path)
                         envHash:compute_frame0_env_hash(dark_mode, display_scale, content_size_category)
                           error:nil];
}

void save_frame0_if_applicable(NvAppleComponentHost *host,
                               NSString *dylib_path,
                               BOOL dark_mode,
                               CGFloat display_scale,
                               NSString *content_size_category) noexcept {
  if (host == nil || !host.isAppAttached || host.isPaired || host.nodeCount == 0u) return;
  NSString *f0Path = default_frame0_path();
  if (f0Path.length == 0u || !ensure_parent_directory(f0Path)) return;
  (void)[host saveFrame0ToPath:f0Path
                    appBuildId:compute_frame0_build_id(dylib_path)
                       envHash:compute_frame0_env_hash(dark_mode, display_scale, content_size_category)
                         error:nil];
}

UIStackView *install_error_overlay(UIView *host_view, UITextView * __strong *out_text_view) {
  UITextView *tv = [[UITextView alloc] initWithFrame:CGRectZero];
  tv.editable = NO;
  tv.selectable = YES;
  tv.scrollEnabled = NO;
  tv.backgroundColor = UIColor.clearColor;
  tv.textAlignment = NSTextAlignmentCenter;
  tv.textColor = [UIColor colorWithRed:0.97 green:0.44 blue:0.44 alpha:1.0];
  tv.font = [UIFont monospacedSystemFontOfSize:13.0 weight:UIFontWeightMedium];
  UIButtonConfiguration *cfg = [UIButtonConfiguration tintedButtonConfiguration];
  cfg.title = @"Copy Error";
  cfg.cornerStyle = UIButtonConfigurationCornerStyleCapsule;
  cfg.buttonSize = UIButtonConfigurationSizeSmall;
  __weak UITextView *weakTv = tv;
  UIButton *copyBtn = [UIButton buttonWithConfiguration:cfg primaryAction:[UIAction actionWithHandler:^(__kindof UIAction *action) {
    UIPasteboard.generalPasteboard.string = weakTv.text ?: @"";
    UIButton *btn = (UIButton *)action.sender;
    __weak UIButton *weakBtn = btn;
    UIButtonConfiguration *copied = [btn.configuration copy];
    copied.title = @"Copied";
    btn.configuration = copied;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(1.5 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
      UIButtonConfiguration *reset = [weakBtn.configuration copy];
      reset.title = @"Copy Error";
      weakBtn.configuration = reset;
    });
  }]];
  UIStackView *stack = [[UIStackView alloc] initWithArrangedSubviews:@[ tv, copyBtn ]];
  stack.translatesAutoresizingMaskIntoConstraints = NO;
  stack.axis = UILayoutConstraintAxisVertical;
  stack.alignment = UIStackViewAlignmentCenter;
  stack.spacing = 12.0;
  [host_view addSubview:stack];
  UILayoutGuide *safeArea = host_view.safeAreaLayoutGuide;
  [NSLayoutConstraint activateConstraints:@[
    [stack.centerYAnchor constraintEqualToAnchor:safeArea.centerYAnchor],
    [stack.leadingAnchor constraintEqualToAnchor:safeArea.leadingAnchor constant:24.0],
    [stack.trailingAnchor constraintEqualToAnchor:safeArea.trailingAnchor constant:-24.0],
    [tv.widthAnchor constraintEqualToAnchor:stack.widthAnchor],
  ]];
  if (out_text_view != nullptr) *out_text_view = tv;
  return stack;
}

}  // namespace nv::ios

#if defined(NV_ENABLE_OS_MODULES) && NV_ENABLE_OS_MODULES

#import "RCTNvComponentView.h"

#include <nv/app_scene/apple/uikit.h>
#include <nv/clipboard/apple/host.h>
#include <nv/filesystem/apple/host.h>
#include <nv/haptics/apple/host.h>
#include <nv/linking/apple/host.h>
#include <nv/secure_store/apple/host.h>
#include <nv/system_env/apple/host.h>
#include <nv_host_modules.generated.h>

#include <atomic>
#include <memory>
#include <mutex>

extern "C" int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn);

namespace nv::ios {
namespace {

struct IosDirectOsBundle {
  nv::app_scene::apple::UiKitAppSceneHost app_scene;
  nv::clipboard::apple::AppleClipboardHost clipboard;
  nv::filesystem::apple::AppleFilesystemHost filesystem;
  nv::secure_store::apple::AppleSecureStoreHost secure_store;
  nv::linking::apple::AppleLinkingHost linking;
  nv::system_env::apple::AppleSystemEnvHost system_env;
  nv::haptics::apple::AppleHapticsHost haptics;

  nv::hybrid::AppSceneHostRegistration app_scene_reg{app_scene};
  nv::hybrid::ClipboardHostRegistration clipboard_reg{clipboard};
  nv::hybrid::FilesystemHostRegistration filesystem_reg{filesystem};
  nv::hybrid::SecureStoreHostRegistration secure_store_reg{secure_store};
  nv::hybrid::LinkingHostRegistration linking_reg{linking};
  nv::hybrid::SystemEnvHostRegistration system_env_reg{system_env};
  nv::hybrid::HapticsHostRegistration haptics_reg{haptics};
  nv::host_modules::OptionalDirectModules optional_modules{};
  std::atomic<bool> torn_down{false};
};

std::mutex &bundle_mu() { static std::mutex mu; return mu; }
std::shared_ptr<IosDirectOsBundle> &active_bundle() { static std::shared_ptr<IosDirectOsBundle> p; return p; }
std::shared_ptr<IosDirectOsBundle> copy_active_bundle() { std::lock_guard<std::mutex> l(bundle_mu()); return active_bundle(); }

void set_event_sinks(IosDirectOsBundle &b, NvDirectEventSink sink) {
  b.app_scene.setEventSink(sink);
  b.linking.setEventSink(sink);
  if (sink.emit_fn) b.system_env.startObserving(sink);
  else b.system_env.stopObserving();
  b.optional_modules.activate_sinks(sink);
}

}  // namespace

bool register_os_modules(const NvRuntimeApi *api) noexcept {
  try {
    if (!api || !api->register_host_ops || !api->unregister_host_ops) return false;
    const NvDirectEventSink sink{nullptr, api->direct_event_emit};
    std::shared_ptr<IosDirectOsBundle> b;
    {
      std::lock_guard<std::mutex> lock(bundle_mu());
      if (active_bundle() != nullptr) return true;
      b = std::make_shared<IosDirectOsBundle>();
      b->optional_modules.set_event_sink(sink);
      auto reg_all = [&](auto &...r) {
        return ((r.register_with(api->register_host_ops, api->unregister_host_ops,
                                 &nv_runtime_register_wire_bridge) >= 0) && ...);
      };
      const bool ok = reg_all(b->app_scene_reg, b->clipboard_reg, b->filesystem_reg,
                              b->secure_store_reg, b->linking_reg, b->system_env_reg,
                              b->haptics_reg, b->optional_modules);
      if (!ok) {
        b->optional_modules.unregister();
        return false;
      }
      active_bundle() = b;
    }
    set_event_sinks(*b, sink);
    if (b->torn_down.load(std::memory_order_acquire)) {
      set_event_sinks(*b, NvDirectEventSink{nullptr, nullptr});
    }
    return true;
  } catch (...) { return false; }
}

void unregister_os_modules() noexcept {
  try {
    std::shared_ptr<IosDirectOsBundle> old;
    { std::lock_guard<std::mutex> lock(bundle_mu()); old = std::move(active_bundle()); }
    if (old) {
      old->torn_down.store(true, std::memory_order_release);
      old->optional_modules.unregister();
      set_event_sinks(*old, NvDirectEventSink{nullptr, nullptr});
      auto unreg_all = [](auto &...r) { (r.unregister(), ...); };
      unreg_all(old->haptics_reg, old->system_env_reg, old->linking_reg,
                old->secure_store_reg, old->filesystem_reg, old->clipboard_reg,
                old->app_scene_reg);
    }
  } catch (...) {}
}

void register_view_plugins(NvUiKitSurfaceView *componentView) noexcept {
  auto b = copy_active_bundle();
  nv::host_modules::register_view_plugins(componentView, b ? &b->optional_modules : nullptr);
}

void notify_incoming_url(NSString *url, NvSurfaceToken target) noexcept {
  const char *utf8 = url.UTF8String;
  if (utf8 == nullptr) return;
  try { if (auto b = copy_active_bundle()) (void)b->linking.handleIncomingUrl(utf8, target); } catch (...) {}
}

void discard_surface_urls(uint32_t surface_id) noexcept {
  try { if (auto b = copy_active_bundle()) b->linking.discardSurface(surface_id); } catch (...) {}
}

void notify_theme_changed() noexcept {
  try { if (auto b = copy_active_bundle()) (void)b->system_env.notifyThemeChanged(); } catch (...) {}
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

void force_hide_splash() noexcept {
#if defined(NV_MOD_SPLASH) && NV_MOD_SPLASH
  nv::splash::apple::force_hide();
#endif
}

}  // namespace nv::ios
#endif
