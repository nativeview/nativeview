#import "ComponentHostInternal.h"
#import <nv/apple/text_core.h>
#import <nv/apple/text_layout.h>

/// OS memory pressure & Dynamic Type: flushes text caches and notifies runtime/plugins.
@implementation NvAppleComponentHost (MemoryPressure)

- (void)notifyMemoryPressure:(NvMemoryPressureLevel)level {
  [NvAppleTextLayout clearSharedCache];
  nv_apple_text_clear_font_cache();
  (void)_session.notify_memory_pressure(level);
  [_reconciler notifyMemoryPressure:level];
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
  [self renderFrame];
  if (_reconciler.mountedViewCount > 0u) {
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
  _contentSizeCategoryObserver = [center addObserverForName:UIContentSizeCategoryDidChangeNotification
                                                     object:nil
                                                      queue:[NSOperationQueue mainQueue]
                                                 usingBlock:^(NSNotification * _Nonnull note) {
                                                   (void)note;
                                                   NvAppleComponentHost *strongSelf = weakSelf;
                                                   if (strongSelf != nil && !strongSelf->_tornDown) {
                                                     [strongSelf invalidateForDynamicTypeChange];
                                                   }
                                                 }];
#endif
}

- (void)_removeMemoryPressureObservers {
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
  if (_contentSizeCategoryObserver != nil) {
    [center removeObserver:_contentSizeCategoryObserver];
    _contentSizeCategoryObserver = nil;
  }
#endif
}

@end
