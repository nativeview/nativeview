#import "nve_video_apple_internal.h"

#if !__has_feature(objc_arc)
#error "nve_video_apple_session.m requires ARC (-fobjc-arc)"
#endif

#if !TARGET_OS_WATCH

#import <CoreMedia/CoreMedia.h>
#import <dispatch/dispatch.h>
#include <limits.h>

static void *kNveVideoItemStatusKvoContext = &kNveVideoItemStatusKvoContext;

NS_ASSUME_NONNULL_BEGIN

@implementation NveVideoAppleSession {
  __weak NveVideoAppleRegistry *_registry;
  AVPlayerItem *_Nullable _observedItem;
  id _Nullable _timeObserver;
  NSHashTable<NveAppleVideoPlayerView *> *_attachedViews;
  BOOL _autoplay;
  BOOL _muted;
  BOOL _looping;
  BOOL _closed;
  float _volume;
  float _playbackRate;
  uint32_t _progressIntervalMs;
  uint64_t _positionMs;
  uint64_t _durationMs;
  uint64_t _bufferedMs;
  uint32_t _videoWidth;
  uint32_t _videoHeight;
}

- (instancetype)initWithSessionId:(uint32_t)sessionId
                        surfaceId:(uint32_t)surfaceId
                        reloadGen:(uint32_t)reloadGen
                         registry:(NveVideoAppleRegistry *)registry
                           config:(const NveVideoAppleConfig *)cfg
                     validatedUri:(nullable NSString *)validatedUri {
  self = [super init];
  if (self) {
    _sessionId = sessionId;
    _ownerSurfaceId = surfaceId;
    _ownerReloadGen = reloadGen;
    _registry = registry;
    _player = [[AVPlayer alloc] init];
    _attachedViews = [NSHashTable weakObjectsHashTable];
    _autoplay = cfg->autoplay ? YES : NO;
    _muted = cfg->muted ? YES : NO;
    _looping = cfg->looping ? YES : NO;
    _allowBackgroundAudio = cfg->allow_background_audio ? YES : NO;
    _volume = nve_video_clamp_volume(cfg->volume);
    _playbackRate = (cfg->playback_rate == 0.0f) ? 1.0f : nve_video_clamp_rate(cfg->playback_rate);
    _progressIntervalMs = cfg->progress_interval_ms;
    _state = NVE_APPLE_VIDEO_STATE_IDLE;

    _player.muted = _muted;
    _player.volume = _volume;
    _player.actionAtItemEnd =
        _looping ? AVPlayerActionAtItemEndNone : AVPlayerActionAtItemEndPause;

    if (validatedUri.length > 0u) {
      [self _loadItemForUri:validatedUri];
      if (_autoplay) {
        _state = NVE_APPLE_VIDEO_STATE_PLAYING;
        [_player playImmediatelyAtRate:_playbackRate];
      } else {
        _state = NVE_APPLE_VIDEO_STATE_LOADING;
      }
      [_registry emitStateChangedForSession:self state:_state];
    }
    [self _syncProgressObserver];
  }
  return self;
}

- (void)dealloc {
  [self closeAndCleanup];
}

- (BOOL)hasProgressObserver {
  return _timeObserver != nil ? YES : NO;
}

- (void)_syncProgressObserver {
  if (_timeObserver != nil && _player != nil) {
    [_player removeTimeObserver:_timeObserver];
    _timeObserver = nil;
  }
  if (_closed || _progressIntervalMs == 0u || _player == nil) return;
  __weak NveVideoAppleSession *weakSelf = self;
  const CMTime interval = CMTimeMake((int64_t)_progressIntervalMs, 1000);
  _timeObserver = [_player addPeriodicTimeObserverForInterval:interval
                                                        queue:dispatch_get_main_queue()
                                                   usingBlock:^(CMTime time) {
                                                     NveVideoAppleSession *strongSelf = weakSelf;
                                                     if (strongSelf == nil || strongSelf->_closed) return;
                                                     const double posSec =
                                                         CMTIME_IS_NUMERIC(time) ? CMTimeGetSeconds(time) : 0.0;
                                                     const uint64_t posMs =
                                                         nve_apple_video_seconds_to_clamped_ms(posSec);
                                                     strongSelf->_positionMs = posMs;
                                                     [strongSelf _refreshDurationAndBuffer];
                                                     [strongSelf->_registry emitProgressForSession:strongSelf
                                                                                        positionMs:posMs
                                                                                        durationMs:strongSelf->_durationMs
                                                                                        bufferedMs:strongSelf->_bufferedMs];
                                                   }];
}

- (void)_refreshDurationAndBuffer {
  AVPlayerItem *item = _player.currentItem;
  if (item == nil) return;
  const CMTime dur = item.duration;
  if (CMTIME_IS_NUMERIC(dur)) {
    _durationMs = nve_apple_video_seconds_to_clamped_ms(CMTimeGetSeconds(dur));
  }
  NSArray<NSValue *> *ranges = item.loadedTimeRanges;
  if (ranges.count > 0u) {
    const CMTimeRange r = ranges.lastObject.CMTimeRangeValue;
    const CMTime end = CMTimeRangeGetEnd(r);
    if (CMTIME_IS_NUMERIC(end)) {
      _bufferedMs = nve_apple_video_seconds_to_clamped_ms(CMTimeGetSeconds(end));
    }
  }
  const CGSize sz = item.presentationSize;
  if (sz.width > 0.0 && sz.height > 0.0) {
    _videoWidth = (uint32_t)sz.width;
    _videoHeight = (uint32_t)sz.height;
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

- (void)_loadItemForUri:(NSString *)uri {
  [self _detachObservedItem];
  NSURL *url = [NSURL URLWithString:uri];
  if (url == nil) return;
  _positionMs = 0u;
  _durationMs = 0u;
  _bufferedMs = 0u;
  _videoWidth = 0u;
  _videoHeight = 0u;
  AVPlayerItem *item = [AVPlayerItem playerItemWithURL:url];
  _observedItem = item;
  [item addObserver:self
         forKeyPath:@"status"
            options:NSKeyValueObservingOptionNew | NSKeyValueObservingOptionInitial
            context:kNveVideoItemStatusKvoContext];
  [[NSNotificationCenter defaultCenter] addObserver:self
                                           selector:@selector(_handleItemDidReachEnd:)
                                               name:AVPlayerItemDidPlayToEndTimeNotification
                                             object:item];
  [_player replaceCurrentItemWithPlayerItem:item];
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
  const int32_t errorCode = (int32_t)item.error.code;

  void (^handleOnMain)(NveVideoAppleSession *) = ^(NveVideoAppleSession *strongSelf) {
    if (strongSelf == nil || strongSelf->_closed || strongSelf->_observedItem != item) return;
    if (status == AVPlayerItemStatusReadyToPlay) {
      [strongSelf _refreshDurationAndBuffer];
      [strongSelf->_registry emitReadyForSession:strongSelf
                                      durationMs:strongSelf->_durationMs
                                           width:strongSelf->_videoWidth
                                          height:strongSelf->_videoHeight];
      if (strongSelf->_state == NVE_APPLE_VIDEO_STATE_LOADING ||
          strongSelf->_state == NVE_APPLE_VIDEO_STATE_IDLE) {
        strongSelf->_state = NVE_APPLE_VIDEO_STATE_READY;
        [strongSelf->_registry emitStateChangedForSession:strongSelf state:strongSelf->_state];
      }
    } else if (status == AVPlayerItemStatusFailed) {
      strongSelf->_state = NVE_APPLE_VIDEO_STATE_FAILED;
      NSString *msg = errorDesc.length > 0u ? errorDesc : @"Video playback failed";
      [strongSelf->_registry emitErrorForSession:strongSelf code:errorCode message:msg];
      [strongSelf->_registry emitStateChangedForSession:strongSelf state:strongSelf->_state];
    }
  };

  if ([NSThread isMainThread]) {
    handleOnMain(self);
    return;
  }
  __weak NveVideoAppleSession *weakSelf = self;
  dispatch_async(dispatch_get_main_queue(), ^{ handleOnMain(weakSelf); });
}

- (void)_handleItemDidReachEnd:(NSNotification *)note {
  if (![note.object isKindOfClass:[AVPlayerItem class]]) return;
  AVPlayerItem *item = (AVPlayerItem *)note.object;
  void (^handleOnMain)(NveVideoAppleSession *) = ^(NveVideoAppleSession *strongSelf) {
    if (strongSelf == nil || strongSelf->_closed || strongSelf->_observedItem != item) return;
    [strongSelf->_registry emitEndedForSession:strongSelf];
    if (strongSelf->_looping) {
      strongSelf->_positionMs = 0u;
      [strongSelf->_player seekToTime:kCMTimeZero];
      [strongSelf->_player playImmediatelyAtRate:strongSelf->_playbackRate];
    } else {
      strongSelf->_state = NVE_APPLE_VIDEO_STATE_ENDED;
      [strongSelf->_registry emitStateChangedForSession:strongSelf state:strongSelf->_state];
    }
  };
  if ([NSThread isMainThread]) {
    handleOnMain(self);
    return;
  }
  __weak NveVideoAppleSession *weakSelf = self;
  dispatch_async(dispatch_get_main_queue(), ^{ handleOnMain(weakSelf); });
}

- (void)setValidatedSourceUri:(NSString *)uri {
  [self _loadItemForUri:uri];
  if (_autoplay) {
    _state = NVE_APPLE_VIDEO_STATE_PLAYING;
    [_player playImmediatelyAtRate:_playbackRate];
  } else {
    _state = NVE_APPLE_VIDEO_STATE_LOADING;
  }
  [_registry emitStateChangedForSession:self state:_state];
}

- (void)play {
  const BOOL changed = (_state != NVE_APPLE_VIDEO_STATE_PLAYING);
  _state = NVE_APPLE_VIDEO_STATE_PLAYING;
  [_player playImmediatelyAtRate:_playbackRate];
  if (changed) {
    [_registry emitStateChangedForSession:self state:_state];
  }
}

- (void)pause {
  const BOOL changed = (_state != NVE_APPLE_VIDEO_STATE_PAUSED);
  _state = NVE_APPLE_VIDEO_STATE_PAUSED;
  [_player pause];
  if (changed) {
    [_registry emitStateChangedForSession:self state:_state];
  }
}

- (void)seekMs:(uint64_t)positionMs {
  _positionMs = positionMs;
  const uint64_t maxI64 = (uint64_t)INT64_MAX;
  const uint64_t capped = positionMs < maxI64 ? positionMs : maxI64;
  [_player seekToTime:CMTimeMake((int64_t)capped, 1000)];
}

- (void)setVolume:(float)volume {
  _volume = nve_video_clamp_volume(volume);
  _player.volume = _volume;
}

- (void)setMuted:(BOOL)muted {
  _muted = muted ? YES : NO;
  _player.muted = _muted;
}

- (void)setLooping:(BOOL)looping {
  _looping = looping ? YES : NO;
  _player.actionAtItemEnd =
      _looping ? AVPlayerActionAtItemEndNone : AVPlayerActionAtItemEndPause;
}

- (void)setPlaybackRate:(float)rate {
  _playbackRate = nve_video_clamp_rate(rate);
  if (_state == NVE_APPLE_VIDEO_STATE_PLAYING) {
    _player.rate = _playbackRate;
  }
}

- (void)setAllowBackgroundAudio:(BOOL)allow {
  _allowBackgroundAudio = allow ? YES : NO;
}

- (void)setProgressIntervalMs:(uint32_t)intervalMs {
  if (_progressIntervalMs == intervalMs) return;
  _progressIntervalMs = intervalMs;
  [self _syncProgressObserver];
}

- (void)fillSnapshot:(NveVideoAppleSnapshot *)outSnap {
  [self _refreshDurationAndBuffer];
  const CMTime cur = _player.currentTime;
  if (CMTIME_IS_NUMERIC(cur) && _player.currentItem != nil) {
    const uint64_t livePos = nve_apple_video_seconds_to_clamped_ms(CMTimeGetSeconds(cur));
    if (livePos > 0u) _positionMs = livePos;
  }
  outSnap->position_ms = _positionMs;
  outSnap->duration_ms = _durationMs;
  outSnap->buffered_ms = _bufferedMs;
  outSnap->volume = _volume;
  outSnap->playback_rate = _playbackRate;
  outSnap->video_width = _videoWidth;
  outSnap->video_height = _videoHeight;
  outSnap->state = _state;
  outSnap->muted = _muted ? true : false;
  outSnap->looping = _looping ? true : false;
  outSnap->allow_background_audio = _allowBackgroundAudio ? true : false;
}

- (void)attachView:(NveAppleVideoPlayerView *)view {
  if (_closed || view == nil) return;
  [_attachedViews addObject:view];
  view.nvePlayerLayer.player = _player;
}

- (void)detachView:(NveAppleVideoPlayerView *)view {
  if (view != nil) {
    [_attachedViews removeObject:view];
    if (view.nvePlayerLayer.player == _player) {
      view.nvePlayerLayer.player = nil;
    }
  }
  if (_closed) return;
  if (_attachedViews.allObjects.count == 0u && !_allowBackgroundAudio &&
      _state == NVE_APPLE_VIDEO_STATE_PLAYING) {
    [self pause];
  }
}

- (void)closeAndCleanup {
  if (_closed) return;
  _closed = YES;
  if (_timeObserver != nil && _player != nil) {
    [_player removeTimeObserver:_timeObserver];
    _timeObserver = nil;
  }
  [self _detachObservedItem];
  [[NSNotificationCenter defaultCenter] removeObserver:self];
  for (NveAppleVideoPlayerView *v in _attachedViews.allObjects) {
    if (v.nvePlayerLayer.player == _player) {
      v.nvePlayerLayer.player = nil;
    }
  }
  [_attachedViews removeAllObjects];
  [_player pause];
  [_player replaceCurrentItemWithPlayerItem:nil];
}

@end

@interface NveAppleVideoPlayerView ()
@property (nonatomic, strong, readwrite) AVPlayerLayer *nvePlayerLayer;
@property (nonatomic, readwrite) uint32_t nveSessionId;
@property (nonatomic, readwrite) NveAppleVideoResizeMode nveFit;
@property (nonatomic, readwrite) BOOL nveControls;
@end

@implementation NveAppleVideoPlayerView {
  __weak NveVideoAppleRegistry *_registry;
  __weak NveVideoAppleSession *_boundSession;
}

#if !TARGET_OS_OSX
+ (Class)layerClass {
  return [AVPlayerLayer class];
}
#endif

- (instancetype)initWithFrame:(CGRect)frame {
  return [self initWithFrame:frame registry:NULL];
}

- (instancetype)initWithFrame:(CGRect)frame
                     registry:(nullable NveVideoAppleRegistryRef)registry {
  self = [super initWithFrame:frame];
  if (self) {
    _registry = nve_video_resolve_reg(registry);
#if TARGET_OS_OSX
    _nvePlayerLayer = [AVPlayerLayer layer];
    _nvePlayerLayer.videoGravity = AVLayerVideoGravityResizeAspect;
    self.layer = _nvePlayerLayer;
    self.wantsLayer = YES;
    _nvePlayerLayer.frame = self.bounds;
#else
    _nvePlayerLayer = (AVPlayerLayer *)self.layer;
    _nvePlayerLayer.videoGravity = AVLayerVideoGravityResizeAspect;
    self.clipsToBounds = YES;
#endif
    _nveFit = NVE_APPLE_VIDEO_FIT_CONTAIN;
    _nveControls = YES;
  }
  return self;
}

- (void)dealloc {
  [self detachSession];
}

#if TARGET_OS_OSX
- (BOOL)isFlipped {
  return YES;
}

- (void)layout {
  [super layout];
  _nvePlayerLayer.frame = self.bounds;
}

- (void)viewWillMoveToWindow:(nullable NSWindow *)newWindow {
  [super viewWillMoveToWindow:newWindow];
  if (self.window != nil && newWindow == nil) {
    [self detachSession];
  }
}
#else
- (void)willMoveToWindow:(nullable UIWindow *)newWindow {
  [super willMoveToWindow:newWindow];
  if (self.window != nil && newWindow == nil) {
    [self detachSession];
  }
}
#endif

- (void)attachSessionId:(uint32_t)sessionId
                    fit:(NveAppleVideoResizeMode)fit
               controls:(BOOL)controls {
  _nveFit = fit;
  _nveControls = controls ? YES : NO;
  switch (fit) {
    case NVE_APPLE_VIDEO_FIT_COVER:
      _nvePlayerLayer.videoGravity = AVLayerVideoGravityResizeAspectFill;
      break;
    case NVE_APPLE_VIDEO_FIT_FILL:
      _nvePlayerLayer.videoGravity = AVLayerVideoGravityResize;
      break;
    case NVE_APPLE_VIDEO_FIT_CONTAIN:
    default:
      _nvePlayerLayer.videoGravity = AVLayerVideoGravityResizeAspect;
      break;
  }

  NveVideoAppleSession *target =
      (sessionId != 0u) ? [_registry sessionForId:sessionId] : nil;
  if (_boundSession != target) {
    if (_boundSession != nil) {
      [_boundSession detachView:self];
      _boundSession = nil;
    }
    _nveSessionId = sessionId;
    if (target != nil) {
      _boundSession = target;
      [target attachView:self];
    } else {
      _nvePlayerLayer.player = nil;
    }
  } else {
    _nveSessionId = sessionId;
  }
}

- (void)detachSession {
  if (_boundSession != nil) {
    NveVideoAppleSession *old = _boundSession;
    _boundSession = nil;
    [old detachView:self];
  }
  _nveSessionId = 0u;
  _nvePlayerLayer.player = nil;
}

@end

NS_ASSUME_NONNULL_END

#endif /* !TARGET_OS_WATCH */
