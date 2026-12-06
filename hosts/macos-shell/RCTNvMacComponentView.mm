#import <nv/macos_shell/component_view.h>

@implementation RCTNvMacComponentView

- (BOOL)nvWantsEventPayloadDictionary {
  if (self.onNvEvent != nil) return YES;
  id<RCTNvMacComponentViewDelegate> delegate = self.delegate;
  if ([delegate respondsToSelector:@selector(nvComponentView:didEmitEvent:payload:)]) return YES;
  return [self methodForSelector:@selector(handleNvEvent:payload:)] !=
         [RCTNvMacComponentView instanceMethodForSelector:@selector(handleNvEvent:payload:)];
}

- (void)handleNvEvent:(NSString *)eventName payload:(NSDictionary<NSString *, id> *)payload {
  [super handleNvEvent:eventName payload:payload];
  id<RCTNvMacComponentViewDelegate> delegate = self.delegate;
  if ([delegate respondsToSelector:@selector(nvComponentView:didEmitEvent:payload:)]) {
    [delegate nvComponentView:self didEmitEvent:eventName payload:payload];
  }
}

@end
