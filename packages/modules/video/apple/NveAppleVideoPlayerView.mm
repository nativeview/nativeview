#import "NveAppleVideoPlayerView.h"

#if !TARGET_OS_WATCH

#import <CoreMedia/CoreMedia.h>
#import <dispatch/dispatch.h>
#import "NveAppleComponentHost.h"

#include <nve/host/ascii.hpp>
#include <nve/host/bound_table.hpp>
#include <nve/video/nve_video_tables.generated.h>

#include <algorithm>
#include <bit>
#include <cmath>
#include <cstring>
#include <limits>

namespace nve::video::apple {

namespace {

static_assert(std::endian::native == std::endian::little, "Video command payloads require little-endian layout");

constexpr uint32_t kVideoEventReady = 0u;
constexpr uint32_t kVideoEventProgress = 1u;
constexpr uint32_t kVideoEventEnded = 2u;
constexpr uint32_t kVideoEventError = 3u;

void *kVideoItemStatusKvoContext = &kVideoItemStatusKvoContext;

}  // namespace

bool is_safe_apple_media_uri(std::string_view uri) noexcept {
  const std::string_view trimmed = nve::host::ascii_trim_leading_spaces(uri);
  if (trimmed.empty() || nve::host::ascii_has_control(trimmed)) return false;
  return nve::host::ascii_starts_with_ci(trimmed, "https://") ||
         nve::host::ascii_starts_with_ci(trimmed, "http://") ||
         nve::host::ascii_starts_with_ci(trimmed, "file://");
}

uint64_t seconds_to_clamped_ms(double sec) noexcept {
  if (!std::isfinite(sec) || sec <= 0.0) return 0u;
  const double ms = sec * 1000.0;
  // Largest IEEE-754 binary64 value strictly below 2^64 is 2^64 - 2048 (0x1.fffffffffffffp+63).
  constexpr double kMaxUint64AsDouble = 18446744073709549568.0;
  if (!std::isfinite(ms) || ms >= kMaxUint64AsDouble) {
    return std::numeric_limits<uint64_t>::max();
  }
  return static_cast<uint64_t>(ms);
}

std::optional<VideoPlayerCommand> decode_video_command(uint32_t op,
                                                       std::span<const uint8_t> payload) noexcept {
  VideoPlayerCommand cmd{};
  switch (op) {
    case static_cast<uint32_t>(VideoPlayerCommandKind::Play):
      if (!payload.empty()) return std::nullopt;
      cmd.kind = VideoPlayerCommandKind::Play;
      return cmd;
    case static_cast<uint32_t>(VideoPlayerCommandKind::Pause):
      if (!payload.empty()) return std::nullopt;
      cmd.kind = VideoPlayerCommandKind::Pause;
      return cmd;
    case static_cast<uint32_t>(VideoPlayerCommandKind::SeekMs): {
      if (payload.size() != sizeof(uint64_t)) return std::nullopt;
      uint64_t ms = 0u;
      std::memcpy(&ms, payload.data(), sizeof(ms));
      cmd.kind = VideoPlayerCommandKind::SeekMs;
      cmd.seek_ms = ms;
      return cmd;
    }
    case static_cast<uint32_t>(VideoPlayerCommandKind::SetVolume): {
      if (payload.size() != sizeof(float)) return std::nullopt;
      float vol = 0.0f;
      std::memcpy(&vol, payload.data(), sizeof(vol));
      if (!std::isfinite(vol)) return std::nullopt;
      cmd.kind = VideoPlayerCommandKind::SetVolume;
      cmd.volume = vol;
      return cmd;
    }
    default:
      return std::nullopt;
  }
}

}  // namespace nve::video::apple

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
  __weak NveAppleComponentHost *_eventHost;
  uint32_t _nodeId;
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
             flags:(uint32_t)flags
           payload:(nullable const uint32_t *)payload
      payloadCount:(NSUInteger)payloadCount
             bytes:(nullable NSData *)bytes {
  if ((_nveEventMask & maskBit) == 0u || _nodeId == 0u) return;
  NveAppleComponentHost *host = _eventHost;
  if (host == nil) return;
  [host dispatchTableEvent:eventId
                  forTable:NVE_TABLE_VIDEO_PLAYER_KEY
                    nodeId:_nodeId
                     flags:flags
                   payload:payload
              payloadCount:payloadCount
                     bytes:bytes];
}

- (void)_syncProgressObserver {
  const BOOL want =
      (_nveEventMask & NVE_VIDEO_PLAYER_EVENT_SET_PROGRESS) != 0u && _eventHost != nil && _nodeId != 0u;
  if (want && _timeObserver == nil && _nvePlayer != nil) {
    __weak NveAppleVideoPlayerView *weakSelf = self;
    _timeObserver = [_nvePlayer addPeriodicTimeObserverForInterval:CMTimeMake(250, 1000)
                                                             queue:dispatch_get_main_queue()
                                                        usingBlock:^(CMTime time) {
                                                          NveAppleVideoPlayerView *strongSelf = weakSelf;
                                                          if (strongSelf == nil) return;
                                                          const double posSec = CMTIME_IS_NUMERIC(time) ? CMTimeGetSeconds(time) : 0.0;
                                                          const uint64_t posMs =
                                                              nve::video::apple::seconds_to_clamped_ms(posSec);
                                                          CMTime dur = strongSelf->_nvePlayer.currentItem.duration;
                                                          const double durSec = CMTIME_IS_NUMERIC(dur) ? CMTimeGetSeconds(dur) : 0.0;
                                                          const uint64_t durMs =
                                                              nve::video::apple::seconds_to_clamped_ms(durSec);
                                                          strongSelf->_nvePositionMs = posMs;
                                                          const uint32_t words[4] = {
                                                              static_cast<uint32_t>(posMs & 0xFFFFFFFFu),
                                                              static_cast<uint32_t>((posMs >> 32u) & 0xFFFFFFFFu),
                                                              static_cast<uint32_t>(durMs & 0xFFFFFFFFu),
                                                              static_cast<uint32_t>((durMs >> 32u) & 0xFFFFFFFFu),
                                                          };
                                                          [strongSelf _emitEvent:nve::video::apple::kVideoEventProgress
                                                                         maskBit:NVE_VIDEO_PLAYER_EVENT_SET_PROGRESS
                                                                           flags:0u
                                                                         payload:words
                                                                    payloadCount:4u
                                                                           bytes:nil];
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
                        context:nve::video::apple::kVideoItemStatusKvoContext];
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
            context:nve::video::apple::kVideoItemStatusKvoContext];
  [[NSNotificationCenter defaultCenter] addObserver:self
                                           selector:@selector(_handleItemDidReachEnd:)
                                               name:AVPlayerItemDidPlayToEndTimeNotification
                                             object:item];
}

- (void)observeValueForKeyPath:(nullable NSString *)keyPath
                      ofObject:(nullable id)object
                        change:(nullable NSDictionary<NSKeyValueChangeKey, id> *)change
                       context:(nullable void *)context {
  if (context != nve::video::apple::kVideoItemStatusKvoContext) {
    [super observeValueForKeyPath:keyPath ofObject:object change:change context:context];
    return;
  }
  if (![object isKindOfClass:[AVPlayerItem class]]) return;
  AVPlayerItem *item = (AVPlayerItem *)object;
  const AVPlayerItemStatus status = item.status;
  NSString *errorDesc = item.error.localizedDescription;

  auto handleOnMain = ^(NveAppleVideoPlayerView *strongSelf) {
    if (strongSelf == nil || strongSelf->_observedItem != item) return;
    if (status == AVPlayerItemStatusReadyToPlay) {
      [strongSelf _emitEvent:nve::video::apple::kVideoEventReady
                     maskBit:NVE_VIDEO_PLAYER_EVENT_SET_READY
                       flags:0u
                     payload:nullptr
                payloadCount:0u
                       bytes:nil];
    } else if (status == AVPlayerItemStatusFailed) {
      NSString *msg = errorDesc.length > 0u ? errorDesc : @"Video playback failed";
      NSData *utf8 = [msg dataUsingEncoding:NSUTF8StringEncoding];
      [strongSelf _emitEvent:nve::video::apple::kVideoEventError
                     maskBit:NVE_VIDEO_PLAYER_EVENT_SET_ERROR
                       flags:NVE_EVENT_FLAG_UTF8_BYTES
                     payload:nullptr
                payloadCount:0u
                       bytes:utf8];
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
  auto handleOnMain = ^(NveAppleVideoPlayerView *strongSelf) {
    if (strongSelf == nil || strongSelf->_observedItem != item) return;
    ++strongSelf->_nveEndedCount;
    [strongSelf _emitEvent:nve::video::apple::kVideoEventEnded
                   maskBit:NVE_VIDEO_PLAYER_EVENT_SET_ENDED
                     flags:0u
                   payload:nullptr
              payloadCount:0u
                     bytes:nil];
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

- (void)configureEventHost:(nullable NveAppleComponentHost *)host
                    nodeId:(uint32_t)nodeId
                 eventMask:(uint32_t)eventMask {
  _eventHost = host;
  _nodeId = nodeId;
  _nveEventMask = eventMask;
  [self _syncProgressObserver];
}

- (void)applyVideoProps:(const nve::video::apple::VideoPlayerProps &)props {
  const BOOL prevAutoplay = _nveAutoplay;
  const std::string_view trimmedUri = nve::host::ascii_trim_leading_spaces(props.source_uri);
  NSString *nextUri = nve::apple::nsstring_from_utf8_or_empty(trimmedUri);
  const BOOL uriChanged = (_nveSourceUri == nil || ![_nveSourceUri isEqualToString:nextUri]);
  if (uriChanged && nve::video::apple::is_safe_apple_media_uri(trimmedUri)) {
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
  _nveAutoplay = props.autoplay ? YES : NO;
  if (!prevAutoplay && _nveAutoplay) {
    _autoplayedCurrentSource = NO;
  }
  _nveMuted = props.muted ? YES : NO;
  _nveLooping = props.looping ? YES : NO;
  _nveControls = props.controls ? YES : NO;
  _nvePlayer.muted = _nveMuted;
  _nvePlayer.actionAtItemEnd =
      _nveLooping ? AVPlayerActionAtItemEndNone : AVPlayerActionAtItemEndPause;
  if (_nveAutoplay && !_autoplayedCurrentSource && _nveSourceUri.length > 0) {
    _autoplayedCurrentSource = YES;
    if (!_nveIsPlaying) {
      _nveIsPlaying = YES;
      ++_nvePlayCount;
      [_nvePlayer play];
    }
  }
}

- (BOOL)dispatchVideoCommand:(const nve::video::apple::VideoPlayerCommand &)cmd {
  using Kind = nve::video::apple::VideoPlayerCommandKind;
  switch (cmd.kind) {
    case Kind::Play:
      _nveIsPlaying = YES;
      ++_nvePlayCount;
      [_nvePlayer play];
      return YES;
    case Kind::Pause:
      _nveIsPlaying = NO;
      ++_nvePauseCount;
      [_nvePlayer pause];
      return YES;
    case Kind::SeekMs: {
      _nvePositionMs = cmd.seek_ms;
      ++_nveSeekCount;
      const uint64_t capped = std::min<uint64_t>(
          cmd.seek_ms, static_cast<uint64_t>(std::numeric_limits<int64_t>::max()));
      [_nvePlayer seekToTime:CMTimeMake(static_cast<int64_t>(capped), 1000)];
      return YES;
    }
    case Kind::SetVolume: {
      if (!std::isfinite(cmd.volume)) return NO;
      _nveVolume = std::clamp(cmd.volume, 0.0f, 1.0f);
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
  _eventHost = nil;
  _nodeId = 0u;
  _nveEventMask = 0u;
  _nveIsPlaying = NO;
  _autoplayedCurrentSource = NO;
  [_nvePlayer pause];
  [_nvePlayer replaceCurrentItemWithPlayerItem:nil];
  _nvePlayerLayer.player = nil;
}

@end

NS_ASSUME_NONNULL_END

namespace nve::video::apple {

namespace {

class VideoTablePlugin final : public nve::apple::TablePlugin {
 public:
  uint64_t table_key() const noexcept override { return NVE_TABLE_VIDEO_PLAYER_KEY; }

  void bind(const nve::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NVE_TABLE_VIDEO_PLAYER_DESC);
  }

  bool matches(uint32_t node_index) const noexcept override { return table_.has(node_index); }

  NvePlatformView *_Nullable create_view(const nve::apple::TablePluginContext &ctx) override {
    (void)ctx;
    return [[NveAppleVideoPlayerView alloc] initWithFrame:CGRectZero];
  }

  void update_view(NvePlatformView *_Nonnull view, const nve::apple::TablePluginContext &ctx) override {
    if (![view isKindOfClass:[NveAppleVideoPlayerView class]]) return;
    NveAppleVideoPlayerView *playerView = (NveAppleVideoPlayerView *)view;
    const nve::host::RowRef row = table_.at(ctx.node_index);
    const uint32_t eventMask = row.events(NVE_TABLE_VIDEO_PLAYER_EVENTS_WORD);
    [playerView configureEventHost:ctx.host nodeId:ctx.node_id eventMask:eventMask];
    VideoPlayerProps props{};
    props.source_uri = row.str(NVE_TABLE_VIDEO_PLAYER_SOURCE_URI, *ctx.scene);
    props.autoplay = row.boolean(NVE_TABLE_VIDEO_PLAYER_AUTOPLAY);
    props.muted = row.boolean(NVE_TABLE_VIDEO_PLAYER_MUTED);
    props.looping = row.boolean(NVE_TABLE_VIDEO_PLAYER_LOOPING);
    props.controls = row.boolean(NVE_TABLE_VIDEO_PLAYER_CONTROLS);
    [playerView applyVideoProps:props];
  }

  bool handle_command(NvePlatformView *_Nonnull view,
                      uint32_t op,
                      std::span<const uint8_t> payload,
                      const nve::apple::TablePluginContext &ctx) override {
    (void)ctx;
    if (![view isKindOfClass:[NveAppleVideoPlayerView class]]) return false;
    const std::optional<VideoPlayerCommand> cmd = decode_video_command(op, payload);
    if (!cmd) return false;
    return [(NveAppleVideoPlayerView *)view dispatchVideoCommand:*cmd] ? true : false;
  }

  void destroy_view(NvePlatformView *_Nonnull view, uint32_t node_id) override {
    (void)node_id;
    if ([view isKindOfClass:[NveAppleVideoPlayerView class]]) {
      [(NveAppleVideoPlayerView *)view stopAndCleanup];
    }
  }

 private:
  nve::host::BoundTable table_;
};

}  // namespace

std::shared_ptr<nve::apple::TablePlugin> make_video_table_plugin() {
  return std::make_shared<VideoTablePlugin>();
}

}  // namespace nve::video::apple

#endif
