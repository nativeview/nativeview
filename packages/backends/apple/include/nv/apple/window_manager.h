#pragma once

#import <AppKit/AppKit.h>
#import <nv/apple/appkit_surface_view.h>

#include <stdint.h>

#ifdef __cplusplus
#include <nv/host/window_manager.hpp>

#include <functional>
#include <optional>
#include <string_view>
#include <utility>
#include <vector>

namespace nv::apple {

/// Optional policy bridge allowing a host shell to delegate window-graph operations to an
/// external orchestrator (such as `AppleAppSceneHost`) that owns the canonical `WindowManagerHost`.
/// When unset, `NvMacWindowManager` uses its own internal `nv::host::WindowManagerHost` directly.
struct WindowPolicyBridge {
  std::function<size_t()> visible_count;
  std::function<uint32_t()> focused_surface_id;
  std::function<uint32_t()> primary_surface_id;
  std::function<bool(uint32_t)> is_surface_open;
  std::function<bool()> should_exit_on_last_window_closed;
  std::function<void(uint8_t presence)> set_presence;
  std::function<bool(uint32_t sid, const NvWmOpenDesc &desc, std::string_view title)> register_surface;
  std::function<uint32_t(uint32_t sid)> active_modal_blocker;
  std::function<bool(uint32_t sid, bool focused, uint32_t *_Nullable out_blocker)> on_focused;
  std::function<bool(uint32_t sid)> request_close;
  std::function<bool(uint32_t sid, bool allow)> respond_close_request;
  std::function<std::vector<uint32_t>(uint32_t sid)> on_closed;
};

/// Module-free RAII handle for an externally realized AppKit flyout (`NSPanel` / `NSPopover`).
struct FlyoutAdapter {
  void *_Nullable nswindow = nullptr;
  void *_Nullable user_ptr = nullptr;
  std::function<void(void *_Nullable status_item)> set_ignored_status_item;
  std::function<void(const NvWmRect &bounds)> set_frame;
  std::function<bool(void *_Nullable anchor_obj, uint8_t preferred_edge, const NvWmRect *_Nullable rel_rect)> show;
  std::function<void()> hide;
  std::function<void()> destroy;

  FlyoutAdapter() = default;
  FlyoutAdapter(const FlyoutAdapter &) = delete;
  FlyoutAdapter &operator=(const FlyoutAdapter &) = delete;
  FlyoutAdapter(FlyoutAdapter &&other) noexcept
      : nswindow(std::exchange(other.nswindow, nullptr)),
        user_ptr(std::exchange(other.user_ptr, nullptr)),
        set_ignored_status_item(std::move(other.set_ignored_status_item)),
        set_frame(std::move(other.set_frame)),
        show(std::move(other.show)),
        hide(std::move(other.hide)),
        destroy(std::exchange(other.destroy, nullptr)) {}
  FlyoutAdapter &operator=(FlyoutAdapter &&other) noexcept {
    if (this != &other) {
      reset();
      nswindow = std::exchange(other.nswindow, nullptr);
      user_ptr = std::exchange(other.user_ptr, nullptr);
      set_ignored_status_item = std::move(other.set_ignored_status_item);
      set_frame = std::move(other.set_frame);
      show = std::move(other.show);
      hide = std::move(other.hide);
      destroy = std::exchange(other.destroy, nullptr);
    }
    return *this;
  }
  ~FlyoutAdapter() { reset(); }

  [[nodiscard]] bool valid() const noexcept { return nswindow != nullptr || static_cast<bool>(destroy); }
  void reset() noexcept {
    if (destroy) {
      auto fn = std::exchange(destroy, nullptr);
      fn();
    }
    nswindow = nullptr;
    user_ptr = nullptr;
    set_ignored_status_item = nullptr;
    set_frame = nullptr;
    show = nullptr;
    hide = nullptr;
  }
};

/// Placement metadata for an attached flyout slot managed by `NvMacWindowManager`.
struct FlyoutSlotParams {
  uint32_t parent_surface_id = 0u;
  bool attached_popover = false;
  uint8_t preferred_edge = 0u;
  std::optional<NvWmRect> anchor_rect;
  NvWmRect initial_bounds{};
};

}  // namespace nv::apple
#endif

NS_ASSUME_NONNULL_BEGIN

typedef BOOL (^NvMacWindowCloseVetoHandler)(uint32_t surfaceId);
typedef void (^NvMacWindowClosedHandler)(uint32_t surfaceId);
typedef void (^NvMacAllWindowsClosedHandler)(void);

/// Module-free AppKit multi-window lifecycle manager (`surfaceId -> NSWindow / NvAppKitSurfaceView`)
/// backed by `nv::host::WindowManagerHost` (or an optional shell-provided `WindowPolicyBridge`).
@interface NvMacWindowManager : NSObject <NSWindowDelegate>

/// Optional `NvAppKitSurfaceView` subclass to instantiate for new surfaces (defaults to `NvAppKitSurfaceView`).
@property (nonatomic, assign, nullable) Class surfaceViewClass;
@property (nonatomic, copy, nullable) NvMacWindowCloseVetoHandler shouldCloseWindow;
@property (nonatomic, copy, nullable) NvMacWindowClosedHandler onAppCloseRequested;
@property (nonatomic, copy, nullable) NvMacWindowClosedHandler onWindowClosed;
@property (nonatomic, copy, nullable) NvMacAllWindowsClosedHandler onAllWindowsClosed;
@property (nonatomic, readonly) NSUInteger windowCount;
@property (nonatomic, readonly) NSUInteger visibleWindowCount;
@property (nonatomic, readonly) uint32_t focusedSurfaceId;

#ifdef __cplusplus
- (instancetype)initWithPolicyBridge:(nv::apple::WindowPolicyBridge)bridge;
#endif

- (nullable NvAppKitSurfaceView *)openWindowWithSurfaceId:(uint32_t)surfaceId
                                                    title:(NSString *)title
                                                    frame:(NSRect)frame
                                                styleMask:(NSWindowStyleMask)styleMask
                                          parentSurfaceId:(uint32_t)parentSurfaceId
                                                    modal:(BOOL)modal
                                              alwaysOnTop:(BOOL)alwaysOnTop
                                             cascadeClose:(BOOL)cascadeClose
                                                  present:(BOOL)present;

- (nullable NvAppKitSurfaceView *)openWindowWithSurfaceId:(uint32_t)surfaceId
                                                    title:(NSString *)title
                                                    frame:(NSRect)frame
                                                  present:(BOOL)present;

/// Registers a `SurfacePresentation::Headless` controller surface (0 OS windows).
- (BOOL)openHeadlessSurfaceId:(uint32_t)surfaceId;

#ifdef __cplusplus
/// Registers a flyout surface whose backing `NSPanel` / `NSPopover` is constructed by `createAdapter`.
- (nullable NvAppKitSurfaceView *)openFlyoutWithSurfaceId:(uint32_t)surfaceId
                                                   params:(const nv::apple::FlyoutSlotParams &)params
                                               statusItem:(nullable void *)nsStatusItem
                                                  present:(BOOL)present
                                            createAdapter:(const std::function<nv::apple::FlyoutAdapter(NvAppKitSurfaceView *)> &)createAdapter;

- (BOOL)showFlyoutSurfaceId:(uint32_t)surfaceId
                     bounds:(const NvWmRect &)bounds
                 statusItem:(nullable void *)nsStatusItem
              preferredEdge:(uint8_t)preferredEdge;

- (BOOL)setFlyoutBounds:(const NvWmRect &)bounds forSurfaceId:(uint32_t)surfaceId;
- (BOOL)hasFlyoutForSurfaceId:(uint32_t)surfaceId;
- (nullable void *)flyoutUserPtrForSurfaceId:(uint32_t)surfaceId;
- (void)teardownSurfaceIds:(const std::vector<uint32_t> &)closed;
#endif

- (BOOL)hibernateSurfaceId:(uint32_t)surfaceId;
- (void)setAppPresence:(uint8_t)presence;
- (BOOL)shouldExitOnLastWindowClosed;

- (nullable NSWindow *)windowForSurfaceId:(uint32_t)surfaceId;
- (nullable NvAppKitSurfaceView *)componentViewForSurfaceId:(uint32_t)surfaceId;
- (NSArray<NSNumber *> *)activeSurfaceIds;
- (uint32_t)activeModalBlockerForSurfaceId:(uint32_t)surfaceId;
- (BOOL)focusWindowWithSurfaceId:(uint32_t)surfaceId;
- (BOOL)setTitle:(NSString *)title forSurfaceId:(uint32_t)surfaceId;
- (BOOL)setFrame:(NSRect)frame forSurfaceId:(uint32_t)surfaceId;
- (BOOL)setAlwaysOnTop:(BOOL)alwaysOnTop forSurfaceId:(uint32_t)surfaceId;
/// Synchronously measures a macOS sheet's intrinsic content size (clamped to `maxSize` / parent
/// screen work area) and applies it to the sheet `NSWindow` before presentation.
- (CGSize)measureAndSizeSheetSurfaceId:(uint32_t)surfaceId maxSize:(CGSize)maxSize;
/// Synchronously measures `surfaceId`'s content height and presents it via `beginSheet:` on its
/// parent window so the sheet opens at exact content height on frame 1 with zero jump.
- (BOOL)presentSheetSurfaceId:(uint32_t)surfaceId;
- (BOOL)requestCloseSurfaceId:(uint32_t)surfaceId;
- (BOOL)closeWindowWithSurfaceId:(uint32_t)surfaceId;
- (void)closeAllWindows;

@end

NS_ASSUME_NONNULL_END
