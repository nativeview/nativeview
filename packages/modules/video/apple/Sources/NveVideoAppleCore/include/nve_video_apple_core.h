#ifndef NVE_VIDEO_APPLE_CORE_H
#define NVE_VIDEO_APPLE_CORE_H

#include <TargetConditionals.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef NVE_VIDEO_APPLE_CORE_RUST_BUILD
#define NveAppleVideoPlayerView NveAppleVideoPlayerView_RustBuild
#endif

#ifdef __OBJC__
#import <Foundation/Foundation.h>
#if !TARGET_OS_WATCH
#import <AVFoundation/AVFoundation.h>
#import <QuartzCore/QuartzCore.h>
#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
typedef NSView NveVideoPlatformView;
#else
#import <UIKit/UIKit.h>
typedef UIView NveVideoPlatformView;
#endif
#endif
#endif

#ifdef __cplusplus
extern "C" {
#endif

enum {
  NVE_VIDEO_APPLE_OK = 0,
  NVE_VIDEO_APPLE_ERR_UNSUPPORTED = -2,
  NVE_VIDEO_APPLE_ERR_INVALID_ARG = -4,
  NVE_VIDEO_APPLE_ERR_NOT_FOUND = -5,
  NVE_VIDEO_APPLE_ERR_INTERNAL = -8,
};

typedef enum NveAppleVideoPlaybackState {
  NVE_APPLE_VIDEO_STATE_IDLE = 0,
  NVE_APPLE_VIDEO_STATE_LOADING = 1,
  NVE_APPLE_VIDEO_STATE_READY = 2,
  NVE_APPLE_VIDEO_STATE_PLAYING = 3,
  NVE_APPLE_VIDEO_STATE_PAUSED = 4,
  NVE_APPLE_VIDEO_STATE_BUFFERING = 5,
  NVE_APPLE_VIDEO_STATE_ENDED = 6,
  NVE_APPLE_VIDEO_STATE_FAILED = 7,
} NveAppleVideoPlaybackState;

typedef enum NveAppleVideoResizeMode {
  NVE_APPLE_VIDEO_FIT_CONTAIN = 0,
  NVE_APPLE_VIDEO_FIT_COVER = 1,
  NVE_APPLE_VIDEO_FIT_FILL = 2,
} NveAppleVideoResizeMode;

typedef struct NveVideoAppleConfig {
  const char * _Nullable source_uri;
  size_t source_uri_len;
  bool autoplay;
  bool muted;
  bool looping;
  bool allow_background_audio;
  float volume;
  float playback_rate;
  uint32_t progress_interval_ms;
} NveVideoAppleConfig;

typedef struct NveVideoAppleSnapshot {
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
} NveVideoAppleSnapshot;

typedef struct NveVideoAppleEventCallbacks {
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
} NveVideoAppleEventCallbacks;

typedef struct NveVideoAppleRegistryOpaque *NveVideoAppleRegistryRef;

/// Returns `true` if `uri` uses a safe native media scheme (`https://`, `http://`, or `file://`)
/// within `NVE_VIDEO_MAX_URI_BYTES`, with optional leading ASCII spaces, non-empty authority for
/// `http(s)://`, and zero ASCII control bytes or unencoded spaces.
bool nve_apple_video_is_safe_media_uri(const char * _Nullable uri, size_t len);

/// Converts finite non-negative seconds to milliseconds, clamping safely below `2^64` before cast.
uint64_t nve_apple_video_seconds_to_clamped_ms(double sec);

/// Queries native Apple AVFoundation video capabilities.
void nve_video_apple_capabilities(
    bool * _Nullable supported,
    bool * _Nullable hardware_decode,
    bool * _Nullable external_texture,
    bool * _Nullable rate_control,
    bool * _Nullable pip);

/// Returns the process-shared video session registry used by `AppleVideoHost` and
/// `NveAppleVideoPlayerView` by default.
NveVideoAppleRegistryRef _Nonnull nve_video_apple_shared_registry(void);

/// Creates an isolated video session registry (refcount = 1); release with `destroy` or `release`.
NveVideoAppleRegistryRef _Nonnull nve_video_apple_registry_create(void);

/// Increments the atomic reference count on an isolated registry (no-op on the shared registry).
void nve_video_apple_registry_retain(NveVideoAppleRegistryRef _Nullable reg);

/// Decrements the atomic reference count on an isolated registry, tearing down & freeing at 0.
void nve_video_apple_registry_release(NveVideoAppleRegistryRef _Nullable reg);

/// Tears down all sessions on an isolated registry and releases the caller's reference.
void nve_video_apple_registry_destroy(NveVideoAppleRegistryRef _Nullable reg);

/// Installs or clears (NULL) push-event callbacks on `reg` (synchronized on main thread).
void nve_video_apple_set_callbacks(
    NveVideoAppleRegistryRef _Nullable reg,
    const NveVideoAppleEventCallbacks * _Nullable callbacks);

/// Clears push-event callbacks on `reg` iff `expected_ctx == NULL` or currently matches `expected_ctx`.
void nve_video_apple_clear_callbacks(
    NveVideoAppleRegistryRef _Nullable reg,
    void * _Nullable expected_ctx);

int32_t nve_video_apple_create_session(
    NveVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    const NveVideoAppleConfig * _Nullable cfg,
    uint32_t * _Nullable out_session_id);

int32_t nve_video_apple_close_session(
    NveVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id);

int32_t nve_video_apple_set_source(
    NveVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    const char * _Nullable uri,
    size_t uri_len);

int32_t nve_video_apple_play(
    NveVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id);

int32_t nve_video_apple_pause(
    NveVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id);

int32_t nve_video_apple_seek_ms(
    NveVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    uint64_t position_ms);

int32_t nve_video_apple_set_volume(
    NveVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    float volume);

int32_t nve_video_apple_set_muted(
    NveVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    bool muted);

int32_t nve_video_apple_set_looping(
    NveVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    bool looping);

int32_t nve_video_apple_set_playback_rate(
    NveVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    float rate);

int32_t nve_video_apple_set_allow_background_audio(
    NveVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    bool allow);

int32_t nve_video_apple_set_progress_interval_ms(
    NveVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    uint32_t interval_ms);

int32_t nve_video_apple_playback_state(
    NveVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    NveVideoAppleSnapshot * _Nullable out_snapshot);

/// Closes every session owned by `(surface_id, reload_gen)`.
void nve_video_apple_on_surface_teardown(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t surface_id, uint32_t reload_gen);

/// Inspection helpers for tests.
bool nve_video_apple_session_has_progress_observer(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id);
uint32_t nve_video_apple_session_count(NveVideoAppleRegistryRef _Nullable reg);

#ifdef __cplusplus
}
#endif

#if defined(__OBJC__) && !TARGET_OS_WATCH
NS_ASSUME_NONNULL_BEGIN

/// Slim presentation-only Apple (AppKit & UIKit) `AVPlayerLayer` view binding by `session_id`.
///
/// Auto-pauses its bound session when its last view detaches unless `allow_background_audio == true`.
/// Note: `nveControls` records the `VideoPlayer` table's `controls` presentation hint for callers
/// / overlays; the bare `AVPlayerLayer` itself does not render native transport chrome (NVE apps
/// compose declarative controls over the surface or opt into platform player chrome separately).
@interface NveAppleVideoPlayerView : NveVideoPlatformView
@property (nonatomic, strong, readonly) AVPlayerLayer *nvePlayerLayer;
@property (nonatomic, readonly) uint32_t nveSessionId;
@property (nonatomic, readonly) NveAppleVideoResizeMode nveFit;
@property (nonatomic, readonly) BOOL nveControls;

- (instancetype)initWithFrame:(CGRect)frame
                     registry:(nullable NveVideoAppleRegistryRef)registry;
- (void)attachSessionId:(uint32_t)sessionId
                    fit:(NveAppleVideoResizeMode)fit
               controls:(BOOL)controls;
- (void)detachSession;
@end

NS_ASSUME_NONNULL_END
#endif

#endif /* NVE_VIDEO_APPLE_CORE_H */
