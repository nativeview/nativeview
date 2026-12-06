#pragma once

#import <AppKit/AppKit.h>
#import <nv/apple/appkit_surface_view.h>

NS_ASSUME_NONNULL_BEGIN

@protocol RCTNvMacComponentViewDelegate <NSObject>
@optional
- (void)nvComponentView:(NSView *)view
            didEmitEvent:(NSString *)eventName
                 payload:(NSDictionary<NSString *, id> *)payload;
@end

/// Embeddable macOS AppKit / `react-native-macos` Fabric `RCTViewComponentView`-compatible view
/// that hosts any NV Rust component (`nv_get_interface` / `NvModule`) inside a native macOS app.
///
/// Subclasses reusable `NvAppKitSurfaceView` (in `packages/backends/apple`) and adds delegate
/// forwarding.
@interface RCTNvMacComponentView : NvAppKitSurfaceView

@property (nonatomic, weak, nullable) id<RCTNvMacComponentViewDelegate> delegate;

@end

NS_ASSUME_NONNULL_END
