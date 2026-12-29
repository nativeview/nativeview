#import <nv/apple/zoom_transition.h>
#import "SharedTransitionUtil.h"

#include <nv/generated/nv_tables.generated.h>

#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>
#include <vector>

#if TARGET_OS_IOS && !TARGET_OS_WATCH

#import <QuartzCore/QuartzCore.h>

using nv::apple::detail::find_presenting_vc;
using nv::apple::detail::is_descendant_of;
using nv::apple::detail::is_subtree_hidden;

static NvAppleOverlayContainerView *_Nullable find_overlay_container(UIView *_Nullable root) {
  if (root == nil) return nil;
  for (UIView *sub in root.subviews) {
    if ([sub isKindOfClass:[NvAppleOverlayContainerView class]]) {
      return (NvAppleOverlayContainerView *)sub;
    }
  }
  return nil;
}

@interface NvUiKitZoomViewController : UIViewController <UIAdaptivePresentationControllerDelegate>
@property (nonatomic, assign) uint32_t destinationNodeId;
@property (nonatomic, assign) BOOL closingFromRust;
@property (nonatomic, assign) BOOL hasModalOverlay;
@property (nonatomic, assign) BOOL dismissAttemptNotified;
@property (nonatomic, assign) CFTimeInterval lastDismissAttemptTime;
@property (nonatomic, assign) CGRect destSurfaceRect;
@property (nonatomic, weak, nullable) UIView *hostedView;
@property (nonatomic, strong, nullable) UIGestureRecognizer *pressRecognizer;
@property (nonatomic, copy, nullable) void (^onHostedOriginChanged)(CGPoint origin);
@property (nonatomic, copy, nullable) void (^onOsDismiss)(uint32_t nodeId);
@property (nonatomic, copy, nullable) void (^onDismissAttempt)(uint32_t nodeId);
- (void)notifyDismissAttemptIfNeeded;
@end

@implementation NvUiKitZoomViewController

- (void)notifyDismissAttemptIfNeeded {
  if (self.closingFromRust || !self.modalInPresentation || self.destinationNodeId == 0u ||
      self.onDismissAttempt == nil) {
    return;
  }
  const CFTimeInterval now = CACurrentMediaTime();
  if (self.dismissAttemptNotified && (self.hasModalOverlay || (now - self.lastDismissAttemptTime) <= 0.6)) {
    return;
  }
  self.dismissAttemptNotified = YES;
  self.lastDismissAttemptTime = now;
  __weak NvUiKitZoomViewController *weakSelf = self;
  dispatch_async(dispatch_get_main_queue(), ^{
    NvUiKitZoomViewController *strongSelf = weakSelf;
    if (strongSelf == nil || strongSelf.closingFromRust || !strongSelf.modalInPresentation) return;
    void (^cb)(uint32_t) = strongSelf.onDismissAttempt;
    const uint32_t nid = strongSelf.destinationNodeId;
    if (cb != nil && nid != 0u) cb(nid);
  });
}

- (BOOL)presentationControllerShouldDismiss:(UIPresentationController *)presentationController {
  (void)presentationController;
  return !self.modalInPresentation && !self.closingFromRust;
}

- (void)presentationControllerDidAttemptToDismiss:(UIPresentationController *)presentationController {
  (void)presentationController;
  [self notifyDismissAttemptIfNeeded];
}

- (void)viewDidLayoutSubviews {
  [super viewDidLayoutSubviews];
  UIView *hosted = self.hostedView;
  if (hosted != nil && hosted.superview == self.view) {
    const CGRect safe = self.view.safeAreaLayoutGuide.layoutFrame;
    const CGFloat dw = self.destSurfaceRect.size.width > 0.0 ? self.destSurfaceRect.size.width : safe.size.width;
    const CGFloat dh = self.destSurfaceRect.size.height > 0.0 ? self.destSurfaceRect.size.height : safe.size.height;
    const CGFloat hx = safe.origin.x + (safe.size.width > dw ? (safe.size.width - dw) * 0.5 : 0.0);
    const CGFloat hy = safe.origin.y + (dh + 16.0 < safe.size.height ? 12.0 : 0.0);
    const CGRect target = CGRectMake(hx, hy, dw, dh);
    if (!CGRectEqualToRect(hosted.frame, target)) hosted.frame = target;
    if (self.onHostedOriginChanged != nil) self.onHostedOriginChanged(target.origin);
  }
  for (UIView *sub in self.view.subviews) {
    if ([sub isKindOfClass:[NvAppleOverlayContainerView class]]) {
      if (!CGRectEqualToRect(sub.frame, self.view.bounds)) sub.frame = self.view.bounds;
      [self.view bringSubviewToFront:sub];
    }
  }
}

- (void)viewDidDisappear:(BOOL)animated {
  [super viewDidDisappear:animated];
  if (!self.closingFromRust && (self.isBeingDismissed || self.presentingViewController == nil)) {
    const uint32_t nid = self.destinationNodeId;
    void (^cb)(uint32_t) = self.onOsDismiss;
    self.onOsDismiss = nil;
    if (cb != nil && nid != 0u) cb(nid);
  }
}

@end

namespace nv::apple {

struct ZoomTransitionHost::Impl : std::enable_shared_from_this<Impl> {
  struct PendingPresent {
    uint32_t dest_id = 0u;
    std::string tag;
    CGRect surface_rect = CGRectZero;
    bool prevent_dismiss = false;
    bool has_modal = false;
    __weak NvPlatformView *root = nil;
  };

  ZoomTransitionCallbacks callbacks;
  NvUiKitZoomViewController *presented_vc = nil;
  uint32_t presented_dest_id = 0u;
  uint32_t dismissed_by_os_id = 0u;
  std::string presented_tag;
  bool retry_scheduled = false;
  bool last_has_modal = false;
  PendingPresent pending;
  __weak NvAppleOverlayContainerView *hoisted_overlay = nil;
  __weak UIView *original_overlay_superview = nil;
  std::unordered_map<std::string, uint32_t> source_ids_by_tag;

  void restore_hoisted_overlay() {
    NvAppleOverlayContainerView *ov = hoisted_overlay;
    UIView *orig = original_overlay_superview;
    hoisted_overlay = nil;
    original_overlay_superview = nil;
    if (presented_vc != nil) {
      presented_vc.hasModalOverlay = NO;
      if (presented_vc.hostedView != nil) {
        presented_vc.hostedView.userInteractionEnabled = YES;
        presented_vc.hostedView.accessibilityElementsHidden = NO;
      }
    }
    if (ov != nil) {
      ov.nvExternalHost = nil;
      if (orig != nil && ov.superview != orig) {
        ov.frame = orig.bounds;
        [orig addSubview:ov];
        [orig bringSubviewToFront:ov];
      }
    }
  }

  void sync_modal_hoist(bool hasModal, UIView *root) {
    if (presented_vc == nil || !hasModal) {
      restore_hoisted_overlay();
      return;
    }
    presented_vc.hasModalOverlay = YES;
    NvAppleOverlayContainerView *ov = hoisted_overlay ?: find_overlay_container(root);
    if (ov == nil) return;
    ov.nvExternalHost = presented_vc.view;
    if (ov.superview != presented_vc.view) {
      if (original_overlay_superview == nil) original_overlay_superview = ov.superview ?: root;
      hoisted_overlay = ov;
      ov.frame = presented_vc.view.bounds;
      [presented_vc.view addSubview:ov];
    }
    [presented_vc.view bringSubviewToFront:ov];
    if (presented_vc.hostedView != nil) {
      presented_vc.hostedView.userInteractionEnabled = NO;
      presented_vc.hostedView.accessibilityElementsHidden = YES;
    }
  }

  void clear_presented_state() {
    presented_vc = nil;
    presented_dest_id = 0u;
    presented_tag.clear();
  }

  void dismiss_current(bool animated) {
    restore_hoisted_overlay();
    if (presented_vc == nil) return;
    NvUiKitZoomViewController *vc = presented_vc;
    clear_presented_state();
    vc.closingFromRust = YES;
    vc.onOsDismiss = nil;
    vc.onDismissAttempt = nil;
    if (vc.presentationController.delegate == vc) vc.presentationController.delegate = nil;
    if (vc.pressRecognizer != nil) {
      nv_apple_remove_top_layer_press(vc.pressRecognizer);
      vc.pressRecognizer = nil;
    }
    if (vc.presentingViewController != nil) {
      std::weak_ptr<Impl> weakSelf = shared_from_this();
      [vc dismissViewControllerAnimated:animated completion:^{
        if (auto shared = weakSelf.lock()) shared->present_pending();
      }];
    }
  }

  void schedule_pending_retry(int attempts) {
    if (retry_scheduled || attempts <= 0) return;
    retry_scheduled = true;
    std::weak_ptr<Impl> weakSelf = shared_from_this();
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 50 * static_cast<int64_t>(NSEC_PER_MSEC)),
                   dispatch_get_main_queue(), ^{
      auto shared = weakSelf.lock();
      if (!shared) return;
      shared->retry_scheduled = false;
      if (shared->pending.dest_id == 0u || shared->presented_vc != nil) return;
      shared->present_pending(attempts - 1);
    });
  }

  void present_pending(int remaining_retries = 20) {
    if (@available(iOS 18.0, *)) {
      if (pending.dest_id == 0u || presented_vc != nil) return;
      if (dismissed_by_os_id == pending.dest_id && !pending.prevent_dismiss) return;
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
      const bool preventDismiss = pending.prevent_dismiss;
      const bool hasModal = pending.has_modal;

      NvUiKitZoomViewController *vc = [[NvUiKitZoomViewController alloc] init];
      vc.destinationNodeId = activeDestId;
      vc.destSurfaceRect = surfaceRect;
      vc.modalPresentationStyle = UIModalPresentationFullScreen;
      vc.view.backgroundColor = root.window.backgroundColor ?: UIColor.systemBackgroundColor;
      vc.hostedView = destView;

      UIView *origDestSuper = destView.superview;
      const CGRect origDestFrame = destView.frame;
      [destView removeFromSuperview];
      destView.autoresizingMask = UIViewAutoresizingNone;
      [vc.view addSubview:destView];

      std::weak_ptr<Impl> weakImpl = shared_from_this();
      if (callbacks.make_press_recognizer) {
        UIGestureRecognizer *rec = callbacks.make_press_recognizer(
            static_cast<float>(surfaceRect.origin.x), static_cast<float>(surfaceRect.origin.y));
        if (rec != nil) {
          [vc.view addGestureRecognizer:rec];
          vc.pressRecognizer = rec;
        }
      }
      vc.modalInPresentation = preventDismiss;
      vc.hasModalOverlay = hasModal;
      __weak NvUiKitZoomViewController *weakVc = vc;
      vc.onDismissAttempt = ^(uint32_t nid) {
        auto shared = weakImpl.lock();
        NvUiKitZoomViewController *strongVc = weakVc;
        if (!shared || strongVc == nil || shared->presented_vc != strongVc || shared->presented_dest_id != nid) return;
        if (shared->callbacks.on_os_dismiss) shared->callbacks.on_os_dismiss(nid);
      };
      vc.onHostedOriginChanged = ^(CGPoint ho) {
        auto shared = weakImpl.lock();
        NvUiKitZoomViewController *strongVc = weakVc;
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

      UIZoomTransitionOptions *opts = [[UIZoomTransitionOptions alloc] init];
      opts.interactiveDismissShouldBegin = ^BOOL(UIZoomTransitionInteractionContext *ctx) {
        (void)ctx;
        NvUiKitZoomViewController *presented = weakVc;
        if (presented == nil || presented.closingFromRust) return NO;
        if (presented.modalInPresentation) {
          [presented notifyDismissAttemptIfNeeded];
          return NO;
        }
        return YES;
      };
      vc.preferredTransition = [UIViewControllerTransition
          zoomWithOptions:opts
          sourceViewProvider:^UIView *_Nullable(UIZoomTransitionSourceViewProviderContext *ctx) {
            (void)ctx;
            auto shared = weakImpl.lock();
            if (!shared || !shared->callbacks.resolve_view) return nil;
            const auto it = shared->source_ids_by_tag.find(tagCopy);
            return it != shared->source_ids_by_tag.end() ? shared->callbacks.resolve_view(it->second) : nil;
          }];
      if (vc.presentationController != nil && vc.presentationController.delegate == nil) {
        vc.presentationController.delegate = vc;
      }

      vc.onOsDismiss = ^(uint32_t nid) {
        auto shared = weakImpl.lock();
        if (!shared) return;
        shared->restore_hoisted_overlay();
        shared->clear_presented_state();
        shared->dismissed_by_os_id = nid;
        if (shared->pending.dest_id == nid) shared->pending.dest_id = 0u;
        if (shared->callbacks.on_os_dismiss) shared->callbacks.on_os_dismiss(nid);
        shared->present_pending();
      };

      presented_vc = vc;
      presented_dest_id = activeDestId;
      presented_tag = tagCopy;
      [presenter presentViewController:vc animated:YES completion:nil];
      if (vc.presentingViewController == nil) {
        [destView removeFromSuperview];
        if (origDestSuper != nil && destView.superview == nil) {
          destView.frame = origDestFrame;
          [origDestSuper addSubview:destView];
        }
        clear_presented_state();
        vc.onOsDismiss = nil;
        vc.onDismissAttempt = nil;
        if (vc.presentationController.delegate == vc) vc.presentationController.delegate = nil;
        if (vc.pressRecognizer != nil) {
          nv_apple_remove_top_layer_press(vc.pressRecognizer);
          vc.pressRecognizer = nil;
        }
        if (remaining_retries > 0) schedule_pending_retry(remaining_retries);
      } else {
        pending.dest_id = 0u;
        sync_modal_hoist(hasModal, root);
      }
    }
  }
};

ZoomTransitionHost::ZoomTransitionHost() : impl_(std::make_shared<Impl>()) {}
ZoomTransitionHost::~ZoomTransitionHost() { clear(); }

void ZoomTransitionHost::set_callbacks(ZoomTransitionCallbacks callbacks) {
  impl_->callbacks = std::move(callbacks);
}

bool ZoomTransitionHost::is_presenting(uint32_t node_id) const noexcept {
  return impl_ != nullptr && node_id != 0u && impl_->presented_dest_id == node_id && impl_->presented_vc != nil;
}

void ZoomTransitionHost::clear() {
  if (!impl_) return;
  impl_->pending.dest_id = 0u;
  impl_->dismiss_current(false);
  impl_->dismissed_by_os_id = 0u;
  impl_->last_has_modal = false;
  impl_->source_ids_by_tag.clear();
}

void ZoomTransitionHost::sync(const nv::host::SceneReader &scene, NvPlatformView *root) {
  if (@available(iOS 18.0, *)) {
    const auto st = scene.find_table(nv::host::Key64{NV_TABLE_SHARED_TRANSITION_KEY});
    if (!st || st->row_count() == 0u) {
      impl_->pending.dest_id = 0u;
      impl_->dismissed_by_os_id = 0u;
      impl_->last_has_modal = false;
      impl_->source_ids_by_tag.clear();
      impl_->dismiss_current(true);
      return;
    }

    uint32_t activeDestId = 0u;
    uint32_t activeDestIdx = 0u;
    bool preventDismiss = false;
    std::string activeDestTag;
    std::vector<std::pair<std::string, uint32_t>> rawSources;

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
      if (role == NV_SHARED_TRANSITION_ROLE_ZOOM_DESTINATION) {
        activeDestId = ownerId;
        activeDestIdx = idx;
        preventDismiss = st->bits(row, NV_TABLE_SHARED_TRANSITION_PREVENT_DISMISS).value_or(0u) != 0u;
        activeDestTag.assign(tagView->data(), tagView->size());
      } else if (role == NV_SHARED_TRANSITION_ROLE_ELEMENT) {
        rawSources.emplace_back(std::string(tagView->data(), tagView->size()), ownerId);
      }
    }

    impl_->source_ids_by_tag.clear();
    for (const auto &[tag, nid] : rawSources) {
      if (activeDestId != 0u && is_descendant_of(scene, nv::host::node_index(nid), activeDestId)) continue;
      impl_->source_ids_by_tag.try_emplace(tag, nid);
    }

    if (activeDestId == 0u || impl_->source_ids_by_tag.find(activeDestTag) == impl_->source_ids_by_tag.end()) {
      impl_->pending.dest_id = 0u;
      impl_->dismissed_by_os_id = 0u;
      impl_->last_has_modal = false;
      impl_->dismiss_current(true);
      return;
    }
    if (impl_->dismissed_by_os_id == activeDestId) {
      if (!preventDismiss) return;
      impl_->dismissed_by_os_id = 0u;
    }

    UIView *destView = impl_->callbacks.resolve_view ? impl_->callbacks.resolve_view(activeDestId) : nil;
    if (destView == nil) return;

    const NvLayoutRect *rectPtr = scene.rect(activeDestIdx);
    const CGRect surfaceRect = rectPtr != nullptr
        ? CGRectMake(rectPtr->x, rectPtr->y, rectPtr->width, rectPtr->height)
        : CGRectZero;
    const bool hasModal = scene.facts().topmost_modal() != 0u;

    if (impl_->presented_vc != nil && impl_->presented_dest_id == activeDestId && impl_->presented_tag == activeDestTag) {
      const bool modalClosed = impl_->last_has_modal && !hasModal;
      const bool guardChanged = static_cast<bool>(impl_->presented_vc.modalInPresentation) != preventDismiss;
      const bool inlineCooldownElapsed =
          !hasModal && impl_->presented_vc.dismissAttemptNotified &&
          (CACurrentMediaTime() - impl_->presented_vc.lastDismissAttemptTime) > 0.6;
      if (modalClosed || guardChanged || inlineCooldownElapsed) {
        impl_->presented_vc.dismissAttemptNotified = NO;
      }
      impl_->last_has_modal = hasModal;
      impl_->presented_vc.hasModalOverlay = hasModal;
      impl_->presented_vc.modalInPresentation = preventDismiss;
      impl_->presented_vc.destSurfaceRect = surfaceRect;
      if (destView.superview != impl_->presented_vc.view) {
        [destView removeFromSuperview];
        [impl_->presented_vc.view addSubview:destView];
      }
      [impl_->presented_vc.view setNeedsLayout];
      impl_->sync_modal_hoist(hasModal, root);
      if (impl_->presented_vc.pressRecognizer != nil && impl_->callbacks.update_press_recognizer_offset) {
        const CGPoint ho = destView.frame.origin;
        impl_->callbacks.update_press_recognizer_offset(
            impl_->presented_vc.pressRecognizer,
            static_cast<float>(surfaceRect.origin.x - ho.x),
            static_cast<float>(surfaceRect.origin.y - ho.y));
      }
      return;
    }

    impl_->last_has_modal = hasModal;
    impl_->pending.dest_id = activeDestId;
    impl_->pending.tag = activeDestTag;
    impl_->pending.surface_rect = surfaceRect;
    impl_->pending.prevent_dismiss = preventDismiss;
    impl_->pending.has_modal = hasModal;
    impl_->pending.root = root;
    if (impl_->presented_vc != nil) {
      impl_->dismiss_current(false);
    }
    impl_->present_pending();
  } else {
    (void)scene;
    (void)root;
  }
}

}  // namespace nv::apple

#else

namespace nv::apple {
struct ZoomTransitionHost::Impl {};
ZoomTransitionHost::ZoomTransitionHost() = default;
ZoomTransitionHost::~ZoomTransitionHost() = default;
void ZoomTransitionHost::set_callbacks(ZoomTransitionCallbacks) {}
void ZoomTransitionHost::sync(const nv::host::SceneReader &, NvPlatformView *) {}
void ZoomTransitionHost::clear() {}
bool ZoomTransitionHost::is_presenting(uint32_t) const noexcept { return false; }
}  // namespace nv::apple

#endif
