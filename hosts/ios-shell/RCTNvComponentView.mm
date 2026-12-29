#import "RCTNvComponentView.h"

@implementation RCTNvComponentView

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
