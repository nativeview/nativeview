#import <nv/apple/privacy_screen.h>
#import <nv/apple/surface.h>

#include <mutex>
#include <optional>
#include <unordered_set>

namespace nv::apple {

bool plist_bool_enabled(NSDictionary *info, NSString *key) noexcept {
  if (info == nil || key.length == 0u) return false;
  id raw = info[key];
  if ([raw isKindOfClass:[NSNumber class]]) return [(NSNumber *)raw boolValue];
  if ([raw isKindOfClass:[NSString class]]) {
    NSString *trimmed = [(NSString *)raw stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    return [trimmed caseInsensitiveCompare:@"true"] == NSOrderedSame ||
           [trimmed caseInsensitiveCompare:@"yes"] == NSOrderedSame || [trimmed isEqualToString:@"1"];
  }
  return false;
}

namespace {

/// Platform-neutral multi-scene privacy veil state machine shared by UIKit and SwiftPM tests.
class PrivacyVeilTracker {
 public:
  void reset() noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    override_enabled_.reset();
    veiled_.clear();
  }
  void set_enabled(bool enabled) noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    override_enabled_ = enabled;
    if (!enabled) veiled_.clear();
  }
  bool is_enabled(NSDictionary *info) const noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    return override_enabled_.value_or(plist_bool_enabled(info, @"NvPrivacyScreen"));
  }
  bool show(uint64_t scene_id, NSDictionary *info) noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    if (!override_enabled_.value_or(plist_bool_enabled(info, @"NvPrivacyScreen")) || scene_id == 0u) return false;
    return veiled_.insert(scene_id).second;
  }
  bool hide(uint64_t scene_id) noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    if (scene_id == 0u) { const bool had = !veiled_.empty(); veiled_.clear(); return had; }
    return veiled_.erase(scene_id) > 0u;
  }
  uint32_t active_count() const noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    return static_cast<uint32_t>(veiled_.size());
  }
  bool is_veiled(uint64_t scene_id) const noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    return veiled_.find(scene_id) != veiled_.end();
  }

 private:
  mutable std::mutex mu_;
  std::optional<bool> override_enabled_;
  std::unordered_set<uint64_t> veiled_;
};

PrivacyVeilTracker &shared_tracker() noexcept {
  static PrivacyVeilTracker tracker;
  return tracker;
}

}  // namespace

#if TARGET_OS_IOS

namespace {

inline void run_on_main(void (^block)(void)) noexcept {
  if ([NSThread isMainThread]) block();
  else dispatch_async(dispatch_get_main_queue(), block);
}

NSMapTable<UIWindowScene *, UIWindow *> *veil_windows() noexcept {
  static NSMapTable<UIWindowScene *, UIWindow *> *table = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{ table = [NSMapTable strongToStrongObjectsMapTable]; });
  return table;
}

void teardown_window(UIWindow *veil) noexcept {
  if (veil == nil) return;
  veil.hidden = YES;
  veil.rootViewController = nil;
  veil.windowScene = nil;
}

void show_one_scene_main(UIWindowScene *scene) noexcept {
  if (scene == nil) return;
  const uint64_t key = static_cast<uint64_t>(reinterpret_cast<uintptr_t>((__bridge const void *)scene));
  if (!shared_tracker().show(key, NSBundle.mainBundle.infoDictionary)) return;
  NSMapTable<UIWindowScene *, UIWindow *> *table = veil_windows();
  if ([table objectForKey:scene] != nil) return;
  UIWindow *veil = [[UIWindow alloc] initWithWindowScene:scene];
  veil.windowLevel = UIWindowLevelAlert + 1.0;
  veil.backgroundColor = UIColor.systemBackgroundColor;
  UIViewController *vc = [[UIViewController alloc] initWithNibName:nil bundle:nil];
  vc.view.backgroundColor = UIColor.systemBackgroundColor;
  veil.rootViewController = vc;
  // Set `hidden = NO` instead of `makeKeyAndVisible` so Control Center / biometric alerts never lose focus.
  veil.hidden = NO;
  [table setObject:veil forKey:scene];
}

void hide_one_scene_main(UIWindowScene *scene) noexcept {
  if (scene == nil) return;
  const uint64_t key = static_cast<uint64_t>(reinterpret_cast<uintptr_t>((__bridge const void *)scene));
  shared_tracker().hide(key);
  NSMapTable<UIWindowScene *, UIWindow *> *table = veil_windows();
  UIWindow *veil = [table objectForKey:scene];
  if (veil != nil) {
    teardown_window(veil);
    [table removeObjectForKey:scene];
  }
}

void hide_all_scenes_main() noexcept {
  shared_tracker().hide(0u);
  NSMapTable<UIWindowScene *, UIWindow *> *table = veil_windows();
  for (UIWindowScene *scene in [[table keyEnumerator] allObjects]) teardown_window([table objectForKey:scene]);
  [table removeAllObjects];
}

}  // namespace

bool privacy_screen_enabled() noexcept { return shared_tracker().is_enabled(NSBundle.mainBundle.infoDictionary); }

void privacy_screen_set_enabled(bool enabled) noexcept {
  shared_tracker().set_enabled(enabled);
  if (!enabled) run_on_main(^{ hide_all_scenes_main(); });
}

void privacy_screen_install() noexcept {
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    NSNotificationCenter *nc = NSNotificationCenter.defaultCenter;
    // Pass `queue:nil` so observers run synchronously on the posting (main) thread BEFORE iOS
    // captures the App Switcher snapshot and never reorder behind SceneDelegate callbacks.
    [nc addObserverForName:UISceneWillDeactivateNotification object:nil queue:nil usingBlock:^(NSNotification *n) {
      if ([n.object isKindOfClass:[UIWindowScene class]]) privacy_screen_show((UIWindowScene *)n.object);
    }];
    [nc addObserverForName:UISceneDidEnterBackgroundNotification object:nil queue:nil usingBlock:^(NSNotification *n) {
      if ([n.object isKindOfClass:[UIWindowScene class]]) privacy_screen_show((UIWindowScene *)n.object);
    }];
    [nc addObserverForName:UISceneDidActivateNotification object:nil queue:nil usingBlock:^(NSNotification *n) {
      if ([n.object isKindOfClass:[UIWindowScene class]]) privacy_screen_hide((UIWindowScene *)n.object);
    }];
    [nc addObserverForName:UISceneDidDisconnectNotification object:nil queue:nil usingBlock:^(NSNotification *n) {
      if ([n.object isKindOfClass:[UIWindowScene class]]) privacy_screen_disconnect((UIWindowScene *)n.object);
    }];
  });
}

void privacy_screen_show(UIWindowScene *scene) noexcept {
  if (!privacy_screen_enabled()) return;
  privacy_screen_install();
  run_on_main(^{
    if (!privacy_screen_enabled()) return;
    if (scene != nil) { show_one_scene_main(scene); return; }
    for (UIScene *s in UIApplication.sharedApplication.connectedScenes) {
      if ([s isKindOfClass:[UIWindowScene class]]) show_one_scene_main((UIWindowScene *)s);
    }
  });
}

void privacy_screen_hide(UIWindowScene *scene) noexcept {
  run_on_main(^{
    if (scene != nil) hide_one_scene_main(scene);
    else hide_all_scenes_main();
  });
}

void privacy_screen_disconnect(UIWindowScene *scene) noexcept {
  run_on_main(^{ hide_one_scene_main(scene); });
}

#endif  // TARGET_OS_IOS

}  // namespace nv::apple

extern "C" {

bool nv_apple_privacy_screen_plist_enabled(NSDictionary *info) {
  return nv::apple::plist_bool_enabled(info ?: NSBundle.mainBundle.infoDictionary, @"NvPrivacyScreen");
}
void nv_apple_privacy_veil_reset(void) {
  nv::apple::shared_tracker().reset();
#if TARGET_OS_IOS
  nv::apple::run_on_main(^{ nv::apple::hide_all_scenes_main(); });
#endif
}
void nv_apple_privacy_veil_set_enabled(bool enabled) {
#if TARGET_OS_IOS
  nv::apple::privacy_screen_set_enabled(enabled);
#else
  nv::apple::shared_tracker().set_enabled(enabled);
#endif
}
bool nv_apple_privacy_veil_is_enabled(void) { return nv::apple::shared_tracker().is_enabled(NSBundle.mainBundle.infoDictionary); }
bool nv_apple_privacy_veil_scene_resign_active(uint64_t scene_id) { return nv::apple::shared_tracker().show(scene_id, NSBundle.mainBundle.infoDictionary); }
bool nv_apple_privacy_veil_scene_enter_background(uint64_t scene_id) { return nv::apple::shared_tracker().show(scene_id, NSBundle.mainBundle.infoDictionary); }
bool nv_apple_privacy_veil_scene_become_active(uint64_t scene_id) { return nv::apple::shared_tracker().hide(scene_id); }
bool nv_apple_privacy_veil_scene_disconnect(uint64_t scene_id) { return nv::apple::shared_tracker().hide(scene_id); }
uint32_t nv_apple_privacy_veil_active_count(void) { return nv::apple::shared_tracker().active_count(); }
bool nv_apple_privacy_veil_is_scene_veiled(uint64_t scene_id) { return nv::apple::shared_tracker().is_veiled(scene_id); }

}  // extern "C"
