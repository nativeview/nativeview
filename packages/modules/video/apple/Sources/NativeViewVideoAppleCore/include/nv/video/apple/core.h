#ifndef NV_VIDEO_APPLE_CORE_H
#define NV_VIDEO_APPLE_CORE_H

#include <TargetConditionals.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef NV_VIDEO_APPLE_CORE_RUST_BUILD
#define NvAppleVideoPlayerView NvAppleVideoPlayerView_RustBuild
#endif

#ifdef __OBJC__
#import <Foundation/Foundation.h>
#if !TARGET_OS_WATCH
#import <AVFoundation/AVFoundation.h>
#import <QuartzCore/QuartzCore.h>
#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
typedef NSView NvVideoPlatformView;
#else
#import <UIKit/UIKit.h>
typedef UIView NvVideoPlatformView;
#endif
#endif
#endif

#ifdef __cplusplus
extern "C" {
#endif

enum {
  NV_VIDEO_APPLE_OK = 0,
  NV_VIDEO_APPLE_ERR_UNSUPPORTED = -2,
  NV_VIDEO_APPLE_ERR_INVALID_ARG = -4,
  NV_VIDEO_APPLE_ERR_NOT_FOUND = -5,
  NV_VIDEO_APPLE_ERR_INTERNAL = -8,
};

typedef enum NvAppleVideoPlaybackState {
  NV_APPLE_VIDEO_STATE_IDLE = 0,
  NV_APPLE_VIDEO_STATE_LOADING = 1,
  NV_APPLE_VIDEO_STATE_READY = 2,
  NV_APPLE_VIDEO_STATE_PLAYING = 3,
  NV_APPLE_VIDEO_STATE_PAUSED = 4,
  NV_APPLE_VIDEO_STATE_BUFFERING = 5,
  NV_APPLE_VIDEO_STATE_ENDED = 6,
  NV_APPLE_VIDEO_STATE_FAILED = 7,
} NvAppleVideoPlaybackState;

typedef enum NvAppleVideoResizeMode {
  NV_APPLE_VIDEO_FIT_CONTAIN = 0,
  NV_APPLE_VIDEO_FIT_COVER = 1,
  NV_APPLE_VIDEO_FIT_FILL = 2,
  NV_APPLE_VIDEO_FIT_NONE = 3,
  NV_APPLE_VIDEO_FIT_SCALE_DOWN = 4,
} NvAppleVideoResizeMode;

typedef struct NvAppleVideoFraming {
  NvAppleVideoResizeMode fit;
  float position_x;
  float position_y;
  float view_x;
  float view_y;
  float view_w;
  float view_h;
} NvAppleVideoFraming;

typedef struct NvVideoAppleConfig {
  const char * _Nullable source_uri;
  size_t source_uri_len;
  bool autoplay;
  bool muted;
  bool looping;
  bool allow_background_audio;
  float volume;
  float playback_rate;
  uint32_t progress_interval_ms;
} NvVideoAppleConfig;

typedef struct NvVideoAppleSnapshot {
  uint64_t position_ms;
  uint64_t duration_ms;
  uint64_t buffered_ms;
  float volume;
  float playback_rate;
  uint32_t video_width;
  uint32_t video_height;
  uint8_t state;
  bool muted;
  bool looping;
  bool allow_background_audio;
} NvVideoAppleSnapshot;

typedef struct NvVideoAppleEventCallbacks {
  void * _Nullable ctx;
  void (* _Nullable on_ready)(
      void * _Nullable ctx, uint32_t surface_id, uint32_t reload_gen,
      uint32_t session_id, uint64_t duration_ms, uint32_t width, uint32_t height);
  void (* _Nullable on_state_changed)(
      void * _Nullable ctx, uint32_t surface_id, uint32_t reload_gen,
      uint32_t session_id, uint8_t state);
  void (* _Nullable on_progress)(
      void * _Nullable ctx, uint32_t surface_id, uint32_t reload_gen,
      uint32_t session_id, uint64_t position_ms, uint64_t duration_ms, uint64_t buffered_ms);
  void (* _Nullable on_ended)(
      void * _Nullable ctx, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id);
  void (* _Nullable on_error)(
      void * _Nullable ctx, uint32_t surface_id, uint32_t reload_gen,
      uint32_t session_id, int32_t code, const char * _Nullable msg_utf8, size_t msg_len);
  void (* _Nullable on_pip_changed)(
      void * _Nullable ctx, uint32_t surface_id, uint32_t reload_gen,
      uint32_t session_id, bool active, bool rejected, uint32_t request_gen);
} NvVideoAppleEventCallbacks;

typedef struct NvVideoAppleRegistryOpaque *NvVideoAppleRegistryRef;

/// Returns `true` if `uri` uses a safe native media scheme (`https://`, `http://`, or `file://`)
/// within `NV_VIDEO_MAX_URI_BYTES`, with optional leading ASCII spaces, non-empty authority for
/// `http(s)://`, and zero ASCII control bytes or unencoded spaces.
bool nv_apple_video_is_safe_media_uri(const char * _Nullable uri, size_t len);

/// Converts finite non-negative seconds to milliseconds, clamping safely below `2^64` before cast.
uint64_t nv_apple_video_seconds_to_clamped_ms(double sec);

/// Clamps a finite positive playback rate to the single-source policy bounds
/// `[NV_VIDEO_MIN_PLAYBACK_RATE_TEN_THOUSANDTHS / 10000.0, NV_VIDEO_MAX_PLAYBACK_RATE_TEN_THOUSANDTHS / 10000.0]`.
float nv_apple_video_clamp_playback_rate(float rate);

/// Queries native Apple AVFoundation video capabilities.
void nv_video_apple_capabilities(
    bool * _Nullable supported,
    bool * _Nullable hardware_decode,
    bool * _Nullable external_texture,
    bool * _Nullable rate_control,
    bool * _Nullable pip);

/// Returns the process-shared video session registry used by `AppleVideoHost` and
/// `NvAppleVideoPlayerView` by default.
NvVideoAppleRegistryRef _Nonnull nv_video_apple_shared_registry(void);

/// Creates an isolated video session registry (refcount = 1); release with `destroy` or `release`.
NvVideoAppleRegistryRef _Nonnull nv_video_apple_registry_create(void);

/// Increments the atomic reference count on an isolated registry (no-op on the shared registry).
void nv_video_apple_registry_retain(NvVideoAppleRegistryRef _Nullable reg);

/// Decrements the atomic reference count on an isolated registry, tearing down & freeing at 0.
void nv_video_apple_registry_release(NvVideoAppleRegistryRef _Nullable reg);

/// Tears down all sessions on an isolated registry and releases the caller's reference.
void nv_video_apple_registry_destroy(NvVideoAppleRegistryRef _Nullable reg);

/// Installs or clears (NULL) push-event callbacks on `reg` (synchronized on main thread).
void nv_video_apple_set_callbacks(
    NvVideoAppleRegistryRef _Nullable reg,
    const NvVideoAppleEventCallbacks * _Nullable callbacks);

/// Clears push-event callbacks on `reg` iff `expected_ctx == NULL` or currently matches `expected_ctx`.
void nv_video_apple_clear_callbacks(
    NvVideoAppleRegistryRef _Nullable reg,
    void * _Nullable expected_ctx);

int32_t nv_video_apple_create_session(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    const NvVideoAppleConfig * _Nullable cfg,
    uint32_t * _Nullable out_session_id);

int32_t nv_video_apple_close_session(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id);

int32_t nv_video_apple_set_source(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    const char * _Nullable uri,
    size_t uri_len);

int32_t nv_video_apple_play(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id);

int32_t nv_video_apple_pause(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id);

int32_t nv_video_apple_seek_ms(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    uint64_t position_ms);

int32_t nv_video_apple_set_volume(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    float volume);

int32_t nv_video_apple_set_muted(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    bool muted);

int32_t nv_video_apple_set_looping(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    bool looping);

int32_t nv_video_apple_set_playback_rate(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    float rate);

int32_t nv_video_apple_set_allow_background_audio(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    bool allow);

int32_t nv_video_apple_set_progress_interval_ms(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    uint32_t interval_ms);

int32_t nv_video_apple_playback_state(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    NvVideoAppleSnapshot * _Nullable out_snapshot);

/// Closes every session owned by `(surface_id, reload_gen)`.
void nv_video_apple_on_surface_teardown(
    NvVideoAppleRegistryRef _Nullable reg, uint32_t surface_id, uint32_t reload_gen);

/// Inspection helpers for tests.
bool nv_video_apple_session_has_progress_observer(
    NvVideoAppleRegistryRef _Nullable reg, uint32_t session_id);
uint32_t nv_video_apple_session_count(NvVideoAppleRegistryRef _Nullable reg);

#ifdef __cplusplus
}
#endif

#if defined(__OBJC__) && !TARGET_OS_WATCH
NS_ASSUME_NONNULL_BEGIN

/// Slim presentation-only Apple (AppKit & UIKit) `AVPlayerLayer` view binding by `session_id`.
///
/// Auto-pauses its bound session when its last view detaches unless `allow_background_audio == true`.
/// Note: `nvControls` records the `VideoPlayer` table's `controls` presentation hint for callers
/// / overlays; the bare `AVPlayerLayer` itself does not render native transport chrome (NV apps
/// compose declarative controls over the surface or opt into platform player chrome separately).
/// Notification posted when an `NvAppleVideoPlayerView` enters, exits, or rejects PiP.
/// `userInfo` contains `@"sessionId"` (`NSNumber`), `@"active"` (`NSNumber`), `@"rejected"` (`NSNumber`).
extern NSString * const NvVideoPipChangedNotification;

@interface NvAppleVideoPlayerView : NvVideoPlatformView
@property (nonatomic, strong, readonly) AVPlayerLayer *nvPlayerLayer;
@property (nonatomic, readonly) uint32_t nvSessionId;
@property (nonatomic, readonly) NvAppleVideoResizeMode nvFit;
@property (nonatomic, readonly) NvAppleVideoFraming nvFraming;
@property (nonatomic, readonly) BOOL nvControls;
@property (nonatomic, readonly) BOOL nvPip;
@property (nonatomic, copy, nullable) void (^nvOnPipChanged)(BOOL active, BOOL rejected, uint32_t requestGen);

- (instancetype)initWithFrame:(CGRect)frame
                     registry:(nullable NvVideoAppleRegistryRef)registry;
- (void)attachSessionId:(uint32_t)sessionId
                    fit:(NvAppleVideoResizeMode)fit
               controls:(BOOL)controls;
- (void)attachSessionId:(uint32_t)sessionId
                framing:(NvAppleVideoFraming)framing
               controls:(BOOL)controls
                    pip:(BOOL)pip;
- (void)attachSessionId:(uint32_t)sessionId
                framing:(NvAppleVideoFraming)framing
               controls:(BOOL)controls
                    pip:(BOOL)pip
          pipRequestGen:(uint32_t)pipRequestGen;
- (void)detachSession;
@end

NS_ASSUME_NONNULL_END
#endif

#endif /* NV_VIDEO_APPLE_CORE_H */
