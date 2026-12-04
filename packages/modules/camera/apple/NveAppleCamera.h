#pragma once

#import "NveAppleTablePlugin.h"
#include "nve_camera_apple_core.h"

#include <nve/host/bound_table.hpp>

#include <cstdint>
#include <memory>

namespace nve::apple {

enum class CameraPreviewError : uint8_t {
  Ok = 0,
  InvalidEnum = 1,
};

enum class CameraResizeMode : uint8_t {
  Cover = 0,
  Contain = 1,
  Fill = 2,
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
  uint32_t event_mask{0u};
};

/// Reads and validates the slim `nve.camera.preview` presentation row from a bound `RowRef`.
CameraPreviewError extract_camera_preview_props(const nve::host::RowRef &row,
                                                CameraPreviewProps &out) noexcept;

/// Returns a `NativeViewComponent` binding `nve.camera.preview` (`NVE_TABLE_CAMERA_PREVIEW_DESC`) to
/// `NveAppleCameraPreviewView`. When `core` is non-null, live `AVCaptureVideoPreviewLayer`
/// attachment and layout updates route directly to `NveCameraAppleCore`.
std::shared_ptr<NativeViewComponent> make_camera_table_plugin(NveCameraAppleCore *_Nullable core = nullptr);

}  // namespace nve::apple

NS_ASSUME_NONNULL_BEGIN

/// Native Apple camera preview container bound to a Direct-FFI camera `session_id` and backed by
/// `NveCameraAppleCore`'s `AVCaptureVideoPreviewLayer` attachment when a live core is bound.
@interface NveAppleCameraPreviewView : NvePlatformView

@property (nonatomic, readonly) uint32_t nveSessionId;
@property (nonatomic, readonly) nve::apple::CameraResizeMode nveFit;
@property (nonatomic, readonly) nve::apple::CameraMirrorMode nveMirror;
@property (nonatomic, readonly) nve::apple::CameraOrientationLock nveOrientationLock;
@property (nonatomic, readonly) uint8_t nveSampling;
@property (nonatomic, readonly) uint32_t nveEventMask;
@property (nonatomic, readonly) NSUInteger nveUpdateCount;

- (void)bindCameraCore:(NveCameraAppleCore *_Nullable)core;
- (void)applyCameraPreviewProps:(const nve::apple::CameraPreviewProps &)props;
- (void)stopAndCleanup;

@end

NS_ASSUME_NONNULL_END
