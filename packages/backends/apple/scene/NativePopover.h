#pragma once

// Apple native OS popover portal (`NSPopover` on macOS, `UIPopoverPresentationController` on iOS)
// hosting a single-surface top-layer subtree when `ov.layer == NV_OVERLAY_LAYER_POPOVER` and
// `(ov.flags & NV_OVERLAY_FLAG_NATIVE) != 0`.

#import <nv/apple/top_layer.h>

#include <cstdint>
#include <optional>
#include <span>
#include <unordered_map>
#include <vector>

NS_ASSUME_NONNULL_BEGIN

/// Content root view inside a native popover window. Flipped on macOS so scene child frames
/// match the surface's top-left origin without Y-inversion.
@interface NvApplePopoverContentView : NvPlatformView
@end

/// Manages one live native OS popover portal (`NSPopover` on macOS, `UIViewController` with
/// `UIModalPresentationPopover` on iOS) hosting a single-surface overlay subtree view.
@interface NvAppleNativePopoverPortal : NSObject
#if TARGET_OS_OSX
    <NSPopoverDelegate>
#else
    <UIPopoverPresentationControllerDelegate>
#endif

@property (nonatomic, readonly) uint32_t nodeId;
@property (nonatomic, readonly) uint32_t anchorNodeId;
@property (nonatomic, readonly) CGPoint viewportOrigin;
@property (nonatomic, assign) BOOL closingFromRust;
@property (nonatomic, readonly) NvApplePopoverContentView *contentView;
@property (nonatomic, copy, nullable) void (^onOsLightDismiss)(uint32_t nodeId, uint32_t anchorNodeId);

#if TARGET_OS_OSX
@property (nonatomic, readonly) NSPopover *popover;
/// When the OS began to close it (`steady_now_us`; `0`: it did not). `popoverWillClose:` fires
/// immediately while `popoverDidClose:` arrives ~0.52s later after the fade completes.
@property (nonatomic, readonly) uint64_t osCloseBeganUs;
/// `YES` between `popoverWillClose:` and `popoverDidClose:` while the OS fade is in flight.
@property (nonatomic, readonly) BOOL osClosing;
/// `YES` once `popoverDidClose:` (or forced teardown) has finished closing the popover.
@property (nonatomic, readonly) BOOL fadeFinished;
- (nullable NSWindow *)popoverWindow;
- (void)forceCloseForTeardown;
#else
@property (nonatomic, readonly) UIViewController *viewController;
@property (nonatomic, strong, nullable) UIGestureRecognizer *pressRecognizer;
#endif

/// Open in Rust but not on screen yet (no window to attach to), and not dismissed by the OS.
@property (nonatomic, readonly, getter=isPendingPresentation) BOOL pendingPresentation;
/// The hosted overlay view, root and item of the last `openOrUpdate…`.
@property (nonatomic, readonly, weak, nullable) NvPlatformView *hostedView;
@property (nonatomic, readonly, weak, nullable) NvPlatformView *root;
@property (nonatomic, readonly) NvOverlayItem item;

- (instancetype)initWithNodeId:(uint32_t)nodeId NS_DESIGNATED_INITIALIZER;
- (instancetype)init NS_UNAVAILABLE;

- (void)openOrUpdateWithOverlay:(const NvOverlayItem &)ov
                           view:(NvPlatformView *)view
                           root:(nullable NvPlatformView *)root
                     anchorView:(nullable NvPlatformView *)anchorView;
- (void)closeFromRust;

@end

NS_ASSUME_NONNULL_END

namespace nv::apple {

/// Owns the active `NvAppleNativePopoverPortal` instances for one `TopLayerHost`, plus the
/// short-lived OS-dismiss debounce map suppressing trigger-click bounce within `< 150ms`.
class NativePopoverManager {
 public:
  static constexpr uint64_t kAnchorBounceSuppressUs = 150'000u;

  NativePopoverManager() = default;
  ~NativePopoverManager() { clear(); }
  NativePopoverManager(const NativePopoverManager &) = delete;
  NativePopoverManager &operator=(const NativePopoverManager &) = delete;

  void set_callbacks(NativePopoverCallbacks callbacks) { callbacks_ = std::move(callbacks); }

  /// Opens or updates the native popover portal for `ov` hosting `view`.
  void open_or_update(const NvOverlayItem &ov, NvPlatformView *_Nonnull view, NvPlatformView *_Nullable root);
  /// Presents every open portal that could not present while its root had no window (or, on
  /// iOS, while its presenter was still transitioning in). Returns `true` while one still waits
  /// with a windowed root.
  bool present_pending();
  void sync_appearance();
  /// Closes and removes every portal whose `node_id` is not in `active_ids`.
  void prune(std::span<const uint32_t> active_ids);
  /// Closes all active portals (`closingFromRust = YES`) and clears bounce state.
  void clear();

  [[nodiscard]] bool empty() const noexcept { return portals_.empty(); }

#if TARGET_OS_OSX
  [[nodiscard]] std::optional<NativePopoverHit> find_for_window(NSWindow *_Nullable window) const noexcept;
  [[nodiscard]] bool contains_window(NSWindow *_Nullable window) const noexcept;
  [[nodiscard]] bool is_view_inside(NSView *_Nullable view) const noexcept;
  [[nodiscard]] NSView *_Nullable focused_view() const noexcept;
#endif

  /// Records that `anchor_node_id`'s popover was dismissed by the OS at `now_us`.
  void record_os_dismiss(uint32_t anchor_node_id, uint64_t now_us);
  /// Returns `true` when `anchor_node_id` had an OS popover dismiss within `kAnchorBounceSuppressUs`.
  [[nodiscard]] bool should_suppress_anchor_click(uint32_t anchor_node_id, uint64_t now_us);

 private:
  struct Entry {
    uint32_t node_id = 0u;
    NvAppleNativePopoverPortal *_Nullable portal = nil;
  };

  NativePopoverCallbacks callbacks_;
  std::vector<Entry> portals_;
#if TARGET_OS_OSX
  std::vector<NvAppleNativePopoverPortal *> fading_portals_;
  void sweep_finished_fading();
#endif
  std::unordered_map<uint32_t, uint64_t> recent_os_dismiss_us_;
};

}  // namespace nv::apple
