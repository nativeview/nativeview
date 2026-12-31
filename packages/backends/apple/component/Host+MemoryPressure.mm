#import "HostInternal.h"
#import <nv/apple/text_core.h>
#import <nv/apple/text_fast_path.h>
#import <nv/apple/text_layout.h>

#import <CoreText/CoreText.h>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstring>

namespace {

std::atomic<bool> g_text_stack_prewarmed{false};

uint64_t nv_apple_frame_budget_ns(NvPlatformView * _Nullable root) noexcept {
  NSInteger fps = 60;
#if TARGET_OS_OSX
  if (@available(macOS 12.0, *)) {
    NSScreen *screen = root.window.screen ?: NSScreen.mainScreen;
    if (screen != nil && screen.maximumFramesPerSecond > 0) fps = screen.maximumFramesPerSecond;
  }
#elif defined(TARGET_OS_VISION) && TARGET_OS_VISION
  (void)root;
  fps = 90;
#else
  UIScreen *screen = nil;
  if (@available(iOS 13.0, tvOS 13.0, *)) {
    screen = root.window.windowScene.screen;
  }
  if (screen == nil) {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    screen = UIScreen.mainScreen;
#pragma clang diagnostic pop
  }
  if (screen != nil && screen.maximumFramesPerSecond > 0) fps = screen.maximumFramesPerSecond;
#endif
  const NSInteger clamped = std::clamp<NSInteger>(fps, 60, 120);
  return 1'000'000'000ULL / static_cast<uint64_t>(clamped);
}

}  // namespace

namespace nv::apple {

void prewarm_text_stack_async() noexcept {
  static dispatch_once_t onceToken;
  dispatch_once(&onceToken, ^{
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
      CTFontRef sysFont = CTFontCreateUIFontForLanguage(kCTFontUIFontSystem, 14.0, nullptr);
      if (sysFont != nullptr) {
        if (CTFontDescriptorRef desc = CTFontCopyFontDescriptor(sysFont); desc != nullptr) {
          if (CTFontRef matched = CTFontCreateWithFontDescriptor(desc, 14.0, nullptr); matched != nullptr) {
            CFRelease(matched);
          }
          CFRelease(desc);
        }
        const void *keys[] = {kCTFontAttributeName};
        const void *vals[] = {sysFont};
        CFDictionaryRef attrs = CFDictionaryCreate(
            kCFAllocatorDefault, keys, vals, 1,
            &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
        if (attrs != nullptr) {
          if (CFAttributedStringRef str = CFAttributedStringCreate(kCFAllocatorDefault, CFSTR("Ag"), attrs);
              str != nullptr) {
            if (CTFramesetterRef fs = CTFramesetterCreateWithAttributedString(str); fs != nullptr) {
              (void)CTFramesetterSuggestFrameSizeWithConstraints(
                  fs, CFRangeMake(0, 0), nullptr, CGSizeMake(200.0, 200.0), nullptr);
              CFRelease(fs);
            }
            CFRelease(str);
          }
          CFRelease(attrs);
        }
        CFRelease(sysFont);
      }
      g_text_stack_prewarmed.store(true, std::memory_order_release);
    });
  });
}

bool is_text_stack_prewarmed() noexcept {
  return g_text_stack_prewarmed.load(std::memory_order_acquire);
}

}  // namespace nv::apple

/// OS memory pressure & Dynamic Type: flushes text caches and notifies runtime/plugins.
@implementation NvAppleComponentHost (MemoryPressure)

- (void)notifyMemoryPressure:(NvMemoryPressureLevel)level {
  if (!NSThread.isMainThread) {
    __weak NvAppleComponentHost *weakSelf = self;
    dispatch_async(dispatch_get_main_queue(), ^{ [weakSelf notifyMemoryPressure:level]; });
    return;
  }
  [self _disarmIdlePreallocObserver];
  [NvAppleTextLayout clearSharedCache];
  [NvAppleSingleLineLineCache clearSharedCache];
  nv_apple_text_clear_font_cache();
  [self _syncTextScale];
  (void)_session.notify_memory_pressure(level);
  [_reconciler notifyMemoryPressure:level];
}

- (NSUInteger)preallocPoolCount {
  NSAssert(NSThread.isMainThread, @"preallocPoolCount must run on the main thread");
  return _reconciler.preallocPoolCount;
}

- (uint32_t)runIdlePreallocSlice {
  NSAssert(NSThread.isMainThread, @"runIdlePreallocSlice must run on the main thread");
  if (!NSThread.isMainThread || _tornDown || _reconciling || _displayLink != nil) return 0u;
  id<NvAppleComponentViewAdapter> adapter = _adapter;
  if (adapter == nil) {
    [self _disarmIdlePreallocObserver];
    return 0u;
  }
  BOOL factoryFailed = NO;
  const uint32_t allocated = [_reconciler preallocateIdleViewsWithBudgetNs:nv_apple_frame_budget_ns([adapter nvHostRootView])
                                                          lastFrameStartNs:_lastFrameStartNs
                                                            lastFrameEndNs:_lastFrameEndNs
                                                             factoryFailed:&factoryFailed];
  if (factoryFailed || !_reconciler.needsIdlePrealloc) [self _disarmIdlePreallocObserver];
  return allocated;
}

- (NSUInteger)drainPreallocPool {
  if (!NSThread.isMainThread) {
    __weak NvAppleComponentHost *weakSelf = self;
    dispatch_async(dispatch_get_main_queue(), ^{ (void)[weakSelf drainPreallocPool]; });
    return 0u;
  }
  [self _disarmIdlePreallocObserver];
  return [_reconciler drainPreallocPool];
}

- (void)resumePreallocAfterMemoryPressure {
  if (!NSThread.isMainThread) {
    __weak NvAppleComponentHost *weakSelf = self;
    dispatch_async(dispatch_get_main_queue(), ^{ [weakSelf resumePreallocAfterMemoryPressure]; });
    return;
  }
  if (_tornDown) return;
  [_reconciler resumePreallocAfterMemoryPressure];
  [self _armIdlePreallocObserver];
}

- (void)_armIdlePreallocObserver {
  if (_tornDown || _adapter == nil || _displayLink != nil || _idlePreallocObserver != nullptr ||
      !_reconciler.needsIdlePrealloc) {
    return;
  }
  __weak NvAppleComponentHost *weakSelf = self;
  _idlePreallocObserver = CFRunLoopObserverCreateWithHandler(
      kCFAllocatorDefault, kCFRunLoopBeforeWaiting, true, LONG_MAX,
      ^(CFRunLoopObserverRef observer, CFRunLoopActivity activity) {
        (void)activity;
        NvAppleComponentHost *strongSelf = weakSelf;
        if (strongSelf == nil || strongSelf->_tornDown) {
          if (observer != nullptr) CFRunLoopObserverInvalidate(observer);
          return;
        }
        if (strongSelf->_adapter == nil) {
          [strongSelf _disarmIdlePreallocObserver];
          return;
        }
        if (strongSelf->_reconciling || strongSelf->_displayLink != nil) return;
        BOOL factoryFailed = NO;
        (void)[strongSelf->_reconciler
            preallocateIdleViewsWithBudgetNs:nv_apple_frame_budget_ns([strongSelf->_adapter nvHostRootView])
                            lastFrameStartNs:strongSelf->_lastFrameStartNs
                              lastFrameEndNs:strongSelf->_lastFrameEndNs
                               factoryFailed:&factoryFailed];
        if (factoryFailed || !strongSelf->_reconciler.needsIdlePrealloc) {
          [strongSelf _disarmIdlePreallocObserver];
        }
      });
  if (_idlePreallocObserver != nullptr) {
    CFRunLoopAddObserver(CFRunLoopGetMain(), _idlePreallocObserver, kCFRunLoopDefaultMode);
  }
}

- (void)_disarmIdlePreallocObserver {
  if (_idlePreallocObserver != nullptr) {
    CFRunLoopRemoveObserver(CFRunLoopGetMain(), _idlePreallocObserver, kCFRunLoopDefaultMode);
    CFRunLoopObserverInvalidate(_idlePreallocObserver);
    CFRelease(_idlePreallocObserver);
    _idlePreallocObserver = nullptr;
  }
}

- (void)invalidateForDynamicTypeChange {
  if (_tornDown) return;
  if (_reconciling) {
    [self _deferToNextTurn:^(NvAppleComponentHost *host) { [host invalidateForDynamicTypeChange]; }];
    return;
  }
  [NvAppleTextLayout clearSharedCache];
  [NvAppleSingleLineLineCache clearSharedCache];
  nv_apple_text_clear_font_cache();
  [self _syncTextScale];
  (void)_session.set_paragraph_measurer(&nv::apple::native_paragraph_measure,
                                        &nv::apple::native_paragraph_hit_test, nullptr);
  (void)_session.set_paragraph_placeholder_measurer(&nv::apple::native_paragraph_layout_placeholders, nullptr);
  [_reconciler forceResync];
  const uint64_t syncBefore = _syncGeneration;
  [self renderFrame];
  if (_syncGeneration == syncBefore && _reconciler.mountedViewCount > 0u) {
    [self syncNativeViewsFromHost];
  }
}

@end

#if !TARGET_OS_OSX
// A sibling inherits the embedding environment even when the surface has an explicit style.
@interface NvAppleAmbientTraitView : UIView
@property (nonatomic, weak) NvAppleComponentHost *host;
@end

@implementation NvAppleAmbientTraitView
- (void)traitCollectionDidChange:(UITraitCollection *)previous API_DEPRECATED("Use trait registration", ios(8.0, 17.0), tvos(9.0, 17.0)) {
  [super traitCollectionDidChange:previous];
  UITraitCollection *traits = self.traitCollection;
  if (previous.userInterfaceStyle != traits.userInterfaceStyle ||
      previous.accessibilityContrast != traits.accessibilityContrast ||
      ![previous.preferredContentSizeCategory isEqualToString:traits.preferredContentSizeCategory]) {
    [self.host syncWindowTraits:traits];
  }
}
@end
#endif

@implementation NvAppleComponentHost (Appearance)

// Use the runtime's window latch for deduplication, wake coalescing and replay on reload.
// The app styles the root. Read its superview, then its window, then NSApp on macOS.
- (void)_pushWindowTrait:(uint32_t)event value:(uint32_t)value {
  const uint32_t word = CFSwapInt32HostToLittle(value);
  (void)_session.push_host_event(NV_SERVICE_WINDOW, event, {reinterpret_cast<const uint8_t *>(&word), sizeof(word)});
}

- (void)_pushTextScale:(float)scale {
  if (!std::isfinite(scale) || scale <= 0.0f) return;
  const float clamped = std::clamp(scale, 0.5f, 3.5f);
  uint32_t bits = 0u;
  std::memcpy(&bits, &clamped, sizeof(bits));
  [self _pushWindowTrait:NV_EVENT_WINDOW_TEXT_SCALE value:bits];
}

#if TARGET_OS_OSX
+ (BOOL)isDarkAppearance:(NSAppearance *)appearance {
  static NSArray *const names = @[ NSAppearanceNameAqua, NSAppearanceNameDarkAqua ];
  return [[(appearance ?: NSApp.effectiveAppearance) bestMatchFromAppearancesWithNames:names]
      isEqualToString:NSAppearanceNameDarkAqua];
}

static char appearanceContext;

- (void)_unbindWindowAppearance {
  [_appearanceSource removeObserver:self forKeyPath:@"effectiveAppearance" context:&appearanceContext];
  _appearanceSource = nil;
}

- (void)_bindWindowAppearance {
  if (_tornDown) return;
  NSView *root = [_adapter nvHostRootView];
  NSObject<NSAppearanceCustomization> *source = root.superview;
  if (!source) source = root.window;
  if (!source) source = NSApp;
  if (_appearanceSource == source) return;
  [self _unbindWindowAppearance];
  [self _syncContrast];
  [self _syncTextScale];
  _appearanceSource = source;
  [source addObserver:self forKeyPath:@"effectiveAppearance" options:NSKeyValueObservingOptionInitial
              context:&appearanceContext];
}

- (void)observeValueForKeyPath:(NSString *)path ofObject:(id)object
                       change:(NSDictionary<NSKeyValueChangeKey, id> *)change context:(void *)context {
  if (context != &appearanceContext) {
    [super observeValueForKeyPath:path ofObject:object change:change context:context];
    return;
  }
  if (!NSThread.isMainThread) {
    __weak NvAppleComponentHost *host = self;
    dispatch_async(dispatch_get_main_queue(), ^{ [host _syncWindowAppearance]; });
  } else if (object == _appearanceSource) {
    [self _syncWindowAppearance];
  }
}

- (void)_syncWindowAppearance {
  if (_tornDown || !_appearanceSource) return;
  NSAppearance *appearance = _appearanceSource.effectiveAppearance;
  [self _pushWindowTrait:NV_EVENT_WINDOW_COLOR_SCHEME
                   value:[NvAppleComponentHost isDarkAppearance:appearance] ? NV_COLOR_SCHEME_DARK : NV_COLOR_SCHEME_LIGHT];
}

- (void)_syncContrast {
  [self _pushWindowTrait:NV_EVENT_WINDOW_HIGH_CONTRAST
                   value:NSWorkspace.sharedWorkspace.accessibilityDisplayShouldIncreaseContrast];
}

- (void)_syncTextScale {
  float scale = 1.0f;
  if (@available(macOS 11.0, *)) {
    NSFont *body = [NSFont preferredFontForTextStyle:NSFontTextStyleBody options:@{}];
    if (body != nil && body.pointSize > 0.0) scale = static_cast<float>(body.pointSize / 13.0);
  }
  [self _pushTextScale:scale];
}
#else
- (void)syncWindowTraits:(UITraitCollection *)traits {
  if (_tornDown) return;
  if (traits.userInterfaceStyle != UIUserInterfaceStyleUnspecified) {
    [self _pushWindowTrait:NV_EVENT_WINDOW_COLOR_SCHEME
                     value:traits.userInterfaceStyle == UIUserInterfaceStyleDark ? NV_COLOR_SCHEME_DARK : NV_COLOR_SCHEME_LIGHT];
  }
  [self _pushContrastForTraits:traits];
  [self _pushTextScaleForTraits:traits];
}

- (void)_pushContrastForTraits:(UITraitCollection *)traits {
  [self _pushWindowTrait:NV_EVENT_WINDOW_HIGH_CONTRAST
                   value:traits.accessibilityContrast == UIAccessibilityContrastHigh || UIAccessibilityDarkerSystemColorsEnabled()];
}

- (void)_pushTextScaleForTraits:(UITraitCollection *)traits {
  const CGFloat scaled = [UIFontMetrics.defaultMetrics scaledValueForValue:1000.0 compatibleWithTraitCollection:traits];
  [self _pushTextScale:static_cast<float>(scaled / 1000.0)];
}

- (void)_syncTextScale {
  [self _pushTextScaleForTraits:_appearanceSource.traitCollection ?: [_adapter nvHostRootView].traitCollection];
}

- (void)_syncContrast {
  [self _pushContrastForTraits:_appearanceSource.traitCollection ?: [_adapter nvHostRootView].traitCollection];
}

- (void)_unbindWindowAppearance {
  UIView *source = _appearanceSource;
  _appearanceSource = nil;
  if (@available(iOS 17.0, tvOS 17.0, visionOS 1.0, *)) {
    if (_appearanceRegistration) [source unregisterForTraitChanges:_appearanceRegistration];
    _appearanceRegistration = nil;
  } else {
    _ambientTraitView.host = nil;
    // A deallocating parent clears weak references before it releases its own children.
    if (source && _ambientTraitView.superview == source) [_ambientTraitView removeFromSuperview];
    _ambientTraitView = nil;
  }
}

- (void)_bindWindowAppearance {
  if (_tornDown) return;
  UIView *root = [_adapter nvHostRootView];
  UIView *source = root.superview ?: root.window;
  if (!source) {
    [self syncWindowTraits:root.traitCollection];
    return;
  }
  if (_appearanceSource == source && (!_ambientTraitView || _ambientTraitView.superview == source)) {
    // The parent may have joined a scene since the surface was embedded.
    [self syncWindowTraits:source.traitCollection];
    return;
  }
  [self _unbindWindowAppearance];
  _appearanceSource = source;
  if (@available(iOS 17.0, tvOS 17.0, visionOS 1.0, *)) {
    __weak NvAppleComponentHost *weakSelf = self;
    _appearanceRegistration = [source registerForTraitChanges:@[
      UITraitUserInterfaceStyle.class, UITraitAccessibilityContrast.class,
      UITraitPreferredContentSizeCategory.class
    ]
        withHandler:^(__kindof id<UITraitEnvironment> environment, UITraitCollection *) {
          [weakSelf syncWindowTraits:environment.traitCollection];
        }];
  } else {
    _ambientTraitView = [[NvAppleAmbientTraitView alloc] initWithFrame:CGRectZero];
    _ambientTraitView.hidden = YES;
    _ambientTraitView.userInteractionEnabled = NO;
    [source addSubview:_ambientTraitView];
    _ambientTraitView.host = self;
  }
  [self syncWindowTraits:source.traitCollection];
}
#endif

@end

@implementation NvAppleComponentHost (SystemObservers)

- (void)_syncReducedMotion {
#if TARGET_OS_OSX
  const BOOL reduced = [[NSWorkspace sharedWorkspace] accessibilityDisplayShouldReduceMotion];
#else
  const BOOL reduced = UIAccessibilityIsReduceMotionEnabled();
#endif
  [_reconciler setReducedMotion:reduced];
  (void)_session.set_reduced_motion(reduced);
}

- (void)_installMemoryPressureObservers {
  [self _bindWindowAppearance];
  __weak NvAppleComponentHost *weakSelf = self;
#if TARGET_OS_OSX
  dispatch_source_t source = dispatch_source_create(
      DISPATCH_SOURCE_TYPE_MEMORYPRESSURE,
      0,
      DISPATCH_MEMORYPRESSURE_NORMAL | DISPATCH_MEMORYPRESSURE_WARN | DISPATCH_MEMORYPRESSURE_CRITICAL,
      dispatch_get_main_queue());
  if (source != nil) {
    dispatch_source_set_event_handler(source, ^{
      NvAppleComponentHost *strongSelf = weakSelf;
      if (strongSelf == nil || strongSelf->_memoryPressureSource == nil) return;
      const unsigned long flags = dispatch_source_get_data(strongSelf->_memoryPressureSource);
      if ((flags & (DISPATCH_MEMORYPRESSURE_WARN | DISPATCH_MEMORYPRESSURE_CRITICAL)) != 0u) {
        const NvMemoryPressureLevel level = (flags & DISPATCH_MEMORYPRESSURE_CRITICAL) != 0u
                                                ? NV_MEMORY_PRESSURE_CRITICAL
                                                : NV_MEMORY_PRESSURE_MODERATE;
        [strongSelf notifyMemoryPressure:level];
      } else if ((flags & DISPATCH_MEMORYPRESSURE_NORMAL) != 0u) {
        [strongSelf resumePreallocAfterMemoryPressure];
      }
    });
    dispatch_resume(source);
    _memoryPressureSource = source;
  }
#endif
  [self _syncReducedMotion];
  NSNotificationCenter *center = [self _systemNotificationCenter];
  auto observe = ^id(NSNotificationName name, void (^callback)(NvAppleComponentHost *)) {
    return [center addObserverForName:name object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *) {
      NvAppleComponentHost *host = weakSelf;
      if (host && !host->_tornDown) callback(host);
    }];
  };
  _systemObservers = @[
#if TARGET_OS_OSX
    observe(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification, ^(NvAppleComponentHost *host) {
      [host _syncContrast];
      [host _syncReducedMotion];
      [host _syncTextScale];
    }),
#else
    observe(UIAccessibilityDarkerSystemColorsStatusDidChangeNotification, ^(NvAppleComponentHost *host) { [host _syncContrast]; }),
    observe(UIAccessibilityReduceMotionStatusDidChangeNotification, ^(NvAppleComponentHost *host) { [host _syncReducedMotion]; }),
    observe(UIContentSizeCategoryDidChangeNotification, ^(NvAppleComponentHost *host) { [host invalidateForDynamicTypeChange]; }),
    observe(UIApplicationDidReceiveMemoryWarningNotification, ^(NvAppleComponentHost *host) { [host notifyMemoryPressure:NV_MEMORY_PRESSURE_CRITICAL]; }),
    observe(UIApplicationDidEnterBackgroundNotification, ^(NvAppleComponentHost *host) { [host notifyMemoryPressure:NV_MEMORY_PRESSURE_BACKGROUND]; }),
    observe(UIApplicationWillEnterForegroundNotification, ^(NvAppleComponentHost *host) { [host resumePreallocAfterMemoryPressure]; }),
#endif
  ];
  [self _armIdlePreallocObserver];
}

- (void)_removeMemoryPressureObservers {
  [self _disarmIdlePreallocObserver];
#if TARGET_OS_OSX
  if (_memoryPressureSource != nil) {
    dispatch_source_cancel(_memoryPressureSource);
    _memoryPressureSource = nil;
  }
#endif
  [self _unbindWindowAppearance];
  NSNotificationCenter *center = [self _systemNotificationCenter];
  for (id token in _systemObservers) [center removeObserver:token];
  _systemObservers = nil;
}

- (NSNotificationCenter *)_systemNotificationCenter {
#if TARGET_OS_OSX
  return NSWorkspace.sharedWorkspace.notificationCenter;
#else
  return NSNotificationCenter.defaultCenter;
#endif
}

@end
