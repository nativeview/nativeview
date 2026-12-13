#pragma once

#import <nv/apple/table_plugin.h>

#ifdef __cplusplus
#include <nv/gpu_canvas/frame_store.hpp>
#include <nv/gpu_canvas/nv_gpu_canvas_tables.generated.h>
#include <memory>
#endif

NS_ASSUME_NONNULL_BEGIN

/// Shared macOS AppKit (`NSView`) and iOS UIKit (`UIView`) layer-backed presentation view for
/// `nv.gpu_surface`. Assigns zero-copy `IOSurfaceRef` or sRGB `CGImageRef` fallback frames directly
/// to `CALayer.contents` inside disabled-action `CATransaction`s.
@interface NvAppleGpuSurfaceView : NvPlatformView
@property (nonatomic, assign) uint32_t nvSurfaceId;
@property (nonatomic, assign, readonly) uint64_t nvPresentedFrameSeq;
- (void)nvClearFrame;
@end

NS_ASSUME_NONNULL_END

#ifdef __cplusplus
namespace nv::gpu_canvas::apple {

/// Returns an `nv::apple::NativeViewComponent` binding `nv.gpu_surface`
/// (`NV_TABLE_GPU_SURFACE_DESC`) to `NvAppleGpuSurfaceView` backed by `store` (or
/// `FrameStore::shared()` when `store == nullptr`).
[[nodiscard]] std::shared_ptr<nv::apple::NativeViewComponent> make_gpu_surface_plugin(
    nv::gpu_canvas::FrameStore *_Nullable store = nullptr);

}  // namespace nv::gpu_canvas::apple
NV_APPLE_DEFINE_LAZY_PLUGIN_WITH_ARG(nv::gpu_canvas::apple::make_gpu_surface_plugin, NV_TABLE_GPU_SURFACE_KEY, nullptr)
#endif
