#import "ComponentHostInternal.h"
#import <nv/apple/text_core.h>
#import <nv/apple/text_layout.h>

#include <nv/host/view_prealloc.hpp>

#include <algorithm>

namespace {

uint64_t nv_apple_frame_budget_ns() noexcept {
  NSInteger fps = 60;
#if TARGET_OS_OSX
  if (@available(macOS 12.0, *)) {
    if (NSScreen *screen = NSScreen.mainScreen; screen != nil && screen.maximumFramesPerSecond > 0) {
      fps = screen.maximumFramesPerSecond;
    }
  }
#else
  if (UIScreen *screen = UIScreen.mainScreen; screen != nil && screen.maximumFramesPerSecond > 0) {
    fps = screen.maximumFramesPerSecond;
  }
#endif
  const NSInteger clamped = std::clamp<NSInteger>(fps, 60, 120);
  return 1'000'000'000ULL / static_cast<uint64_t>(clamped);
}

}  // namespace

/// OS memory pressure & Dynamic Type: flushes text caches and notifies runtime/plugins.
@implementation NvAppleComponentHost (MemoryPressure)

- (void)notifyMemoryPressure:(NvMemoryPressureLevel)level {
  [self _disarmIdlePreallocObserver];
  [NvAppleTextLayout clearSharedCache];
  nv_apple_text_clear_font_cache();
  (void)_session.notify_memory_pressure(level);
  [_reconciler notifyMemoryPressure:level];
}

- (NSUInteger)preallocPoolCount { return _reconciler.preallocPoolCount; }

- (uint32_t)runIdlePreallocSlice {
  if (_tornDown || _reconciling) return 0u;
  return [_reconciler preallocateIdleViewsWithBudgetNs:nv_apple_frame_budget_ns()];
}

- (NSUInteger)drainPreallocPool {
  [self _disarmIdlePreallocObserver];
  return [_reconciler drainPreallocPool];
}

- (void)resumePreallocAfterMemoryPressure {
  if (_tornDown) return;
  [_reconciler resumePreallocAfterMemoryPressure];
  [self _armIdlePreallocObserver];
}

- (void)_armIdlePreallocObserver {
  if (_tornDown || _idlePreallocObserver != nullptr || !_reconciler.needsIdlePrealloc) return;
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
        if (strongSelf->_reconciling) return;
        (void)[strongSelf->_reconciler preallocateIdleViewsWithBudgetNs:nv_apple_frame_budget_ns()];
        if (!strongSelf->_reconciler.needsIdlePrealloc) [strongSelf _disarmIdlePreallocObserver];
      });
  if (_idlePreallocObserver != nullptr) {
    CFRunLoopAddObserver(CFRunLoopGetMain(), _idlePreallocObserver, kCFRunLoopCommonModes);
  }
}

- (void)_disarmIdlePreallocObserver {
  if (_idlePreallocObserver != nullptr) {
    CFRunLoopRemoveObserver(CFRunLoopGetMain(), _idlePreallocObserver, kCFRunLoopCommonModes);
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
  nv_apple_text_clear_font_cache();
  (void)_session.set_paragraph_measurer(&nv::apple::native_paragraph_measure,
                                        &nv::apple::native_paragraph_hit_test, nullptr);
  [_reconciler forceResync];
  const uint64_t syncBefore = _syncGeneration;
  [self renderFrame];
  if (_syncGeneration == syncBefore && _reconciler.mountedViewCount > 0u) {
    [self syncNativeViewsFromHost];
  }
}

- (void)_installMemoryPressureObservers {
  __weak NvAppleComponentHost *weakSelf = self;
#if TARGET_OS_OSX
  dispatch_source_t source = dispatch_source_create(
      DISPATCH_SOURCE_TYPE_MEMORYPRESSURE,
      0,
      DISPATCH_MEMORYPRESSURE_WARN | DISPATCH_MEMORYPRESSURE_CRITICAL,
      dispatch_get_main_queue());
  if (source != nil) {
    dispatch_source_set_event_handler(source, ^{
      NvAppleComponentHost *strongSelf = weakSelf;
      if (strongSelf == nil || strongSelf->_memoryPressureSource == nil) return;
      const unsigned long flags = dispatch_source_get_data(strongSelf->_memoryPressureSource);
      const NvMemoryPressureLevel level = (flags & DISPATCH_MEMORYPRESSURE_CRITICAL) != 0u
                                               ? NV_MEMORY_PRESSURE_CRITICAL
                                               : NV_MEMORY_PRESSURE_MODERATE;
      [strongSelf notifyMemoryPressure:level];
    });
    dispatch_resume(source);
    _memoryPressureSource = source;
  }
  (void)_session.set_reduced_motion([[NSWorkspace sharedWorkspace] accessibilityDisplayShouldReduceMotion] ? true : false);
  _reduceMotionObserver = [[[NSWorkspace sharedWorkspace] notificationCenter]
      addObserverForName:NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification
                  object:nil
                   queue:[NSOperationQueue mainQueue]
              usingBlock:^(NSNotification * _Nonnull note) {
                (void)note;
                NvAppleComponentHost *strongSelf = weakSelf;
                if (strongSelf != nil && !strongSelf->_tornDown) {
                  (void)strongSelf->_session.set_reduced_motion(
                      [[NSWorkspace sharedWorkspace] accessibilityDisplayShouldReduceMotion] ? true : false);
                }
              }];
#else
  NSNotificationCenter *center = [NSNotificationCenter defaultCenter];
  (void)_session.set_reduced_motion(UIAccessibilityIsReduceMotionEnabled() ? true : false);
  _reduceMotionObserver = [center addObserverForName:UIAccessibilityReduceMotionStatusDidChangeNotification
                                              object:nil
                                               queue:[NSOperationQueue mainQueue]
                                          usingBlock:^(NSNotification * _Nonnull note) {
                                            (void)note;
                                            NvAppleComponentHost *strongSelf = weakSelf;
                                            if (strongSelf != nil && !strongSelf->_tornDown) {
                                              (void)strongSelf->_session.set_reduced_motion(
                                                  UIAccessibilityIsReduceMotionEnabled() ? true : false);
                                            }
                                          }];
  _memoryWarningObserver = [center addObserverForName:UIApplicationDidReceiveMemoryWarningNotification
                                               object:nil
                                                queue:[NSOperationQueue mainQueue]
                                           usingBlock:^(NSNotification * _Nonnull note) {
                                             (void)note;
                                             NvAppleComponentHost *strongSelf = weakSelf;
                                             if (strongSelf != nil) {
                                               [strongSelf notifyMemoryPressure:NV_MEMORY_PRESSURE_CRITICAL];
                                             }
                                           }];
  _didEnterBackgroundObserver = [center addObserverForName:UIApplicationDidEnterBackgroundNotification
                                                    object:nil
                                                     queue:[NSOperationQueue mainQueue]
                                                usingBlock:^(NSNotification * _Nonnull note) {
                                                  (void)note;
                                                  NvAppleComponentHost *strongSelf = weakSelf;
                                                  if (strongSelf != nil) {
                                                    [strongSelf notifyMemoryPressure:NV_MEMORY_PRESSURE_BACKGROUND];
                                                  }
                                                }];
#endif
  [self _armIdlePreallocObserver];
}

- (void)_removeMemoryPressureObservers {
  [self _disarmIdlePreallocObserver];
#if TARGET_OS_OSX
  if (_memoryPressureSource != nil) {
    dispatch_source_cancel(_memoryPressureSource);
    _memoryPressureSource = nil;
  }
  if (_reduceMotionObserver != nil) {
    [[[NSWorkspace sharedWorkspace] notificationCenter] removeObserver:_reduceMotionObserver];
    _reduceMotionObserver = nil;
  }
#else
  NSNotificationCenter *center = [NSNotificationCenter defaultCenter];
  if (_reduceMotionObserver != nil) {
    [center removeObserver:_reduceMotionObserver];
    _reduceMotionObserver = nil;
  }
  if (_memoryWarningObserver != nil) {
    [center removeObserver:_memoryWarningObserver];
    _memoryWarningObserver = nil;
  }
  if (_didEnterBackgroundObserver != nil) {
    [center removeObserver:_didEnterBackgroundObserver];
    _didEnterBackgroundObserver = nil;
  }
#endif
}

@end
