#import "internal.h"

#if !__has_feature(objc_arc)
#error "session.m requires ARC (-fobjc-arc)"
#endif

#if !TARGET_OS_WATCH

#import <CoreMedia/CoreMedia.h>
#include <limits.h>
#include <nv/media_fit/placement_c.h>

static void *kNvVideoItemStatusKvoContext = &kNvVideoItemStatusKvoContext;
static void *kNvVideoItemSizeKvoContext = &kNvVideoItemSizeKvoContext;
NSString * const NvVideoPipChangedNotification = @"NvVideoPipChangedNotification";

@interface NvAppleVideoPlayerView (NvInternalRefresh)
- (void)_applyFramingNow;
@end

NS_ASSUME_NONNULL_BEGIN

@implementation NvVideoAppleSession {
  __weak NvVideoAppleRegistryObj *_registry;
  AVPlayerItem *_Nullable _observedItem;
  id _Nullable _timeObserver;
  NSHashTable<NvAppleVideoPlayerView *> *_attachedViews;
  NSUInteger _attachedViewCount;
  BOOL _autoplay;
  BOOL _muted;
  BOOL _looping;
  BOOL _closed;
  BOOL _hasPendingSeek;
  uint64_t _seekGeneration;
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
                         registry:(NvVideoAppleRegistryObj *)registry
                           config:(const NvVideoAppleConfig *)cfg {
  self = [super init];
  if (self) {
    _sessionId = sessionId;
    _ownerSurfaceId = surfaceId;
    _ownerReloadGen = reloadGen;
    _registry = registry;
    _player = [[AVPlayer alloc] init];
    _attachedViews = [NSHashTable weakObjectsHashTable];
    _attachedViewCount = 0u;
    _autoplay = cfg->autoplay ? YES : NO;
    _muted = cfg->muted ? YES : NO;
    _looping = cfg->looping ? YES : NO;
    _allowBackgroundAudio = cfg->allow_background_audio ? YES : NO;
    _volume = nv_video_clamp_volume(cfg->volume);
    _playbackRate = (cfg->playback_rate == 0.0f) ? 1.0f : nv_video_clamp_rate(cfg->playback_rate);
    _progressIntervalMs = cfg->progress_interval_ms;
    _state = NV_APPLE_VIDEO_STATE_IDLE;

    _player.muted = _muted;
    _player.volume = _volume;
    _player.actionAtItemEnd =
        _looping ? AVPlayerActionAtItemEndNone : AVPlayerActionAtItemEndPause;
  }
  return self;
}

- (void)startInitialLoadWithValidatedUri:(nullable NSString *)validatedUri {
  if (validatedUri.length > 0u) {
    _state = _autoplay ? NV_APPLE_VIDEO_STATE_PLAYING : NV_APPLE_VIDEO_STATE_LOADING;
    [self _loadItemForUri:validatedUri];
    if (_autoplay) [_player playImmediatelyAtRate:_playbackRate];
    [_registry emitStateChangedForSession:self state:_state];
    [self _handleItemStatusNow:_observedItem];
  }
  [self _syncProgressObserver];
}

- (void)dealloc { if (!_closed) [self closeAndCleanup]; }

- (BOOL)matchesSurfaceId:(uint32_t)surfaceId reloadGen:(uint32_t)reloadGen {
  return (surfaceId == 0u || _ownerSurfaceId == 0u) ? YES : (_ownerSurfaceId == surfaceId && _ownerReloadGen == reloadGen);
}

- (BOOL)hasProgressObserver { return _timeObserver != nil ? YES : NO; }

- (void)_syncProgressObserver {
  if (_timeObserver != nil && _player != nil) {
    [_player removeTimeObserver:_timeObserver];
    _timeObserver = nil;
  }
  if (_closed || _progressIntervalMs == 0u || _player == nil) return;
  __weak NvVideoAppleSession *weakSelf = self;
  const CMTime interval = CMTimeMake((int64_t)_progressIntervalMs, 1000);
  _timeObserver = [_player addPeriodicTimeObserverForInterval:interval queue:dispatch_get_main_queue()
      usingBlock:^(CMTime time) {
        NvVideoAppleSession *s = weakSelf;
        if (s == nil || s->_closed) return;
        const double posSec = CMTIME_IS_NUMERIC(time) ? CMTimeGetSeconds(time) : 0.0;
        if (!s->_hasPendingSeek) s->_positionMs = nv_apple_video_seconds_to_clamped_ms(posSec);
        [s _refreshDurationAndBuffer];
        [s->_registry emitProgressForSession:s positionMs:s->_positionMs durationMs:s->_durationMs bufferedMs:s->_bufferedMs];
      }];
}

- (void)_refreshDurationAndBuffer {
  AVPlayerItem *item = _player.currentItem;
  if (item == nil) return;
  const CMTime dur = item.duration;
  if (CMTIME_IS_NUMERIC(dur)) {
    _durationMs = nv_apple_video_seconds_to_clamped_ms(CMTimeGetSeconds(dur));
  }
  NSArray<NSValue *> *ranges = item.loadedTimeRanges;
  if (ranges.count > 0u) {
    const CMTimeRange r = ranges.lastObject.CMTimeRangeValue;
    const CMTime end = CMTimeRangeGetEnd(r);
    if (CMTIME_IS_NUMERIC(end)) {
      _bufferedMs = nv_apple_video_seconds_to_clamped_ms(CMTimeGetSeconds(end));
    }
  }
  const CGSize sz = item.presentationSize;
  if (sz.width > 0.0 && sz.height > 0.0) {
    const uint32_t nw = (uint32_t)sz.width;
    const uint32_t nh = (uint32_t)sz.height;
    const BOOL changed = (nw != _videoWidth || nh != _videoHeight);
    _videoWidth = nw;
    _videoHeight = nh;
    if (changed) {
      for (NvAppleVideoPlayerView *v in _attachedViews.allObjects) {
        [v _applyFramingNow];
      }
    }
  }
}

- (void)_detachObservedItem {
  if (_observedItem == nil) return;
  [_observedItem removeObserver:self forKeyPath:@"status" context:kNvVideoItemStatusKvoContext];
  [_observedItem removeObserver:self forKeyPath:@"presentationSize" context:kNvVideoItemSizeKvoContext];
  [[NSNotificationCenter defaultCenter] removeObserver:self
                                                  name:AVPlayerItemDidPlayToEndTimeNotification
                                                object:_observedItem];
  _observedItem = nil;
}

- (void)_loadItemForUri:(NSString *)uri {
  [self _detachObservedItem];
  NSURL *url = [NSURL URLWithString:uri];
  if (url == nil) return;
  _hasPendingSeek = NO; ++_seekGeneration;
  _positionMs = 0u; _durationMs = 0u; _bufferedMs = 0u; _videoWidth = 0u; _videoHeight = 0u;
  AVPlayerItem *item = [AVPlayerItem playerItemWithURL:url];
  _observedItem = item;
  [item addObserver:self forKeyPath:@"status" options:NSKeyValueObservingOptionNew context:kNvVideoItemStatusKvoContext];
  [item addObserver:self forKeyPath:@"presentationSize" options:NSKeyValueObservingOptionNew context:kNvVideoItemSizeKvoContext];
  [[NSNotificationCenter defaultCenter] addObserver:self selector:@selector(_handleItemDidReachEnd:)
      name:AVPlayerItemDidPlayToEndTimeNotification object:item];
  [_player replaceCurrentItemWithPlayerItem:item];
}

- (void)_handleItemStatusNow:(nullable AVPlayerItem *)item {
  if (_closed || item == nil || _observedItem != item) return;
  const AVPlayerItemStatus status = item.status;
  if (status == AVPlayerItemStatusReadyToPlay) {
    [self _refreshDurationAndBuffer];
    [_registry emitReadyForSession:self durationMs:_durationMs width:_videoWidth height:_videoHeight];
    if (_state == NV_APPLE_VIDEO_STATE_LOADING || _state == NV_APPLE_VIDEO_STATE_IDLE) {
      _state = NV_APPLE_VIDEO_STATE_READY;
      [_registry emitStateChangedForSession:self state:_state];
    }
  } else if (status == AVPlayerItemStatusFailed) {
    _state = NV_APPLE_VIDEO_STATE_FAILED;
    NSString *msg = item.error.localizedDescription.length > 0u ? item.error.localizedDescription : @"Video playback failed";
    [_registry emitErrorForSession:self code:(int32_t)item.error.code message:msg];
    [_registry emitStateChangedForSession:self state:_state];
  }
}

- (void)observeValueForKeyPath:(nullable NSString *)keyPath
                      ofObject:(nullable id)object
                        change:(nullable NSDictionary<NSKeyValueChangeKey, id> *)change
                       context:(nullable void *)context {
  if (context != kNvVideoItemStatusKvoContext && context != kNvVideoItemSizeKvoContext) {
    [super observeValueForKeyPath:keyPath ofObject:object change:change context:context];
    return;
  }
  if (![object isKindOfClass:[AVPlayerItem class]]) return;
  AVPlayerItem *item = (AVPlayerItem *)object;
  const BOOL isSize = (context == kNvVideoItemSizeKvoContext);
  void (^runOnMain)(NvVideoAppleSession *) = ^(NvVideoAppleSession *s) {
    if (s == nil || s->_closed || s->_observedItem != item) return;
    if (isSize) [s _refreshDurationAndBuffer];
    else [s _handleItemStatusNow:item];
  };
  if ([NSThread isMainThread]) {
    runOnMain(self);
    return;
  }
  __weak NvVideoAppleSession *weakSelf = self;
  dispatch_async(dispatch_get_main_queue(), ^{ runOnMain(weakSelf); });
}

- (void)_handleItemDidReachEnd:(NSNotification *)note {
  if (![note.object isKindOfClass:[AVPlayerItem class]]) return;
  AVPlayerItem *item = (AVPlayerItem *)note.object;
  void (^handleOnMain)(NvVideoAppleSession *) = ^(NvVideoAppleSession *strongSelf) {
    if (strongSelf == nil || strongSelf->_closed || strongSelf->_observedItem != item) return;
    [strongSelf->_registry emitEndedForSession:strongSelf];
    if (strongSelf->_looping) {
      strongSelf->_hasPendingSeek = NO;
      strongSelf->_positionMs = 0u;
      [strongSelf->_player seekToTime:kCMTimeZero];
      [strongSelf->_player playImmediatelyAtRate:strongSelf->_playbackRate];
    } else {
      strongSelf->_state = NV_APPLE_VIDEO_STATE_ENDED;
      [strongSelf->_registry emitStateChangedForSession:strongSelf state:strongSelf->_state];
    }
  };
  if ([NSThread isMainThread]) {
    handleOnMain(self);
    return;
  }
  __weak NvVideoAppleSession *weakSelf = self;
  dispatch_async(dispatch_get_main_queue(), ^{ handleOnMain(weakSelf); });
}

- (void)setValidatedSourceUri:(NSString *)uri {
  _state = _autoplay ? NV_APPLE_VIDEO_STATE_PLAYING : NV_APPLE_VIDEO_STATE_LOADING;
  [self _loadItemForUri:uri];
  if (_autoplay) [_player playImmediatelyAtRate:_playbackRate];
  [_registry emitStateChangedForSession:self state:_state];
  [self _handleItemStatusNow:_observedItem];
}

- (void)play {
  const BOOL changed = (_state != NV_APPLE_VIDEO_STATE_PLAYING);
  _state = NV_APPLE_VIDEO_STATE_PLAYING;
  [_player playImmediatelyAtRate:_playbackRate];
  if (changed) [_registry emitStateChangedForSession:self state:_state];
}

- (void)pause {
  const BOOL changed = (_state != NV_APPLE_VIDEO_STATE_PAUSED);
  _state = NV_APPLE_VIDEO_STATE_PAUSED;
  [_player pause];
  if (changed) [_registry emitStateChangedForSession:self state:_state];
}

- (void)seekMs:(uint64_t)positionMs {
  _positionMs = positionMs;
  _hasPendingSeek = YES;
  const uint64_t gen = ++_seekGeneration;
  const uint64_t capped = positionMs < (uint64_t)INT64_MAX ? positionMs : (uint64_t)INT64_MAX;
  __weak NvVideoAppleSession *weakSelf = self;
  [_player seekToTime:CMTimeMake((int64_t)capped, 1000) completionHandler:^(BOOL finished) {
    (void)finished;
    dispatch_async(dispatch_get_main_queue(), ^{
      NvVideoAppleSession *s = weakSelf;
      if (s != nil && !s->_closed && s->_seekGeneration == gen) s->_hasPendingSeek = NO;
    });
  }];
}

- (void)setVolume:(float)volume { _volume = nv_video_clamp_volume(volume); _player.volume = _volume; }
- (void)setMuted:(BOOL)muted { _muted = muted ? YES : NO; _player.muted = _muted; }
- (void)setLooping:(BOOL)looping {
  _looping = looping ? YES : NO;
  _player.actionAtItemEnd = _looping ? AVPlayerActionAtItemEndNone : AVPlayerActionAtItemEndPause;
}
- (void)setPlaybackRate:(float)rate {
  _playbackRate = nv_video_clamp_rate(rate);
  if (_state == NV_APPLE_VIDEO_STATE_PLAYING) _player.rate = _playbackRate;
}
- (void)setAllowBackgroundAudio:(BOOL)allow { _allowBackgroundAudio = allow ? YES : NO; }
- (void)setProgressIntervalMs:(uint32_t)intervalMs {
  if (_progressIntervalMs == intervalMs) return;
  _progressIntervalMs = intervalMs;
  [self _syncProgressObserver];
}

- (void)fillSnapshot:(NvVideoAppleSnapshot *)outSnap {
  [self _refreshDurationAndBuffer];
  if (!_hasPendingSeek) {
    const CMTime cur = _player.currentTime;
    if (CMTIME_IS_NUMERIC(cur) && _player.currentItem != nil) {
      _positionMs = nv_apple_video_seconds_to_clamped_ms(CMTimeGetSeconds(cur));
    }
  }
  outSnap->position_ms = _positionMs; outSnap->duration_ms = _durationMs; outSnap->buffered_ms = _bufferedMs;
  outSnap->volume = _volume; outSnap->playback_rate = _playbackRate;
  outSnap->video_width = _videoWidth; outSnap->video_height = _videoHeight;
  outSnap->state = _state; outSnap->muted = _muted ? true : false;
  outSnap->looping = _looping ? true : false; outSnap->allow_background_audio = _allowBackgroundAudio ? true : false;
}

- (void)attachView:(NvAppleVideoPlayerView *)view {
  if (_closed || view == nil) return;
  if (![_attachedViews containsObject:view]) { [_attachedViews addObject:view]; ++_attachedViewCount; }
  view.nvPlayerLayer.player = _player;
}

- (void)detachView:(nullable NvAppleVideoPlayerView *)view isDeallocating:(BOOL)isDeallocating {
  if (isDeallocating) {
    if (_attachedViewCount > 0u) --_attachedViewCount;
  } else if (view != nil) {
    if ([_attachedViews containsObject:view]) {
      [_attachedViews removeObject:view];
      if (_attachedViewCount > 0u) --_attachedViewCount;
    }
    if (view.nvPlayerLayer.player == _player) view.nvPlayerLayer.player = nil;
  }
  if (!_closed && _attachedViewCount == 0u && !_allowBackgroundAudio &&
      _state == NV_APPLE_VIDEO_STATE_PLAYING) {
    [self pause];
  }
}

- (void)closeAndCleanup {
  if (_closed) return;
  _closed = YES;
  _hasPendingSeek = NO;
  if (_timeObserver != nil && _player != nil) {
    [_player removeTimeObserver:_timeObserver];
    _timeObserver = nil;
  }
  [self _detachObservedItem];
  [[NSNotificationCenter defaultCenter] removeObserver:self];
  for (NvAppleVideoPlayerView *v in _attachedViews.allObjects) {
    if (v.nvPlayerLayer.player == _player) v.nvPlayerLayer.player = nil;
  }
  [_attachedViews removeAllObjects];
  _attachedViewCount = 0u;
  [_player pause];
  [_player replaceCurrentItemWithPlayerItem:nil];
}

@end

@interface NvAppleVideoPlayerView ()
@property (nonatomic, strong, readwrite) AVPlayerLayer *nvPlayerLayer;
@property (nonatomic, readwrite) uint32_t nvSessionId;
@property (nonatomic, readwrite) NvAppleVideoResizeMode nvFit;
@property (nonatomic, readwrite) NvAppleVideoFraming nvFraming;
@property (nonatomic, readwrite) BOOL nvControls;
@property (nonatomic, readwrite) BOOL nvPip;
@end

static inline NvAppleVideoFraming nv_plain_video_framing(NvAppleVideoResizeMode fit) {
  NvAppleVideoFraming f = {fit, 0.5f, 0.5f, 0.0f, 0.0f, 1.0f, 1.0f};
  return f;
}

static inline BOOL nv_video_framing_is_plain(NvAppleVideoFraming f) {
  const float px = isfinite(f.position_x) ? f.position_x : 0.5f, py = isfinite(f.position_y) ? f.position_y : 0.5f;
  const BOOL full = (!isfinite(f.view_x) || !isfinite(f.view_y) || !isfinite(f.view_w) || !isfinite(f.view_h)) ||
                    (f.view_x == 0.0f && f.view_y == 0.0f && f.view_w == 1.0f && f.view_h == 1.0f);
  return full && px == 0.5f && py == 0.5f && f.fit <= NV_APPLE_VIDEO_FIT_FILL;
}

static inline uint32_t nv_video_fit_to_image_fit(NvAppleVideoResizeMode fit) {
  switch (fit) {
    case NV_APPLE_VIDEO_FIT_COVER: return NV_IMAGE_FIT_COVER;
    case NV_APPLE_VIDEO_FIT_FILL: return NV_IMAGE_FIT_FILL;
    case NV_APPLE_VIDEO_FIT_NONE: return NV_IMAGE_FIT_NONE;
    case NV_APPLE_VIDEO_FIT_SCALE_DOWN: return NV_IMAGE_FIT_SCALE_DOWN;
    case NV_APPLE_VIDEO_FIT_CONTAIN:
    default: return NV_IMAGE_FIT_CONTAIN;
  }
}

static void nv_apply_video_layer_framing(
    CALayer *clipLayer, AVPlayerLayer *layer, CGRect bounds, NvAppleVideoFraming f, CGSize nat) {
  if (nv_video_framing_is_plain(f) || nat.width <= 0.0 || nat.height <= 0.0 ||
      bounds.size.width <= 0.0 || bounds.size.height <= 0.0) {
    clipLayer.frame = bounds;
    layer.videoGravity = f.fit == NV_APPLE_VIDEO_FIT_COVER ? AVLayerVideoGravityResizeAspectFill
                       : f.fit == NV_APPLE_VIDEO_FIT_FILL ? AVLayerVideoGravityResize : AVLayerVideoGravityResizeAspect;
    layer.frame = clipLayer.bounds;
    return;
  }
  const NvMediaFitFraming cf = {
      nv_video_fit_to_image_fit(f.fit), f.position_x, f.position_y, f.view_x, f.view_y, f.view_w, f.view_h};
  NvMediaFitPlacement p;
  if (!nv_media_fit_compute_placement((float)bounds.origin.x, (float)bounds.origin.y,
                                      (float)bounds.size.width, (float)bounds.size.height,
                                      (float)nat.width, (float)nat.height, cf, &p)) {
    clipLayer.frame = CGRectZero;
    layer.frame = CGRectZero;
    return;
  }
  clipLayer.frame = CGRectMake(p.dst_x, p.dst_y, p.dst_w, p.dst_h);
  layer.videoGravity = AVLayerVideoGravityResize;
  layer.frame = CGRectMake(p.image_x - p.dst_x, p.image_y - p.dst_y, p.image_w, p.image_h);
}

@implementation NvAppleVideoPlayerView {
  NvVideoAppleRegistryRef _Nullable _registryRef;
  __weak NvVideoAppleSession *_boundSession;
  CALayer *_clipLayer;
  id _Nullable _pipController;
  BOOL _nvPipRequested;
  BOOL _nvPipInFlight;
  BOOL _pipInFlightTarget;
  uint32_t _nvPipRequestGen;
  uint32_t _nvLastHandledPipGen;
  __weak NvVideoAppleSession *_pipInFlightSession;
  uint32_t _pipInFlightGen;
  __weak NvVideoAppleSession *_pipOwnerSession;
}

- (instancetype)initWithFrame:(CGRect)frame { return [self initWithFrame:frame registry:NULL]; }

- (instancetype)initWithFrame:(CGRect)frame registry:(nullable NvVideoAppleRegistryRef)registry {
  self = [super initWithFrame:frame];
  if (self) {
    _registryRef = registry != NULL ? registry : nv_video_apple_shared_registry();
    nv_video_apple_registry_retain(_registryRef);
    _clipLayer = [CALayer layer]; _clipLayer.masksToBounds = YES;
    _nvPlayerLayer = [AVPlayerLayer layer]; _nvPlayerLayer.videoGravity = AVLayerVideoGravityResizeAspect;
    [_clipLayer addSublayer:_nvPlayerLayer];
#if TARGET_OS_OSX
    self.wantsLayer = YES; self.layer.masksToBounds = YES;
#else
    self.clipsToBounds = YES;
#endif
    [self.layer addSublayer:_clipLayer];
    _clipLayer.frame = self.bounds; _nvPlayerLayer.frame = _clipLayer.bounds;
    _nvFit = NV_APPLE_VIDEO_FIT_CONTAIN; _nvFraming = nv_plain_video_framing(NV_APPLE_VIDEO_FIT_CONTAIN);
    _nvControls = YES; _nvPip = NO; _nvPipRequested = NO;
  }
  return self;
}

- (void)dealloc {
  if (_pipController != nil) {
    SEL setDel = NSSelectorFromString(@"setDelegate:");
    if ([_pipController respondsToSelector:setDel]) {
      ((void (*)(id, SEL, id _Nullable))[_pipController methodForSelector:setDel])(_pipController, setDel, nil);
    }
    _pipController = nil;
  }
  NvVideoAppleSession *old = _boundSession;
  _boundSession = nil;
  _nvPlayerLayer.player = nil;
  if (old != nil) {
    if ([NSThread isMainThread]) [old detachView:nil isDeallocating:YES];
    else dispatch_async(dispatch_get_main_queue(), ^{ [old detachView:nil isDeallocating:YES]; });
  }
  nv_video_apple_registry_release(_registryRef);
  _registryRef = NULL;
}

- (void)_detachTransiently {
  if (_boundSession != nil) {
    NvVideoAppleSession *old = _boundSession;
    _boundSession = nil;
    [old detachView:self isDeallocating:NO];
  }
  _nvPlayerLayer.player = nil;
}

- (void)_reattachIfNeeded {
  if (_nvSessionId == 0u || _boundSession != nil) return;
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(_registryRef);
  NvVideoAppleSession *target = obj != nil ? [obj sessionForIdOnMain:_nvSessionId] : nil;
  if (target != nil) {
    _boundSession = target;
    [target attachView:self];
    [self _applyFramingNow];
  }
}

- (void)_applyFramingNow {
  CGSize nat = _boundSession != nil && _boundSession.player.currentItem != nil
      ? _boundSession.player.currentItem.presentationSize : CGSizeZero;
  [CATransaction begin];
  [CATransaction setDisableActions:YES];
  nv_apply_video_layer_framing(_clipLayer, _nvPlayerLayer, self.bounds, _nvFraming, nat);
  [CATransaction commit];
}

- (void)_notifyPipChangedForSession:(nullable NvVideoAppleSession *)sess
                             active:(BOOL)active
                           rejected:(BOOL)rejected
                         requestGen:(uint32_t)requestGen {
  NvVideoAppleRegistryObj *reg = nv_video_reg_obj(_registryRef);
  if (reg != nil && sess != nil) {
    [reg emitPipChangedForSession:sess active:active rejected:rejected requestGen:requestGen];
  }
  if (_nvOnPipChanged != nil) _nvOnPipChanged(active, rejected, requestGen);
  [[NSNotificationCenter defaultCenter] postNotificationName:NvVideoPipChangedNotification
      object:self userInfo:@{@"sessionId": @(sess != nil ? sess.sessionId : _nvSessionId),
                             @"active": @(active), @"rejected": @(rejected), @"requestGen": @(requestGen)}];
}

- (void)_retirePipController {
  if (_pipController != nil) {
    SEL setDel = NSSelectorFromString(@"setDelegate:");
    if ([_pipController respondsToSelector:setDel]) {
      ((void (*)(id, SEL, id _Nullable))[_pipController methodForSelector:setDel])(_pipController, setDel, nil);
    }
    _pipController = nil;
  }
  _nvPip = NO; _nvPipRequested = NO; _nvPipInFlight = NO;
  _pipInFlightSession = nil; _pipInFlightGen = 0u; _pipOwnerSession = nil; _nvPipRequestGen = 0u; _nvLastHandledPipGen = 0u;
}

- (void)_reconcileQueuedPipAfterGen:(uint32_t)finishedGen {
  if (_nvPipInFlight) return;
  if (_nvPipRequested != _nvPip || (_nvPipRequestGen != 0u && _nvPipRequestGen != finishedGen && _nvPipRequestGen != _nvLastHandledPipGen)) {
    [self _syncPipState:_nvPipRequested requestGen:_nvPipRequestGen];
  }
}

- (void)pictureInPictureControllerDidStartPictureInPicture:(id)controller {
  if (controller != _pipController) return;
  const BOOL matched = _nvPipInFlight && _pipInFlightTarget;
  NvVideoAppleSession *origin = matched ? _pipInFlightSession : _boundSession;
  const uint32_t gen = matched ? _pipInFlightGen : 0u;
  const BOOL queued = _nvPipInFlight && (!_nvPipRequested || (_nvPipRequestGen != 0u && _nvPipRequestGen != _pipInFlightGen));
  _nvPip = YES; _nvPipInFlight = NO; _pipOwnerSession = origin;
  _pipInFlightSession = nil; _pipInFlightGen = 0u;
  if (gen == 0u && !queued) { _nvPipRequested = YES; _nvPipRequestGen = 0u; }
  [self _notifyPipChangedForSession:origin active:YES rejected:NO requestGen:gen];
  if (queued) [self _reconcileQueuedPipAfterGen:gen];
}
- (void)pictureInPictureControllerDidStopPictureInPicture:(id)controller {
  if (controller != _pipController) return;
  const BOOL matched = _nvPipInFlight && !_pipInFlightTarget;
  NvVideoAppleSession *origin = matched ? _pipInFlightSession : _pipOwnerSession;
  const uint32_t gen = matched ? _pipInFlightGen : 0u;
  const BOOL queued = _nvPipInFlight && (_nvPipRequested || (_nvPipRequestGen != 0u && _nvPipRequestGen != _pipInFlightGen));
  _nvPip = NO; _nvPipInFlight = NO; _pipInFlightSession = nil; _pipInFlightGen = 0u; _pipOwnerSession = nil;
  if ((gen == 0u || matched) && !queued) { _nvPipRequested = NO; if (gen == 0u) _nvPipRequestGen = 0u; }
  [self _notifyPipChangedForSession:origin active:NO rejected:NO requestGen:gen];
  if (queued) [self _reconcileQueuedPipAfterGen:gen];
}
- (void)pictureInPictureController:(id)controller failedToStartPictureInPictureWithError:(NSError *)error {
  (void)error;
  if (controller != _pipController) return;
  NvVideoAppleSession *origin = _nvPipInFlight ? _pipInFlightSession : _boundSession;
  const uint32_t gen = _nvPipInFlight ? _pipInFlightGen : 0u;
  const BOOL queued = _nvPipInFlight && (_nvPipRequested != _pipInFlightTarget || (_nvPipRequestGen != 0u && _nvPipRequestGen != _pipInFlightGen));
  _nvPip = NO; _nvPipInFlight = NO; _pipInFlightSession = nil; _pipInFlightGen = 0u;
  if (!queued) _nvPipRequested = NO;
  [self _notifyPipChangedForSession:origin active:NO rejected:YES requestGen:gen];
  if (queued) [self _reconcileQueuedPipAfterGen:gen];
}

- (void)_syncPipState:(BOOL)enable requestGen:(uint32_t)gen {
  _nvPipRequested = enable; _nvPipRequestGen = gen;
  if (_nvPipInFlight) return;
  _nvLastHandledPipGen = gen;
  NvVideoAppleSession *sess = _boundSession;
  Class pipCls = NSClassFromString(@"AVPictureInPictureController");
  SEL supSel = NSSelectorFromString(@"isPictureInPictureSupported");
  if (pipCls == Nil || ![pipCls respondsToSelector:supSel] ||
      !((BOOL (*)(id, SEL))[pipCls methodForSelector:supSel])(pipCls, supSel)) {
    _nvPip = NO; _nvPipRequested = NO;
    if (enable) [self _notifyPipChangedForSession:sess active:NO rejected:YES requestGen:gen];
    else if (gen != 0u) [self _notifyPipChangedForSession:sess active:NO rejected:NO requestGen:gen];
    return;
  }
  if (enable) {
    if (_nvPip) { if (gen != 0u) [self _notifyPipChangedForSession:sess active:YES rejected:NO requestGen:gen]; return; }
    if (_pipController == nil) {
      SEL initSel = NSSelectorFromString(@"initWithPlayerLayer:");
      id allocd = [pipCls alloc];
      if ([allocd respondsToSelector:initSel]) {
        _pipController = ((id (*)(id, SEL, AVPlayerLayer *))[allocd methodForSelector:initSel])(allocd, initSel, _nvPlayerLayer);
        SEL setDel = NSSelectorFromString(@"setDelegate:");
        if (_pipController != nil && [_pipController respondsToSelector:setDel]) {
          ((void (*)(id, SEL, id))[_pipController methodForSelector:setDel])(_pipController, setDel, self);
        }
      }
    }
    SEL startSel = NSSelectorFromString(@"startPictureInPicture");
    if (_pipController != nil && [_pipController respondsToSelector:startSel]) {
      _nvPipInFlight = YES; _pipInFlightTarget = YES; _pipInFlightSession = sess; _pipInFlightGen = gen;
      ((void (*)(id, SEL))[_pipController methodForSelector:startSel])(_pipController, startSel);
    } else { _nvPipRequested = _nvPip; [self _notifyPipChangedForSession:sess active:_nvPip rejected:YES requestGen:gen]; }
  } else if (_pipController != nil && _nvPip) {
    SEL stopSel = NSSelectorFromString(@"stopPictureInPicture");
    if ([_pipController respondsToSelector:stopSel]) {
      _nvPipInFlight = YES; _pipInFlightTarget = NO; _pipInFlightSession = _pipOwnerSession ?: sess; _pipInFlightGen = gen;
      ((void (*)(id, SEL))[_pipController methodForSelector:stopSel])(_pipController, stopSel);
    } else { _nvPipRequested = YES; [self _notifyPipChangedForSession:sess active:YES rejected:YES requestGen:gen]; }
  } else if (_nvPip) { _nvPipRequested = YES; [self _notifyPipChangedForSession:sess active:YES rejected:YES requestGen:gen]; }
  else if (gen != 0u) { [self _notifyPipChangedForSession:sess active:NO rejected:NO requestGen:gen]; }
}

#if TARGET_OS_OSX
- (BOOL)isFlipped { return YES; }
- (void)layout { [super layout]; [self _applyFramingNow]; }
- (void)viewWillMoveToWindow:(nullable NSWindow *)w { [super viewWillMoveToWindow:w]; if (self.window != nil && w == nil) [self _detachTransiently]; }
- (void)viewDidMoveToWindow { [super viewDidMoveToWindow]; if (self.window != nil) [self _reattachIfNeeded]; }
#else
- (void)layoutSubviews { [super layoutSubviews]; [self _applyFramingNow]; }
- (void)willMoveToWindow:(nullable UIWindow *)w { [super willMoveToWindow:w]; if (self.window != nil && w == nil) [self _detachTransiently]; }
- (void)didMoveToWindow { [super didMoveToWindow]; if (self.window != nil) [self _reattachIfNeeded]; }
#endif

- (void)attachSessionId:(uint32_t)sid fit:(NvAppleVideoResizeMode)fit controls:(BOOL)c {
  [self attachSessionId:sid framing:nv_plain_video_framing(fit) controls:c pip:NO pipRequestGen:0u];
}
- (void)attachSessionId:(uint32_t)sid framing:(NvAppleVideoFraming)f controls:(BOOL)c pip:(BOOL)p {
  [self attachSessionId:sid framing:f controls:c pip:p pipRequestGen:0u];
}
- (void)attachSessionId:(uint32_t)sessionId framing:(NvAppleVideoFraming)framing controls:(BOOL)controls pip:(BOOL)pip pipRequestGen:(uint32_t)pipRequestGen {
  _nvFit = framing.fit; _nvFraming = framing; _nvControls = controls ? YES : NO;
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(_registryRef);
  NvVideoAppleSession *target = (sessionId != 0u && obj != nil) ? [obj sessionForIdOnMain:sessionId] : nil;
  if (_boundSession != target) {
    [self _retirePipController];
    if (_boundSession != nil) { [_boundSession detachView:self isDeallocating:NO]; _boundSession = nil; }
    _nvSessionId = sessionId;
    if (target != nil) { _boundSession = target; [target attachView:self]; } else { _nvPlayerLayer.player = nil; }
  } else { _nvSessionId = sessionId; }
  [self _applyFramingNow];
  if (_nvPipRequested != pip || (pipRequestGen != 0u && pipRequestGen != _nvLastHandledPipGen)) {
    [self _syncPipState:pip requestGen:pipRequestGen];
  }
}

- (void)detachSession {
  if (_nvPipRequested || _nvPip) [self _syncPipState:NO requestGen:0u];
  [self _retirePipController];
  [self _detachTransiently];
  _nvSessionId = 0u;
}

@end

NS_ASSUME_NONNULL_END

#endif /* !TARGET_OS_WATCH */
