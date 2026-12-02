#import "NveCameraFlutterTexture.h"

#import <os/lock.h>

@implementation NveCameraFlutterTexture {
    os_unfair_lock _lock;
    CVPixelBufferRef _latestBuffer;
}

- (instancetype)initWithSessionId:(uint32_t)sessionId {
    self = [super init];
    if (self) {
        _lock = OS_UNFAIR_LOCK_INIT;
        _latestBuffer = NULL;
        _sessionId = sessionId;
        _textureId = -1;
        _unregistered = NO;
    }
    return self;
}

- (void)updatePixelBuffer:(CVPixelBufferRef)pixelBuffer {
    if (!pixelBuffer) return;
    CVPixelBufferRetain(pixelBuffer);
    os_unfair_lock_lock(&_lock);
    CVPixelBufferRef old = _latestBuffer;
    _latestBuffer = pixelBuffer;
    os_unfair_lock_unlock(&_lock);
    if (old) CVPixelBufferRelease(old);
}

- (void)clearBuffer {
    os_unfair_lock_lock(&_lock);
    CVPixelBufferRef old = _latestBuffer;
    _latestBuffer = NULL;
    os_unfair_lock_unlock(&_lock);
    if (old) CVPixelBufferRelease(old);
}

- (CVPixelBufferRef _Nullable)copyPixelBuffer {
    os_unfair_lock_lock(&_lock);
    CVPixelBufferRef buf = _latestBuffer ? CVPixelBufferRetain(_latestBuffer) : NULL;
    os_unfair_lock_unlock(&_lock);
    return buf;
}

- (void)dealloc {
    [self clearBuffer];
}

@end
