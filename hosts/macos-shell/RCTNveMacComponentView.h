#pragma once

#import <AppKit/AppKit.h>
#import "NveAppKitSurfaceView.h"

#define NVE_MAC_COMPONENT_BASE_CLASS NVE_APPLE_COMPONENT_BASE_CLASS

NS_ASSUME_NONNULL_BEGIN

/// Callback block fired whenever the embedded NVE component emits an outbound event
/// via `NveComponentApi::drain_emitted_events`.
typedef NveAppleEventHandler RCTNveMacEventHandler;

@protocol RCTNveMacComponentViewDelegate <NSObject>
@optional
- (void)nveComponentView:(NSView *)view
            didEmitEvent:(NSString *)eventName
                 payload:(NSDictionary<NSString *, id> *)payload;
@end

/// Embeddable macOS AppKit / `react-native-macos` Fabric `RCTViewComponentView`-compatible view
/// that hosts any NVE Rust component (`nve_get_interface` / `NveModule`) inside a native macOS app.
///
/// Subclasses reusable `NveAppKitSurfaceView` (in `packages/backends/apple`) and adds delegate
/// forwarding.
@interface RCTNveMacComponentView : NveAppKitSurfaceView

@property (nonatomic, weak, nullable) id<RCTNveMacComponentViewDelegate> delegate;

@end

NS_ASSUME_NONNULL_END
