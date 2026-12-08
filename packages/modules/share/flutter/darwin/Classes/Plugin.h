#import <TargetConditionals.h>
#if TARGET_OS_IPHONE
#import <Flutter/Flutter.h>
#else
#import <FlutterMacOS/FlutterMacOS.h>
#endif

NS_ASSUME_NONNULL_BEGIN

@interface NvShareFlutterPlugin : NSObject <FlutterPlugin>
+ (NSString *)channelName;
- (void)detach;
@end

NS_ASSUME_NONNULL_END
