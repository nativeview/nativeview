#import "RCTNveMacComponentView.h"

@implementation RCTNveMacComponentView

- (BOOL)nveWantsEventPayloadDictionary {
  if (self.onNveEvent != nil) return YES;
  id<RCTNveMacComponentViewDelegate> delegate = self.delegate;
  if ([delegate respondsToSelector:@selector(nveComponentView:didEmitEvent:payload:)]) return YES;
  return [self methodForSelector:@selector(handleNveEvent:payload:)] !=
         [RCTNveMacComponentView instanceMethodForSelector:@selector(handleNveEvent:payload:)];
}

- (void)handleNveEvent:(NSString *)eventName payload:(NSDictionary<NSString *, id> *)payload {
  [super handleNveEvent:eventName payload:payload];
  id<RCTNveMacComponentViewDelegate> delegate = self.delegate;
  if ([delegate respondsToSelector:@selector(nveComponentView:didEmitEvent:payload:)]) {
    [delegate nveComponentView:self didEmitEvent:eventName payload:payload];
  }
}

@end
