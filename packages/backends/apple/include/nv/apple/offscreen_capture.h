#pragma once

#include <TargetConditionals.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>

#include <cstdint>
#include <string>
#include <string_view>
#include <vector>

namespace nv::apple {

/// Captures `rootView` into premultiplied little-endian BGRA8 pixels (`out_px_w * 4` bytes/row,
/// top-to-bottom row order) by rendering its layer tree with `CARenderer`, so layer filters,
/// `CABackdropLayer` backdrops, IOSurface and Metal contents appear as on screen.
bool capture_view_to_bgra(NSView *_Nonnull rootView, int width_dips, int height_dips, float scale,
                          std::vector<uint8_t> &out_bgra, uint32_t &out_px_w, uint32_t &out_px_h,
                          std::string *_Nullable out_error = nullptr);

/// Captures `rootView` and atomically persists `<frame0_path>.snap` via `nv_macos_fast_launch_save_snapshot`.
bool save_view_frame0_snapshot(NSString *_Nonnull frame0_path, NSView *_Nonnull rootView,
                               NSWindow *_Nullable window, float scale, uint64_t app_build_id,
                               uint64_t env_hash, bool dark_mode) noexcept;

/// Captures `rootView` inside an offscreen un-ordered `NSWindow` (never `orderFront:` or focus
/// steal) into a `px_w x px_h` sRGB PNG at `scale`.
///
/// Renders like `capture_view_to_bgra`: native AppKit controls, `drawRect:` content
/// (`NvApplePaintHostView`), `IOSurfaceRef`-backed `GpuSurface` sublayers and layer filters appear
/// upright at exact `scale` resolution.
bool capture_view_to_png(NSView *_Nonnull rootView, int width_dips, int height_dips, float scale,
                         std::string_view out_png_path, std::string *_Nullable out_error = nullptr);

}  // namespace nv::apple
#endif
