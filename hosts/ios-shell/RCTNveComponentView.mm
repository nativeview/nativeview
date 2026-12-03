#import "RCTNveComponentView.h"
#if defined(NVE_ENABLE_OS_MODULES) && NVE_ENABLE_OS_MODULES
#import "NveIosOsModules.h"
#endif

@implementation RCTNveComponentView

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
#if defined(NVE_ENABLE_OS_MODULES) && NVE_ENABLE_OS_MODULES
    if (@available(iOS 17.0, *)) {
      [self registerForTraitChanges:@[
        [UITraitUserInterfaceStyle class],
        [UITraitAccessibilityContrast class],
        [UITraitPreferredContentSizeCategory class],
        [UITraitDisplayScale class],
      ]
                         withAction:@selector(_nveTraitEnvironmentDidChange)];
    }
#endif
  }
  return self;
}

#if defined(NVE_ENABLE_OS_MODULES) && NVE_ENABLE_OS_MODULES
- (void)_nveTraitEnvironmentDidChange {
  nve::ios::notify_theme_changed();
}
#endif

- (BOOL)nveWantsEventPayloadDictionary {
  if (self.onNveEvent != nil) return YES;
  id<RCTNveComponentViewDelegate> delegate = self.delegate;
  if ([delegate respondsToSelector:@selector(nveComponentView:didEmitEvent:payload:)]) return YES;
  return [self methodForSelector:@selector(handleNveEvent:payload:)] !=
         [RCTNveComponentView instanceMethodForSelector:@selector(handleNveEvent:payload:)];
}

- (void)handleNveEvent:(NSString *)eventName payload:(NSDictionary<NSString *, id> *)payload {
  [super handleNveEvent:eventName payload:payload];
  id<RCTNveComponentViewDelegate> delegate = self.delegate;
  if ([delegate respondsToSelector:@selector(nveComponentView:didEmitEvent:payload:)]) {
    [delegate nveComponentView:self didEmitEvent:eventName payload:payload];
  }
}

@end
