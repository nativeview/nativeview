#import <nv/apple/docked_sheet.h>
#import <nv/apple/private_spi_core.h>
#import <nv/apple/sheet_anim_core.h>
#import "SharedTransitionUtil.h"

#include <nv/generated/nv_tables.generated.h>

#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

#if TARGET_OS_IOS && !TARGET_OS_WATCH

using nv::apple::detail::find_presenting_vc;
using nv::apple::detail::is_descendant_of;
using nv::apple::detail::is_subtree_hidden;

static UIView *_Nullable make_dock_mirror(UIView *src) {
  if (src == nil || CGRectIsEmpty(src.bounds)) return nil;
  // Prefer zero-copy live `_UIPortalView` mirroring when runtime-probed SPI is enabled, with
  // automatic public `UIGraphicsImageRenderer` snapshot fallback inside `nv_apple_make_portal_view`.
  return nv_apple_make_portal_view(src, /*hides_source=*/false, /*matches_alpha=*/false,
                                   /*allows_backdrop_groups=*/true);
}

@interface NvUiKitDockedSheetTransitionDelegate : NSObject <UIViewControllerTransitioningDelegate>
@property (nonatomic, copy, nullable) UIView *_Nullable (^resolveSourceView)(void);
@property (nonatomic, copy, nullable) CGRect (^resolveUnscaledSourceWindowFrame)(void);
@property (nonatomic, weak, nullable) UIView *hostedView;
@property (nonatomic, weak, nullable) UIView *dismissSnapshot;
@property (nonatomic, strong, nullable) UIView *dockSnapshot;
@property (nonatomic, weak, nullable) UIView *hiddenSourceView;
@end

@implementation NvUiKitDockedSheetTransitionDelegate

- (void)restoreHiddenSource {
  if (self.hiddenSourceView != nil) { self.hiddenSourceView.alpha = 1.0; self.hiddenSourceView = nil; }
  if (self.dockSnapshot.superview != nil) [self.dockSnapshot removeFromSuperview];
}

- (nullable id<UIViewControllerAnimatedTransitioning>)makeAnimatorFor:(UIViewController *)vc dismissing:(BOOL)dismissing {
  if (!nv_apple_docked_sheet_spi_available() || self.resolveSourceView == nil) {
    if (dismissing) [self restoreHiddenSource];
    return nil;
  }
  UIView *src = self.resolveSourceView();
  if (src == nil || src.window == nil || CGRectIsEmpty(src.bounds)) {
    if (dismissing) [self restoreHiddenSource];
    return nil;
  }
  const CGRect resolved = self.resolveUnscaledSourceWindowFrame ? self.resolveUnscaledSourceWindowFrame() : CGRectZero;
  const CGRect sourceFrame = !CGRectIsEmpty(resolved) ? resolved : [src convertRect:src.bounds toView:nil];
  UIView *snapshot = dismissing ? (make_dock_mirror(src) ?: self.dockSnapshot) : make_dock_mirror(src);
  if (snapshot != nil) {
    snapshot.frame = CGRectMake(0.0, 0.0, dismissing ? vc.view.bounds.size.width : sourceFrame.size.width, sourceFrame.size.height);
    snapshot.autoresizingMask = UIViewAutoresizingFlexibleWidth;
    snapshot.alpha = dismissing ? 0.0 : 1.0;
    [vc.view addSubview:snapshot];
  }
  self.dockSnapshot = snapshot;
  UIView *content = dismissing ? (self.dismissSnapshot ?: self.hostedView) : self.hostedView;
  if (!dismissing) {
    self.hiddenSourceView = src;
    src.alpha = 0.0;
    if (content != nil) content.alpha = 0.0;
  }
  __weak NvUiKitDockedSheetTransitionDelegate *weakSelf = self;
  __weak UIView *weakSnap = snapshot, *weakContent = content, *weakSrc = src;
  id<UIViewControllerAnimatedTransitioning> animator = nv_apple_make_docked_sheet_animator(
      sourceFrame, dismissing,
      ^{ weakSnap.alpha = dismissing ? 1.0 : 0.0; weakContent.alpha = dismissing ? 0.0 : 1.0; },
      nil,
      ^(BOOL completed) {
        [weakSnap removeFromSuperview];
        weakContent.alpha = 1.0;
        if (dismissing ? completed : !completed) {
          weakSrc.alpha = 1.0;
          if (weakSelf.hiddenSourceView == weakSrc) weakSelf.hiddenSourceView = nil;
        } else if (dismissing) {
          weakSrc.alpha = 0.0;
        }
      });
  if (animator == nil) {
    [snapshot removeFromSuperview];
    if (self.dockSnapshot == snapshot) self.dockSnapshot = nil;
    if (content != nil) content.alpha = 1.0;
    if (dismissing) {
      [self restoreHiddenSource];
    } else {
      src.alpha = 1.0;
      if (self.hiddenSourceView == src) self.hiddenSourceView = nil;
    }
    return nil;
  }
  return animator;
}

- (nullable id<UIViewControllerAnimatedTransitioning>)
    animationControllerForPresentedController:(UIViewController *)presented
                         presentingController:(UIViewController *)presenting
                             sourceController:(UIViewController *)source {
  (void)presenting; (void)source;
  return [self makeAnimatorFor:presented dismissing:NO];
}

- (nullable id<UIViewControllerAnimatedTransitioning>)
    animationControllerForDismissedController:(UIViewController *)dismissed {
  return [self makeAnimatorFor:dismissed dismissing:YES];
}

@end

@interface NvUiKitDockedSheetViewController : UIViewController <UISheetPresentationControllerDelegate>
@property (nonatomic, assign) uint32_t destinationNodeId;
@property (nonatomic, assign) BOOL closingFromRust;
@property (nonatomic, assign) CGRect destSurfaceRect;
@property (nonatomic, assign) CGFloat measuredDetentHeight;
@property (nonatomic, assign) BOOL usesCustomDetent;
@property (nonatomic, assign) BOOL pendingDetentSync;
@property (nonatomic, weak, nullable) UIView *hostedView;
@property (nonatomic, strong, nullable) UIView *dismissSnapshot;
@property (nonatomic, strong, nullable) NvUiKitDockedSheetTransitionDelegate *sheetDelegate;
@property (nonatomic, strong, nullable) UIGestureRecognizer *pressRecognizer;
@property (nonatomic, copy, nullable) void (^onHostedOriginChanged)(CGPoint origin);
@property (nonatomic, copy, nullable) void (^onOsDismiss)(uint32_t nodeId, BOOL docked);
- (void)captureDismissSnapshot;
- (void)clearDismissSnapshot;
- (nullable UIView *)finishDismissAndRestoreFocus;
- (void)syncBackgroundFromLayerColor:(nullable CGColorRef)cg;
- (void)applySheetDetentsAnimated:(BOOL)animated;
@end

@implementation NvUiKitDockedSheetViewController {
  CGColorRef _lastBgColor;
}

- (void)dealloc { if (_lastBgColor != nil) CGColorRelease(_lastBgColor); }

- (void)syncBackgroundFromLayerColor:(nullable CGColorRef)cg {
  if (cg == nil || (_lastBgColor != nil && CGColorEqualToColor(_lastBgColor, cg))) return;
  if (_lastBgColor != nil) CGColorRelease(_lastBgColor);
  _lastBgColor = CGColorRetain(cg);
  self.view.backgroundColor = [UIColor colorWithCGColor:cg];
}

- (void)captureDismissSnapshot {
  if (self.dismissSnapshot != nil || self.hostedView == nil || self.hostedView.window == nil) return;
  UIView *snap = [self.hostedView snapshotViewAfterScreenUpdates:NO];
  if (snap == nil) return;
  snap.frame = self.hostedView.frame;
  snap.userInteractionEnabled = NO;
  [self.view addSubview:snap];
  self.dismissSnapshot = snap;
  self.sheetDelegate.dismissSnapshot = snap;
}

- (void)clearDismissSnapshot {
  [self.dismissSnapshot removeFromSuperview];
  self.dismissSnapshot = nil;
  self.sheetDelegate.dismissSnapshot = nil;
}

- (void)viewDidLoad { [super viewDidLoad]; self.view.clipsToBounds = YES; }

- (void)viewDidLayoutSubviews {
  [super viewDidLayoutSubviews];
  UIView *hosted = self.hostedView;
  if (hosted == nil || hosted.superview != self.view) return;
  const CGRect b = self.view.bounds;
  const CGFloat dw = MIN(self.destSurfaceRect.size.width > 0.0 ? self.destSurfaceRect.size.width : b.size.width, b.size.width);
  const CGFloat dh = MIN(self.destSurfaceRect.size.height > 0.0 ? self.destSurfaceRect.size.height : b.size.height, b.size.height);
  const CGRect target = CGRectMake(b.size.width > dw ? (b.size.width - dw) * 0.5 : 0.0, 0.0, dw, dh);
  if (!CGRectEqualToRect(hosted.frame, target)) hosted.frame = target;
  if (self.onHostedOriginChanged != nil) self.onHostedOriginChanged(target.origin);
}

- (nullable UIView *)finishDismissAndRestoreFocus {
  [self clearDismissSnapshot];
  UIView *dockSrc = self.sheetDelegate.resolveSourceView ? self.sheetDelegate.resolveSourceView() : nil;
  [self.sheetDelegate restoreHiddenSource];
  if (dockSrc != nil) UIAccessibilityPostNotification(UIAccessibilityScreenChangedNotification, dockSrc);
  return dockSrc;
}

- (void)_notifyOsDismissIfNeeded {
  if (self.closingFromRust || self.onOsDismiss == nil || self.destinationNodeId == 0u) return;
  UIView *dockSrc = [self finishDismissAndRestoreFocus];
  void (^cb)(uint32_t, BOOL) = self.onOsDismiss;
  self.onOsDismiss = nil;
  cb(self.destinationNodeId, dockSrc != nil);
}

- (void)applySheetDetentsAnimated:(BOOL)animated {
  UISheetPresentationController *sheet = self.sheetPresentationController;
  if (sheet == nil) return;
  if (animated && (self.isBeingPresented || self.isBeingDismissed)) {
    self.pendingDetentSync = YES;
    return;
  }
  self.pendingDetentSync = NO;
  void (^apply)(void) = ^{
    if (@available(iOS 16.0, *)) {
      if (self.usesCustomDetent && self.measuredDetentHeight > 0.0) {
        __weak NvUiKitDockedSheetViewController *weakVc = self;
        UISheetPresentationControllerDetentIdentifier fitId = @"nv.sheet.fit";
        UISheetPresentationControllerDetent *fit =
            [UISheetPresentationControllerDetent customDetentWithIdentifier:fitId
                                                                   resolver:^CGFloat(id<UISheetPresentationControllerDetentResolutionContext> ctx) {
              const CGFloat h = weakVc != nil ? weakVc.measuredDetentHeight : 0.0;
              return std::min<CGFloat>(h, ctx.maximumDetentValue);
            }];
        sheet.detents = @[fit];
        sheet.selectedDetentIdentifier = fitId;
        return;
      }
    }
    sheet.detents = @[UISheetPresentationControllerDetent.largeDetent];
    sheet.selectedDetentIdentifier = UISheetPresentationControllerDetentIdentifierLarge;
  };
  if (animated) [sheet animateChanges:apply];
  else apply();
}

- (void)viewDidAppear:(BOOL)animated {
  [super viewDidAppear:animated];
  if (self.pendingDetentSync) [self applySheetDetentsAnimated:YES];
  UIAccessibilityPostNotification(UIAccessibilityScreenChangedNotification, self.hostedView ?: self.view);
}
- (void)viewWillDisappear:(BOOL)animated { [super viewWillDisappear:animated]; if (self.isBeingDismissed) [self.view endEditing:YES]; }
- (void)viewDidDisappear:(BOOL)animated {
  [super viewDidDisappear:animated];
  [self clearDismissSnapshot];
  if (self.isBeingDismissed || self.presentingViewController == nil) [self _notifyOsDismissIfNeeded];
}
- (void)presentationControllerDidDismiss:(UIPresentationController *)pc { (void)pc; [self _notifyOsDismissIfNeeded]; }

@end

namespace nv::apple {

struct DockedSheetHost::Impl : std::enable_shared_from_this<Impl> {
  struct SourceInfo {
    uint32_t node_id = 0u;
    CGRect surface_rect = CGRectZero;
  };
  struct PendingPresent {
    uint32_t dest_id = 0u;
    std::string tag;
    CGRect surface_rect = CGRectZero;
    bool dismissible = true;
    __weak NvPlatformView *root = nil;
  };

  DockedSheetCallbacks callbacks;
  NvUiKitDockedSheetViewController *presented_vc = nil;
  uint32_t presented_dest_id = 0u;
  uint32_t dismissed_by_os_id = 0u;
  std::string presented_tag;
  CGPoint root_window_origin = CGPointZero;
  bool retry_scheduled = false;
  PendingPresent pending;
  std::unordered_map<std::string, SourceInfo> sources_by_tag;
  std::vector<std::tuple<std::string_view, uint32_t, CGRect>> raw_sources_scratch;

  void sync_press_offset(NvUiKitDockedSheetViewController *vc, CGPoint ho) const {
    if (vc == nil || vc.pressRecognizer == nil || !callbacks.update_press_recognizer_offset) return;
    const CGRect sr = vc.destSurfaceRect;
    callbacks.update_press_recognizer_offset(
        vc.pressRecognizer, static_cast<float>(sr.origin.x - ho.x), static_cast<float>(sr.origin.y - ho.y));
  }

  void dismiss_inactive(const nv::host::SceneReader &scene, bool clear_sources) {
    const uint32_t prevId = presented_dest_id;
    pending.dest_id = 0u;
    dismissed_by_os_id = 0u;
    if (clear_sources) sources_by_tag.clear();
    dismiss_current(!(prevId != 0u && scene.is_live(nv::host::node_index(prevId))));
  }

  void clear_presented_state() {
    presented_vc = nil;
    presented_dest_id = 0u;
    presented_tag.clear();
  }

  void dismiss_current(bool animated) {
    if (presented_vc == nil) return;
    NvUiKitDockedSheetViewController *vc = presented_vc;
    clear_presented_state();
    vc.closingFromRust = YES;
    vc.onOsDismiss = nil;
    [vc.view endEditing:YES];
    if (!animated) [vc clearDismissSnapshot];
    if (vc.pressRecognizer != nil) {
      nv_apple_remove_top_layer_press(vc.pressRecognizer);
      vc.pressRecognizer = nil;
    }
    if (vc.presentingViewController != nil) {
      std::weak_ptr<Impl> weakSelf = shared_from_this();
      [vc dismissViewControllerAnimated:animated completion:^{
        [vc finishDismissAndRestoreFocus];
        if (auto shared = weakSelf.lock()) shared->present_pending();
      }];
    } else {
      [vc finishDismissAndRestoreFocus];
    }
  }

  void schedule_pending_retry(int attempts) {
    if (retry_scheduled || attempts <= 0) return;
    retry_scheduled = true;
    std::weak_ptr<Impl> weakSelf = shared_from_this();
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 50 * static_cast<int64_t>(NSEC_PER_MSEC)), dispatch_get_main_queue(), ^{
      auto shared = weakSelf.lock();
      if (!shared) return;
      shared->retry_scheduled = false;
      if (shared->pending.dest_id == 0u || shared->presented_vc != nil) return;
      shared->present_pending(attempts - 1);
    });
  }

  void present_pending(int remaining_retries = 20) {
    if (!nv_apple_docked_sheet_spi_available() || pending.dest_id == 0u || presented_vc != nil) return;
    if (dismissed_by_os_id == pending.dest_id) return;
    NvPlatformView *root = pending.root;
    if (root == nil) return;
    UIViewController *presenter = root.window != nil ? find_presenting_vc(root) : nil;
    if (presenter == nil || presenter.viewIfLoaded.window == nil || presenter.presentedViewController != nil) {
      if (remaining_retries > 0) schedule_pending_retry(remaining_retries);
      return;
    }
    UIView *destView = callbacks.resolve_view ? callbacks.resolve_view(pending.dest_id) : nil;
    if (destView == nil) return;

    const uint32_t activeDestId = pending.dest_id;
    const std::string tagCopy = pending.tag;
    CGRect surfaceRect = pending.surface_rect;
    const bool hasDock = sources_by_tag.find(tagCopy) != sources_by_tag.end();
    root_window_origin = [root convertPoint:CGPointZero toView:nil];

    // Synchronous first-frame sheet measurement before presentation so sheets open at exact
    // content height on frame 1 with zero pop/jump and safe-area / Dynamic Island clearance.
    const CGSize containerSize = presenter.view.bounds.size;
    const UIEdgeInsets safe = presenter.view.safeAreaInsets;
    const CGSize maxAvail = CGSizeMake(
        containerSize.width,
        std::max<CGFloat>(44.0, containerSize.height - safe.top - safe.bottom));
    CGSize rawMeasured = surfaceRect.size;
    if (callbacks.measure_sheet_content) {
      const CGSize cbSize = callbacks.measure_sheet_content(activeDestId, maxAvail);
      if (std::isfinite(cbSize.width) && std::isfinite(cbSize.height) && cbSize.height > 0.0) {
        rawMeasured = cbSize;
      }
    } else if (rawMeasured.height <= 0.0) {
      const CGSize fit = [destView sizeThatFits:maxAvail];
      if (std::isfinite(fit.width) && std::isfinite(fit.height) && fit.height > 0.0) {
        rawMeasured = fit;
      }
    }
    const NvAppleSheetFirstFrameMetrics metrics = nv_apple_compute_sheet_first_frame_metrics(
        rawMeasured, containerSize, safe.top, safe.bottom, 44.0, 0.0);
    if (metrics.content_size.width > 0.0 && metrics.content_size.height > 0.0) {
      surfaceRect.size = metrics.content_size;
    }

    NvUiKitDockedSheetViewController *vc = [[NvUiKitDockedSheetViewController alloc] init];
    vc.destinationNodeId = activeDestId;
    vc.destSurfaceRect = surfaceRect;
    vc.measuredDetentHeight = metrics.detent_height;
    vc.usesCustomDetent = (!hasDock && metrics.uses_custom_detent) ? YES : NO;
    vc.modalPresentationStyle = UIModalPresentationPageSheet;
    vc.modalInPresentation = (!hasDock && !pending.dismissible) ? YES : NO;
    if (metrics.content_size.width > 0.0 && metrics.content_size.height > 0.0) {
      vc.preferredContentSize = metrics.content_size;
    }
    if (destView.layer.backgroundColor != nil) [vc syncBackgroundFromLayerColor:destView.layer.backgroundColor];
    else vc.view.backgroundColor = UIColor.systemBackgroundColor;
    vc.hostedView = destView;

    if (UISheetPresentationController *sheet = vc.sheetPresentationController) {
      // `Sheet` draws the pill itself, aligned with the docked bar's: UIKit's would show as a second one.
      sheet.prefersGrabberVisible = NO;
      sheet.prefersEdgeAttachedInCompactHeight = YES;
      sheet.delegate = vc;
      [vc applySheetDetentsAnimated:NO];
    }

    [destView removeFromSuperview];
    destView.autoresizingMask = UIViewAutoresizingNone;
    [vc.view addSubview:destView];

    std::weak_ptr<Impl> weakImpl = shared_from_this();
    NvUiKitDockedSheetTransitionDelegate *delegate = [[NvUiKitDockedSheetTransitionDelegate alloc] init];
    delegate.hostedView = destView;
    delegate.resolveSourceView = ^UIView *_Nullable {
      auto shared = weakImpl.lock();
      if (!shared || !shared->callbacks.resolve_view) return nil;
      const auto it = shared->sources_by_tag.find(tagCopy);
      return it != shared->sources_by_tag.end() ? shared->callbacks.resolve_view(it->second.node_id) : nil;
    };
    delegate.resolveUnscaledSourceWindowFrame = ^CGRect {
      auto shared = weakImpl.lock();
      if (!shared) return CGRectZero;
      const auto it = shared->sources_by_tag.find(tagCopy);
      if (it == shared->sources_by_tag.end() || CGRectIsEmpty(it->second.surface_rect)) return CGRectZero;
      return CGRectOffset(it->second.surface_rect, shared->root_window_origin.x, shared->root_window_origin.y);
    };
    vc.sheetDelegate = delegate;
    vc.transitioningDelegate = delegate;

    if (callbacks.make_press_recognizer) {
      UIGestureRecognizer *rec = callbacks.make_press_recognizer(
          static_cast<float>(surfaceRect.origin.x), static_cast<float>(surfaceRect.origin.y));
      if (rec != nil) {
        [vc.view addGestureRecognizer:rec];
        vc.pressRecognizer = rec;
      }
    }
    __weak NvUiKitDockedSheetViewController *weakVc = vc;
    vc.onHostedOriginChanged = ^(CGPoint ho) {
      if (auto shared = weakImpl.lock()) shared->sync_press_offset(weakVc, ho);
    };

    vc.onOsDismiss = ^(uint32_t nid, BOOL docked) {
      auto shared = weakImpl.lock();
      if (!shared) return;
      shared->clear_presented_state();
      shared->dismissed_by_os_id = nid;
      if (shared->pending.dest_id == nid) shared->pending.dest_id = 0u;
      if (shared->callbacks.on_os_dismiss) shared->callbacks.on_os_dismiss(nid, docked == YES);
      shared->present_pending();
    };

    presented_vc = vc;
    presented_dest_id = activeDestId;
    presented_tag = tagCopy;
    [presenter presentViewController:vc animated:YES completion:nil];
    if (vc.presentingViewController == nil) {
      [destView removeFromSuperview];
      clear_presented_state();
      vc.onOsDismiss = nil;
      if (remaining_retries > 0) schedule_pending_retry(remaining_retries);
    } else {
      pending.dest_id = 0u;
    }
  }
};

static CGRect surface_rect_for_node(const nv::host::SceneReader &scene, uint32_t node_id, uint32_t idx) {
  for (const NvOverlayItem &ov : scene.overlays()) {
    if (ov.node_id == node_id && ov.width > 0.0f && ov.height > 0.0f) return CGRectMake(ov.x, ov.y, ov.width, ov.height);
  }
  const NvLayoutRect *r = scene.rect(idx);
  return r != nullptr ? CGRectMake(r->x, r->y, r->width, r->height) : CGRectZero;
}

static bool overlay_is_dismissible(const nv::host::SceneReader &scene, uint32_t node_id) noexcept {
  if (scene.facts().close_target() == node_id) return true;
  for (const NvOverlayItem &ov : scene.overlays()) {
    if (ov.node_id == node_id) return (ov.flags & NV_OVERLAY_FLAG_LIGHT_DISMISS) != 0u;
  }
  return true;
}

DockedSheetHost::DockedSheetHost() : impl_(std::make_shared<Impl>()) {}
DockedSheetHost::~DockedSheetHost() { clear(); }
void DockedSheetHost::set_callbacks(DockedSheetCallbacks callbacks) { impl_->callbacks = std::move(callbacks); }
bool DockedSheetHost::is_presenting(uint32_t node_id) const noexcept {
  return impl_ != nullptr && node_id != 0u && impl_->presented_dest_id == node_id && impl_->presented_vc != nil;
}
bool DockedSheetHost::has_pending() const noexcept { return impl_ != nullptr && impl_->pending.dest_id != 0u; }
void DockedSheetHost::retry_pending_present() { if (impl_) impl_->present_pending(); }
void DockedSheetHost::clear() {
  if (!impl_) return;
  impl_->pending.dest_id = 0u;
  impl_->dismiss_current(false);
  impl_->dismissed_by_os_id = 0u;
  impl_->sources_by_tag.clear();
}

void DockedSheetHost::prepare_unmount(const nv::host::SceneReader &scene) {
  if (!impl_ || impl_->presented_vc == nil || impl_->presented_dest_id == 0u) return;
  const uint32_t cur = impl_->presented_dest_id;
  bool stillActive = false;
  if (const auto st = scene.find_table(nv::host::Key64{NV_TABLE_SHARED_TRANSITION_KEY})) {
    for (uint32_t row = 0u; row < st->row_count(); ++row) {
      if (st->owner(row).value_or(0u) != cur) continue;
      if (st->bits(row, NV_TABLE_SHARED_TRANSITION_MODE).value_or(1u) == NV_HERO_TRANSITION_MODE_NATIVE &&
          st->bits(row, NV_TABLE_SHARED_TRANSITION_ROLE).value_or(0u) == NV_SHARED_TRANSITION_ROLE_SHEET_DESTINATION &&
          !is_subtree_hidden(scene, nv::host::node_index(cur))) {
        stillActive = true;
        break;
      }
    }
  }
  // Only snapshot when the node is actually being removed (not when switching Native -> CrossPlatform).
  if (!stillActive && !scene.is_live(nv::host::node_index(cur))) {
    [impl_->presented_vc captureDismissSnapshot];
  }
}

void DockedSheetHost::sync(const nv::host::SceneReader &scene, NvPlatformView *root) {
  if (!nv_apple_docked_sheet_spi_available()) return;

  const auto st = scene.find_table(nv::host::Key64{NV_TABLE_SHARED_TRANSITION_KEY});
  if (!st || st->row_count() == 0u) {
    impl_->dismiss_inactive(scene, true);
    return;
  }

  uint32_t activeDestId = 0u;
  uint32_t activeDestIdx = 0u;
  std::string_view activeDestTagView;
  impl_->raw_sources_scratch.clear();

  for (uint32_t row = 0u; row < st->row_count(); ++row) {
    const uint32_t ownerId = st->owner(row).value_or(0u);
    if (ownerId == 0u) continue;
    const uint32_t idx = nv::host::node_index(ownerId);
    if (is_subtree_hidden(scene, idx)) continue;
    if (st->bits(row, NV_TABLE_SHARED_TRANSITION_MODE).value_or(1u) != NV_HERO_TRANSITION_MODE_NATIVE) continue;
    const auto tagSpan = st->str(row, NV_TABLE_SHARED_TRANSITION_TAG);
    const auto tagView = tagSpan ? scene.text(tagSpan->offset, tagSpan->len) : std::nullopt;
    if (!tagView || tagView->empty()) continue;
    const uint32_t role = st->bits(row, NV_TABLE_SHARED_TRANSITION_ROLE).value_or(0u);
    if (role == NV_SHARED_TRANSITION_ROLE_SHEET_DESTINATION) {
      activeDestId = ownerId;
      activeDestIdx = idx;
      activeDestTagView = *tagView;
    } else if (role == NV_SHARED_TRANSITION_ROLE_ELEMENT) {
      impl_->raw_sources_scratch.emplace_back(*tagView, ownerId, surface_rect_for_node(scene, ownerId, idx));
    }
  }

  impl_->sources_by_tag.clear();
  for (const auto &[tagView, nid, srect] : impl_->raw_sources_scratch) {
    if (activeDestId != 0u && is_descendant_of(scene, nv::host::node_index(nid), activeDestId)) continue;
    impl_->sources_by_tag.try_emplace(std::string(tagView), Impl::SourceInfo{nid, srect});
  }

  if (activeDestId == 0u) {
    impl_->dismiss_inactive(scene, false);
    return;
  }
  if (impl_->dismissed_by_os_id == activeDestId) return;

  UIView *destView = impl_->callbacks.resolve_view ? impl_->callbacks.resolve_view(activeDestId) : nil;
  if (destView == nil) return;

  const NvLayoutRect *rectPtr = scene.rect(activeDestIdx);
  const CGRect surfaceRect = rectPtr != nullptr
      ? CGRectMake(rectPtr->x, rectPtr->y, rectPtr->width, rectPtr->height)
      : CGRectZero;
  const bool dismissible = overlay_is_dismissible(scene, activeDestId);

  if (impl_->presented_vc != nil && impl_->presented_dest_id == activeDestId && impl_->presented_tag == activeDestTagView) {
    const bool hasDock = impl_->sources_by_tag.find(impl_->presented_tag) != impl_->sources_by_tag.end();
    impl_->presented_vc.modalInPresentation = (!hasDock && !dismissible) ? YES : NO;
    [impl_->presented_vc syncBackgroundFromLayerColor:destView.layer.backgroundColor];
    bool needsLayout = false;
    if (!CGRectEqualToRect(impl_->presented_vc.destSurfaceRect, surfaceRect)) {
      impl_->presented_vc.destSurfaceRect = surfaceRect;
      UIView *pView = impl_->presented_vc.presentingViewController.view;
      const CGSize pSize = pView != nil ? pView.bounds.size : CGSizeZero;
      const UIEdgeInsets pSafe = pView != nil ? pView.safeAreaInsets : UIEdgeInsetsZero;
      const NvAppleSheetFirstFrameMetrics liveM = nv_apple_compute_sheet_first_frame_metrics(
          surfaceRect.size, pSize, pSafe.top, pSafe.bottom, 44.0, 0.0);
      if (liveM.content_size.width > 0.0 && liveM.content_size.height > 0.0) {
        impl_->presented_vc.preferredContentSize = liveM.content_size;
      }
      const BOOL nextCustom = (!hasDock && liveM.uses_custom_detent) ? YES : NO;
      if (impl_->presented_vc.usesCustomDetent != nextCustom ||
          std::fabs(impl_->presented_vc.measuredDetentHeight - liveM.detent_height) > 0.5) {
        impl_->presented_vc.usesCustomDetent = nextCustom;
        impl_->presented_vc.measuredDetentHeight = liveM.detent_height;
        [impl_->presented_vc applySheetDetentsAnimated:YES];
      }
      needsLayout = true;
    }
    if (destView.superview != impl_->presented_vc.view) {
      [destView removeFromSuperview];
      [impl_->presented_vc.view addSubview:destView];
      needsLayout = true;
    }
    if (needsLayout) {
      [impl_->presented_vc.view setNeedsLayout];
      impl_->sync_press_offset(impl_->presented_vc, destView.frame.origin);
    }
    return;
  }

  impl_->pending.dest_id = activeDestId;
  impl_->pending.tag.assign(activeDestTagView.data(), activeDestTagView.size());
  impl_->pending.surface_rect = surfaceRect;
  impl_->pending.dismissible = dismissible;
  impl_->pending.root = root;
  if (impl_->presented_vc != nil) {
    impl_->dismiss_current(false);
  }
  impl_->present_pending();
}

}  // namespace nv::apple

#else

namespace nv::apple {
struct DockedSheetHost::Impl {};
DockedSheetHost::DockedSheetHost() = default;
DockedSheetHost::~DockedSheetHost() = default;
void DockedSheetHost::set_callbacks(DockedSheetCallbacks) {}
void DockedSheetHost::prepare_unmount(const nv::host::SceneReader &) {}
void DockedSheetHost::sync(const nv::host::SceneReader &, NvPlatformView *) {}
void DockedSheetHost::retry_pending_present() {}
bool DockedSheetHost::has_pending() const noexcept { return false; }
void DockedSheetHost::clear() {}
bool DockedSheetHost::is_presenting(uint32_t) const noexcept { return false; }
}  // namespace nv::apple

#endif
