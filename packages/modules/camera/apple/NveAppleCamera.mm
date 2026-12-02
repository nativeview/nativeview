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

@implementation NveAppleCameraPreviewView

- (instancetype)initWithFrame:(CGRect)frame {
  self = [super initWithFrame:frame];
  if (self != nil) {
    _nveSessionId = 0u;
    _nveFit = nve::apple::CameraResizeMode::Cover;
    _nveMirror = nve::apple::CameraMirrorMode::Auto;
    _nveOrientationLock = nve::apple::CameraOrientationLock::Auto;
    _nveEventMask = 0u;
    _nveUpdateCount = 0u;
  }
  return self;
}

- (void)applyCameraPreviewProps:(const nve::apple::CameraPreviewProps &)props {
  _nveSessionId = props.session_id;
  _nveFit = props.fit;
  _nveMirror = props.mirror;
  _nveOrientationLock = props.orientation_lock;
  _nveEventMask = props.event_mask;
  ++_nveUpdateCount;
}

- (void)stopAndCleanup {
  _nveSessionId = 0u;
  _nveEventMask = 0u;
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

  out.event_mask = row.events(NVE_TABLE_CAMERA_PREVIEW_EVENTS_WORD);
  return CameraPreviewError::Ok;
}

namespace {

class CameraApplePlugin final : public TablePlugin {
 public:
  uint64_t table_key() const noexcept override { return NVE_TABLE_CAMERA_PREVIEW_KEY; }

  void bind(const nve::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NVE_TABLE_CAMERA_PREVIEW_DESC);
  }

  bool matches(uint32_t node_index) const noexcept override { return table_.has(node_index); }

  NvePlatformView *_Nullable create_view(const TablePluginContext &ctx) override {
    (void)ctx;
    return [[NveAppleCameraPreviewView alloc] initWithFrame:CGRectZero];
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
  nve::host::BoundTable table_;
};

}  // namespace

std::shared_ptr<TablePlugin> make_camera_table_plugin() {
  return std::make_shared<CameraApplePlugin>();
}

}  // namespace nve::apple
