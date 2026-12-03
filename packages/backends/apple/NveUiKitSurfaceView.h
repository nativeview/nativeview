#pragma once

#import <UIKit/UIKit.h>
#import "NveAppleComponentViewBase.h"

NS_ASSUME_NONNULL_BEGIN

/// Reusable UIKit surface view realizing an `NveSceneView` as native `UIView` / `UILabel` /
/// `UITextField` / `UITextView` / `UIScrollView` / CoreGraphics views.
///
/// Module-free backend layer: contains zero OS Direct-FFI module dependencies. Thin shells such as
/// `RCTNveComponentView` (in `hosts/ios-shell`) subclass this to add React Native Fabric delegate
/// forwarding and optional OS-module hooks.
@interface NveUiKitSurfaceView : NveAppleComponentViewBase

@end

NS_ASSUME_NONNULL_END
