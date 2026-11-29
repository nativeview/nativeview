#import "NveSystemEnvApple.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#if TARGET_OS_IPHONE
#import <UIKit/UIKit.h>
#else
#import <AppKit/AppKit.h>
#endif

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <functional>
#include <mutex>
#include <string>

static void *const kNveAppearanceKvoContext = const_cast<void *>(static_cast<const void *>(&kNveAppearanceKvoContext));

@interface NveAppleSystemEnvObserver : NSObject
- (instancetype)initWithOnTheme:(std::function<void()>)onTheme
                       onLocale:(std::function<void()>)onLocale;
- (void)start;
- (void)stop;
@end

@implementation NveAppleSystemEnvObserver {
  std::function<void()> _onTheme;
  std::function<void()> _onLocale;
  NSMutableArray<id<NSObject>> *_defaultTokens;
#if !TARGET_OS_IPHONE
  NSMutableArray<id<NSObject>> *_workspaceTokens;
  NSMutableArray<id<NSObject>> *_distributedTokens;
  BOOL _observingAppAppearance;
#endif
  BOOL _started;
}

- (instancetype)initWithOnTheme:(std::function<void()>)onTheme
                       onLocale:(std::function<void()>)onLocale {
  if ((self = [super init])) {
    _onTheme = std::move(onTheme);
    _onLocale = std::move(onLocale);
    _defaultTokens = [NSMutableArray array];
#if !TARGET_OS_IPHONE
    _workspaceTokens = [NSMutableArray array];
    _distributedTokens = [NSMutableArray array];
#endif
  }
  return self;
}

- (void)dealloc {
  [self stop];
}

- (void)_fireTheme {
  if (_onTheme) _onTheme();
}

- (void)_fireLocale {
  if (_onLocale) _onLocale();
}

- (void)start {
  if (_started) return;
  _started = YES;
  __weak NveAppleSystemEnvObserver *weakSelf = self;
  NSNotificationCenter *dc = [NSNotificationCenter defaultCenter];

  NSOperationQueue *mainQueue = [NSOperationQueue mainQueue];
  auto addDefault = ^(NSNotificationName name, BOOL isLocale) {
    id<NSObject> tok = [dc addObserverForName:name
                                       object:nil
                                        queue:mainQueue
                                   usingBlock:^(NSNotification * _Nonnull note) {
                                     (void)note;
                                     NveAppleSystemEnvObserver *strongSelf = weakSelf;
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

#if TARGET_OS_IPHONE
  addDefault(UIAccessibilityReduceMotionStatusDidChangeNotification, NO);
  addDefault(UIAccessibilityReduceTransparencyStatusDidChangeNotification, NO);
  addDefault(UIAccessibilityDarkerSystemColorsStatusDidChangeNotification, NO);
  addDefault(UIContentSizeCategoryDidChangeNotification, NO);
#else
  addDefault(NSApplicationDidChangeScreenParametersNotification, NO);

  NSNotificationCenter *wsCenter = [[NSWorkspace sharedWorkspace] notificationCenter];
  id<NSObject> wsTok = [wsCenter addObserverForName:NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification
                                             object:nil
                                              queue:mainQueue
                                         usingBlock:^(NSNotification * _Nonnull note) {
                                           (void)note;
                                           [weakSelf _fireTheme];
                                         }];
  if (wsTok != nil) [_workspaceTokens addObject:wsTok];

  NSDistributedNotificationCenter *dist = [NSDistributedNotificationCenter defaultCenter];
  for (NSNotificationName name in @[ @"AppleInterfaceThemeChangedNotification", @"AppleColorPreferencesChangedNotification" ]) {
    id<NSObject> dTok = [dist addObserverForName:name
                                          object:nil
                                           queue:mainQueue
                                      usingBlock:^(NSNotification * _Nonnull note) {
                                        (void)note;
                                        [weakSelf _fireTheme];
                                      }];
    if (dTok != nil) [_distributedTokens addObject:dTok];
  }

  if (NSApp != nil) {
    [NSApp addObserver:self
            forKeyPath:@"effectiveAppearance"
               options:NSKeyValueObservingOptionNew
               context:kNveAppearanceKvoContext];
    _observingAppAppearance = YES;
  }
#endif
}

- (void)stop {
  if (!_started) return;
  _started = NO;
  NSNotificationCenter *dc = [NSNotificationCenter defaultCenter];
  for (id<NSObject> tok in _defaultTokens) [dc removeObserver:tok];
  [_defaultTokens removeAllObjects];

#if !TARGET_OS_IPHONE
  NSNotificationCenter *wsCenter = [[NSWorkspace sharedWorkspace] notificationCenter];
  for (id<NSObject> tok in _workspaceTokens) [wsCenter removeObserver:tok];
  [_workspaceTokens removeAllObjects];

  NSDistributedNotificationCenter *dist = [NSDistributedNotificationCenter defaultCenter];
  for (id<NSObject> tok in _distributedTokens) [dist removeObserver:tok];
  [_distributedTokens removeAllObjects];

  if (_observingAppAppearance && NSApp != nil) {
    [NSApp removeObserver:self forKeyPath:@"effectiveAppearance" context:kNveAppearanceKvoContext];
  }
  _observingAppAppearance = NO;
#endif
}

#if !TARGET_OS_IPHONE
- (void)observeValueForKeyPath:(NSString *)keyPath
                      ofObject:(id)object
                        change:(NSDictionary<NSKeyValueChangeKey, id> *)change
                       context:(void *)context {
  if (context == kNveAppearanceKvoContext) {
    [self _fireTheme];
    return;
  }
  [super observeValueForKeyPath:keyPath ofObject:object change:change context:context];
}
#endif

@end

namespace nve::system_env::apple {

namespace {

constexpr uint32_t kAppleDefaultAccentRgba = 0x007AFFFFu;

uint32_t pack_rgba(double r, double g, double b, double a) noexcept {
  auto chan = [](double v) -> uint32_t {
    const double clamped = std::clamp(std::isfinite(v) ? v : 0.0, 0.0, 1.0);
    return static_cast<uint32_t>(std::lround(clamped * 255.0)) & 0xFFu;
  };
  return (chan(r) << 24u) | (chan(g) << 16u) | (chan(b) << 8u) | chan(a);
}

uint16_t clamp_u16(double value, uint16_t fallback) noexcept {
  if (!std::isfinite(value) || value <= 0.0) return fallback;
  const double rounded = std::round(value);
  if (rounded < 1.0) return 1u;
  if (rounded > 65535.0) return 65535u;
  return static_cast<uint16_t>(rounded);
}

std::string utf8_from_nsstring(NSString *s) {
  if (s == nil || s.length == 0u) return {};
  NSData *data = [s dataUsingEncoding:NSUTF8StringEncoding];
  if (data == nil || data.length == 0u) return {};
  return std::string(static_cast<const char *>(data.bytes), data.length);
}

nve::hybrid::RawThemeSnapshot read_live_theme_on_main() {
  @autoreleasepool {
    nve::hybrid::RawThemeSnapshot snap{};
    snap.colorScheme = nve::hybrid::RawColorScheme::Light;
    snap.contrast = nve::hybrid::RawContrastLevel::Standard;
    snap.reducedMotion = false;
    snap.reducedTransparency = false;
    snap.accentRgba = kAppleDefaultAccentRgba;
    snap.fontScaleX1000 = 1000u;
    snap.scaleFactorX100 = 200u;

#if TARGET_OS_IPHONE
    UITraitCollection *traits = [UITraitCollection currentTraitCollection];
    CGFloat display_scale = traits.displayScale;
    for (UIScene *scene in UIApplication.sharedApplication.connectedScenes) {
      if (![scene isKindOfClass:[UIWindowScene class]]) continue;
      UIWindowScene *ws = (UIWindowScene *)scene;
      for (UIWindow *w in ws.windows) {
        if (w.isKeyWindow || !w.hidden) {
          traits = w.traitCollection;
          display_scale = ws.screen.scale;
          if (w.isKeyWindow) break;
        }
      }
      if (display_scale > 0.0) break;
    }

    switch (traits.userInterfaceStyle) {
      case UIUserInterfaceStyleDark:
        snap.colorScheme = nve::hybrid::RawColorScheme::Dark;
        break;
      case UIUserInterfaceStyleLight:
        snap.colorScheme = nve::hybrid::RawColorScheme::Light;
        break;
      default:
        snap.colorScheme = nve::hybrid::RawColorScheme::Unspecified;
        break;
    }

    if (UIAccessibilityDarkerSystemColorsEnabled() ||
        traits.accessibilityContrast == UIAccessibilityContrastHigh) {
      snap.contrast = nve::hybrid::RawContrastLevel::High;
    }
    snap.reducedMotion = UIAccessibilityIsReduceMotionEnabled() == YES;
    snap.reducedTransparency = UIAccessibilityIsReduceTransparencyEnabled() == YES;

    UIColor *accent = [UIColor.tintColor resolvedColorWithTraitCollection:traits];
    CGFloat r = 0.0, g = 0.0, b = 0.0, a = 1.0;
    if (accent != nil && [accent getRed:&r green:&g blue:&b alpha:&a]) {
      snap.accentRgba = pack_rgba(r, g, b, a);
    }

    const CGFloat scaled = [[UIFontMetrics defaultMetrics] scaledValueForValue:17.0 compatibleWithTraitCollection:traits];
    const double ratio = std::clamp(static_cast<double>(scaled) / 17.0, 0.5, 3.5);
    snap.fontScaleX1000 = clamp_u16(ratio * 1000.0, 1000u);
    snap.scaleFactorX100 = clamp_u16((display_scale > 0.0 ? display_scale : 2.0) * 100.0, 200u);
#else
    if (NSApp != nil) {
      NSAppearance *appearance = NSApp.effectiveAppearance;
      if (appearance != nil) {
        NSAppearanceName match =
            [appearance bestMatchFromAppearancesWithNames:@[ NSAppearanceNameAqua, NSAppearanceNameDarkAqua ]];
        snap.colorScheme = [match isEqualToString:NSAppearanceNameDarkAqua]
                               ? nve::hybrid::RawColorScheme::Dark
                               : nve::hybrid::RawColorScheme::Light;
      }
    } else {
      NSString *style = [[NSUserDefaults standardUserDefaults] stringForKey:@"AppleInterfaceStyle"];
      if (style != nil && [style caseInsensitiveCompare:@"Dark"] == NSOrderedSame) {
        snap.colorScheme = nve::hybrid::RawColorScheme::Dark;
      }
    }

    NSWorkspace *ws = [NSWorkspace sharedWorkspace];
    if (ws != nil) {
      if (ws.accessibilityDisplayShouldIncreaseContrast) {
        snap.contrast = nve::hybrid::RawContrastLevel::High;
      }
      snap.reducedMotion = ws.accessibilityDisplayShouldReduceMotion == YES;
      snap.reducedTransparency = ws.accessibilityDisplayShouldReduceTransparency == YES;
    }

    NSColor *accent = [[NSColor controlAccentColor] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    if (accent != nil) {
      snap.accentRgba = pack_rgba(accent.redComponent, accent.greenComponent, accent.blueComponent, accent.alphaComponent);
    }

    if (@available(macOS 11.0, *)) {
      NSFont *body = [NSFont preferredFontForTextStyle:NSFontTextStyleBody options:@{}];
      if (body != nil && body.pointSize > 0.0) {
        const double ratio = std::clamp(static_cast<double>(body.pointSize) / 13.0, 0.5, 3.5);
        snap.fontScaleX1000 = clamp_u16(ratio * 1000.0, 1000u);
      }
    }

    NSScreen *screen = [NSScreen mainScreen];
    const CGFloat scale = screen != nil && screen.backingScaleFactor > 0.0 ? screen.backingScaleFactor : 2.0;
    snap.scaleFactorX100 = clamp_u16(scale * 100.0, 200u);
#endif
    return snap;
  }
}

nve::hybrid::RawThemeSnapshot read_live_theme() {
  if (NSThread.isMainThread) {
    return read_live_theme_on_main();
  }
  __block nve::hybrid::RawThemeSnapshot snap{};
  dispatch_sync(dispatch_get_main_queue(), ^{
    snap = read_live_theme_on_main();
  });
  return snap;
}

nve::hybrid::LocaleSnapshot read_live_locale() {
  @autoreleasepool {
    NSLocale *current = [NSLocale autoupdatingCurrentLocale];
    NSString *preferred = NSLocale.preferredLanguages.firstObject;
    if (preferred.length == 0u) preferred = current.localeIdentifier;
    if (preferred.length == 0u) preferred = @"en-US";

    NSDictionary<NSString *, NSString *> *comps = [NSLocale componentsFromLocaleIdentifier:preferred];
    NSString *lang_ns = comps[NSLocaleLanguageCode];
    if (lang_ns.length == 0u) lang_ns = current.languageCode;
    if (lang_ns.length == 0u) lang_ns = @"en";
    NSString *region_ns = comps[NSLocaleCountryCode];
    if (region_ns.length == 0u) region_ns = current.countryCode;

    std::string language = utf8_from_nsstring(lang_ns.lowercaseString);
    if (language.empty()) language = "en";
    std::string region = region_ns.length > 0u ? utf8_from_nsstring(region_ns.uppercaseString) : std::string{};
    std::string tag = region.empty() ? language : (language + "-" + region);

    const NSLocaleLanguageDirection dir = [NSLocale characterDirectionForLanguage:lang_ns];
    const nve::hybrid::TextDirection text_dir =
        (dir == NSLocaleLanguageDirectionRightToLeft) ? nve::hybrid::TextDirection::Rtl : nve::hybrid::TextDirection::Ltr;

    NSString *time_fmt = [NSDateFormatter dateFormatFromTemplate:@"j" options:0 locale:current];
    const bool uses_24h = (time_fmt != nil) && ([time_fmt rangeOfString:@"a"].location == NSNotFound);

    NSString *tz_ns = [NSTimeZone localTimeZone].name;
    std::string timezone = tz_ns.length > 0u ? utf8_from_nsstring(tz_ns) : std::string("UTC");

    nve::hybrid::LocaleSnapshot out{};
    out.tag = std::move(tag);
    out.language = std::move(language);
    out.region = std::move(region);
    out.textDirection = text_dir;
    out.uses24hClock = uses_24h;
    out.timezone = std::move(timezone);
    return out;
  }
}

}  // namespace

struct AppleSystemEnvHost::State {
  std::mutex mu;
  NveDirectEventSink sink{nullptr, nullptr};
  uint64_t observer_gen = 0u;
  NveAppleSystemEnvObserver *observer = nil;
};

AppleSystemEnvHost::AppleSystemEnvHost() : state_(std::make_shared<State>()) {}

AppleSystemEnvHost::~AppleSystemEnvHost() {
  stopObserving();
}

nve::hybrid::RawThemeSnapshot AppleSystemEnvHost::getTheme(NveSurfaceToken /*surface*/) {
  return read_live_theme();
}

nve::hybrid::LocaleSnapshot AppleSystemEnvHost::getLocale(NveSurfaceToken /*surface*/) {
  return read_live_locale();
}

void AppleSystemEnvHost::startObserving(NveDirectEventSink sink) {
  std::weak_ptr<State> weak_state = state_;
  NveAppleSystemEnvObserver *observer = nil;
  uint64_t gen = 0u;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->sink = sink;
    gen = ++state_->observer_gen;
    if (state_->observer == nil) {
      observer = [[NveAppleSystemEnvObserver alloc]
          initWithOnTheme:[weak_state]() {
            auto st = weak_state.lock();
            if (!st) return;
            NveDirectEventSink cur{nullptr, nullptr};
            {
              std::lock_guard<std::mutex> inner(st->mu);
              cur = st->sink;
            }
            if (cur.emit_fn != nullptr) {
              (void)nve::hybrid::SystemEnvHostRegistration::pushThemeChanged(
                  cur, NveSurfaceToken{0u, 0u}, read_live_theme());
            }
          }
          onLocale:[weak_state]() {
            auto st = weak_state.lock();
            if (!st) return;
            NveDirectEventSink cur{nullptr, nullptr};
            {
              std::lock_guard<std::mutex> inner(st->mu);
              cur = st->sink;
            }
            if (cur.emit_fn != nullptr) {
              (void)nve::hybrid::SystemEnvHostRegistration::pushLocaleChanged(
                  cur, NveSurfaceToken{0u, 0u}, read_live_locale());
            }
          }];
      state_->observer = observer;
    } else {
      // Reuse the existing observer and still schedule an idempotent `[observer start]` for the
      // bumped `observer_gen` so back-to-back off-main calls cannot strand it unstarted.
      observer = state_->observer;
    }
  }
  if (observer != nil) {
    auto state = state_;
    auto start_block = ^{
      @autoreleasepool {
        {
          std::lock_guard<std::mutex> lock(state->mu);
          if (state->observer_gen != gen || state->observer != observer) return;
        }
        [observer start];
      }
    };
    if (NSThread.isMainThread) {
      start_block();
    } else {
      dispatch_async(dispatch_get_main_queue(), start_block);
    }
  }
  if (sink.emit_fn != nullptr) {
    (void)nve::hybrid::SystemEnvHostRegistration::pushThemeChanged(
        sink, NveSurfaceToken{0u, 0u}, read_live_theme());
    (void)nve::hybrid::SystemEnvHostRegistration::pushLocaleChanged(
        sink, NveSurfaceToken{0u, 0u}, read_live_locale());
  }
}

void AppleSystemEnvHost::stopObserving() {
  NveAppleSystemEnvObserver *old_observer = nil;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->sink = NveDirectEventSink{nullptr, nullptr};
    ++state_->observer_gen;
    old_observer = state_->observer;
    state_->observer = nil;
  }
  if (old_observer != nil) {
    auto stop_block = ^{
      @autoreleasepool {
        [old_observer stop];
      }
    };
    if (NSThread.isMainThread) {
      stop_block();
    } else {
      dispatch_async(dispatch_get_main_queue(), stop_block);
    }
  }
}

int32_t AppleSystemEnvHost::notifyThemeChanged(
    std::optional<nve::hybrid::RawThemeSnapshot> override_snapshot, NveSurfaceToken target) {
  NveDirectEventSink cur{nullptr, nullptr};
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    cur = state_->sink;
  }
  if (cur.emit_fn == nullptr) return NVE_MOD_UNSUPPORTED;
  const auto snap = override_snapshot.has_value() ? *override_snapshot : read_live_theme();
  return nve::hybrid::SystemEnvHostRegistration::pushThemeChanged(cur, target, snap);
}

int32_t AppleSystemEnvHost::notifyLocaleChanged(
    std::optional<nve::hybrid::LocaleSnapshot> override_locale, NveSurfaceToken target) {
  NveDirectEventSink cur{nullptr, nullptr};
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    cur = state_->sink;
  }
  if (cur.emit_fn == nullptr) return NVE_MOD_UNSUPPORTED;
  const auto loc = override_locale.has_value() ? *override_locale : read_live_locale();
  return nve::hybrid::SystemEnvHostRegistration::pushLocaleChanged(cur, target, loc);
}

}  // namespace nve::system_env::apple
