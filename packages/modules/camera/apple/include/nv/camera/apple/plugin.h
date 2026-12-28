#pragma once

#import <nv/apple/table_plugin.h>
#include "nv/camera/apple/core.h"
#include <nv/camera/nv_camera_tables.generated.h>

#include <nv/host/bound_table.hpp>

#include <cstdint>
#include <memory>

namespace nv::apple {

enum class CameraPreviewError : uint8_t {
  Ok = 0,
  InvalidEnum = 1,
};

enum class CameraResizeMode : uint8_t {
  Cover = 0,
  Contain = 1,
  Fill = 2,
  None = 3,
  ScaleDown = 4,
};

enum class CameraMirrorMode : uint8_t {
  Auto = 0,
  Never = 1,
  Always = 2,
};

enum class CameraOrientationLock : uint8_t {
  Auto = 0,
  Portrait = 1,
  LandscapeLeft = 2,
  LandscapeRight = 3,
  PortraitUpsideDown = 4,
};

struct CameraPreviewProps {
  uint32_t session_id{0u};
  CameraResizeMode fit{CameraResizeMode::Cover};
  CameraMirrorMode mirror{CameraMirrorMode::Auto};
  CameraOrientationLock orientation_lock{CameraOrientationLock::Auto};
  uint8_t sampling{0u};
  float position_x{0.5f};
  float position_y{0.5f};
  float view_x{0.0f};
  float view_y{0.0f};
  float view_w{1.0f};
  float view_h{1.0f};
  uint32_t event_mask{0u};
};

/// Reads and validates the slim `nv.camera.preview` presentation row from a bound `RowRef`.
CameraPreviewError extract_camera_preview_props(const nv::host::RowRef &row,
                                                CameraPreviewProps &out) noexcept;

/// Returns a `NativeViewComponent` binding `nv.camera.preview` (`NV_TABLE_CAMERA_PREVIEW_DESC`) to
/// `NvAppleCameraPreviewView`. When `core` is non-null, live `AVCaptureVideoPreviewLayer`
/// attachment and layout updates route directly to `NativeViewCameraAppleCore`.
std::shared_ptr<NativeViewComponent> make_camera_table_plugin(NativeViewCameraAppleCore *_Nullable core = nullptr);

}  // namespace nv::apple

NV_APPLE_DEFINE_LAZY_PLUGIN_WITH_ARG(nv::apple::make_camera_table_plugin, NV_TABLE_CAMERA_PREVIEW_KEY, nullptr)

NS_ASSUME_NONNULL_BEGIN

/// Native Apple camera preview container bound to a Direct-FFI camera `session_id` and backed by
/// `NativeViewCameraAppleCore`'s `AVCaptureVideoPreviewLayer` attachment when a live core is bound.
@interface NvAppleCameraPreviewView : NvPlatformView

@property (nonatomic, readonly) uint32_t nvSessionId;
@property (nonatomic, readonly) nv::apple::CameraResizeMode nvFit;
@property (nonatomic, readonly) nv::apple::CameraMirrorMode nvMirror;
@property (nonatomic, readonly) nv::apple::CameraOrientationLock nvOrientationLock;
@property (nonatomic, readonly) uint8_t nvSampling;
@property (nonatomic, readonly) uint32_t nvEventMask;
@property (nonatomic, readonly) NSUInteger nvUpdateCount;

- (void)bindCameraCore:(NativeViewCameraAppleCore *_Nullable)core;
- (void)applyCameraPreviewProps:(const nv::apple::CameraPreviewProps &)props;
- (void)stopAndCleanup;

@end

NS_ASSUME_NONNULL_END
