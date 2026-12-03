#import "NveAppleCamera.h"

#include <nve/camera/nve_camera_tables.generated.h>

static_assert(static_cast<uint32_t>(nve::apple::CameraResizeMode::Cover) == NVE_CAMERA_RESIZE_MODE_COVER);
static_assert(static_cast<uint32_t>(nve::apple::CameraResizeMode::Contain) == NVE_CAMERA_RESIZE_MODE_CONTAIN);
static_assert(static_cast<uint32_t>(nve::apple::CameraResizeMode::Fill) == NVE_CAMERA_RESIZE_MODE_FILL);

static_assert(static_cast<uint32_t>(nve::apple::CameraMirrorMode::Auto) == NVE_CAMERA_MIRROR_MODE_AUTO);
static_assert(static_cast<uint32_t>(nve::apple::CameraMirrorMode::Never) == NVE_CAMERA_MIRROR_MODE_NEVER);
static_assert(static_cast<uint32_t>(nve::apple::CameraMirrorMode::Always) == NVE_CAMERA_MIRROR_MODE_ALWAYS);

static_assert(static_cast<uint32_t>(nve::apple::CameraOrientationLock::Auto) == NVE_CAMERA_ORIENTATION_LOCK_AUTO);
static_assert(static_cast<uint32_t>(nve::apple::CameraOrientationLock::Portrait) == NVE_CAMERA_ORIENTATION_LOCK_PORTRAIT);
static_assert(static_cast<uint32_t>(nve::apple::CameraOrientationLock::LandscapeLeft) == NVE_CAMERA_ORIENTATION_LOCK_LANDSCAPE_LEFT);
static_assert(static_cast<uint32_t>(nve::apple::CameraOrientationLock::LandscapeRight) == NVE_CAMERA_ORIENTATION_LOCK_LANDSCAPE_RIGHT);
static_assert(static_cast<uint32_t>(nve::apple::CameraOrientationLock::PortraitUpsideDown) == NVE_CAMERA_ORIENTATION_LOCK_PORTRAIT_UPSIDE_DOWN);

static void nve_apply_layer_sampling(CALayer *_Nullable layer, uint8_t sampling) {
  if (layer == nil) return;
  switch (sampling) {
    case NVE_IMAGE_SAMPLING_NEAREST:
      layer.minificationFilter = kCAFilterNearest;
      layer.magnificationFilter = kCAFilterNearest;
      break;
    case NVE_IMAGE_SAMPLING_LINEAR:
      layer.minificationFilter = kCAFilterLinear;
      layer.magnificationFilter = kCAFilterLinear;
      break;
    case NVE_IMAGE_SAMPLING_HIGH:
    case NVE_IMAGE_SAMPLING_AUTO:
    default:
      layer.minificationFilter = kCAFilterTrilinear;
      layer.magnificationFilter = kCAFilterLinear;
      break;
  }
}

@implementation NveAppleCameraPreviewView {
  __weak id _coreObj;
  uint32_t _attachedSessionId;
}

- (instancetype)initWithFrame:(CGRect)frame {
  self = [super initWithFrame:frame];
  if (self != nil) {
    _coreObj = nil;
    _attachedSessionId = 0u;
    _nveSessionId = 0u;
    _nveFit = nve::apple::CameraResizeMode::Cover;
    _nveMirror = nve::apple::CameraMirrorMode::Auto;
    _nveOrientationLock = nve::apple::CameraOrientationLock::Auto;
    _nveSampling = NVE_IMAGE_SAMPLING_AUTO;
    _nveEventMask = 0u;
    _nveUpdateCount = 0u;
  }
  return self;
}

- (void)bindCameraCoreObj:(id _Nullable)nextObj {
  id prevObj = _coreObj;
  if (prevObj != nextObj && prevObj != nil && _attachedSessionId != 0u) {
    nve_camera_apple_core_objc_detach_preview((__bridge void *)prevObj, (__bridge void *)self, false);
    _attachedSessionId = 0u;
  }
  _coreObj = nextObj;
}

- (void)bindCameraCore:(NveCameraAppleCore *)core {
  id nextObj = core != nullptr ? (__bridge id)nve_camera_apple_core_objc_handle(core) : nil;
  [self bindCameraCoreObj:nextObj];
}

- (void)applyCameraPreviewProps:(const nve::apple::CameraPreviewProps &)props {
  _nveSessionId = props.session_id;
  _nveFit = props.fit;
  _nveMirror = props.mirror;
  _nveOrientationLock = props.orientation_lock;
  _nveSampling = props.sampling;
  _nveEventMask = props.event_mask;
  ++_nveUpdateCount;

  id coreObj = _coreObj;
  if (coreObj != nil) {
    const uint8_t fit = static_cast<uint8_t>(props.fit);
    const uint8_t mirror = static_cast<uint8_t>(props.mirror);
    const uint8_t orient = static_cast<uint8_t>(props.orientation_lock);
    if (props.session_id == 0u) {
      if (_attachedSessionId != 0u) {
        nve_camera_apple_core_objc_detach_preview((__bridge void *)coreObj, (__bridge void *)self, false);
        _attachedSessionId = 0u;
      }
    } else if (_attachedSessionId != props.session_id) {
      if (nve_camera_apple_core_objc_attach_preview(
              (__bridge void *)coreObj, props.session_id, (__bridge void *)self, false, fit, mirror, orient) == NVE_MOD_OK) {
        _attachedSessionId = props.session_id;
      } else {
        _attachedSessionId = 0u;
      }
    } else {
      nve_camera_apple_core_objc_update_preview_layout(
          (__bridge void *)coreObj, (__bridge void *)self, false, fit, mirror, orient);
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
  nve_apply_layer_sampling(hostLayer, _nveSampling);
  for (CALayer *sub in hostLayer.sublayers) {
    nve_apply_layer_sampling(sub, _nveSampling);
  }
}

#if TARGET_OS_OSX
- (void)viewWillMoveToWindow:(NSWindow *)newWindow {
  [super viewWillMoveToWindow:newWindow];
  id coreObj = _coreObj;
  if (coreObj == nil) return;
  if (newWindow == nil) {
    if (_attachedSessionId != 0u) {
      nve_camera_apple_core_objc_detach_preview((__bridge void *)coreObj, (__bridge void *)self, false);
      _attachedSessionId = 0u;
    }
  } else if (_nveSessionId != 0u && _attachedSessionId == 0u) {
    if (nve_camera_apple_core_objc_attach_preview((__bridge void *)coreObj,
                                                  _nveSessionId,
                                                  (__bridge void *)self,
                                                  false,
                                                  static_cast<uint8_t>(_nveFit),
                                                  static_cast<uint8_t>(_nveMirror),
                                                  static_cast<uint8_t>(_nveOrientationLock)) == NVE_MOD_OK) {
      _attachedSessionId = _nveSessionId;
      [self applySamplingToLayers];
    }
  }
}

- (void)layout {
  [super layout];
  id coreObj = _coreObj;
  if (coreObj != nil && _attachedSessionId != 0u) {
    nve_camera_apple_core_objc_update_preview_layout((__bridge void *)coreObj,
                                                     (__bridge void *)self,
                                                     false,
                                                     static_cast<uint8_t>(_nveFit),
                                                     static_cast<uint8_t>(_nveMirror),
                                                     static_cast<uint8_t>(_nveOrientationLock));
  }
}
#else
- (void)willMoveToWindow:(UIWindow *)newWindow {
  [super willMoveToWindow:newWindow];
  id coreObj = _coreObj;
  if (coreObj == nil) return;
  if (newWindow == nil) {
    if (_attachedSessionId != 0u) {
      nve_camera_apple_core_objc_detach_preview((__bridge void *)coreObj, (__bridge void *)self, false);
      _attachedSessionId = 0u;
    }
  } else if (_nveSessionId != 0u && _attachedSessionId == 0u) {
    if (nve_camera_apple_core_objc_attach_preview((__bridge void *)coreObj,
                                                  _nveSessionId,
                                                  (__bridge void *)self,
                                                  false,
                                                  static_cast<uint8_t>(_nveFit),
                                                  static_cast<uint8_t>(_nveMirror),
                                                  static_cast<uint8_t>(_nveOrientationLock)) == NVE_MOD_OK) {
      _attachedSessionId = _nveSessionId;
      [self applySamplingToLayers];
    }
  }
}

- (void)layoutSubviews {
  [super layoutSubviews];
  id coreObj = _coreObj;
  if (coreObj != nil && _attachedSessionId != 0u) {
    nve_camera_apple_core_objc_update_preview_layout((__bridge void *)coreObj,
                                                     (__bridge void *)self,
                                                     false,
                                                     static_cast<uint8_t>(_nveFit),
                                                     static_cast<uint8_t>(_nveMirror),
                                                     static_cast<uint8_t>(_nveOrientationLock));
  }
}
#endif

- (void)stopAndCleanup {
  id coreObj = _coreObj;
  if (coreObj != nil && _attachedSessionId != 0u) {
    nve_camera_apple_core_objc_detach_preview((__bridge void *)coreObj, (__bridge void *)self, false);
  }
  _attachedSessionId = 0u;
  _nveSessionId = 0u;
  _nveEventMask = 0u;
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
      nve_camera_apple_core_objc_detach_preview((__bridge void *)coreObj, (__bridge void *)hostLayer, true);
    }
  }
}

@end

namespace nve::apple {

CameraPreviewError extract_camera_preview_props(const nve::host::RowRef &row,
                                                CameraPreviewProps &out) noexcept {
  out = CameraPreviewProps{};
  out.session_id = row.bits(NVE_TABLE_CAMERA_PREVIEW_SESSION_ID);

  const uint32_t fit = row.bits(NVE_TABLE_CAMERA_PREVIEW_FIT);
  if (fit > NVE_CAMERA_RESIZE_MODE_FILL) return CameraPreviewError::InvalidEnum;
  out.fit = static_cast<CameraResizeMode>(fit);

  const uint32_t mirror = row.bits(NVE_TABLE_CAMERA_PREVIEW_MIRROR);
  if (mirror > NVE_CAMERA_MIRROR_MODE_ALWAYS) return CameraPreviewError::InvalidEnum;
  out.mirror = static_cast<CameraMirrorMode>(mirror);

  const uint32_t orient = row.bits(NVE_TABLE_CAMERA_PREVIEW_ORIENTATION_LOCK);
  if (orient > NVE_CAMERA_ORIENTATION_LOCK_PORTRAIT_UPSIDE_DOWN) {
    return CameraPreviewError::InvalidEnum;
  }
  out.orientation_lock = static_cast<CameraOrientationLock>(orient);

  const uint32_t sampling = row.bits(NVE_TABLE_CAMERA_PREVIEW_SAMPLING);
  if (sampling > NVE_IMAGE_SAMPLING_HIGH) return CameraPreviewError::InvalidEnum;
  out.sampling = static_cast<uint8_t>(sampling);

  out.event_mask = row.events(NVE_TABLE_CAMERA_PREVIEW_EVENTS_WORD);
  return CameraPreviewError::Ok;
}

namespace {

class CameraApplePlugin final : public TablePlugin {
 public:
  explicit CameraApplePlugin(NveCameraAppleCore *core)
      : core_obj_(core != nullptr ? (__bridge id)nve_camera_apple_core_objc_handle(core) : nil) {}

  uint64_t table_key() const noexcept override { return NVE_TABLE_CAMERA_PREVIEW_KEY; }

  void bind(const nve::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NVE_TABLE_CAMERA_PREVIEW_DESC);
  }

  bool matches(uint32_t node_index) const noexcept override { return table_.has(node_index); }

  NvePlatformView *_Nullable create_view(const TablePluginContext &ctx) override {
    (void)ctx;
    NveAppleCameraPreviewView *view = [[NveAppleCameraPreviewView alloc] initWithFrame:CGRectZero];
    id coreObj = core_obj_;
    if (coreObj != nil) {
      [view bindCameraCoreObj:coreObj];
    }
    return view;
  }

  void update_view(NvePlatformView *_Nonnull view, const TablePluginContext &ctx) override {
    if (![view isKindOfClass:[NveAppleCameraPreviewView class]]) return;
    CameraPreviewProps props{};
    if (extract_camera_preview_props(table_.at(ctx.node_index), props) != CameraPreviewError::Ok) {
      return;
    }
    [(NveAppleCameraPreviewView *)view applyCameraPreviewProps:props];
  }

  void destroy_view(NvePlatformView *_Nonnull view, uint32_t node_id) override {
    (void)node_id;
    if ([view isKindOfClass:[NveAppleCameraPreviewView class]]) {
      [(NveAppleCameraPreviewView *)view stopAndCleanup];
    }
  }

 private:
  __weak id core_obj_{nil};
  nve::host::BoundTable table_;
};

}  // namespace

std::shared_ptr<TablePlugin> make_camera_table_plugin(NveCameraAppleCore *core) {
  return std::make_shared<CameraApplePlugin>(core);
}

}  // namespace nve::apple
