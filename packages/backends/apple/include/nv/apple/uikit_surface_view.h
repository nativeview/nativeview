#pragma once

#import <UIKit/UIKit.h>
#import <nv/apple/component_view_base.h>

NS_ASSUME_NONNULL_BEGIN

/// Reusable UIKit surface view realizing an `NvSceneView` as native `UIView` / `UILabel` /
/// `UIScrollView` / CoreGraphics views (opt-in inputs mount via `NativeViewComponent` plugins).
///
/// Module-free backend layer: contains zero OS Direct-FFI module dependencies. Thin shells such as
/// `RCTNvComponentView` (in `hosts/ios-shell`) subclass this to add React Native Fabric delegate
/// forwarding and optional OS-module hooks.
@interface NvUiKitSurfaceView : NvAppleComponentViewBase

@end

NS_ASSUME_NONNULL_END
