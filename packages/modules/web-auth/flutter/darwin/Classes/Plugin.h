#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

#if TARGET_OS_IPHONE
#import <Flutter/Flutter.h>
#else
#import <FlutterMacOS/FlutterMacOS.h>
#endif

NS_ASSUME_NONNULL_BEGIN

/**
 * Darwin (iOS & macOS) Flutter web-auth plugin bridging
 * `io.github.nativeview.webauth/host` directly to `NativeViewWebAuthAppleCore`
 * (`nv_web_auth_apple_*`).
 */
@interface NvWebAuthFlutterPlugin : NSObject <FlutterPlugin>

+ (NSString *)channelName;

- (instancetype)initWithChannel:(FlutterMethodChannel * _Nullable)channel NS_DESIGNATED_INITIALIZER;
- (void)detach;

@end

NS_ASSUME_NONNULL_END
