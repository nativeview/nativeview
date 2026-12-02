#import <Foundation/Foundation.h>
#import <CoreVideo/CoreVideo.h>

#if TARGET_OS_IPHONE
#import <Flutter/Flutter.h>
#else
#import <FlutterMacOS/FlutterMacOS.h>
#endif

NS_ASSUME_NONNULL_BEGIN

/**
 * Opt-in Apple (iOS & macOS) Flutter camera plugin bridging `FlutterTexture` zero-copy
 * `CVPixelBuffer` frames directly to `NveCameraAppleCore` (zero duplicate capture logic).
 */
@interface NveCameraFlutterPlugin : NSObject <FlutterPlugin>
@end

NS_ASSUME_NONNULL_END
