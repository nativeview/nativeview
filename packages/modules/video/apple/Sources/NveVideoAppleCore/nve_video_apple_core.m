#import "nve_video_apple_core.h"

#include <ctype.h>
#include <limits.h>
#include <math.h>
#include <string.h>

#if !__has_feature(objc_arc)
#error "nve_video_apple_core.m requires ARC (-fobjc-arc)"
#endif

bool nve_apple_video_is_safe_media_uri(const char * _Nullable uri, size_t len) {
  if (uri == NULL || len == 0u) return false;
  size_t off = 0u;
  while (off < len && uri[off] == ' ') ++off;
  if (off == len) return false;
  const char *s = uri + off;
  const size_t n = len - off;
  for (size_t i = 0u; i < n; ++i) {
    const unsigned char c = (unsigned char)s[i];
    if (c < 0x20u || c == 0x7Fu) return false;
  }
  static const char *const kPrefixes[3] = {"https://", "http://", "file://"};
  static const size_t kLens[3] = {8u, 7u, 7u};
  for (size_t p = 0u; p < 3u; ++p) {
    if (n < kLens[p]) continue;
    bool ok = true;
    for (size_t i = 0u; i < kLens[p]; ++i) {
      if (tolower((unsigned char)s[i]) != (unsigned char)kPrefixes[p][i]) {
        ok = false;
        break;
      }
    }
    if (ok) return true;
  }
  return false;
}

uint64_t nve_apple_video_seconds_to_clamped_ms(double sec) {
  if (!isfinite(sec) || sec <= 0.0) return 0u;
  const double ms = sec * 1000.0;
  /* Largest IEEE-754 binary64 value strictly below 2^64 is 2^64 - 2048 (0x1.fffffffffffffp+63). */
  const double kMaxUint64AsDouble = 18446744073709549568.0;
  if (!isfinite(ms) || ms >= kMaxUint64AsDouble) return UINT64_MAX;
  return (uint64_t)ms;
}

#if !TARGET_OS_WATCH

#import <CoreMedia/CoreMedia.h>
#import <dispatch/dispatch.h>

static void *kNveVideoItemStatusKvoContext = &kNveVideoItemStatusKvoContext;

NS_ASSUME_NONNULL_BEGIN

@interface NveAppleVideoPlayerView ()
@property (nonatomic, strong, readwrite) AVPlayer *nvePlayer;
@property (nonatomic, strong, readwrite) AVPlayerLayer *nvePlayerLayer;
@property (nonatomic, readwrite, copy, nullable) NSString *nveSourceUri;
@property (nonatomic, readwrite) BOOL nveAutoplay;
@property (nonatomic, readwrite) BOOL nveMuted;
@property (nonatomic, readwrite) BOOL nveLooping;
@property (nonatomic, readwrite) BOOL nveControls;
@property (nonatomic, readwrite) BOOL nveIsPlaying;
@property (nonatomic, readwrite) uint64_t nvePositionMs;
@property (nonatomic, readwrite) float nveVolume;
@property (nonatomic, readwrite) uint32_t nveEventMask;
@property (nonatomic, readwrite) NSUInteger nvePlayCount;
@property (nonatomic, readwrite) NSUInteger nvePauseCount;
@property (nonatomic, readwrite) NSUInteger nveSeekCount;
@property (nonatomic, readwrite) NSUInteger nveVolumeChangeCount;
@property (nonatomic, readwrite) NSUInteger nveEndedCount;
@end

@implementation NveAppleVideoPlayerView {
  NveAppleVideoEventHandler _Nullable _eventHandler;
  AVPlayerItem *_Nullable _observedItem;
  id _Nullable _timeObserver;
  BOOL _autoplayedCurrentSource;
}

#if !TARGET_OS_OSX
+ (Class)layerClass {
  return [AVPlayerLayer class];
}
#endif

- (instancetype)initWithFrame:(CGRect)frame {
  self = [super initWithFrame:frame];
  if (self) {
    _nvePlayer = [[AVPlayer alloc] init];
    _nvePlayer.actionAtItemEnd = AVPlayerActionAtItemEndPause;
#if TARGET_OS_OSX
    _nvePlayerLayer = [AVPlayerLayer playerLayerWithPlayer:_nvePlayer];
    _nvePlayerLayer.videoGravity = AVLayerVideoGravityResizeAspect;
    self.layer = _nvePlayerLayer;
    self.wantsLayer = YES;
    _nvePlayerLayer.frame = self.bounds;
#else
    _nvePlayerLayer = (AVPlayerLayer *)self.layer;
    _nvePlayerLayer.player = _nvePlayer;
    _nvePlayerLayer.videoGravity = AVLayerVideoGravityResizeAspect;
    self.clipsToBounds = YES;
#endif
    _nveControls = YES;
    _nveVolume = 1.0f;
  }
  return self;
}

- (void)dealloc {
  [self stopAndCleanup];
}

- (BOOL)nveHasProgressObserver {
  return _timeObserver != nil ? YES : NO;
}

#if TARGET_OS_OSX
- (BOOL)isFlipped {
  return YES;
}

- (void)layout {
  [super layout];
  _nvePlayerLayer.frame = self.bounds;
}
#endif

- (void)_emitEvent:(uint32_t)eventId
           maskBit:(uint32_t)maskBit
             posMs:(uint64_t)posMs
             durMs:(uint64_t)durMs
         errorText:(nullable NSString *)errorText {
  if ((_nveEventMask & maskBit) == 0u) return;
  NveAppleVideoEventHandler handler = _eventHandler;
  if (handler == nil) return;
  handler(eventId, posMs, durMs, errorText);
}

- (void)_syncProgressObserver {
  const BOOL want = (_nveEventMask & NVE_APPLE_VIDEO_EVENT_MASK_PROGRESS) != 0u && _eventHandler != nil;
  if (want && _timeObserver == nil && _nvePlayer != nil) {
    __weak NveAppleVideoPlayerView *weakSelf = self;
    _timeObserver = [_nvePlayer addPeriodicTimeObserverForInterval:CMTimeMake(250, 1000)
                                                             queue:dispatch_get_main_queue()
                                                        usingBlock:^(CMTime time) {
                                                          NveAppleVideoPlayerView *strongSelf = weakSelf;
                                                          if (strongSelf == nil) return;
                                                          const double posSec =
                                                              CMTIME_IS_NUMERIC(time) ? CMTimeGetSeconds(time) : 0.0;
                                                          const uint64_t posMs =
                                                              nve_apple_video_seconds_to_clamped_ms(posSec);
                                                          CMTime dur = strongSelf->_nvePlayer.currentItem.duration;
                                                          const double durSec =
                                                              CMTIME_IS_NUMERIC(dur) ? CMTimeGetSeconds(dur) : 0.0;
                                                          const uint64_t durMs =
                                                              nve_apple_video_seconds_to_clamped_ms(durSec);
                                                          strongSelf->_nvePositionMs = posMs;
                                                          [strongSelf _emitEvent:NVE_APPLE_VIDEO_EVENT_PROGRESS
                                                                         maskBit:NVE_APPLE_VIDEO_EVENT_MASK_PROGRESS
                                                                           posMs:posMs
                                                                           durMs:durMs
                                                                       errorText:nil];
                                                        }];
  } else if (!want && _timeObserver != nil) {
    [_nvePlayer removeTimeObserver:_timeObserver];
    _timeObserver = nil;
  }
}

- (void)_detachObservedItem {
  if (_observedItem == nil) return;
  [_observedItem removeObserver:self
                     forKeyPath:@"status"
                        context:kNveVideoItemStatusKvoContext];
  [[NSNotificationCenter defaultCenter] removeObserver:self
                                                  name:AVPlayerItemDidPlayToEndTimeNotification
                                                object:_observedItem];
  _observedItem = nil;
}

- (void)_attachObservedItem:(nullable AVPlayerItem *)item {
  [self _detachObservedItem];
  if (item == nil) return;
  _observedItem = item;
  [item addObserver:self
         forKeyPath:@"status"
            options:NSKeyValueObservingOptionNew | NSKeyValueObservingOptionInitial
            context:kNveVideoItemStatusKvoContext];
  [[NSNotificationCenter defaultCenter] addObserver:self
                                           selector:@selector(_handleItemDidReachEnd:)
                                               name:AVPlayerItemDidPlayToEndTimeNotification
                                             object:item];
}

- (void)observeValueForKeyPath:(nullable NSString *)keyPath
                      ofObject:(nullable id)object
                        change:(nullable NSDictionary<NSKeyValueChangeKey, id> *)change
                       context:(nullable void *)context {
  if (context != kNveVideoItemStatusKvoContext) {
    [super observeValueForKeyPath:keyPath ofObject:object change:change context:context];
    return;
  }
  if (![object isKindOfClass:[AVPlayerItem class]]) return;
  AVPlayerItem *item = (AVPlayerItem *)object;
  const AVPlayerItemStatus status = item.status;
  NSString *errorDesc = item.error.localizedDescription;

  void (^handleOnMain)(NveAppleVideoPlayerView *) = ^(NveAppleVideoPlayerView *strongSelf) {
    if (strongSelf == nil || strongSelf->_observedItem != item) return;
    if (status == AVPlayerItemStatusReadyToPlay) {
      [strongSelf _emitEvent:NVE_APPLE_VIDEO_EVENT_READY
                     maskBit:NVE_APPLE_VIDEO_EVENT_MASK_READY
                       posMs:0u
                       durMs:0u
                   errorText:nil];
    } else if (status == AVPlayerItemStatusFailed) {
      NSString *msg = errorDesc.length > 0u ? errorDesc : @"Video playback failed";
      [strongSelf _emitEvent:NVE_APPLE_VIDEO_EVENT_ERROR
                     maskBit:NVE_APPLE_VIDEO_EVENT_MASK_ERROR
                       posMs:0u
                       durMs:0u
                   errorText:msg];
    }
  };

  if ([NSThread isMainThread]) {
    handleOnMain(self);
    return;
  }
  __weak NveAppleVideoPlayerView *weakSelf = self;
  dispatch_async(dispatch_get_main_queue(), ^{
    handleOnMain(weakSelf);
  });
}

- (void)_handleItemDidReachEnd:(NSNotification *)note {
  if (![note.object isKindOfClass:[AVPlayerItem class]]) return;
  AVPlayerItem *item = (AVPlayerItem *)note.object;
  void (^handleOnMain)(NveAppleVideoPlayerView *) = ^(NveAppleVideoPlayerView *strongSelf) {
    if (strongSelf == nil || strongSelf->_observedItem != item) return;
    ++strongSelf->_nveEndedCount;
    [strongSelf _emitEvent:NVE_APPLE_VIDEO_EVENT_ENDED
                   maskBit:NVE_APPLE_VIDEO_EVENT_MASK_ENDED
                     posMs:0u
                     durMs:0u
                 errorText:nil];
    if (!strongSelf->_nveLooping) {
      strongSelf->_nveIsPlaying = NO;
      return;
    }
    [strongSelf->_nvePlayer seekToTime:kCMTimeZero];
    [strongSelf->_nvePlayer play];
  };
  if ([NSThread isMainThread]) {
    handleOnMain(self);
    return;
  }
  __weak NveAppleVideoPlayerView *weakSelf = self;
  dispatch_async(dispatch_get_main_queue(), ^{
    handleOnMain(weakSelf);
  });
}

- (void)configureEventMask:(uint32_t)eventMask handler:(nullable NveAppleVideoEventHandler)handler {
  _nveEventMask = eventMask;
  _eventHandler = [handler copy];
  [self _syncProgressObserver];
}

- (void)applySourceUri:(NSString *)sourceUri
              autoplay:(BOOL)autoplay
                 muted:(BOOL)muted
               looping:(BOOL)looping
              controls:(BOOL)controls {
  const BOOL prevAutoplay = _nveAutoplay;
  NSString *raw = sourceUri ?: @"";
  NSData *utf8Data = [raw dataUsingEncoding:NSUTF8StringEncoding];
  const char *bytes = utf8Data != nil ? (const char *)utf8Data.bytes : "";
  const size_t len = utf8Data != nil ? utf8Data.length : 0u;
  size_t off = 0u;
  while (off < len && bytes[off] == ' ') ++off;
  NSString *nextUri = (off == 0u || utf8Data == nil)
                          ? raw
                          : ([[NSString alloc] initWithBytes:bytes + off
                                                      length:len - off
                                                    encoding:NSUTF8StringEncoding] ?: @"");
  const BOOL uriChanged = (_nveSourceUri == nil || ![_nveSourceUri isEqualToString:nextUri]);
  if (uriChanged && nve_apple_video_is_safe_media_uri(bytes + off, len - off)) {
    NSURL *url = [NSURL URLWithString:nextUri];
    NSString *scheme = url.scheme;
    const BOOL schemeOk =
        (url != nil && scheme != nil &&
         ([scheme caseInsensitiveCompare:@"https"] == NSOrderedSame ||
          [scheme caseInsensitiveCompare:@"http"] == NSOrderedSame ||
          [scheme caseInsensitiveCompare:@"file"] == NSOrderedSame));
    if (schemeOk) {
      [self _detachObservedItem];
      _nveSourceUri = [nextUri copy];
      _autoplayedCurrentSource = NO;
      _nveIsPlaying = NO;
      AVPlayerItem *item = [AVPlayerItem playerItemWithURL:url];
      [self _attachObservedItem:item];
      [_nvePlayer replaceCurrentItemWithPlayerItem:item];
    }
  }
  _nveAutoplay = autoplay ? YES : NO;
  if (!prevAutoplay && _nveAutoplay) {
    _autoplayedCurrentSource = NO;
  }
  _nveMuted = muted ? YES : NO;
  _nveLooping = looping ? YES : NO;
  _nveControls = controls ? YES : NO;
  _nvePlayer.muted = _nveMuted;
  _nvePlayer.actionAtItemEnd =
      _nveLooping ? AVPlayerActionAtItemEndNone : AVPlayerActionAtItemEndPause;
  if (_nveAutoplay && !_autoplayedCurrentSource && _nveSourceUri.length > 0u) {
    _autoplayedCurrentSource = YES;
    if (!_nveIsPlaying) {
      _nveIsPlaying = YES;
      ++_nvePlayCount;
      [_nvePlayer play];
    }
  }
}

- (BOOL)dispatchCommandKind:(NveAppleVideoCommandKind)kind seekMs:(uint64_t)seekMs volume:(float)volume {
  switch (kind) {
    case NVE_APPLE_VIDEO_CMD_PLAY:
      _nveIsPlaying = YES;
      ++_nvePlayCount;
      [_nvePlayer play];
      return YES;
    case NVE_APPLE_VIDEO_CMD_PAUSE:
      _nveIsPlaying = NO;
      ++_nvePauseCount;
      [_nvePlayer pause];
      return YES;
    case NVE_APPLE_VIDEO_CMD_SEEK_MS: {
      _nvePositionMs = seekMs;
      ++_nveSeekCount;
      const uint64_t maxI64 = (uint64_t)INT64_MAX;
      const uint64_t capped = seekMs < maxI64 ? seekMs : maxI64;
      [_nvePlayer seekToTime:CMTimeMake((int64_t)capped, 1000)];
      return YES;
    }
    case NVE_APPLE_VIDEO_CMD_SET_VOLUME: {
      if (!isfinite(volume)) return NO;
      const float clamped = volume < 0.0f ? 0.0f : (volume > 1.0f ? 1.0f : volume);
      _nveVolume = clamped;
      ++_nveVolumeChangeCount;
      _nvePlayer.volume = _nveVolume;
      return YES;
    }
  }
  return NO;
}

- (void)stopAndCleanup {
  if (_timeObserver != nil && _nvePlayer != nil) {
    [_nvePlayer removeTimeObserver:_timeObserver];
    _timeObserver = nil;
  }
  [self _detachObservedItem];
  [[NSNotificationCenter defaultCenter] removeObserver:self];
  _eventHandler = nil;
  _nveEventMask = 0u;
  _nveIsPlaying = NO;
  _autoplayedCurrentSource = NO;
  [_nvePlayer pause];
  [_nvePlayer replaceCurrentItemWithPlayerItem:nil];
  _nvePlayerLayer.player = nil;
}

@end

NS_ASSUME_NONNULL_END

#endif
