#pragma once

#include <TargetConditionals.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>

#include <string>
#include <string_view>

namespace nv::apple {

/// Captures `rootView` inside an offscreen un-ordered `NSWindow` (never `orderFront:` or focus
/// steal) into a `px_w x px_h` sRGB PNG at `scale`.
///
/// Uses a hybrid two-pass rasterizer into a `CGBitmapContext` so BOTH native AppKit controls /
/// `drawRect:` (`NvApplePaintHostView`) AND `CALayer` / `IOSurfaceRef`-backed `GpuSurface`
/// sublayers appear upright at exact `scale` resolution.
bool capture_view_to_png(NSView *_Nonnull rootView, int width_dips, int height_dips, float scale,
                         std::string_view out_png_path, std::string *_Nullable out_error = nullptr);

}  // namespace nv::apple
#endif
