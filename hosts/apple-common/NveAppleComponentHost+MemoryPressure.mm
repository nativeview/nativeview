#import "NveAppleComponentHostInternal.h"
#import "NveAppleImageCache.h"

/// OS memory pressure: trims every image cache and, when critical, the reconciler's inline images.
@implementation NveAppleComponentHost (MemoryPressure)

- (void)_installMemoryPressureObservers {
  __weak NveAppleComponentHost *weakSelf = self;
#if TARGET_OS_OSX
  dispatch_source_t source = dispatch_source_create(
      DISPATCH_SOURCE_TYPE_MEMORYPRESSURE,
      0,
      DISPATCH_MEMORYPRESSURE_WARN | DISPATCH_MEMORYPRESSURE_CRITICAL,
      dispatch_get_main_queue());
  if (source != nil) {
    dispatch_source_set_event_handler(source, ^{
      NveAppleComponentHost *strongSelf = weakSelf;
      if (strongSelf == nil || strongSelf->_memoryPressureSource == nil) return;
      const unsigned long flags = dispatch_source_get_data(strongSelf->_memoryPressureSource);
      const auto level = (flags & DISPATCH_MEMORYPRESSURE_CRITICAL) != 0u
                             ? nve::apple::MemoryPressureLevel::Critical
                             : nve::apple::MemoryPressureLevel::Moderate;
      nve::apple::trim_all_image_caches(level);
      if (level == nve::apple::MemoryPressureLevel::Critical) {
        [strongSelf->_reconciler clearInlineImages];
      }
    });
    dispatch_resume(source);
    _memoryPressureSource = source;
  }
#else
  NSNotificationCenter *center = [NSNotificationCenter defaultCenter];
  _memoryWarningObserver = [center addObserverForName:UIApplicationDidReceiveMemoryWarningNotification
                                               object:nil
                                                queue:[NSOperationQueue mainQueue]
                                           usingBlock:^(NSNotification * _Nonnull note) {
                                             (void)note;
                                             nve::apple::trim_all_image_caches(
                                                 nve::apple::MemoryPressureLevel::Critical);
                                             NveAppleComponentHost *strongSelf = weakSelf;
                                             if (strongSelf != nil) {
                                               [strongSelf->_reconciler clearInlineImages];
                                             }
                                           }];
  _didEnterBackgroundObserver = [center addObserverForName:UIApplicationDidEnterBackgroundNotification
                                                    object:nil
                                                     queue:[NSOperationQueue mainQueue]
                                                usingBlock:^(NSNotification * _Nonnull note) {
                                                  (void)note;
                                                  nve::apple::trim_all_image_caches(
                                                      nve::apple::MemoryPressureLevel::Background);
                                                  NveAppleComponentHost *strongSelf = weakSelf;
                                                  if (strongSelf != nil) {
                                                    [strongSelf->_reconciler clearInlineImages];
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
#else
  NSNotificationCenter *center = [NSNotificationCenter defaultCenter];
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
