#import <nv/camera/apple/plugin.h>

#include <nv/camera/nv_camera_tables.generated.h>

static_assert(static_cast<uint32_t>(nv::apple::CameraResizeMode::Cover) == NV_CAMERA_RESIZE_MODE_COVER);
static_assert(static_cast<uint32_t>(nv::apple::CameraResizeMode::Contain) == NV_CAMERA_RESIZE_MODE_CONTAIN);
static_assert(static_cast<uint32_t>(nv::apple::CameraResizeMode::Fill) == NV_CAMERA_RESIZE_MODE_FILL);
static_assert(static_cast<uint32_t>(nv::apple::CameraResizeMode::None) == NV_CAMERA_RESIZE_MODE_NONE);
static_assert(static_cast<uint32_t>(nv::apple::CameraResizeMode::ScaleDown) == NV_CAMERA_RESIZE_MODE_SCALE_DOWN);

static_assert(static_cast<uint32_t>(nv::apple::CameraMirrorMode::Auto) == NV_CAMERA_MIRROR_MODE_AUTO);
static_assert(static_cast<uint32_t>(nv::apple::CameraMirrorMode::Never) == NV_CAMERA_MIRROR_MODE_NEVER);
static_assert(static_cast<uint32_t>(nv::apple::CameraMirrorMode::Always) == NV_CAMERA_MIRROR_MODE_ALWAYS);

static_assert(static_cast<uint32_t>(nv::apple::CameraOrientationLock::Auto) == NV_CAMERA_ORIENTATION_LOCK_AUTO);
static_assert(static_cast<uint32_t>(nv::apple::CameraOrientationLock::Portrait) == NV_CAMERA_ORIENTATION_LOCK_PORTRAIT);
static_assert(static_cast<uint32_t>(nv::apple::CameraOrientationLock::LandscapeLeft) == NV_CAMERA_ORIENTATION_LOCK_LANDSCAPE_LEFT);
static_assert(static_cast<uint32_t>(nv::apple::CameraOrientationLock::LandscapeRight) == NV_CAMERA_ORIENTATION_LOCK_LANDSCAPE_RIGHT);
static_assert(static_cast<uint32_t>(nv::apple::CameraOrientationLock::PortraitUpsideDown) == NV_CAMERA_ORIENTATION_LOCK_PORTRAIT_UPSIDE_DOWN);

static void nv_apply_layer_sampling(CALayer *_Nullable layer, uint8_t sampling) {
  if (layer == nil) return;
  switch (sampling) {
    case NV_IMAGE_SAMPLING_NEAREST:
      layer.minificationFilter = kCAFilterNearest;
      layer.magnificationFilter = kCAFilterNearest;
      break;
    case NV_IMAGE_SAMPLING_LINEAR:
      layer.minificationFilter = kCAFilterLinear;
      layer.magnificationFilter = kCAFilterLinear;
      break;
    case NV_IMAGE_SAMPLING_HIGH:
    case NV_IMAGE_SAMPLING_AUTO:
    default:
      layer.minificationFilter = kCAFilterTrilinear;
      layer.magnificationFilter = kCAFilterLinear;
      break;
  }
}

@implementation NvAppleCameraPreviewView {
  __weak id _coreObj;
  uint32_t _attachedSessionId;
  NvCameraApplePreviewFraming _nvFraming;
}

- (instancetype)initWithFrame:(CGRect)frame {
  self = [super initWithFrame:frame];
  if (self != nil) {
    _coreObj = nil;
    _attachedSessionId = 0u;
    _nvSessionId = 0u;
    _nvFit = nv::apple::CameraResizeMode::Cover;
    _nvMirror = nv::apple::CameraMirrorMode::Auto;
    _nvOrientationLock = nv::apple::CameraOrientationLock::Auto;
    _nvSampling = NV_IMAGE_SAMPLING_AUTO;
    _nvFraming = NvCameraApplePreviewFraming{0.5f, 0.5f, 0.0f, 0.0f, 1.0f, 1.0f};
    _nvEventMask = 0u;
    _nvUpdateCount = 0u;
  }
  return self;
}

- (void)bindCameraCoreObj:(id _Nullable)nextObj {
  id prevObj = _coreObj;
  if (prevObj != nextObj && prevObj != nil && _attachedSessionId != 0u) {
    nv_camera_apple_core_objc_detach_preview((__bridge void *)prevObj, (__bridge void *)self, false);
    _attachedSessionId = 0u;
  }
  _coreObj = nextObj;
}

- (void)bindCameraCore:(NativeViewCameraAppleCore *)core {
  id nextObj = core != nullptr ? (__bridge id)nv_camera_apple_core_objc_handle(core) : nil;
  [self bindCameraCoreObj:nextObj];
}

- (void)applyCameraPreviewProps:(const nv::apple::CameraPreviewProps &)props {
  _nvSessionId = props.session_id;
  _nvFit = props.fit;
  _nvMirror = props.mirror;
  _nvOrientationLock = props.orientation_lock;
  _nvSampling = props.sampling;
  _nvFraming = NvCameraApplePreviewFraming{
      props.position_x, props.position_y, props.view_x, props.view_y, props.view_w, props.view_h};
  _nvEventMask = props.event_mask;
  ++_nvUpdateCount;

  id coreObj = _coreObj;
  if (coreObj != nil) {
    const uint8_t fit = static_cast<uint8_t>(props.fit);
    const uint8_t mirror = static_cast<uint8_t>(props.mirror);
    const uint8_t orient = static_cast<uint8_t>(props.orientation_lock);
    if (props.session_id == 0u) {
      if (_attachedSessionId != 0u) {
        nv_camera_apple_core_objc_detach_preview((__bridge void *)coreObj, (__bridge void *)self, false);
        _attachedSessionId = 0u;
      }
    } else if (_attachedSessionId != props.session_id) {
      if (nv_camera_apple_core_objc_attach_preview(
              (__bridge void *)coreObj, props.session_id, (__bridge void *)self, false, fit, mirror, orient) == NV_MOD_OK) {
        _attachedSessionId = props.session_id;
        nv_camera_apple_core_objc_update_preview_framing(
            (__bridge void *)coreObj, (__bridge void *)self, false, fit, mirror, orient, &_nvFraming);
      } else {
        _attachedSessionId = 0u;
      }
    } else {
      nv_camera_apple_core_objc_update_preview_framing(
          (__bridge void *)coreObj, (__bridge void *)self, false, fit, mirror, orient, &_nvFraming);
    }
  }
  [self applySamplingToLayers];
}

- (void)applySamplingToLayers {
#if TARGET_OS_OSX
  CALayer *hostLayer = self.wantsLayer ? self.layer : nil;
#else
  CALayer *hostLayer = self.layer;
#endif
  nv_apply_layer_sampling(hostLayer, _nvSampling);
  for (CALayer *sub in hostLayer.sublayers) {
    nv_apply_layer_sampling(sub, _nvSampling);
  }
}

#if TARGET_OS_OSX
- (void)viewWillMoveToWindow:(NSWindow *)newWindow {
  [super viewWillMoveToWindow:newWindow];
  id coreObj = _coreObj;
  if (coreObj == nil) return;
  if (newWindow == nil) {
    if (_attachedSessionId != 0u) {
      nv_camera_apple_core_objc_detach_preview((__bridge void *)coreObj, (__bridge void *)self, false);
      _attachedSessionId = 0u;
    }
  } else if (_nvSessionId != 0u && _attachedSessionId == 0u) {
    if (nv_camera_apple_core_objc_attach_preview((__bridge void *)coreObj,
                                                  _nvSessionId,
                                                  (__bridge void *)self,
                                                  false,
                                                  static_cast<uint8_t>(_nvFit),
                                                  static_cast<uint8_t>(_nvMirror),
                                                  static_cast<uint8_t>(_nvOrientationLock)) == NV_MOD_OK) {
      _attachedSessionId = _nvSessionId;
      [self applySamplingToLayers];
    }
  }
}

- (void)layout {
  [super layout];
  id coreObj = _coreObj;
  if (coreObj != nil && _attachedSessionId != 0u) {
    nv_camera_apple_core_objc_update_preview_framing((__bridge void *)coreObj,
                                                      (__bridge void *)self,
                                                      false,
                                                      static_cast<uint8_t>(_nvFit),
                                                      static_cast<uint8_t>(_nvMirror),
                                                      static_cast<uint8_t>(_nvOrientationLock),
                                                      &_nvFraming);
  }
}
#else
- (void)willMoveToWindow:(UIWindow *)newWindow {
  [super willMoveToWindow:newWindow];
  id coreObj = _coreObj;
  if (coreObj == nil) return;
  if (newWindow == nil) {
    if (_attachedSessionId != 0u) {
      nv_camera_apple_core_objc_detach_preview((__bridge void *)coreObj, (__bridge void *)self, false);
      _attachedSessionId = 0u;
    }
  } else if (_nvSessionId != 0u && _attachedSessionId == 0u) {
    if (nv_camera_apple_core_objc_attach_preview((__bridge void *)coreObj,
                                                  _nvSessionId,
                                                  (__bridge void *)self,
                                                  false,
                                                  static_cast<uint8_t>(_nvFit),
                                                  static_cast<uint8_t>(_nvMirror),
                                                  static_cast<uint8_t>(_nvOrientationLock)) == NV_MOD_OK) {
      _attachedSessionId = _nvSessionId;
      [self applySamplingToLayers];
    }
  }
}

- (void)layoutSubviews {
  [super layoutSubviews];
  id coreObj = _coreObj;
  if (coreObj != nil && _attachedSessionId != 0u) {
    nv_camera_apple_core_objc_update_preview_framing((__bridge void *)coreObj,
                                                      (__bridge void *)self,
                                                      false,
                                                      static_cast<uint8_t>(_nvFit),
                                                      static_cast<uint8_t>(_nvMirror),
                                                      static_cast<uint8_t>(_nvOrientationLock),
                                                      &_nvFraming);
  }
}
#endif

- (void)stopAndCleanup {
  id coreObj = _coreObj;
  if (coreObj != nil && _attachedSessionId != 0u) {
    nv_camera_apple_core_objc_detach_preview((__bridge void *)coreObj, (__bridge void *)self, false);
  }
  _attachedSessionId = 0u;
  _nvSessionId = 0u;
  _nvEventMask = 0u;
}

- (void)dealloc {
  id coreObj = _coreObj;
  if (coreObj != nil && _attachedSessionId != 0u) {
#if TARGET_OS_OSX
    CALayer *hostLayer = self.wantsLayer ? self.layer : nil;
#else
    CALayer *hostLayer = self.layer;
#endif
    if (hostLayer != nil) {
      nv_camera_apple_core_objc_detach_preview((__bridge void *)coreObj, (__bridge void *)hostLayer, true);
    }
  }
}

@end

namespace nv::apple {

CameraPreviewError extract_camera_preview_props(const nv::host::RowRef &row,
                                                CameraPreviewProps &out) noexcept {
  out = CameraPreviewProps{};
  out.session_id = row.bits(NV_TABLE_CAMERA_PREVIEW_SESSION_ID);

  const uint32_t fit = row.bits(NV_TABLE_CAMERA_PREVIEW_FIT);
  if (fit > NV_CAMERA_RESIZE_MODE_SCALE_DOWN) return CameraPreviewError::InvalidEnum;
  out.fit = static_cast<CameraResizeMode>(fit);

  const uint32_t mirror = row.bits(NV_TABLE_CAMERA_PREVIEW_MIRROR);
  if (mirror > NV_CAMERA_MIRROR_MODE_ALWAYS) return CameraPreviewError::InvalidEnum;
  out.mirror = static_cast<CameraMirrorMode>(mirror);

  const uint32_t orient = row.bits(NV_TABLE_CAMERA_PREVIEW_ORIENTATION_LOCK);
  if (orient > NV_CAMERA_ORIENTATION_LOCK_PORTRAIT_UPSIDE_DOWN) {
    return CameraPreviewError::InvalidEnum;
  }
  out.orientation_lock = static_cast<CameraOrientationLock>(orient);

  const uint32_t sampling = row.bits(NV_TABLE_CAMERA_PREVIEW_SAMPLING);
  if (sampling > NV_IMAGE_SAMPLING_HIGH) return CameraPreviewError::InvalidEnum;
  out.sampling = static_cast<uint8_t>(sampling);

  out.position_x = row.f32(NV_TABLE_CAMERA_PREVIEW_POSITION_X);
  out.position_y = row.f32(NV_TABLE_CAMERA_PREVIEW_POSITION_Y);
  out.view_x = row.f32(NV_TABLE_CAMERA_PREVIEW_VIEW_X);
  out.view_y = row.f32(NV_TABLE_CAMERA_PREVIEW_VIEW_Y);
  out.view_w = row.f32(NV_TABLE_CAMERA_PREVIEW_VIEW_W);
  out.view_h = row.f32(NV_TABLE_CAMERA_PREVIEW_VIEW_H);

  out.event_mask = row.events(NV_TABLE_CAMERA_PREVIEW_EVENTS_WORD);
  return CameraPreviewError::Ok;
}

namespace {

class CameraApplePlugin final : public NativeViewComponent {
 public:
  explicit CameraApplePlugin(NativeViewCameraAppleCore *core)
      : core_obj_(core != nullptr ? (__bridge id)nv_camera_apple_core_objc_handle(core) : nil) {}

  uint64_t table_key() const noexcept override { return NV_TABLE_CAMERA_PREVIEW_KEY; }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NV_TABLE_CAMERA_PREVIEW_DESC);
  }

  NvPlatformView *_Nullable create_view(const TablePluginContext &ctx) override {
    (void)ctx;
    NvAppleCameraPreviewView *view = [[NvAppleCameraPreviewView alloc] initWithFrame:CGRectZero];
    id coreObj = core_obj_;
    if (coreObj != nil) {
      [view bindCameraCoreObj:coreObj];
    }
    return view;
  }

  void update_view(NvPlatformView *_Nonnull view, const TablePluginContext &ctx) override {
    if (![view isKindOfClass:[NvAppleCameraPreviewView class]]) return;
    CameraPreviewProps props{};
    if (extract_camera_preview_props(table_.at(ctx.node_index), props) != CameraPreviewError::Ok) {
      return;
    }
    [(NvAppleCameraPreviewView *)view applyCameraPreviewProps:props];
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    (void)node_id;
    if ([view isKindOfClass:[NvAppleCameraPreviewView class]]) {
      [(NvAppleCameraPreviewView *)view stopAndCleanup];
    }
  }

 private:
  __weak id core_obj_{nil};
  nv::host::BoundTable table_;
};

}  // namespace

std::shared_ptr<NativeViewComponent> make_camera_table_plugin(NativeViewCameraAppleCore *core) {
  return std::make_shared<CameraApplePlugin>(core);
}

}  // namespace nv::apple
