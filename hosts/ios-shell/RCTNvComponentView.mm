#import "RCTNvComponentView.h"
#if defined(NV_ENABLE_OS_MODULES) && NV_ENABLE_OS_MODULES
#import "NvIosOsModules.h"
#endif

@implementation RCTNvComponentView

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
#if defined(NV_ENABLE_OS_MODULES) && NV_ENABLE_OS_MODULES
    if (@available(iOS 17.0, *)) {
      [self registerForTraitChanges:@[
        [UITraitUserInterfaceStyle class],
        [UITraitAccessibilityContrast class],
        [UITraitPreferredContentSizeCategory class],
        [UITraitDisplayScale class],
      ]
                         withAction:@selector(_nvTraitEnvironmentDidChange)];
    }
#endif
  }
  return self;
}

#if defined(NV_ENABLE_OS_MODULES) && NV_ENABLE_OS_MODULES
- (void)_nvTraitEnvironmentDidChange {
  nv::ios::notify_theme_changed();
}
#endif

- (BOOL)nvWantsEventPayloadDictionary {
  if (self.onNvEvent != nil) return YES;
  id<RCTNvComponentViewDelegate> delegate = self.delegate;
  if ([delegate respondsToSelector:@selector(nvComponentView:didEmitEvent:payload:)]) return YES;
  return [self methodForSelector:@selector(handleNvEvent:payload:)] !=
         [RCTNvComponentView instanceMethodForSelector:@selector(handleNvEvent:payload:)];
}

- (void)handleNvEvent:(NSString *)eventName payload:(NSDictionary<NSString *, id> *)payload {
  [super handleNvEvent:eventName payload:payload];
  id<RCTNvComponentViewDelegate> delegate = self.delegate;
  if ([delegate respondsToSelector:@selector(nvComponentView:didEmitEvent:payload:)]) {
    [delegate nvComponentView:self didEmitEvent:eventName payload:payload];
  }
}

@end
