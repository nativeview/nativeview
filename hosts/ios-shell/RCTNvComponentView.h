#pragma once

#import <UIKit/UIKit.h>
#import <nv/apple/uikit_surface_view.h>

NS_ASSUME_NONNULL_BEGIN

@protocol RCTNvComponentViewDelegate <NSObject>
@optional
- (void)nvComponentView:(UIView *)view
            didEmitEvent:(NSString *)eventName
                 payload:(NSDictionary<NSString *, id> *)payload;
@end

/// Embeddable React Native Fabric `RCTViewComponentView`-compatible view that hosts
/// any NV Rust component (`nv_get_interface` / `NvModule`) inside a standard React Native iOS app.
///
/// Subclasses reusable `NvUiKitSurfaceView` (in `packages/backends/apple`) and adds delegate
/// forwarding plus optional iOS shell OS-module trait notifications.
@interface RCTNvComponentView : NvUiKitSurfaceView

@property (nonatomic, weak, nullable) id<RCTNvComponentViewDelegate> delegate;

@end

NS_ASSUME_NONNULL_END
