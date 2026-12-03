/* Apple AVFoundation Video Effects protocol:
 * - Public (macOS + iOS): Center Stage (`Cooperative` mode), `performEffectForReaction:`,
 *   `showSystemUserInterface:AVCaptureSystemUserInterfaceVideoEffects`, and live KVO state.
 * - macOS (`#if TARGET_OS_OSX` only; zero private selectors on iOS): in-app Control Center
 *   effect toggles & intensity sliders via `AVControlCenterModuleState` + `AVCaptureDevice`
 *   for Portrait (Background Blur + aperture), Studio Light (+ intensity), Background
 *   Replacement (+ image URL), Reactions, and Hand Gestures. */
#import "nve_camera_apple_internal.h"

#include <math.h>
#include <string.h>

#if TARGET_OS_OSX
#import <objc/message.h>

typedef struct NveCamAppleValueRange {
  double min;
  double max;
} NveCamAppleValueRange;

static NSString* const kNveCcEffectCenterStage = @"AVControlCenterVideoEffectCenterStage";
static NSString* const kNveCcEffectBackgroundBlur = @"AVControlCenterVideoEffectBackgroundBlur";
static NSString* const kNveCcEffectStudioLighting = @"AVControlCenterVideoEffectStudioLighting";
static NSString* const kNveCcEffectReactions = @"AVControlCenterVideoEffectReactions";
static NSString* const kNveCcEffectGestures = @"AVControlCenterVideoEffectGestures";
static NSString* const kNveCcEffectBgReplacement = @"AVControlCenterVideoEffectBackgroundReplacement";

static id nve_cam_apple_cc_module_state(void) {
  Class ccCls = NSClassFromString(@"AVControlCenterModuleState");
  if (ccCls == Nil) return nil;
  SEL sel = sel_registerName("moduleStateForBundleID:");
  if (![ccCls respondsToSelector:sel]) return nil;
  NSString* bid = NSBundle.mainBundle.bundleIdentifier;
  if (bid.length == 0u) bid = NSProcessInfo.processInfo.processName;
  if (bid.length == 0u) return nil;
  @try { return ((id (*)(id, SEL, id))objc_msgSend)(ccCls, sel, bid); }
  @catch (NSException* ex) { (void)ex; return nil; }
}

static bool nve_cam_apple_cc_set_enabled(id ccState, NSString* effectName, bool enabled) {
  if (ccState == nil || effectName == nil) return false;
  SEL sel = sel_registerName("setEnabled:forVideoEffect:");
  if (![ccState respondsToSelector:sel]) return false;
  @try {
    return ((BOOL (*)(id, SEL, BOOL, id))objc_msgSend)(ccState, sel, enabled ? YES : NO, effectName) != NO;
  } @catch (NSException* ex) { (void)ex; return false; }
}

static bool nve_cam_apple_cc_set_intensity(id ccState, NSString* effectName, float value) {
  if (ccState == nil || effectName == nil) return false;
  SEL sel = sel_registerName("setEffectIntensityForVideoEffect:forVideoEffect:");
  if (![ccState respondsToSelector:sel]) return false;
  @try { return ((BOOL (*)(id, SEL, float, id))objc_msgSend)(ccState, sel, value, effectName) != NO; }
  @catch (NSException* ex) { (void)ex; return false; }
}

static bool nve_cam_apple_device_bool_getter(const char* sel_name, bool fallback) {
  Class avd = [AVCaptureDevice class];
  SEL sel = sel_registerName(sel_name);
  if (![avd respondsToSelector:sel]) return fallback;
  @try { return ((BOOL (*)(id, SEL))objc_msgSend)(avd, sel) != NO; }
  @catch (NSException* ex) { (void)ex; return fallback; }
}

static float nve_cam_apple_device_float_getter(const char* sel_name, float fallback) {
  Class avd = [AVCaptureDevice class];
  SEL sel = sel_registerName(sel_name);
  if (![avd respondsToSelector:sel]) return fallback;
  @try {
    const float v = ((float (*)(id, SEL))objc_msgSend)(avd, sel);
    return isfinite(v) ? v : fallback;
  } @catch (NSException* ex) { (void)ex; return fallback; }
}

static bool nve_cam_apple_device_bool_setter(const char* sel_name, bool val) {
  Class avd = [AVCaptureDevice class];
  SEL sel = sel_registerName(sel_name);
  if (![avd respondsToSelector:sel]) return false;
  @try { ((void (*)(id, SEL, BOOL))objc_msgSend)(avd, sel, val ? YES : NO); return true; }
  @catch (NSException* ex) { (void)ex; return false; }
}

static id nve_cam_apple_safe_id_getter(id target, const char* sel_name) {
  if (target == nil) return nil;
  SEL sel = sel_registerName(sel_name);
  if (![target respondsToSelector:sel]) return nil;
  @try { return ((id (*)(id, SEL))objc_msgSend)(target, sel); }
  @catch (NSException* ex) { (void)ex; return nil; }
}

static NveCamAppleValueRange nve_cam_apple_blur_aperture_range(void) {
  NveCamAppleValueRange out = {2.0, 4.0};
  Class avd = [AVCaptureDevice class];
  SEL sel = sel_registerName("backgroundBlurApertureRange");
  if ([avd respondsToSelector:sel]) {
    @try {
      const NveCamAppleValueRange r = ((NveCamAppleValueRange (*)(id, SEL))objc_msgSend)(avd, sel);
      if (isfinite(r.min) && isfinite(r.max) && r.max > r.min && r.min > 0.0) {
        out = r;
      }
    } @catch (NSException* ex) {
      (void)ex;
    }
  }
  return out;
}

static NSURL* nve_cam_apple_parse_local_bg_url(const uint8_t* url_ptr, size_t url_len) {
  if (url_ptr == NULL || url_len == 0u) return nil;
  if (memchr(url_ptr, '\0', url_len) != NULL) return nil;
  NSString* raw = [[NSString alloc] initWithBytes:url_ptr
                                           length:url_len
                                         encoding:NSUTF8StringEncoding];
  if (raw == nil || raw.length == 0u) return nil;
  if ([raw hasPrefix:@"/"]) {
    return [NSURL fileURLWithPath:raw];
  }
  NSRange schemeSep = [raw rangeOfString:@"://"];
  if (schemeSep.location == NSNotFound) return nil;
  NSURL* parsed = [NSURL URLWithString:raw];
  if (parsed == nil || !parsed.isFileURL) return nil;
  NSString* host = parsed.host;
  if (host != nil && host.length > 0u &&
      [host caseInsensitiveCompare:@"localhost"] != NSOrderedSame) {
    return nil;
  }
  return parsed.path.length > 0u ? parsed : nil;
}
#endif

static AVCaptureReactionType nve_cam_apple_reaction_type_for_kind(
    NveHybridCameraReactionKind kind) API_AVAILABLE(macos(14.0), ios(17.0)) {
  switch (kind) {
    case NVE_HYBRID_CAMERA_REACTION_KIND_HEART: return AVCaptureReactionTypeHeart;
    case NVE_HYBRID_CAMERA_REACTION_KIND_THUMBS_UP: return AVCaptureReactionTypeThumbsUp;
    case NVE_HYBRID_CAMERA_REACTION_KIND_THUMBS_DOWN: return AVCaptureReactionTypeThumbsDown;
    case NVE_HYBRID_CAMERA_REACTION_KIND_BALLOONS: return AVCaptureReactionTypeBalloons;
    case NVE_HYBRID_CAMERA_REACTION_KIND_RAIN: return AVCaptureReactionTypeRain;
    case NVE_HYBRID_CAMERA_REACTION_KIND_CONFETTI: return AVCaptureReactionTypeConfetti;
    case NVE_HYBRID_CAMERA_REACTION_KIND_LASERS: return AVCaptureReactionTypeLasers;
    case NVE_HYBRID_CAMERA_REACTION_KIND_FIREWORKS: return AVCaptureReactionTypeFireworks;
    default: return nil;
  }
}

static AVCaptureDevice* nve_cam_apple_device_for_session(
    NveCameraAppleCoreObj* obj, NveSurfaceToken surface, uint32_t session_id, int32_t* out_err) {
  if (out_err != NULL) *out_err = NVE_MOD_OK;
  if (session_id == 0u) return nil;
  NveCameraAppleSessionObj* session =
      nve_cam_apple_session_lookup_for_surface(obj, surface, session_id);
  if (session == nil) {
    if (out_err != NULL) *out_err = NVE_MOD_NOT_FOUND;
    return nil;
  }
  return nve_session_video_device(session);
}

typedef struct NveCamAppleEffectsSnapshot {
  NveHybridCameraVideoEffectsStateEncodeView view;
  NveHybridCameraReactionKind reactions[8];
} NveCamAppleEffectsSnapshot;

static void nve_cam_apple_fill_effects_snapshot(
    AVCaptureDevice* dev, NveCamAppleEffectsSnapshot* out, NSString* __autoreleasing* out_bg_url) {
  memset(out, 0, sizeof(*out));
  if (out_bg_url != NULL) *out_bg_url = nil;
  NveHybridCameraVideoEffectsStateEncodeView* v = &out->view;
  v->portrait_aperture = 3.0f;
  v->portrait_aperture_min = 2.0f;
  v->portrait_aperture_max = 4.0f;
  v->studio_light_intensity = 0.5f;

  if (@available(macOS 12.3, iOS 14.5, *)) {
    v->center_stage_enabled = AVCaptureDevice.isCenterStageEnabled != NO;
  }
  if (@available(macOS 12.0, iOS 15.0, *)) {
    v->portrait_enabled = AVCaptureDevice.isPortraitEffectEnabled != NO;
    v->supports_system_effects_ui = true;
  }
  if (@available(macOS 13.0, iOS 16.0, *)) {
    v->studio_light_enabled = AVCaptureDevice.isStudioLightEnabled != NO;
  }
  if (@available(macOS 14.0, iOS 17.0, *)) {
    v->reactions_enabled = AVCaptureDevice.reactionEffectsEnabled != NO;
  }
  if (@available(macOS 14.4, iOS 17.4, *)) {
    v->reaction_gestures_enabled = AVCaptureDevice.reactionEffectGesturesEnabled != NO;
  }
  if (@available(macOS 15.0, iOS 18.0, *)) {
    v->background_replacement_enabled = AVCaptureDevice.isBackgroundReplacementEnabled != NO;
  }

#if TARGET_OS_OSX
  id ccState = nve_cam_apple_cc_module_state();
  v->can_control_effects_in_app = (ccState != nil);
  const NveCamAppleValueRange blurRange = nve_cam_apple_blur_aperture_range();
  v->portrait_aperture_min = (float)blurRange.min;
  v->portrait_aperture_max = (float)blurRange.max;
  v->portrait_aperture = nve_cam_apple_device_float_getter("backgroundBlurAperture", 3.0f);
  v->studio_light_intensity = nve_cam_apple_device_float_getter("studioLightingIntensity", 0.5f);

  id bgObj = nve_cam_apple_safe_id_getter([AVCaptureDevice class], "backgroundReplacementURL");
  if (bgObj == nil && ccState != nil) {
    bgObj = nve_cam_apple_safe_id_getter(ccState, "backgroundReplacementURL");
  }
  if ([bgObj isKindOfClass:[NSURL class]]) {
    NSString* urlStr = ((NSURL*)bgObj).absoluteString;
    if (urlStr.length > 0u) {
      if (out_bg_url != NULL) *out_bg_url = urlStr;
      v->background_replacement_url = nve_c11_str_view(urlStr.UTF8String);
    }
  }
#endif

  if (dev != nil) {
    AVCaptureDeviceFormat* fmt = dev.activeFormat;
    if (@available(macOS 12.3, iOS 14.5, *)) {
      v->center_stage_supported = fmt.isCenterStageSupported != NO;
      v->center_stage_active = dev.isCenterStageActive != NO;
    }
    if (@available(macOS 12.0, iOS 15.0, *)) {
      v->portrait_supported = fmt.isPortraitEffectSupported != NO;
      v->portrait_active = dev.isPortraitEffectActive != NO;
    }
    if (@available(macOS 13.0, iOS 16.0, *)) {
      v->studio_light_supported = fmt.isStudioLightSupported != NO;
      v->studio_light_active = dev.isStudioLightActive != NO;
    }
    if (@available(macOS 15.0, iOS 18.0, *)) {
      v->background_replacement_supported = fmt.isBackgroundReplacementSupported != NO;
      v->background_replacement_active = dev.isBackgroundReplacementActive != NO;
    }
    if (@available(macOS 14.0, iOS 17.0, *)) {
      v->reactions_supported = fmt.reactionEffectsSupported != NO;
      v->can_perform_reactions = dev.canPerformReactionEffects != NO;
      NSSet<AVCaptureReactionType>* avail = dev.availableReactionTypes;
      static const NveHybridCameraReactionKind kCanonicalOrder[8] = {
          NVE_HYBRID_CAMERA_REACTION_KIND_HEART,
          NVE_HYBRID_CAMERA_REACTION_KIND_THUMBS_UP,
          NVE_HYBRID_CAMERA_REACTION_KIND_THUMBS_DOWN,
          NVE_HYBRID_CAMERA_REACTION_KIND_BALLOONS,
          NVE_HYBRID_CAMERA_REACTION_KIND_RAIN,
          NVE_HYBRID_CAMERA_REACTION_KIND_CONFETTI,
          NVE_HYBRID_CAMERA_REACTION_KIND_LASERS,
          NVE_HYBRID_CAMERA_REACTION_KIND_FIREWORKS,
      };
      uint32_t count = 0u;
      for (uint32_t i = 0u; i < 8u; ++i) {
        AVCaptureReactionType rt = nve_cam_apple_reaction_type_for_kind(kCanonicalOrder[i]);
        if (rt != nil && [avail containsObject:rt]) {
          out->reactions[count++] = kCanonicalOrder[i];
        }
      }
      v->available_reactions_ptr = count > 0u ? out->reactions : NULL;
      v->available_reactions_len = count;
    }
  } else {
#if TARGET_OS_OSX
    v->center_stage_supported = true;
    v->portrait_supported = nve_cam_apple_device_bool_getter("isEligibleForBackgroundBlur", false);
    v->studio_light_supported =
        nve_cam_apple_device_bool_getter("isEligibleForStudioLighting", false);
    v->background_replacement_supported =
        nve_cam_apple_device_bool_getter("isEligibleForBackgroundReplacement", false);
    v->reactions_supported =
        nve_cam_apple_device_bool_getter("isEligibleForReactionEffects", false);
#endif
  }
}

static void nve_cam_apple_emit_video_effects(
    NveCameraAppleCoreObj* obj, NveSurfaceToken target, uint32_t session_id, AVCaptureDevice* dev) {
  @autoreleasepool {
    NveCamAppleEffectsSnapshot snap;
    NSString* bgUrlStr = nil;
    nve_cam_apple_fill_effects_snapshot(dev, &snap, &bgUrlStr);
    NveDirectEventSink sink;
    if (!nve_cam_apple_begin_sink_cb(obj, &sink)) return;
    (void)nve_mod_camera_push_video_effects_changed(sink, target, session_id, &snap.view);
    nve_cam_apple_end_sink_cb(obj);
    (void)bgUrlStr;
  }
}

void nve_cam_apple_init_default_video_effects(void) {
  static dispatch_once_t onceToken;
  dispatch_once(&onceToken, ^{
    if (@available(macOS 12.3, iOS 14.5, *)) {
      @try {
        AVCaptureDevice.centerStageControlMode = AVCaptureCenterStageControlModeCooperative;
        AVCaptureDevice.centerStageEnabled = NO;
      } @catch (NSException* ex) {
        (void)ex;
      }
    }
  });
}

@interface NveCameraAppleEffectsObserver : NSObject {
  os_unfair_lock _obsLock;
  bool _installed;
}
@property(nonatomic, weak) NveCameraAppleCoreObj* coreObj;
- (instancetype)initWithCoreObj:(NveCameraAppleCoreObj*)coreObj;
- (void)install;
- (void)uninstall;
@end

static void* kNveCamAppleEffectsKvoContext = &kNveCamAppleEffectsKvoContext;

static NSArray<NSString*>* nve_cam_apple_effect_kvo_keys(void) {
  NSMutableArray<NSString*>* keys = [NSMutableArray array];
  if (@available(macOS 12.3, iOS 14.5, *)) [keys addObject:@"centerStageEnabled"];
  if (@available(macOS 12.0, iOS 15.0, *)) [keys addObject:@"portraitEffectEnabled"];
  if (@available(macOS 13.0, iOS 16.0, *)) [keys addObject:@"studioLightEnabled"];
  if (@available(macOS 14.0, iOS 17.0, *)) [keys addObject:@"reactionEffectsEnabled"];
  if (@available(macOS 14.4, iOS 17.4, *)) [keys addObject:@"reactionEffectGesturesEnabled"];
  if (@available(macOS 15.0, iOS 18.0, *)) [keys addObject:@"backgroundReplacementEnabled"];
  return keys;
}

@implementation NveCameraAppleEffectsObserver

- (instancetype)initWithCoreObj:(NveCameraAppleCoreObj*)coreObj {
  self = [super init];
  if (self != nil) {
    _obsLock = OS_UNFAIR_LOCK_INIT;
    _coreObj = coreObj;
    _installed = false;
  }
  return self;
}

- (void)install {
  os_unfair_lock_lock(&_obsLock);
  if (_installed) {
    os_unfair_lock_unlock(&_obsLock);
    return;
  }
  _installed = true;
  os_unfair_lock_unlock(&_obsLock);
  Class avd = [AVCaptureDevice class];
  for (NSString* key in nve_cam_apple_effect_kvo_keys()) {
    @try {
      [avd addObserver:self forKeyPath:key options:0 context:kNveCamAppleEffectsKvoContext];
    } @catch (NSException* ex) {
      (void)ex;
    }
  }
}

- (void)uninstall {
  os_unfair_lock_lock(&_obsLock);
  if (!_installed) {
    os_unfair_lock_unlock(&_obsLock);
    return;
  }
  _installed = false;
  os_unfair_lock_unlock(&_obsLock);
  Class avd = [AVCaptureDevice class];
  for (NSString* key in nve_cam_apple_effect_kvo_keys()) {
    @try {
      [avd removeObserver:self forKeyPath:key context:kNveCamAppleEffectsKvoContext];
    } @catch (NSException* ex) {
      (void)ex;
    }
  }
}

- (void)dealloc {
  [self uninstall];
}

- (void)observeValueForKeyPath:(NSString*)keyPath
                      ofObject:(id)object
                        change:(NSDictionary<NSKeyValueChangeKey, id>*)change
                       context:(void*)context {
  if (context != kNveCamAppleEffectsKvoContext) {
    [super observeValueForKeyPath:keyPath ofObject:object change:change context:context];
    return;
  }
  NveCameraAppleCoreObj* obj = self.coreObj;
  if (obj == nil || nve_cam_apple_core_is_destroyed(obj)) return;
  NSArray<NveCameraAppleSessionObj*>* sessions = nve_cam_apple_core_all_sessions(obj);
  if (sessions.count == 0u) {
    const NveSurfaceToken broadcast = {0u, 0u};
    nve_cam_apple_emit_video_effects(obj, broadcast, 0u, nil);
    return;
  }
  for (NveCameraAppleSessionObj* session in sessions) {
    if (nve_session_is_closed(session)) continue;
    nve_cam_apple_emit_video_effects(
        obj, session.surface, session.sessionId, nve_session_video_device(session));
  }
}

@end

id nve_cam_apple_install_effects_observer(NveCameraAppleCoreObj* obj) {
  if (obj == nil) return nil;
  NveCameraAppleEffectsObserver* obs = [[NveCameraAppleEffectsObserver alloc] initWithCoreObj:obj];
  [obs install];
  return obs;
}

void nve_cam_apple_uninstall_effects_observer(id observer) {
  if ([observer isKindOfClass:[NveCameraAppleEffectsObserver class]]) {
    [(NveCameraAppleEffectsObserver*)observer uninstall];
  }
}

int32_t nve_cam_apple_get_video_effects_impl(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, NveBytesSink on_ok, void* ok_ctx) {
  if (on_ok == NULL) return NVE_MOD_INVALID_ARG;
  NveCameraAppleCoreObj* obj = nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx);
  if (obj == nil || nve_cam_apple_core_is_destroyed(obj)) return NVE_MOD_NOT_FOUND;
  @autoreleasepool {
    int32_t err = NVE_MOD_OK;
    AVCaptureDevice* dev = nve_cam_apple_device_for_session(obj, surface, session_id, &err);
    if (err != NVE_MOD_OK) return err;
    NveCamAppleEffectsSnapshot snap;
    NSString* bgUrlStr = nil;
    nve_cam_apple_fill_effects_snapshot(dev, &snap, &bgUrlStr);
    const int32_t rc = nve_mod_camera_get_video_effects_reply(on_ok, ok_ctx, &snap.view);
    (void)bgUrlStr;
    return rc;
  }
}

int32_t nve_cam_apple_set_video_effect_enabled_impl(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraVideoEffectKind effect, uint8_t enabled_u8) {
  if (!nve_hybrid_camera_is_valid_camera_video_effect_kind(effect)) return NVE_MOD_INVALID_ARG;
  NveCameraAppleCoreObj* obj = nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx);
  if (obj == nil || nve_cam_apple_core_is_destroyed(obj)) return NVE_MOD_NOT_FOUND;
  const bool enabled = enabled_u8 != 0u;
  @autoreleasepool {
    int32_t err = NVE_MOD_OK;
    AVCaptureDevice* dev = nve_cam_apple_device_for_session(obj, surface, session_id, &err);
    if (err != NVE_MOD_OK) return err;

    if (effect == NVE_HYBRID_CAMERA_VIDEO_EFFECT_KIND_CENTER_STAGE) {
      if (@available(macOS 12.3, iOS 14.5, *)) {
        @try {
          AVCaptureDevice.centerStageControlMode = AVCaptureCenterStageControlModeCooperative;
          AVCaptureDevice.centerStageEnabled = enabled ? YES : NO;
        } @catch (NSException* ex) {
          (void)ex;
          return NVE_MOD_UNSUPPORTED;
        }
#if TARGET_OS_OSX
        (void)nve_cam_apple_cc_set_enabled(
            nve_cam_apple_cc_module_state(), kNveCcEffectCenterStage, enabled);
#endif
        nve_cam_apple_emit_video_effects(obj, surface, session_id, dev);
        return NVE_MOD_OK;
      }
      return NVE_MOD_UNSUPPORTED;
    }

#if TARGET_OS_OSX
    id ccState = nve_cam_apple_cc_module_state();
    bool ok = false;
    switch (effect) {
      case NVE_HYBRID_CAMERA_VIDEO_EFFECT_KIND_PORTRAIT:
        ok = nve_cam_apple_cc_set_enabled(ccState, kNveCcEffectBackgroundBlur, enabled);
        break;
      case NVE_HYBRID_CAMERA_VIDEO_EFFECT_KIND_STUDIO_LIGHT:
        ok = nve_cam_apple_cc_set_enabled(ccState, kNveCcEffectStudioLighting, enabled);
        break;
      case NVE_HYBRID_CAMERA_VIDEO_EFFECT_KIND_BACKGROUND_REPLACEMENT:
        ok = nve_cam_apple_cc_set_enabled(ccState, kNveCcEffectBgReplacement, enabled);
        ok = nve_cam_apple_device_bool_setter("setBackgroundReplacementEnabled:", enabled) || ok;
        break;
      case NVE_HYBRID_CAMERA_VIDEO_EFFECT_KIND_REACTIONS:
        ok = nve_cam_apple_cc_set_enabled(ccState, kNveCcEffectReactions, enabled);
        ok = nve_cam_apple_device_bool_setter("setReactionEffectsEnabled:", enabled) || ok;
        break;
      case NVE_HYBRID_CAMERA_VIDEO_EFFECT_KIND_REACTION_GESTURES:
        ok = nve_cam_apple_cc_set_enabled(ccState, kNveCcEffectGestures, enabled);
        ok = nve_cam_apple_device_bool_setter("setReactionEffectGesturesEnabled:", enabled) || ok;
        break;
      default:
        return NVE_MOD_INVALID_ARG;
    }
    if (!ok) return NVE_MOD_UNSUPPORTED;
    nve_cam_apple_emit_video_effects(obj, surface, session_id, dev);
    return NVE_MOD_OK;
#else
    (void)dev;
    return NVE_MOD_UNSUPPORTED;
#endif
  }
}

int32_t nve_cam_apple_set_video_effect_intensity_impl(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraVideoEffectKind effect, float value) {
  if (!nve_hybrid_camera_is_valid_camera_video_effect_kind(effect) || !isfinite(value)) {
    return NVE_MOD_INVALID_ARG;
  }
  NveCameraAppleCoreObj* obj = nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx);
  if (obj == nil || nve_cam_apple_core_is_destroyed(obj)) return NVE_MOD_NOT_FOUND;
  @autoreleasepool {
    int32_t err = NVE_MOD_OK;
    AVCaptureDevice* dev = nve_cam_apple_device_for_session(obj, surface, session_id, &err);
    if (err != NVE_MOD_OK) return err;
#if TARGET_OS_OSX
    id ccState = nve_cam_apple_cc_module_state();
    bool ok = false;
    if (effect == NVE_HYBRID_CAMERA_VIDEO_EFFECT_KIND_PORTRAIT) {
      const NveCamAppleValueRange rng = nve_cam_apple_blur_aperture_range();
      const float clamped = (float)fmin(fmax((double)value, rng.min), rng.max);
      ok = nve_cam_apple_cc_set_intensity(ccState, kNveCcEffectBackgroundBlur, clamped);
    } else if (effect == NVE_HYBRID_CAMERA_VIDEO_EFFECT_KIND_STUDIO_LIGHT) {
      const float clamped = fminf(fmaxf(value, 0.0f), 1.0f);
      ok = nve_cam_apple_cc_set_intensity(ccState, kNveCcEffectStudioLighting, clamped);
    } else {
      return NVE_MOD_UNSUPPORTED;
    }
    if (!ok) return NVE_MOD_UNSUPPORTED;
    nve_cam_apple_emit_video_effects(obj, surface, session_id, dev);
    return NVE_MOD_OK;
#else
    (void)dev;
    return NVE_MOD_UNSUPPORTED;
#endif
  }
}

int32_t nve_cam_apple_set_background_replacement_url_impl(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id,
    const uint8_t* url_ptr, size_t url_len) {
  if (url_len > 0u && url_ptr == NULL) return NVE_MOD_INVALID_ARG;
  NveCameraAppleCoreObj* obj = nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx);
  if (obj == nil || nve_cam_apple_core_is_destroyed(obj)) return NVE_MOD_NOT_FOUND;
  @autoreleasepool {
    int32_t err = NVE_MOD_OK;
    AVCaptureDevice* dev = nve_cam_apple_device_for_session(obj, surface, session_id, &err);
    if (err != NVE_MOD_OK) return err;
#if TARGET_OS_OSX
    NSURL* targetUrl = nil;
    if (url_len == 0u) {
      id defObj = nve_cam_apple_safe_id_getter(
          [AVCaptureDevice class], "backgroundReplacementURLDefault");
      if ([defObj isKindOfClass:[NSURL class]]) targetUrl = (NSURL*)defObj;
    } else {
      targetUrl = nve_cam_apple_parse_local_bg_url(url_ptr, url_len);
      if (targetUrl == nil) return NVE_MOD_INVALID_ARG;
    }
    bool applied = false;
    id ccState = nve_cam_apple_cc_module_state();
    SEL ccSel = sel_registerName("setBackgroundReplacementURL:");
    if (ccState != nil && [ccState respondsToSelector:ccSel]) {
      @try {
        ((void (*)(id, SEL, id))objc_msgSend)(ccState, ccSel, targetUrl);
        applied = true;
      } @catch (NSException* ex) {
        (void)ex;
      }
    }
    Class avd = [AVCaptureDevice class];
    if ([avd respondsToSelector:ccSel]) {
      @try {
        ((void (*)(id, SEL, id))objc_msgSend)(avd, ccSel, targetUrl);
        applied = true;
      } @catch (NSException* ex) {
        (void)ex;
      }
    }
    if (!applied) return NVE_MOD_UNSUPPORTED;
    nve_cam_apple_emit_video_effects(obj, surface, session_id, dev);
    return NVE_MOD_OK;
#else
    (void)dev;
    return NVE_MOD_UNSUPPORTED;
#endif
  }
}

int32_t nve_cam_apple_perform_reaction_impl(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraReactionKind reaction) {
  if (!nve_hybrid_camera_is_valid_camera_reaction_kind(reaction) || session_id == 0u) {
    return NVE_MOD_INVALID_ARG;
  }
  NveCameraAppleCoreObj* obj = nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx);
  if (obj == nil || nve_cam_apple_core_is_destroyed(obj)) return NVE_MOD_NOT_FOUND;
  @autoreleasepool {
    int32_t err = NVE_MOD_OK;
    AVCaptureDevice* dev = nve_cam_apple_device_for_session(obj, surface, session_id, &err);
    if (err != NVE_MOD_OK) return err;
    if (dev == nil) return NVE_MOD_NOT_FOUND;
    if (@available(macOS 14.0, iOS 17.0, *)) {
      AVCaptureReactionType rt = nve_cam_apple_reaction_type_for_kind(reaction);
      if (rt == nil) return NVE_MOD_INVALID_ARG;
      if (!dev.canPerformReactionEffects || ![dev.availableReactionTypes containsObject:rt]) {
        return NVE_MOD_UNSUPPORTED;
      }
      @try {
        [dev performEffectForReaction:rt];
        return NVE_MOD_OK;
      } @catch (NSException* ex) {
        (void)ex;
        return NVE_MOD_UNSUPPORTED;
      }
    }
    return NVE_MOD_UNSUPPORTED;
  }
}

int32_t nve_cam_apple_show_system_video_effects_ui_impl(
    void* host_ctx, NveSurfaceToken surface) {
  (void)surface;
  NveCameraAppleCoreObj* obj = nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx);
  if (obj == nil || nve_cam_apple_core_is_destroyed(obj)) return NVE_MOD_NOT_FOUND;
  if (@available(macOS 12.0, iOS 15.0, *)) {
    dispatch_async(dispatch_get_main_queue(), ^{
      [AVCaptureDevice showSystemUserInterface:AVCaptureSystemUserInterfaceVideoEffects];
    });
    return NVE_MOD_OK;
  }
  return NVE_MOD_UNSUPPORTED;
}
