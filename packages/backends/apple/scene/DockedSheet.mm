#import <nv/apple/docked_sheet.h>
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

static UIView *_Nullable render_dock_snapshot(UIView *src) {
  if (src == nil || CGRectIsEmpty(src.bounds)) return nil;
  const CGFloat prevAlpha = src.alpha;
  src.alpha = 1.0;
  UIGraphicsImageRendererFormat *fmt = [UIGraphicsImageRendererFormat preferredFormat];
  fmt.opaque = NO;
  UIGraphicsImageRenderer *renderer = [[UIGraphicsImageRenderer alloc] initWithSize:src.bounds.size format:fmt];
  UIImage *img = [renderer imageWithActions:^(UIGraphicsImageRendererContext *ctx) {
    [src.layer renderInContext:ctx.CGContext];
  }];
  src.alpha = prevAlpha;
  UIImageView *iv = [[UIImageView alloc] initWithImage:img];
  iv.userInteractionEnabled = NO;
  iv.contentMode = UIViewContentModeCenter;
  return iv;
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
  if (self.hiddenSourceView != nil) {
    self.hiddenSourceView.alpha = 1.0;
    self.hiddenSourceView = nil;
  }
  if (self.dockSnapshot.superview != nil) {
    [self.dockSnapshot removeFromSuperview];
  }
}

- (nullable id<UIViewControllerAnimatedTransitioning>)
    animationControllerForPresentedController:(UIViewController *)presented
                         presentingController:(UIViewController *)presenting
                             sourceController:(UIViewController *)source {
  (void)presenting;
  (void)source;
  if (!nv_apple_docked_sheet_spi_available() || self.resolveSourceView == nil) return nil;
  UIView *src = self.resolveSourceView();
  if (src == nil || src.window == nil || CGRectIsEmpty(src.bounds)) return nil;

  const CGRect resolved = self.resolveUnscaledSourceWindowFrame ? self.resolveUnscaledSourceWindowFrame() : CGRectZero;
  const CGRect sourceFrame = !CGRectIsEmpty(resolved) ? resolved : [src convertRect:src.bounds toView:nil];
  UIView *snapshot = render_dock_snapshot(src);
  self.dockSnapshot = snapshot;
  self.hiddenSourceView = src;
  src.alpha = 0.0;

  UIView *hosted = self.hostedView;
  if (snapshot != nil) {
    snapshot.frame = CGRectMake(0.0, 0.0, sourceFrame.size.width, sourceFrame.size.height);
    snapshot.autoresizingMask = UIViewAutoresizingFlexibleWidth;
    snapshot.alpha = 1.0;
    [presented.view addSubview:snapshot];
  }
  if (hosted != nil) hosted.alpha = 0.0;

  __weak NvUiKitDockedSheetTransitionDelegate *weakSelf = self;
  __weak UIView *weakSnap = snapshot;
  __weak UIView *weakHosted = hosted;
  __weak UIView *weakSrc = src;
  return nv_apple_make_docked_sheet_animator(
      sourceFrame,
      false,
      ^{
        weakSnap.alpha = 0.0;
        weakHosted.alpha = 1.0;
      },
      nil,
      ^(BOOL completed) {
        [weakSnap removeFromSuperview];
        weakHosted.alpha = 1.0;
        if (!completed) {
          weakSrc.alpha = 1.0;
          if (weakSelf.hiddenSourceView == weakSrc) weakSelf.hiddenSourceView = nil;
        }
      });
}

- (nullable id<UIViewControllerAnimatedTransitioning>)
    animationControllerForDismissedController:(UIViewController *)dismissed {
  if (!nv_apple_docked_sheet_spi_available() || self.resolveSourceView == nil) {
    [self restoreHiddenSource];
    return nil;
  }
  UIView *src = self.resolveSourceView();
  if (src == nil || src.window == nil || CGRectIsEmpty(src.bounds)) {
    [self restoreHiddenSource];
    return nil;
  }

  // Use untransformed window-space rect so UIKit's 0.92x recessed `presenter.view` card never
  // causes the dismissal morph to land inset and pop outward on completion.
  const CGRect resolved = self.resolveUnscaledSourceWindowFrame ? self.resolveUnscaledSourceWindowFrame() : CGRectZero;
  const CGRect sourceFrame = !CGRectIsEmpty(resolved) ? resolved : [src convertRect:src.bounds toView:nil];
  UIView *snapshot = render_dock_snapshot(src) ?: self.dockSnapshot;
  self.dockSnapshot = snapshot;
  UIView *fading = self.dismissSnapshot ?: self.hostedView;
  if (snapshot != nil) {
    snapshot.alpha = 0.0;
    snapshot.frame = CGRectMake(0.0, 0.0, dismissed.view.bounds.size.width, sourceFrame.size.height);
    snapshot.autoresizingMask = UIViewAutoresizingFlexibleWidth;
    [dismissed.view addSubview:snapshot];
  }

  __weak NvUiKitDockedSheetTransitionDelegate *weakSelf = self;
  __weak UIView *weakSnap = snapshot;
  __weak UIView *weakFading = fading;
  __weak UIView *weakSrc = src;
  return nv_apple_make_docked_sheet_animator(
      sourceFrame,
      true,
      ^{
        weakFading.alpha = 0.0;
        weakSnap.alpha = 1.0;
      },
      nil,
      ^(BOOL completed) {
        [weakSnap removeFromSuperview];
        if (completed) {
          weakSrc.alpha = 1.0;
          if (weakSelf.hiddenSourceView == weakSrc) weakSelf.hiddenSourceView = nil;
          weakFading.alpha = 1.0;
        } else {
          weakFading.alpha = 1.0;
          weakSrc.alpha = 0.0;
        }
      });
}

@end

@interface NvUiKitDockedSheetViewController : UIViewController <UISheetPresentationControllerDelegate>
@property (nonatomic, assign) uint32_t destinationNodeId;
@property (nonatomic, assign) BOOL closingFromRust;
@property (nonatomic, assign) CGRect destSurfaceRect;
@property (nonatomic, weak, nullable) UIView *hostedView;
@property (nonatomic, strong, nullable) UIView *dismissSnapshot;
@property (nonatomic, strong, nullable) NvUiKitDockedSheetTransitionDelegate *sheetDelegate;
@property (nonatomic, strong, nullable) UIGestureRecognizer *pressRecognizer;
@property (nonatomic, copy, nullable) void (^onHostedOriginChanged)(CGPoint origin);
@property (nonatomic, copy, nullable) void (^onOsDismiss)(uint32_t nodeId, BOOL docked);
- (void)captureDismissSnapshot;
- (void)clearDismissSnapshot;
- (void)syncBackgroundFromLayerColor:(nullable CGColorRef)cg;
@end

@implementation NvUiKitDockedSheetViewController {
  CGColorRef _lastBgColor;
}

- (void)dealloc {
  if (_lastBgColor != nil) CGColorRelease(_lastBgColor);
}

- (void)syncBackgroundFromLayerColor:(nullable CGColorRef)cg {
  if (cg == nil) return;
  if (_lastBgColor != nil && CGColorEqualToColor(_lastBgColor, cg)) return;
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

- (void)viewDidLoad {
  [super viewDidLoad];
  self.view.clipsToBounds = YES;
}

- (void)viewDidLayoutSubviews {
  [super viewDidLayoutSubviews];
  UIView *hosted = self.hostedView;
  if (hosted != nil && hosted.superview == self.view) {
    const CGRect bounds = self.view.bounds;
    const CGFloat rawW = self.destSurfaceRect.size.width > 0.0 ? self.destSurfaceRect.size.width : bounds.size.width;
    const CGFloat rawH = self.destSurfaceRect.size.height > 0.0 ? self.destSurfaceRect.size.height : bounds.size.height;
    const CGFloat dw = MIN(rawW, bounds.size.width);
    const CGFloat dh = MIN(rawH, bounds.size.height);
    const CGFloat hx = bounds.size.width > dw ? (bounds.size.width - dw) * 0.5 : 0.0;
    const CGRect target = CGRectMake(hx, 0.0, dw, dh);
    if (!CGRectEqualToRect(hosted.frame, target)) hosted.frame = target;
    if (self.onHostedOriginChanged != nil) self.onHostedOriginChanged(target.origin);
  }
}

- (void)_notifyOsDismissIfNeeded {
  if (self.closingFromRust || self.onOsDismiss == nil || self.destinationNodeId == 0u) return;
  UIView *dockSrc = self.sheetDelegate.resolveSourceView ? self.sheetDelegate.resolveSourceView() : nil;
  [self.sheetDelegate restoreHiddenSource];
  if (dockSrc != nil) {
    UIAccessibilityPostNotification(UIAccessibilityScreenChangedNotification, dockSrc);
  }
  const uint32_t nid = self.destinationNodeId;
  void (^cb)(uint32_t, BOOL) = self.onOsDismiss;
  self.onOsDismiss = nil;
  cb(nid, dockSrc != nil);
}

- (void)viewDidAppear:(BOOL)animated {
  [super viewDidAppear:animated];
  UIAccessibilityPostNotification(UIAccessibilityScreenChangedNotification, self.hostedView ?: self.view);
}

- (void)viewWillDisappear:(BOOL)animated {
  [super viewWillDisappear:animated];
  if (self.isBeingDismissed) [self.view endEditing:YES];
}

- (void)viewDidDisappear:(BOOL)animated {
  [super viewDidDisappear:animated];
  [self clearDismissSnapshot];
  if (self.isBeingDismissed || self.presentingViewController == nil) [self _notifyOsDismissIfNeeded];
}

- (void)presentationControllerDidDismiss:(UIPresentationController *)presentationController {
  (void)presentationController;
  [self _notifyOsDismissIfNeeded];
}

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

  void dismiss_current(bool animated) {
    if (presented_vc == nil) return;
    NvUiKitDockedSheetViewController *vc = presented_vc;
    presented_vc = nil;
    presented_dest_id = 0u;
    presented_tag.clear();
    vc.closingFromRust = YES;
    vc.onOsDismiss = nil;
    [vc.view endEditing:YES];
    if (!animated) [vc clearDismissSnapshot];
    if (vc.pressRecognizer != nil) {
      [vc.view removeGestureRecognizer:vc.pressRecognizer];
      vc.pressRecognizer = nil;
    }
    if (vc.presentingViewController != nil) {
      std::weak_ptr<Impl> weakSelf = shared_from_this();
      [vc dismissViewControllerAnimated:animated completion:^{
        [vc clearDismissSnapshot];
        [vc.sheetDelegate restoreHiddenSource];
        if (auto shared = weakSelf.lock()) shared->present_pending();
      }];
    } else {
      [vc clearDismissSnapshot];
      [vc.sheetDelegate restoreHiddenSource];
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
    const CGRect surfaceRect = pending.surface_rect;
    const bool hasDock = sources_by_tag.find(tagCopy) != sources_by_tag.end();
    root_window_origin = [root convertPoint:CGPointZero toView:nil];

    NvUiKitDockedSheetViewController *vc = [[NvUiKitDockedSheetViewController alloc] init];
    vc.destinationNodeId = activeDestId;
    vc.destSurfaceRect = surfaceRect;
    vc.modalPresentationStyle = UIModalPresentationPageSheet;
    vc.modalInPresentation = (!hasDock && !pending.dismissible) ? YES : NO;
    if (destView.layer.backgroundColor != nil) [vc syncBackgroundFromLayerColor:destView.layer.backgroundColor];
    else vc.view.backgroundColor = UIColor.systemBackgroundColor;
    vc.hostedView = destView;

    if (UISheetPresentationController *sheet = vc.sheetPresentationController) {
      sheet.prefersGrabberVisible = YES;
      sheet.prefersEdgeAttachedInCompactHeight = YES;
      sheet.detents = @[UISheetPresentationControllerDetent.largeDetent];
      sheet.delegate = vc;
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
      auto shared = weakImpl.lock();
      NvUiKitDockedSheetViewController *strongVc = weakVc;
      if (!shared || strongVc == nil || strongVc.pressRecognizer == nil ||
          !shared->callbacks.update_press_recognizer_offset) {
        return;
      }
      const CGRect sr = strongVc.destSurfaceRect;
      shared->callbacks.update_press_recognizer_offset(
          strongVc.pressRecognizer,
          static_cast<float>(sr.origin.x - ho.x),
          static_cast<float>(sr.origin.y - ho.y));
    };

    vc.onOsDismiss = ^(uint32_t nid, BOOL docked) {
      auto shared = weakImpl.lock();
      if (!shared) return;
      shared->presented_vc = nil;
      shared->presented_dest_id = 0u;
      shared->presented_tag.clear();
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
      // UIKit refused presentation (e.g. concurrent transition): revert cleanly and retry pending.
      [destView removeFromSuperview];
      presented_vc = nil;
      presented_dest_id = 0u;
      presented_tag.clear();
      vc.onOsDismiss = nil;
      if (remaining_retries > 0) schedule_pending_retry(remaining_retries);
    } else {
      pending.dest_id = 0u;
    }
  }
};

static CGRect surface_rect_for_node(const nv::host::SceneReader &scene, uint32_t node_id, uint32_t idx) {
  for (const NvOverlayItem &ov : scene.overlays()) {
    if (ov.node_id == node_id && ov.width > 0.0f && ov.height > 0.0f) {
      return CGRectMake(ov.x, ov.y, ov.width, ov.height);
    }
  }
  const NvLayoutRect *r = scene.rect(idx);
  return r != nullptr ? CGRectMake(r->x, r->y, r->width, r->height) : CGRectZero;
}

static bool overlay_is_dismissible(const nv::host::SceneReader &scene, uint32_t node_id) noexcept {
  if (scene.facts().close_target() == node_id) return true;
  for (const NvOverlayItem &ov : scene.overlays()) {
    if (ov.node_id == node_id) {
      return (ov.flags & NV_OVERLAY_FLAG_LIGHT_DISMISS) != 0u;
    }
  }
  return true;
}

DockedSheetHost::DockedSheetHost() : impl_(std::make_shared<Impl>()) {}
DockedSheetHost::~DockedSheetHost() { clear(); }

void DockedSheetHost::set_callbacks(DockedSheetCallbacks callbacks) {
  impl_->callbacks = std::move(callbacks);
}

bool DockedSheetHost::is_presenting(uint32_t node_id) const noexcept {
  return impl_ != nullptr && node_id != 0u && impl_->presented_dest_id == node_id && impl_->presented_vc != nil;
}

bool DockedSheetHost::has_pending() const noexcept {
  return impl_ != nullptr && impl_->pending.dest_id != 0u;
}

void DockedSheetHost::retry_pending_present() {
  if (impl_) impl_->present_pending();
}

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
    const uint32_t prevId = impl_->presented_dest_id;
    impl_->pending.dest_id = 0u;
    impl_->dismissed_by_os_id = 0u;
    impl_->sources_by_tag.clear();
    const bool nodeStillLive = prevId != 0u && scene.is_live(nv::host::node_index(prevId));
    impl_->dismiss_current(!nodeStillLive);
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
    const uint32_t prevId = impl_->presented_dest_id;
    impl_->pending.dest_id = 0u;
    impl_->dismissed_by_os_id = 0u;
    const bool nodeStillLive = prevId != 0u && scene.is_live(nv::host::node_index(prevId));
    impl_->dismiss_current(!nodeStillLive);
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
      needsLayout = true;
    }
    if (destView.superview != impl_->presented_vc.view) {
      [destView removeFromSuperview];
      [impl_->presented_vc.view addSubview:destView];
      needsLayout = true;
    }
    if (needsLayout) {
      [impl_->presented_vc.view setNeedsLayout];
      if (impl_->presented_vc.pressRecognizer != nil && impl_->callbacks.update_press_recognizer_offset) {
        const CGPoint ho = destView.frame.origin;
        impl_->callbacks.update_press_recognizer_offset(
            impl_->presented_vc.pressRecognizer,
            static_cast<float>(surfaceRect.origin.x - ho.x),
            static_cast<float>(surfaceRect.origin.y - ho.y));
      }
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
