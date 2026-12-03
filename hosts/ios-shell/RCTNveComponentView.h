#pragma once

#import <UIKit/UIKit.h>
#import "NveUiKitSurfaceView.h"

#define NVE_RN_COMPONENT_BASE_CLASS NVE_APPLE_COMPONENT_BASE_CLASS

NS_ASSUME_NONNULL_BEGIN

/// Callback block fired whenever the embedded NVE component emits an outbound event
/// via `NveComponentApi::drain_emitted_events`.
typedef NveAppleEventHandler RCTNveEventHandler;

@protocol RCTNveComponentViewDelegate <NSObject>
@optional
- (void)nveComponentView:(UIView *)view
            didEmitEvent:(NSString *)eventName
                 payload:(NSDictionary<NSString *, id> *)payload;
@end

/// Embeddable React Native Fabric `RCTViewComponentView`-compatible view that hosts
/// any NVE Rust component (`nve_get_interface` / `NveModule`) inside a standard React Native iOS app.
///
/// Subclasses reusable `NveUiKitSurfaceView` (in `packages/backends/apple`) and adds delegate
/// forwarding plus optional iOS shell OS-module trait notifications.
@interface RCTNveComponentView : NveUiKitSurfaceView

@property (nonatomic, weak, nullable) id<RCTNveComponentViewDelegate> delegate;

@end

NS_ASSUME_NONNULL_END
