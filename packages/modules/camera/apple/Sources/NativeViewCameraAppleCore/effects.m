/* Apple AVFoundation Video Effects protocol:
 * - Public (macOS + iOS): Center Stage (`Cooperative` mode), `performEffectForReaction:`,
 *   `showSystemUserInterface:AVCaptureSystemUserInterfaceVideoEffects`, and live KVO state.
 * - macOS (`#if TARGET_OS_OSX` only; zero private selectors on iOS): in-app Control Center
 *   effect toggles & intensity sliders via `AVControlCenterModuleState` + `AVCaptureDevice`
 *   for Portrait (Background Blur + aperture), Studio Light (+ intensity), Background
 *   Replacement (+ image URL), Reactions, and Hand Gestures. */
#import "internal.h"

#if NV_CAMERA_APPLE_HAS_AVCAPTURE

#include <math.h>
#include <string.h>

#if TARGET_OS_OSX
#import <objc/message.h>

typedef struct NvCamAppleValueRange {
  double min;
  double max;
} NvCamAppleValueRange;

static NSString* const kNvCcEffectCenterStage = @"AVControlCenterVideoEffectCenterStage";
static NSString* const kNvCcEffectBackgroundBlur = @"AVControlCenterVideoEffectBackgroundBlur";
static NSString* const kNvCcEffectStudioLighting = @"AVControlCenterVideoEffectStudioLighting";
static NSString* const kNvCcEffectReactions = @"AVControlCenterVideoEffectReactions";
static NSString* const kNvCcEffectGestures = @"AVControlCenterVideoEffectGestures";
static NSString* const kNvCcEffectBgReplacement = @"AVControlCenterVideoEffectBackgroundReplacement";

#if NV_ALLOW_PRIVATE_APIS
static id nv_cam_apple_cc_module_state(void) {
  if (!nv_private_apis_allowed()) return nil;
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

static bool nv_cam_apple_cc_set_enabled(id ccState, NSString* effectName, bool enabled) {
  if (!nv_private_apis_allowed() || ccState == nil || effectName == nil) return false;
  SEL sel = sel_registerName("setEnabled:forVideoEffect:");
  if (![ccState respondsToSelector:sel]) return false;
  @try {
    return ((BOOL (*)(id, SEL, BOOL, id))objc_msgSend)(ccState, sel, enabled ? YES : NO, effectName) != NO;
  } @catch (NSException* ex) { (void)ex; return false; }
}

static bool nv_cam_apple_cc_set_intensity(id ccState, NSString* effectName, float value) {
  if (!nv_private_apis_allowed() || ccState == nil || effectName == nil) return false;
  SEL sel = sel_registerName("setEffectIntensityForVideoEffect:forVideoEffect:");
  if (![ccState respondsToSelector:sel]) return false;
  @try { return ((BOOL (*)(id, SEL, float, id))objc_msgSend)(ccState, sel, value, effectName) != NO; }
  @catch (NSException* ex) { (void)ex; return false; }
}

static bool nv_cam_apple_device_bool_getter(const char* sel_name, bool fallback) {
  if (!nv_private_apis_allowed()) return fallback;
  Class avd = [AVCaptureDevice class];
  SEL sel = sel_registerName(sel_name);
  if (![avd respondsToSelector:sel]) return fallback;
  @try { return ((BOOL (*)(id, SEL))objc_msgSend)(avd, sel) != NO; }
  @catch (NSException* ex) { (void)ex; return fallback; }
}

static float nv_cam_apple_device_float_getter(const char* sel_name, float fallback) {
  if (!nv_private_apis_allowed()) return fallback;
  Class avd = [AVCaptureDevice class];
  SEL sel = sel_registerName(sel_name);
  if (![avd respondsToSelector:sel]) return fallback;
  @try {
    const float v = ((float (*)(id, SEL))objc_msgSend)(avd, sel);
    return isfinite(v) ? v : fallback;
  } @catch (NSException* ex) { (void)ex; return fallback; }
}

static bool nv_cam_apple_device_bool_setter(const char* sel_name, bool val) {
  if (!nv_private_apis_allowed()) return false;
  Class avd = [AVCaptureDevice class];
  SEL sel = sel_registerName(sel_name);
  if (![avd respondsToSelector:sel]) return false;
  @try { ((void (*)(id, SEL, BOOL))objc_msgSend)(avd, sel, val ? YES : NO); return true; }
  @catch (NSException* ex) { (void)ex; return false; }
}

static id nv_cam_apple_safe_id_getter(id target, const char* sel_name) {
  if (!nv_private_apis_allowed() || target == nil) return nil;
  SEL sel = sel_registerName(sel_name);
  if (![target respondsToSelector:sel]) return nil;
  @try { return ((id (*)(id, SEL))objc_msgSend)(target, sel); }
  @catch (NSException* ex) { (void)ex; return nil; }
}

static NvCamAppleValueRange nv_cam_apple_blur_aperture_range(void) {
  NvCamAppleValueRange out = {2.0, 4.0};
  if (!nv_private_apis_allowed()) return out;
  Class avd = [AVCaptureDevice class];
  SEL sel = sel_registerName("backgroundBlurApertureRange");
  if ([avd respondsToSelector:sel]) {
    @try {
      const NvCamAppleValueRange r = ((NvCamAppleValueRange (*)(id, SEL))objc_msgSend)(avd, sel);
      if (isfinite(r.min) && isfinite(r.max) && r.max > r.min && r.min > 0.0) out = r;
    } @catch (NSException* ex) { (void)ex; }
  }
  return out;
}
#else
static id nv_cam_apple_cc_module_state(void) { return nil; }
static bool nv_cam_apple_cc_set_enabled(id s, NSString* e, bool v) { (void)s; (void)e; (void)v; return false; }
static bool nv_cam_apple_cc_set_intensity(id s, NSString* e, float v) { (void)s; (void)e; (void)v; return false; }
static bool nv_cam_apple_device_bool_getter(const char* s, bool fb) { (void)s; return fb; }
static float nv_cam_apple_device_float_getter(const char* s, float fb) { (void)s; return fb; }
static bool nv_cam_apple_device_bool_setter(const char* s, bool v) { (void)s; (void)v; return false; }
static id nv_cam_apple_safe_id_getter(id t, const char* s) { (void)t; (void)s; return nil; }
static NvCamAppleValueRange nv_cam_apple_blur_aperture_range(void) { return (NvCamAppleValueRange){2.0, 4.0}; }
#endif

static NSURL* nv_cam_apple_parse_local_bg_url(const uint8_t* url_ptr, size_t url_len) {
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

static AVCaptureReactionType nv_cam_apple_reaction_type_for_kind(
    NvHybridCameraReactionKind kind) API_AVAILABLE(macos(14.0), ios(17.0), tvos(17.0)) {
  switch (kind) {
    case NV_HYBRID_CAMERA_REACTION_KIND_HEART: return AVCaptureReactionTypeHeart;
    case NV_HYBRID_CAMERA_REACTION_KIND_THUMBS_UP: return AVCaptureReactionTypeThumbsUp;
    case NV_HYBRID_CAMERA_REACTION_KIND_THUMBS_DOWN: return AVCaptureReactionTypeThumbsDown;
    case NV_HYBRID_CAMERA_REACTION_KIND_BALLOONS: return AVCaptureReactionTypeBalloons;
    case NV_HYBRID_CAMERA_REACTION_KIND_RAIN: return AVCaptureReactionTypeRain;
    case NV_HYBRID_CAMERA_REACTION_KIND_CONFETTI: return AVCaptureReactionTypeConfetti;
    case NV_HYBRID_CAMERA_REACTION_KIND_LASERS: return AVCaptureReactionTypeLasers;
    case NV_HYBRID_CAMERA_REACTION_KIND_FIREWORKS: return AVCaptureReactionTypeFireworks;
    default: return nil;
  }
}

NV_CAMERA_APPLE_AVCAPTURE_API
static AVCaptureDevice* nv_cam_apple_device_for_session(
    NvCameraAppleCoreObj* obj, NvSurfaceToken surface, uint32_t session_id, int32_t* out_err) {
  if (out_err != NULL) *out_err = NV_MOD_OK;
  if (session_id == 0u) return nil;
  NvCameraAppleSessionObj* session =
      nv_cam_apple_session_lookup_for_surface(obj, surface, session_id);
  if (session == nil) {
    if (out_err != NULL) *out_err = NV_MOD_NOT_FOUND;
    return nil;
  }
  return nv_session_video_device(session);
}

typedef struct NvCamAppleEffectsSnapshot {
  NvHybridCameraVideoEffectsStateEncodeView view;
  NvHybridCameraReactionKind reactions[8];
} NvCamAppleEffectsSnapshot;

NV_CAMERA_APPLE_AVCAPTURE_API
static void nv_cam_apple_fill_effects_snapshot(
    AVCaptureDevice* dev, NvCamAppleEffectsSnapshot* out, NSString* __autoreleasing* out_bg_url) {
  memset(out, 0, sizeof(*out));
  if (out_bg_url != NULL) *out_bg_url = nil;
  NvHybridCameraVideoEffectsStateEncodeView* v = &out->view;
  v->portrait_aperture = 3.0f;
  v->portrait_aperture_min = 2.0f;
  v->portrait_aperture_max = 4.0f;
  v->studio_light_intensity = 0.5f;

  if (@available(macOS 12.3, iOS 14.5, tvOS 17.0, *)) {
    v->center_stage_enabled = AVCaptureDevice.isCenterStageEnabled != NO;
  }
  if (@available(macOS 12.0, iOS 15.0, tvOS 17.0, *)) {
    v->portrait_enabled = AVCaptureDevice.isPortraitEffectEnabled != NO;
    v->supports_system_effects_ui = true;
  }
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    v->studio_light_enabled = AVCaptureDevice.isStudioLightEnabled != NO;
  }
  if (@available(macOS 14.0, iOS 17.0, tvOS 17.0, *)) {
    v->reactions_enabled = AVCaptureDevice.reactionEffectsEnabled != NO;
  }
  if (@available(macOS 14.4, iOS 17.4, tvOS 17.0, *)) {
    v->reaction_gestures_enabled = AVCaptureDevice.reactionEffectGesturesEnabled != NO;
  }
  if (@available(macOS 15.0, iOS 18.0, tvOS 18.0, *)) {
    v->background_replacement_enabled = AVCaptureDevice.isBackgroundReplacementEnabled != NO;
  }

#if TARGET_OS_OSX
  id ccState = nv_cam_apple_cc_module_state();
  v->can_control_effects_in_app = (ccState != nil);
  const NvCamAppleValueRange blurRange = nv_cam_apple_blur_aperture_range();
  v->portrait_aperture_min = (float)blurRange.min;
  v->portrait_aperture_max = (float)blurRange.max;
  v->portrait_aperture = nv_cam_apple_device_float_getter("backgroundBlurAperture", 3.0f);
  v->studio_light_intensity = nv_cam_apple_device_float_getter("studioLightingIntensity", 0.5f);

  id bgObj = nv_cam_apple_safe_id_getter([AVCaptureDevice class], "backgroundReplacementURL");
  if (bgObj == nil && ccState != nil) {
    bgObj = nv_cam_apple_safe_id_getter(ccState, "backgroundReplacementURL");
  }
  if ([bgObj isKindOfClass:[NSURL class]]) {
    NSString* urlStr = ((NSURL*)bgObj).absoluteString;
    if (urlStr.length > 0u) {
      if (out_bg_url != NULL) *out_bg_url = urlStr;
      v->background_replacement_url = nv_c11_str_view(urlStr.UTF8String);
    }
  }
#endif

  if (dev != nil) {
    AVCaptureDeviceFormat* fmt = dev.activeFormat;
    if (@available(macOS 12.3, iOS 14.5, tvOS 17.0, *)) {
      v->center_stage_supported = fmt.isCenterStageSupported != NO;
      v->center_stage_active = dev.isCenterStageActive != NO;
    }
    if (@available(macOS 12.0, iOS 15.0, tvOS 17.0, *)) {
      v->portrait_supported = fmt.isPortraitEffectSupported != NO;
      v->portrait_active = dev.isPortraitEffectActive != NO;
    }
    if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
      v->studio_light_supported = fmt.isStudioLightSupported != NO;
      v->studio_light_active = dev.isStudioLightActive != NO;
    }
    if (@available(macOS 15.0, iOS 18.0, tvOS 18.0, *)) {
      v->background_replacement_supported = fmt.isBackgroundReplacementSupported != NO;
      v->background_replacement_active = dev.isBackgroundReplacementActive != NO;
    }
    if (@available(macOS 14.0, iOS 17.0, tvOS 17.0, *)) {
      v->reactions_supported = fmt.reactionEffectsSupported != NO;
      v->can_perform_reactions = dev.canPerformReactionEffects != NO;
      NSSet<AVCaptureReactionType>* avail = dev.availableReactionTypes;
      static const NvHybridCameraReactionKind kCanonicalOrder[8] = {
          NV_HYBRID_CAMERA_REACTION_KIND_HEART,
          NV_HYBRID_CAMERA_REACTION_KIND_THUMBS_UP,
          NV_HYBRID_CAMERA_REACTION_KIND_THUMBS_DOWN,
          NV_HYBRID_CAMERA_REACTION_KIND_BALLOONS,
          NV_HYBRID_CAMERA_REACTION_KIND_RAIN,
          NV_HYBRID_CAMERA_REACTION_KIND_CONFETTI,
          NV_HYBRID_CAMERA_REACTION_KIND_LASERS,
          NV_HYBRID_CAMERA_REACTION_KIND_FIREWORKS,
      };
      uint32_t count = 0u;
      for (uint32_t i = 0u; i < 8u; ++i) {
        AVCaptureReactionType rt = nv_cam_apple_reaction_type_for_kind(kCanonicalOrder[i]);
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
    v->portrait_supported = nv_cam_apple_device_bool_getter("isEligibleForBackgroundBlur", false);
    v->studio_light_supported =
        nv_cam_apple_device_bool_getter("isEligibleForStudioLighting", false);
    v->background_replacement_supported =
        nv_cam_apple_device_bool_getter("isEligibleForBackgroundReplacement", false);
    v->reactions_supported =
        nv_cam_apple_device_bool_getter("isEligibleForReactionEffects", false);
#endif
  }
}

NV_CAMERA_APPLE_AVCAPTURE_API
static void nv_cam_apple_emit_video_effects(
    NvCameraAppleCoreObj* obj, NvSurfaceToken target, uint32_t session_id, AVCaptureDevice* dev) {
  @autoreleasepool {
    NvCamAppleEffectsSnapshot snap;
    NSString* bgUrlStr = nil;
    nv_cam_apple_fill_effects_snapshot(dev, &snap, &bgUrlStr);
    NvDirectEventSink sink;
    if (!nv_cam_apple_begin_sink_cb(obj, &sink)) return;
    (void)nv_mod_camera_push_video_effects_changed(sink, target, session_id, &snap.view);
    nv_cam_apple_end_sink_cb(obj);
    (void)bgUrlStr;
  }
}

void nv_cam_apple_init_default_video_effects(void) {
  static dispatch_once_t onceToken;
  dispatch_once(&onceToken, ^{
    if (@available(macOS 12.3, iOS 14.5, tvOS 17.0, *)) {
      @try {
        AVCaptureDevice.centerStageControlMode = AVCaptureCenterStageControlModeCooperative;
        AVCaptureDevice.centerStageEnabled = NO;
      } @catch (NSException* ex) {
        (void)ex;
      }
    }
  });
}

NV_CAMERA_APPLE_AVCAPTURE_API
@interface NvCameraAppleEffectsObserver : NSObject {
  os_unfair_lock _obsLock;
  bool _installed;
}
@property(nonatomic, weak) NvCameraAppleCoreObj* coreObj;
- (instancetype)initWithCoreObj:(NvCameraAppleCoreObj*)coreObj;
- (void)install;
- (void)uninstall;
@end

static void* kNvCamAppleEffectsKvoContext = &kNvCamAppleEffectsKvoContext;

static NSArray<NSString*>* nv_cam_apple_effect_kvo_keys(void) {
  NSMutableArray<NSString*>* keys = [NSMutableArray array];
  if (@available(macOS 12.3, iOS 14.5, tvOS 17.0, *)) [keys addObject:@"centerStageEnabled"];
  if (@available(macOS 12.0, iOS 15.0, tvOS 17.0, *)) [keys addObject:@"portraitEffectEnabled"];
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) [keys addObject:@"studioLightEnabled"];
  if (@available(macOS 14.0, iOS 17.0, tvOS 17.0, *)) [keys addObject:@"reactionEffectsEnabled"];
  if (@available(macOS 14.4, iOS 17.4, tvOS 17.0, *)) [keys addObject:@"reactionEffectGesturesEnabled"];
  if (@available(macOS 15.0, iOS 18.0, tvOS 18.0, *)) [keys addObject:@"backgroundReplacementEnabled"];
  return keys;
}

@implementation NvCameraAppleEffectsObserver

- (instancetype)initWithCoreObj:(NvCameraAppleCoreObj*)coreObj {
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
  for (NSString* key in nv_cam_apple_effect_kvo_keys()) {
    @try {
      [avd addObserver:self forKeyPath:key options:0 context:kNvCamAppleEffectsKvoContext];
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
  for (NSString* key in nv_cam_apple_effect_kvo_keys()) {
    @try {
      [avd removeObserver:self forKeyPath:key context:kNvCamAppleEffectsKvoContext];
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
  if (context != kNvCamAppleEffectsKvoContext) {
    [super observeValueForKeyPath:keyPath ofObject:object change:change context:context];
    return;
  }
  NvCameraAppleCoreObj* obj = self.coreObj;
  if (obj == nil || nv_cam_apple_core_is_destroyed(obj)) return;
  NSArray<NvCameraAppleSessionObj*>* sessions = nv_cam_apple_core_all_sessions(obj);
  if (sessions.count == 0u) {
    const NvSurfaceToken broadcast = {0u, 0u};
    nv_cam_apple_emit_video_effects(obj, broadcast, 0u, nil);
    return;
  }
  for (NvCameraAppleSessionObj* session in sessions) {
    if (nv_session_is_closed(session)) continue;
    nv_cam_apple_emit_video_effects(
        obj, session.surface, session.sessionId, nv_session_video_device(session));
  }
}

@end

id nv_cam_apple_install_effects_observer(NvCameraAppleCoreObj* obj) {
  if (obj == nil) return nil;
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvCameraAppleEffectsObserver* obs = [[NvCameraAppleEffectsObserver alloc] initWithCoreObj:obj];
    [obs install];
    return obs;
  }
  return nil;
}

void nv_cam_apple_uninstall_effects_observer(id observer) {
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    if ([observer isKindOfClass:[NvCameraAppleEffectsObserver class]]) {
      [(NvCameraAppleEffectsObserver*)observer uninstall];
    }
  }
}

int32_t nv_cam_apple_get_video_effects_impl(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id, NvBytesSink on_ok, void* ok_ctx) {
  if (on_ok == NULL) return NV_MOD_INVALID_ARG;
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvCameraAppleCoreObj* obj = nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx);
    if (obj == nil || nv_cam_apple_core_is_destroyed(obj)) return NV_MOD_NOT_FOUND;
    @autoreleasepool {
      int32_t err = NV_MOD_OK;
      AVCaptureDevice* dev = nv_cam_apple_device_for_session(obj, surface, session_id, &err);
      if (err != NV_MOD_OK) return err;
      NvCamAppleEffectsSnapshot snap;
      NSString* bgUrlStr = nil;
      nv_cam_apple_fill_effects_snapshot(dev, &snap, &bgUrlStr);
      const int32_t rc = nv_mod_camera_get_video_effects_reply(on_ok, ok_ctx, &snap.view);
      (void)bgUrlStr;
      return rc;
    }
  }
  return NV_MOD_UNSUPPORTED;
}

int32_t nv_cam_apple_set_video_effect_enabled_impl(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraVideoEffectKind effect, uint8_t enabled_u8) {
  if (!nv_hybrid_camera_is_valid_camera_video_effect_kind(effect)) return NV_MOD_INVALID_ARG;
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvCameraAppleCoreObj* obj = nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx);
    if (obj == nil || nv_cam_apple_core_is_destroyed(obj)) return NV_MOD_NOT_FOUND;
    const bool enabled = enabled_u8 != 0u;
    @autoreleasepool {
      int32_t err = NV_MOD_OK;
      AVCaptureDevice* dev = nv_cam_apple_device_for_session(obj, surface, session_id, &err);
      if (err != NV_MOD_OK) return err;
      if (effect == NV_HYBRID_CAMERA_VIDEO_EFFECT_KIND_CENTER_STAGE) {
        if (@available(macOS 12.3, iOS 14.5, tvOS 17.0, *)) {
          @try {
            AVCaptureDevice.centerStageControlMode = AVCaptureCenterStageControlModeCooperative;
            AVCaptureDevice.centerStageEnabled = enabled ? YES : NO;
          } @catch (NSException* ex) { (void)ex; return NV_MOD_UNSUPPORTED; }
#if TARGET_OS_OSX
          (void)nv_cam_apple_cc_set_enabled(nv_cam_apple_cc_module_state(), kNvCcEffectCenterStage, enabled);
#endif
          nv_cam_apple_emit_video_effects(obj, surface, session_id, dev);
          return NV_MOD_OK;
        }
        return NV_MOD_UNSUPPORTED;
      }
#if TARGET_OS_OSX
      id ccState = nv_cam_apple_cc_module_state();
      bool ok = false;
      switch (effect) {
        case NV_HYBRID_CAMERA_VIDEO_EFFECT_KIND_PORTRAIT:
          ok = nv_cam_apple_cc_set_enabled(ccState, kNvCcEffectBackgroundBlur, enabled); break;
        case NV_HYBRID_CAMERA_VIDEO_EFFECT_KIND_STUDIO_LIGHT:
          ok = nv_cam_apple_cc_set_enabled(ccState, kNvCcEffectStudioLighting, enabled); break;
        case NV_HYBRID_CAMERA_VIDEO_EFFECT_KIND_BACKGROUND_REPLACEMENT:
          ok = nv_cam_apple_cc_set_enabled(ccState, kNvCcEffectBgReplacement, enabled);
          ok = nv_cam_apple_device_bool_setter("setBackgroundReplacementEnabled:", enabled) || ok; break;
        case NV_HYBRID_CAMERA_VIDEO_EFFECT_KIND_REACTIONS:
          ok = nv_cam_apple_cc_set_enabled(ccState, kNvCcEffectReactions, enabled);
          ok = nv_cam_apple_device_bool_setter("setReactionEffectsEnabled:", enabled) || ok; break;
        case NV_HYBRID_CAMERA_VIDEO_EFFECT_KIND_REACTION_GESTURES:
          ok = nv_cam_apple_cc_set_enabled(ccState, kNvCcEffectGestures, enabled);
          ok = nv_cam_apple_device_bool_setter("setReactionEffectGesturesEnabled:", enabled) || ok; break;
        default: return NV_MOD_INVALID_ARG;
      }
      if (!ok) return NV_MOD_UNSUPPORTED;
      nv_cam_apple_emit_video_effects(obj, surface, session_id, dev);
      return NV_MOD_OK;
#else
      (void)dev;
      return NV_MOD_UNSUPPORTED;
#endif
    }
  }
  return NV_MOD_UNSUPPORTED;
}

int32_t nv_cam_apple_set_video_effect_intensity_impl(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraVideoEffectKind effect, float value) {
  if (!nv_hybrid_camera_is_valid_camera_video_effect_kind(effect) || !isfinite(value)) return NV_MOD_INVALID_ARG;
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvCameraAppleCoreObj* obj = nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx);
    if (obj == nil || nv_cam_apple_core_is_destroyed(obj)) return NV_MOD_NOT_FOUND;
    @autoreleasepool {
      int32_t err = NV_MOD_OK;
      AVCaptureDevice* dev = nv_cam_apple_device_for_session(obj, surface, session_id, &err);
      if (err != NV_MOD_OK) return err;
#if TARGET_OS_OSX
      id ccState = nv_cam_apple_cc_module_state();
      bool ok = false;
      if (effect == NV_HYBRID_CAMERA_VIDEO_EFFECT_KIND_PORTRAIT) {
        const NvCamAppleValueRange rng = nv_cam_apple_blur_aperture_range();
        const float clamped = (float)fmin(fmax((double)value, rng.min), rng.max);
        ok = nv_cam_apple_cc_set_intensity(ccState, kNvCcEffectBackgroundBlur, clamped);
      } else if (effect == NV_HYBRID_CAMERA_VIDEO_EFFECT_KIND_STUDIO_LIGHT) {
        const float clamped = fminf(fmaxf(value, 0.0f), 1.0f);
        ok = nv_cam_apple_cc_set_intensity(ccState, kNvCcEffectStudioLighting, clamped);
      } else {
        return NV_MOD_UNSUPPORTED;
      }
      if (!ok) return NV_MOD_UNSUPPORTED;
      nv_cam_apple_emit_video_effects(obj, surface, session_id, dev);
      return NV_MOD_OK;
#else
      (void)dev;
      return NV_MOD_UNSUPPORTED;
#endif
    }
  }
  return NV_MOD_UNSUPPORTED;
}

int32_t nv_cam_apple_set_background_replacement_url_impl(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id,
    const uint8_t* url_ptr, size_t url_len) {
  if (url_len > 0u && url_ptr == NULL) return NV_MOD_INVALID_ARG;
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvCameraAppleCoreObj* obj = nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx);
    if (obj == nil || nv_cam_apple_core_is_destroyed(obj)) return NV_MOD_NOT_FOUND;
    @autoreleasepool {
      int32_t err = NV_MOD_OK;
      AVCaptureDevice* dev = nv_cam_apple_device_for_session(obj, surface, session_id, &err);
      if (err != NV_MOD_OK) return err;
#if TARGET_OS_OSX && NV_ALLOW_PRIVATE_APIS
      NSURL* targetUrl = nil;
      if (url_len == 0u) {
        id defObj = nv_cam_apple_safe_id_getter([AVCaptureDevice class], "backgroundReplacementURLDefault");
        if ([defObj isKindOfClass:[NSURL class]]) targetUrl = (NSURL*)defObj;
      } else {
        targetUrl = nv_cam_apple_parse_local_bg_url(url_ptr, url_len);
        if (targetUrl == nil) return NV_MOD_INVALID_ARG;
      }
      if (!nv_private_apis_allowed()) return NV_MOD_UNSUPPORTED;
      bool applied = false;
      id ccState = nv_cam_apple_cc_module_state();
      SEL ccSel = sel_registerName("setBackgroundReplacementURL:");
      if (ccState != nil && [ccState respondsToSelector:ccSel]) {
        @try { ((void (*)(id, SEL, id))objc_msgSend)(ccState, ccSel, targetUrl); applied = true; }
        @catch (NSException* ex) { (void)ex; }
      }
      Class avd = [AVCaptureDevice class];
      if ([avd respondsToSelector:ccSel]) {
        @try { ((void (*)(id, SEL, id))objc_msgSend)(avd, ccSel, targetUrl); applied = true; }
        @catch (NSException* ex) { (void)ex; }
      }
      if (!applied) return NV_MOD_UNSUPPORTED;
      nv_cam_apple_emit_video_effects(obj, surface, session_id, dev);
      return NV_MOD_OK;
#else
      (void)dev;
      return NV_MOD_UNSUPPORTED;
#endif
    }
  }
  return NV_MOD_UNSUPPORTED;
}

int32_t nv_cam_apple_perform_reaction_impl(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraReactionKind reaction) {
  if (!nv_hybrid_camera_is_valid_camera_reaction_kind(reaction) || session_id == 0u) return NV_MOD_INVALID_ARG;
  if (@available(macOS 14.0, iOS 17.0, tvOS 17.0, *)) {
    NvCameraAppleCoreObj* obj = nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx);
    if (obj == nil || nv_cam_apple_core_is_destroyed(obj)) return NV_MOD_NOT_FOUND;
    @autoreleasepool {
      int32_t err = NV_MOD_OK;
      AVCaptureDevice* dev = nv_cam_apple_device_for_session(obj, surface, session_id, &err);
      if (err != NV_MOD_OK) return err;
      if (dev == nil) return NV_MOD_NOT_FOUND;
      AVCaptureReactionType rt = nv_cam_apple_reaction_type_for_kind(reaction);
      if (rt == nil) return NV_MOD_INVALID_ARG;
      if (!dev.canPerformReactionEffects || ![dev.availableReactionTypes containsObject:rt]) {
        return NV_MOD_UNSUPPORTED;
      }
      @try { [dev performEffectForReaction:rt]; return NV_MOD_OK; }
      @catch (NSException* ex) { (void)ex; return NV_MOD_UNSUPPORTED; }
    }
  }
  return NV_MOD_UNSUPPORTED;
}

int32_t nv_cam_apple_show_system_video_effects_ui_impl(
    void* host_ctx, NvSurfaceToken surface) {
  (void)surface;
  NvCameraAppleCoreObj* obj = nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx);
  if (obj == nil || nv_cam_apple_core_is_destroyed(obj)) return NV_MOD_NOT_FOUND;
  if (@available(macOS 12.0, iOS 15.0, tvOS 17.0, *)) {
    dispatch_async(dispatch_get_main_queue(), ^{
      [AVCaptureDevice showSystemUserInterface:AVCaptureSystemUserInterfaceVideoEffects];
    });
    return NV_MOD_OK;
  }
  return NV_MOD_UNSUPPORTED;
}

#endif /* NV_CAMERA_APPLE_HAS_AVCAPTURE */
