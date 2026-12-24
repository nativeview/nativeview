#import "nv/system_env/apple/core.h"
#include "../../../cxx/include/nv/system_env/theme_helpers_c.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#import <pthread.h>
#import <stdlib.h>
#import <string.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#elif TARGET_OS_IPHONE && !TARGET_OS_WATCH
#import <UIKit/UIKit.h>
#elif TARGET_OS_WATCH
#import <WatchKit/WatchKit.h>
#endif

#if !__has_feature(objc_arc)
#error "core.m requires ARC (-fobjc-arc)"
#endif

#ifdef NV_SYSTEM_ENV_APPLE_RUST_BUILD
/* Keep Objective-C runtime class names distinct when a host loads both a Rust
 * cdylib (compiled via build.rs) and libnv_os_modules / native Apple targets. */
#define NvAppleSystemEnvCoreObserver NvAppleSystemEnvRustCoreObserver
#endif

static const uint32_t kNvAppleDefaultAccentRgba = 0x007AFFFFu;

#if TARGET_OS_OSX
uint16_t nv_system_env_apple_text_scale_x1000(void) {
  @autoreleasepool {
    if (@available(macOS 11.0, *)) {
      NSFont* body = [NSFont preferredFontForTextStyle:NSFontTextStyleBody options:@{}];
      if (body != nil && body.pointSize > 0.0) {
        return nv_sysenv_c_clamp_font_scale_x1000((double)body.pointSize / 13.0);
      }
    }
    return 1000u;
  }
}
#endif

static void nv_read_live_theme_impl(NvSystemEnvAppleTheme* out) {
  out->color_scheme = 1u; /* Light */
  out->contrast = 0u;     /* Standard */
  out->reduced_motion = 0u;
  out->reduced_transparency = 0u;
  out->accent_rgba = kNvAppleDefaultAccentRgba;
  out->font_scale_x1000 = 1000u;
  out->scale_factor_x100 = 200u;

  @autoreleasepool {
#if TARGET_OS_IPHONE && !TARGET_OS_WATCH
    UITraitCollection* traits = [UITraitCollection currentTraitCollection];
    CGFloat display_scale = traits.displayScale;
    for (UIScene* scene in UIApplication.sharedApplication.connectedScenes) {
      if (![scene isKindOfClass:[UIWindowScene class]]) continue;
      UIWindowScene* ws = (UIWindowScene*)scene;
      if (ws.traitCollection.userInterfaceStyle != UIUserInterfaceStyleUnspecified) {
        traits = ws.traitCollection;
      }
#if !(defined(TARGET_OS_VISION) && TARGET_OS_VISION)
      display_scale = ws.screen.scale;
#else
      display_scale = ws.traitCollection.displayScale;
#endif
      if (traits.userInterfaceStyle == UIUserInterfaceStyleUnspecified) {
        for (UIWindow* w in ws.windows) {
          if (w.isKeyWindow || !w.hidden) {
            traits = w.traitCollection;
            if (w.isKeyWindow) break;
          }
        }
      }
      if (display_scale > 0.0) break;
    }

    switch (traits.userInterfaceStyle) {
      case UIUserInterfaceStyleDark: out->color_scheme = 2u; break;
      case UIUserInterfaceStyleLight: out->color_scheme = 1u; break;
      default: out->color_scheme = 0u; break;
    }

    if (UIAccessibilityDarkerSystemColorsEnabled() ||
        traits.accessibilityContrast == UIAccessibilityContrastHigh) {
      out->contrast = 1u;
    }
    out->reduced_motion = UIAccessibilityIsReduceMotionEnabled() ? 1u : 0u;
    out->reduced_transparency = UIAccessibilityIsReduceTransparencyEnabled() ? 1u : 0u;

    UIColor* accent = [UIColor.tintColor resolvedColorWithTraitCollection:traits];
    CGFloat r = 0.0, g = 0.0, b = 0.0, a = 1.0;
    if (accent != nil && [accent getRed:&r green:&g blue:&b alpha:&a]) {
      out->accent_rgba = nv_sysenv_c_pack_rgba_norm(r, g, b, a);
    }

    CGFloat scaled = [[UIFontMetrics defaultMetrics] scaledValueForValue:17.0
                                           compatibleWithTraitCollection:traits];
    out->font_scale_x1000 = nv_sysenv_c_clamp_font_scale_x1000((double)scaled / 17.0);
    out->scale_factor_x100 =
        nv_sysenv_c_clamp_scale_factor_x100(display_scale > 0.0 ? (double)display_scale : 2.0);
#elif TARGET_OS_OSX
    if (NSApp != nil) {
      NSAppearance* appearance = NSApp.effectiveAppearance;
      if (appearance != nil) {
        NSAppearanceName match = [appearance bestMatchFromAppearancesWithNames:@[
          NSAppearanceNameAqua,
          NSAppearanceNameDarkAqua,
          NSAppearanceNameVibrantLight,
          NSAppearanceNameVibrantDark,
        ]];
        BOOL is_dark = [match isEqualToString:NSAppearanceNameDarkAqua] ||
                       [match isEqualToString:NSAppearanceNameVibrantDark];
        out->color_scheme = is_dark ? 2u : 1u;
      }
    } else {
      NSString* style = [[NSUserDefaults standardUserDefaults] stringForKey:@"AppleInterfaceStyle"];
      if (style != nil && [style caseInsensitiveCompare:@"Dark"] == NSOrderedSame) {
        out->color_scheme = 2u;
      }
    }

    NSWorkspace* ws = [NSWorkspace sharedWorkspace];
    if (ws != nil) {
      if (ws.accessibilityDisplayShouldIncreaseContrast) out->contrast = 1u;
      out->reduced_motion = ws.accessibilityDisplayShouldReduceMotion ? 1u : 0u;
      out->reduced_transparency = ws.accessibilityDisplayShouldReduceTransparency ? 1u : 0u;
    }

    NSColor* accent = [[NSColor controlAccentColor] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    if (accent != nil) {
      out->accent_rgba = nv_sysenv_c_pack_rgba_norm(
          accent.redComponent, accent.greenComponent, accent.blueComponent, accent.alphaComponent);
    }

    out->font_scale_x1000 = nv_system_env_apple_text_scale_x1000();

    NSScreen* screen = [NSScreen mainScreen];
    double scale = (screen != nil && screen.backingScaleFactor > 0.0)
                       ? (double)screen.backingScaleFactor
                       : 2.0;
    out->scale_factor_x100 = nv_sysenv_c_clamp_scale_factor_x100(scale);
#elif TARGET_OS_WATCH
    out->color_scheme = 2u;
    out->scale_factor_x100 =
        nv_sysenv_c_clamp_scale_factor_x100((double)WKInterfaceDevice.currentDevice.screenScale);
#else
    out->color_scheme = 0u;
    out->scale_factor_x100 = 100u;
#endif
    uint8_t env_scheme = nv_sysenv_c_env_color_scheme_override();
    if (env_scheme != 0u) {
      out->color_scheme = env_scheme;
    }
  }
}

uint16_t nv_system_env_apple_clamp_font_scale_x1000(double factor) {
  return nv_sysenv_c_clamp_font_scale_x1000(factor);
}

uint16_t nv_system_env_apple_clamp_scale_factor_x100(double factor) {
  return nv_sysenv_c_clamp_scale_factor_x100(factor);
}

void nv_system_env_apple_get_theme(NvSystemEnvAppleTheme* out_theme) {
  if (out_theme == NULL) return;
  if ([NSThread isMainThread]) {
    nv_read_live_theme_impl(out_theme);
    return;
  }
#if TARGET_OS_OSX
  if (NSApp == nil) {
    /* Headless CLI / Rust test thread with no AppKit run loop: read directly without deadlocking. */
    nv_read_live_theme_impl(out_theme);
    return;
  }
#endif
  __block NvSystemEnvAppleTheme snap;
  dispatch_sync(dispatch_get_main_queue(), ^{
    nv_read_live_theme_impl(&snap);
  });
  *out_theme = snap;
}

void nv_system_env_apple_get_locale(nv_system_env_apple_locale_cb cb, void* ctx) {
  if (cb == NULL) return;
  @autoreleasepool {
    NSLocale* current = [NSLocale autoupdatingCurrentLocale];
    NSString* preferred = NSLocale.preferredLanguages.firstObject;
    if (preferred.length == 0u) preferred = current.localeIdentifier;
    if (preferred.length == 0u) preferred = @"en-US";

    NSDictionary<NSString*, NSString*>* comps = [NSLocale componentsFromLocaleIdentifier:preferred];
    NSString* lang_ns = comps[NSLocaleLanguageCode];
    if (lang_ns.length == 0u) {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
      lang_ns = current.languageCode;
#pragma clang diagnostic pop
    }
    if (lang_ns.length == 0u) lang_ns = @"en";

    NSString* region_ns = comps[NSLocaleCountryCode];
    if (region_ns.length == 0u) {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
      region_ns = current.countryCode;
#pragma clang diagnostic pop
    }

    NSString* lang_lower = lang_ns.lowercaseString;
    if (lang_lower.length == 0u) lang_lower = @"en";
    NSString* region_upper = region_ns.length > 0u ? region_ns.uppercaseString : @"";
    NSString* tag_ns =
        region_upper.length > 0u ? [NSString stringWithFormat:@"%@-%@", lang_lower, region_upper] : lang_lower;

    NSLocaleLanguageDirection dir = [NSLocale characterDirectionForLanguage:lang_lower];
    uint8_t is_rtl = (dir == NSLocaleLanguageDirectionRightToLeft) ? 1u : 0u;

    NSString* time_fmt = [NSDateFormatter dateFormatFromTemplate:@"j" options:0 locale:current];
    uint8_t uses_24h = (time_fmt != nil && [time_fmt rangeOfString:@"a"].location == NSNotFound) ? 1u : 0u;

    NSString* tz_ns = [NSTimeZone localTimeZone].name;
    if (tz_ns.length == 0u) tz_ns = @"UTC";

    NSData* tag_data = [tag_ns dataUsingEncoding:NSUTF8StringEncoding];
    NSData* lang_data = [lang_lower dataUsingEncoding:NSUTF8StringEncoding];
    NSData* region_data = [region_upper dataUsingEncoding:NSUTF8StringEncoding];
    NSData* tz_data = [tz_ns dataUsingEncoding:NSUTF8StringEncoding];

    static const uint8_t kEmpty[1] = {0u};
    cb(ctx,
       tag_data.length > 0u ? (const uint8_t*)tag_data.bytes : kEmpty,
       (size_t)tag_data.length,
       lang_data.length > 0u ? (const uint8_t*)lang_data.bytes : kEmpty,
       (size_t)lang_data.length,
       region_data.length > 0u ? (const uint8_t*)region_data.bytes : kEmpty,
       (size_t)region_data.length,
       is_rtl,
       uses_24h,
       tz_data.length > 0u ? (const uint8_t*)tz_data.bytes : kEmpty,
       (size_t)tz_data.length);
  }
}

#if TARGET_OS_OSX
static int kNvCoreAppearanceKvoContext = 0;
#endif

@interface NvAppleSystemEnvCoreObserver : NSObject
- (instancetype)initWithOnTheme:(nv_system_env_apple_change_cb)onTheme
                       onLocale:(nv_system_env_apple_change_cb)onLocale
                            ctx:(void*)ctx;
- (void)startObserving;
- (void)stopObserving;
@end

@implementation NvAppleSystemEnvCoreObserver {
  pthread_mutex_t _mu;
  pthread_cond_t _cv;
  nv_system_env_apple_change_cb _onTheme;
  nv_system_env_apple_change_cb _onLocale;
  void* _ctx;
  uint64_t _gen;
  uint32_t _inFlight;
  pthread_t _cbThread;
  BOOL _active;
  BOOL _installed;
  NSMutableArray<id<NSObject>>* _defaultTokens;
#if TARGET_OS_OSX
  NSMutableArray<id<NSObject>>* _workspaceTokens;
  NSMutableArray<id<NSObject>>* _distributedTokens;
  BOOL _observingAppAppearance;
#elif TARGET_OS_IPHONE && !TARGET_OS_WATCH
  NSMapTable<UIWindowScene*, id<UITraitChangeRegistration>>* _sceneTraitRegs API_AVAILABLE(ios(17.0), tvos(17.0), visionos(1.0));
  uint8_t _lastObservedScheme;
#endif
}

- (instancetype)initWithOnTheme:(nv_system_env_apple_change_cb)onTheme
                       onLocale:(nv_system_env_apple_change_cb)onLocale
                            ctx:(void*)ctx {
  if ((self = [super init])) {
    pthread_mutex_init(&_mu, NULL);
    pthread_cond_init(&_cv, NULL);
    _onTheme = onTheme;
    _onLocale = onLocale;
    _ctx = ctx;
    _gen = 0u;
    _inFlight = 0u;
    _active = NO;
    _installed = NO;
    _defaultTokens = [NSMutableArray array];
#if TARGET_OS_OSX
    _workspaceTokens = [NSMutableArray array];
    _distributedTokens = [NSMutableArray array];
    _observingAppAppearance = NO;
#elif TARGET_OS_IPHONE && !TARGET_OS_WATCH
    if (@available(iOS 17.0, tvOS 17.0, visionOS 1.0, *)) {
      _sceneTraitRegs = [NSMapTable weakToStrongObjectsMapTable];
    }
    _lastObservedScheme = 0u;
#endif
  }
  return self;
}

- (void)dealloc {
  [self _uninstallOnMainIfNeeded];
  pthread_cond_destroy(&_cv);
  pthread_mutex_destroy(&_mu);
}

- (void)_fireTheme {
  pthread_mutex_lock(&_mu);
  if (!_active || _onTheme == NULL) {
    pthread_mutex_unlock(&_mu);
    return;
  }
  nv_system_env_apple_change_cb cb = _onTheme;
  void* ctx = _ctx;
  _inFlight += 1u;
  _cbThread = pthread_self();
  pthread_mutex_unlock(&_mu);
  cb(ctx);
  pthread_mutex_lock(&_mu);
  _inFlight -= 1u;
  if (_inFlight == 0u) pthread_cond_broadcast(&_cv);
  pthread_mutex_unlock(&_mu);
}

- (void)_fireLocale {
  pthread_mutex_lock(&_mu);
  if (!_active || _onLocale == NULL) {
    pthread_mutex_unlock(&_mu);
    return;
  }
  nv_system_env_apple_change_cb cb = _onLocale;
  void* ctx = _ctx;
  _inFlight += 1u;
  _cbThread = pthread_self();
  pthread_mutex_unlock(&_mu);
  cb(ctx);
  pthread_mutex_lock(&_mu);
  _inFlight -= 1u;
  if (_inFlight == 0u) pthread_cond_broadcast(&_cv);
  pthread_mutex_unlock(&_mu);
}

- (void)_installOnMainForGen:(uint64_t)gen {
  pthread_mutex_lock(&_mu);
  BOOL keep = (_active && _gen == gen);
  pthread_mutex_unlock(&_mu);
  if (!keep || _installed) return;
  _installed = YES;

  __weak NvAppleSystemEnvCoreObserver* weakSelf = self;
  NSNotificationCenter* dc = [NSNotificationCenter defaultCenter];
  NSOperationQueue* mainQueue = [NSOperationQueue mainQueue];

  void (^addDefault)(NSNotificationName, BOOL) = ^(NSNotificationName name, BOOL isLocale) {
    id<NSObject> tok = [dc addObserverForName:name
                                       object:nil
                                        queue:mainQueue
                                   usingBlock:^(NSNotification* note) {
                                     (void)note;
                                     NvAppleSystemEnvCoreObserver* strongSelf = weakSelf;
                                     if (strongSelf == nil) return;
                                     if (isLocale) {
                                       [strongSelf _fireLocale];
                                     } else {
                                       [strongSelf _fireTheme];
                                     }
                                   }];
    if (tok != nil) [_defaultTokens addObject:tok];
  };

  addDefault(NSCurrentLocaleDidChangeNotification, YES);
  addDefault(NSSystemTimeZoneDidChangeNotification, YES);

#if TARGET_OS_IPHONE && !TARGET_OS_WATCH
  addDefault(UIAccessibilityReduceMotionStatusDidChangeNotification, NO);
  addDefault(UIAccessibilityReduceTransparencyStatusDidChangeNotification, NO);
  addDefault(UIAccessibilityDarkerSystemColorsStatusDidChangeNotification, NO);
  addDefault(UIContentSizeCategoryDidChangeNotification, NO);

  void (^attachScenes)(void) = ^{
    NvAppleSystemEnvCoreObserver* strongSelf = weakSelf;
    if (strongSelf == nil) return;
    [strongSelf _attachUiKitTraitObservers];
  };
  for (NSNotificationName name in @[
         UISceneWillConnectNotification,
         UISceneDidActivateNotification,
         UIWindowDidBecomeKeyNotification,
       ]) {
    id<NSObject> tok = [dc addObserverForName:name
                                       object:nil
                                        queue:mainQueue
                                   usingBlock:^(NSNotification* note) {
                                     (void)note;
                                     attachScenes();
                                   }];
    if (tok != nil) [_defaultTokens addObject:tok];
  }
  [self _attachUiKitTraitObservers];
#elif TARGET_OS_OSX
  addDefault(NSApplicationDidChangeScreenParametersNotification, NO);
  addDefault(NSSystemColorsDidChangeNotification, NO);

  NSNotificationCenter* wsCenter = [[NSWorkspace sharedWorkspace] notificationCenter];
  id<NSObject> wsTok =
      [wsCenter addObserverForName:NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification
                            object:nil
                             queue:mainQueue
                        usingBlock:^(NSNotification* note) {
                          (void)note;
                          [weakSelf _fireTheme];
                        }];
  if (wsTok != nil) [_workspaceTokens addObject:wsTok];

  NSDistributedNotificationCenter* dist = [NSDistributedNotificationCenter defaultCenter];
  for (NSNotificationName name in @[
         @"AppleInterfaceThemeChangedNotification",
         @"AppleColorPreferencesChangedNotification",
       ]) {
    id<NSObject> dTok = [dist addObserverForName:name
                                          object:nil
                                           queue:mainQueue
                                      usingBlock:^(NSNotification* note) {
                                        (void)note;
                                        [weakSelf _fireTheme];
                                      }];
    if (dTok != nil) [_distributedTokens addObject:dTok];
  }

  if (NSApp != nil) {
    [NSApp addObserver:self
            forKeyPath:@"effectiveAppearance"
               options:NSKeyValueObservingOptionNew
               context:&kNvCoreAppearanceKvoContext];
    _observingAppAppearance = YES;
  }
#endif
}

- (void)_uninstallOnMainIfNeeded {
  if (!_installed) return;
  _installed = NO;
  NSNotificationCenter* dc = [NSNotificationCenter defaultCenter];
  for (id<NSObject> tok in _defaultTokens) [dc removeObserver:tok];
  [_defaultTokens removeAllObjects];

#if TARGET_OS_OSX
  NSNotificationCenter* wsCenter = [[NSWorkspace sharedWorkspace] notificationCenter];
  for (id<NSObject> tok in _workspaceTokens) [wsCenter removeObserver:tok];
  [_workspaceTokens removeAllObjects];

  NSDistributedNotificationCenter* dist = [NSDistributedNotificationCenter defaultCenter];
  for (id<NSObject> tok in _distributedTokens) [dist removeObserver:tok];
  [_distributedTokens removeAllObjects];

  if (_observingAppAppearance && NSApp != nil) {
    [NSApp removeObserver:self
               forKeyPath:@"effectiveAppearance"
                  context:&kNvCoreAppearanceKvoContext];
  }
  _observingAppAppearance = NO;
#elif TARGET_OS_IPHONE && !TARGET_OS_WATCH
  if (@available(iOS 17.0, tvOS 17.0, visionOS 1.0, *)) {
    for (UIWindowScene* ws in _sceneTraitRegs) {
      id<UITraitChangeRegistration> reg = [_sceneTraitRegs objectForKey:ws];
      if (reg != nil) [ws unregisterForTraitChanges:reg];
    }
    [_sceneTraitRegs removeAllObjects];
  }
  _lastObservedScheme = 0u;
#endif
}

#if TARGET_OS_IPHONE && !TARGET_OS_WATCH
- (void)_attachUiKitTraitObservers {
  NvSystemEnvAppleTheme cur;
  nv_read_live_theme_impl(&cur);
  BOOL schemeChanged = (_lastObservedScheme != 0u && cur.color_scheme != _lastObservedScheme);
  _lastObservedScheme = cur.color_scheme;

  if (@available(iOS 17.0, tvOS 17.0, visionOS 1.0, *)) {
    __weak NvAppleSystemEnvCoreObserver* weakSelf = self;
    NSArray<UITrait>* traits = @[
      UITraitUserInterfaceStyle.class,
      UITraitAccessibilityContrast.class,
      UITraitDisplayScale.class,
      UITraitPreferredContentSizeCategory.class,
    ];
    for (UIScene* scene in UIApplication.sharedApplication.connectedScenes) {
      if (![scene isKindOfClass:[UIWindowScene class]]) continue;
      UIWindowScene* ws = (UIWindowScene*)scene;
      if ([_sceneTraitRegs objectForKey:ws] != nil) continue;
      id<UITraitChangeRegistration> reg = [ws registerForTraitChanges:traits
                                                          withHandler:^(__kindof id<UITraitEnvironment> env,
                                                                        UITraitCollection* prev) {
                                                            (void)env;
                                                            (void)prev;
                                                            NvAppleSystemEnvCoreObserver* strongSelf = weakSelf;
                                                            if (strongSelf == nil) return;
                                                            NvSystemEnvAppleTheme next;
                                                            nv_read_live_theme_impl(&next);
                                                            strongSelf->_lastObservedScheme = next.color_scheme;
                                                            [strongSelf _fireTheme];
                                                          }];
      if (reg != nil) [_sceneTraitRegs setObject:reg forKey:ws];
    }
  }
  if (schemeChanged) {
    [self _fireTheme];
  }
}
#endif

- (void)startObserving {
  pthread_mutex_lock(&_mu);
  _active = YES;
  _gen += 1u;
  uint64_t gen = _gen;
  pthread_mutex_unlock(&_mu);

  void (^block)(void) = ^{
    @autoreleasepool {
      [self _installOnMainForGen:gen];
    }
  };
  if ([NSThread isMainThread]) {
    block();
  } else {
    dispatch_async(dispatch_get_main_queue(), block);
  }
}

- (void)stopObserving {
  pthread_mutex_lock(&_mu);
  _active = NO;
  _gen += 1u;
  uint64_t gen = _gen;
  while (_inFlight > 0u && !pthread_equal(_cbThread, pthread_self())) {
    pthread_cond_wait(&_cv, &_mu);
  }
  pthread_mutex_unlock(&_mu);

  void (^block)(void) = ^{
    @autoreleasepool {
      pthread_mutex_lock(&_mu);
      BOOL stillStopped = (!_active && _gen == gen);
      pthread_mutex_unlock(&_mu);
      if (stillStopped) [self _uninstallOnMainIfNeeded];
    }
  };
  if ([NSThread isMainThread]) {
    block();
  } else {
    dispatch_async(dispatch_get_main_queue(), block);
  }
}

#if TARGET_OS_OSX
- (void)observeValueForKeyPath:(NSString*)keyPath
                      ofObject:(id)object
                        change:(NSDictionary<NSKeyValueChangeKey, id>*)change
                       context:(void*)context {
  if (context == &kNvCoreAppearanceKvoContext) {
    [self _fireTheme];
    return;
  }
  [super observeValueForKeyPath:keyPath ofObject:object change:change context:context];
}
#endif

@end

struct NvSystemEnvAppleObserver {
  void* retained_observer;
};

NvSystemEnvAppleObserver* nv_system_env_apple_observer_create(
    nv_system_env_apple_change_cb on_theme,
    nv_system_env_apple_change_cb on_locale,
    void* ctx) {
  @autoreleasepool {
    NvAppleSystemEnvCoreObserver* obj =
        [[NvAppleSystemEnvCoreObserver alloc] initWithOnTheme:on_theme onLocale:on_locale ctx:ctx];
    if (obj == nil) return NULL;
    NvSystemEnvAppleObserver* handle =
        (NvSystemEnvAppleObserver*)calloc(1u, sizeof(NvSystemEnvAppleObserver));
    if (handle == NULL) return NULL;
    handle->retained_observer = (void*)CFBridgingRetain(obj);
    return handle;
  }
}

void nv_system_env_apple_observer_start(NvSystemEnvAppleObserver* obs) {
  if (obs == NULL || obs->retained_observer == NULL) return;
  @autoreleasepool {
    NvAppleSystemEnvCoreObserver* obj =
        (__bridge NvAppleSystemEnvCoreObserver*)obs->retained_observer;
    [obj startObserving];
  }
}

void nv_system_env_apple_observer_stop(NvSystemEnvAppleObserver* obs) {
  if (obs == NULL || obs->retained_observer == NULL) return;
  @autoreleasepool {
    NvAppleSystemEnvCoreObserver* obj =
        (__bridge NvAppleSystemEnvCoreObserver*)obs->retained_observer;
    [obj stopObserving];
  }
}

void nv_system_env_apple_observer_destroy(NvSystemEnvAppleObserver* obs) {
  if (obs == NULL) return;
  @autoreleasepool {
    NvAppleSystemEnvCoreObserver* obj =
        (NvAppleSystemEnvCoreObserver*)CFBridgingRelease(obs->retained_observer);
    obs->retained_observer = NULL;
    free(obs);
    [obj stopObserving];
  }
}
