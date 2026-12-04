#import <CoreVideo/CoreVideo.h>
#import <Foundation/Foundation.h>

#if TARGET_OS_IPHONE
#import <Flutter/Flutter.h>
#else
#import <FlutterMacOS/FlutterMacOS.h>
#endif

NS_ASSUME_NONNULL_BEGIN

/**
 * Zero-copy `FlutterTexture` backed by a retained `CVPixelBufferRef` supplied from
 * `NativeViewCameraAppleCore`'s `NvCameraAppleFrameFn` callback.
 */
@interface NvCameraFlutterTexture : NSObject <FlutterTexture>
@property(nonatomic, assign) int64_t textureId;
@property(nonatomic, assign) uint32_t sessionId;
@property(nonatomic, assign) BOOL unregistered;
@property(nonatomic, assign) uint32_t lastWidth;
@property(nonatomic, assign) uint32_t lastHeight;
@property(nonatomic, assign) uint16_t lastRotationDeg;
@property(nonatomic, assign) BOOL lastMirrored;
- (instancetype)initWithSessionId:(uint32_t)sessionId;
- (void)updatePixelBuffer:(CVPixelBufferRef)pixelBuffer;
- (void)clearBuffer;
@end

NS_ASSUME_NONNULL_END
