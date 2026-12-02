#ifndef NVE_VIDEO_APPLE_CORE_H
#define NVE_VIDEO_APPLE_CORE_H

#include <TargetConditionals.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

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
  NVE_VIDEO_APPLE_ERR_INTERNAL = -1,
  NVE_VIDEO_APPLE_ERR_UNSUPPORTED = -2,
  NVE_VIDEO_APPLE_ERR_INVALID_ARG = -3,
  NVE_VIDEO_APPLE_ERR_NOT_FOUND = -5,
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
/// with optional leading ASCII spaces and zero ASCII control characters.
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

/// Creates an isolated video session registry (for unit tests); release with `destroy`.
NveVideoAppleRegistryRef _Nonnull nve_video_apple_registry_create(void);

/// Closes all sessions and releases an isolated registry created with `create`.
void nve_video_apple_registry_destroy(NveVideoAppleRegistryRef _Nullable reg);

/// Installs or clears (NULL) push-event callbacks on `reg`.
void nve_video_apple_set_callbacks(
    NveVideoAppleRegistryRef _Nullable reg,
    const NveVideoAppleEventCallbacks * _Nullable callbacks);

int32_t nve_video_apple_create_session(
    NveVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    const NveVideoAppleConfig * _Nullable cfg,
    uint32_t * _Nullable out_session_id);

int32_t nve_video_apple_close_session(NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id);

int32_t nve_video_apple_set_source(
    NveVideoAppleRegistryRef _Nullable reg,
    uint32_t session_id,
    const char * _Nullable uri,
    size_t uri_len);

int32_t nve_video_apple_play(NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id);
int32_t nve_video_apple_pause(NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id);
int32_t nve_video_apple_seek_ms(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id, uint64_t position_ms);
int32_t nve_video_apple_set_volume(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id, float volume);
int32_t nve_video_apple_set_muted(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id, bool muted);
int32_t nve_video_apple_set_looping(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id, bool looping);
int32_t nve_video_apple_set_playback_rate(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id, float rate);
int32_t nve_video_apple_set_allow_background_audio(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id, bool allow);
int32_t nve_video_apple_set_progress_interval_ms(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id, uint32_t interval_ms);
int32_t nve_video_apple_playback_state(
    NveVideoAppleRegistryRef _Nullable reg,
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
/// Auto-pauses its bound session on view detach unless `allow_background_audio == true`.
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
