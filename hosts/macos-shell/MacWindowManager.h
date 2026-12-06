#pragma once

#import <AppKit/AppKit.h>
#import <nv/macos_shell/component_view.h>

#include <cstdint>

#ifdef __cplusplus
#include <nv/app_scene/apple/host.hpp>
#include <vector>
#endif

NS_ASSUME_NONNULL_BEGIN

typedef BOOL (^NvMacWindowCloseVetoHandler)(uint32_t surfaceId);
typedef void (^NvMacWindowClosedHandler)(uint32_t surfaceId);
typedef void (^NvMacAllWindowsClosedHandler)(void);

/// Thin AppKit handle map (`surfaceId -> NSWindow / AppleFlyoutWindow / RCTNvMacComponentView`)
/// backed by the single canonical `nv::app_scene::AppleAppSceneHost` (`nv_wm_*`).
@interface NvMacWindowManager : NSObject <NSWindowDelegate>

@property (nonatomic, copy, nullable) NvMacWindowCloseVetoHandler shouldCloseWindow;
@property (nonatomic, copy, nullable) NvMacWindowClosedHandler onAppCloseRequested;
@property (nonatomic, copy, nullable) NvMacWindowClosedHandler onWindowClosed;
@property (nonatomic, copy, nullable) NvMacAllWindowsClosedHandler onAllWindowsClosed;
@property (nonatomic, readonly) NSUInteger windowCount;
@property (nonatomic, readonly) NSUInteger visibleWindowCount;
@property (nonatomic, readonly) uint32_t focusedSurfaceId;

#ifdef __cplusplus
- (instancetype)initWithAppScene:(nullable nv::app_scene::AppleAppSceneHost *)appScene;
#endif

- (nullable RCTNvMacComponentView *)openWindowWithSurfaceId:(uint32_t)surfaceId
                                                       title:(NSString *)title
                                                       frame:(NSRect)frame
                                                   styleMask:(NSWindowStyleMask)styleMask
                                             parentSurfaceId:(uint32_t)parentSurfaceId
                                                       modal:(BOOL)modal
                                                 alwaysOnTop:(BOOL)alwaysOnTop
                                                cascadeClose:(BOOL)cascadeClose
                                                     present:(BOOL)present;

- (nullable RCTNvMacComponentView *)openWindowWithSurfaceId:(uint32_t)surfaceId
                                                       title:(NSString *)title
                                                       frame:(NSRect)frame
                                                     present:(BOOL)present;

/// Registers a `SurfacePresentation::Headless` controller surface (0 OS windows) in `nv_wm_*`.
- (BOOL)openHeadlessSurfaceId:(uint32_t)surfaceId;

#ifdef __cplusplus
/// Opens a borderless `NSPanel` (`NSVisualEffectView`) or `NSPopover` anchored flyout surface.
- (nullable RCTNvMacComponentView *)openFlyoutWithSurfaceId:(uint32_t)surfaceId
                                               rawAppleCore:(void *)rawAppleCore
                                                       spec:(const nv::hybrid::SurfaceOpenSpec &)spec
                                                     bounds:(const nv::hybrid::ScreenRect &)bounds
                                                 statusItem:(nullable void *)nsStatusItem
                                                    present:(BOOL)present;

- (BOOL)showFlyoutSurfaceId:(uint32_t)surfaceId
                     bounds:(const nv::hybrid::ScreenRect &)bounds
                 statusItem:(nullable void *)nsStatusItem
              preferredEdge:(uint8_t)preferredEdge;

- (BOOL)setFlyoutBounds:(const nv::hybrid::ScreenRect &)bounds forSurfaceId:(uint32_t)surfaceId;
- (nullable nv::app_scene::AppleFlyoutWindow *)flyoutForSurfaceId:(uint32_t)surfaceId;
- (void)teardownSurfaceIds:(const std::vector<uint32_t> &)closed;
#endif

- (BOOL)hibernateSurfaceId:(uint32_t)surfaceId;
- (void)setAppPresence:(uint8_t)presence;
- (BOOL)shouldExitOnLastWindowClosed;

- (nullable NSWindow *)windowForSurfaceId:(uint32_t)surfaceId;
- (nullable RCTNvMacComponentView *)componentViewForSurfaceId:(uint32_t)surfaceId;
- (NSArray<NSNumber *> *)activeSurfaceIds;
- (uint32_t)activeModalBlockerForSurfaceId:(uint32_t)surfaceId;
- (BOOL)focusWindowWithSurfaceId:(uint32_t)surfaceId;
- (BOOL)setTitle:(NSString *)title forSurfaceId:(uint32_t)surfaceId;
- (BOOL)setFrame:(NSRect)frame forSurfaceId:(uint32_t)surfaceId;
- (BOOL)setAlwaysOnTop:(BOOL)alwaysOnTop forSurfaceId:(uint32_t)surfaceId;
- (BOOL)requestCloseSurfaceId:(uint32_t)surfaceId;
- (BOOL)closeWindowWithSurfaceId:(uint32_t)surfaceId;
- (void)closeAllWindows;

@end

NS_ASSUME_NONNULL_END
