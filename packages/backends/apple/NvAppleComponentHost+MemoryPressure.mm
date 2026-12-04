#import "NvAppleComponentHostInternal.h"

/// OS memory pressure: forwards pressure / background notifications to registered component plugins.
@implementation NvAppleComponentHost (MemoryPressure)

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
#else
  NSNotificationCenter *center = [NSNotificationCenter defaultCenter];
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
