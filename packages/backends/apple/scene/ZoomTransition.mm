#import <nv/apple/zoom_transition.h>

#include <nv/generated/nv_tables.generated.h>

#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>
#include <vector>

#if !TARGET_OS_OSX && !TARGET_OS_TV

namespace {

UIViewController *_Nullable find_presenting_vc(UIView *_Nullable view) {
  UIResponder *r = view;
  while (r != nil) {
    if ([r isKindOfClass:[UIViewController class]]) {
      UIViewController *vc = (UIViewController *)r;
      while (vc.presentedViewController != nil && !vc.presentedViewController.isBeingDismissed) {
        vc = vc.presentedViewController;
      }
      return vc;
    }
    r = r.nextResponder;
  }
  return nil;
}

bool is_subtree_hidden(const nv::host::SceneReader &scene, uint32_t startIdx) noexcept {
  uint32_t idx = startIdx;
  const uint32_t cap = scene.node_capacity();
  for (uint32_t hop = 0u; hop <= cap; ++hop) {
    if (!scene.is_live(idx) || scene.box_kind(idx) == NV_BOX_KIND_NONE) return true;
    const NvNodeRow *row = scene.row(idx);
    if (row == nullptr || row->parent == 0u) break;
    const uint32_t pIdx = nv::host::node_index(row->parent);
    if (pIdx == idx || pIdx >= cap) break;
    idx = pIdx;
  }
  return false;
}

bool is_descendant_of(const nv::host::SceneReader &scene, uint32_t startIdx, uint32_t ancestorId) noexcept {
  uint32_t idx = startIdx;
  const uint32_t cap = scene.node_capacity();
  for (uint32_t hop = 0u; hop <= cap; ++hop) {
    const NvNodeRow *row = scene.is_live(idx) ? scene.row(idx) : nullptr;
    if (row == nullptr) return false;
    if (nv::host::make_node_id(idx, row->generation) == ancestorId) return true;
    if (row->parent == 0u) break;
    const uint32_t pIdx = nv::host::node_index(row->parent);
    if (pIdx == idx || pIdx >= cap) break;
    idx = pIdx;
  }
  return false;
}

}  // namespace

@interface NvUiKitZoomViewController : UIViewController
@property (nonatomic, assign) uint32_t destinationNodeId;
@property (nonatomic, assign) BOOL closingFromRust;
@property (nonatomic, assign) CGRect destSurfaceRect;
@property (nonatomic, weak, nullable) UIView *hostedView;
@property (nonatomic, strong, nullable) UIGestureRecognizer *pressRecognizer;
@property (nonatomic, copy, nullable) void (^onHostedOriginChanged)(CGPoint origin);
@property (nonatomic, copy, nullable) void (^onOsDismiss)(uint32_t nodeId);
@end

@implementation NvUiKitZoomViewController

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

struct ZoomTransitionHost::Impl {
  ZoomTransitionCallbacks callbacks;
  NvUiKitZoomViewController *presented_vc = nil;
  uint32_t presented_dest_id = 0u;
  uint32_t dismissed_by_os_id = 0u;
  std::string presented_tag;
  std::unordered_map<std::string, uint32_t> source_ids_by_tag;

  void dismiss_current(bool animated) {
    if (presented_vc == nil) return;
    NvUiKitZoomViewController *vc = presented_vc;
    presented_vc = nil;
    presented_dest_id = 0u;
    presented_tag.clear();
    vc.closingFromRust = YES;
    vc.onOsDismiss = nil;
    if (vc.pressRecognizer != nil) {
      [vc.view removeGestureRecognizer:vc.pressRecognizer];
      vc.pressRecognizer = nil;
    }
    if (vc.presentingViewController != nil) {
      [vc dismissViewControllerAnimated:animated completion:nil];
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
  impl_->dismiss_current(false);
  impl_->dismissed_by_os_id = 0u;
  impl_->source_ids_by_tag.clear();
}

void ZoomTransitionHost::sync(const nv::host::SceneReader &scene, NvPlatformView *root) {
  if (@available(iOS 18.0, *)) {
    const auto st = scene.find_table(nv::host::Key64{NV_TABLE_SHARED_TRANSITION_KEY});
    if (!st || st->row_count() == 0u) {
      impl_->dismissed_by_os_id = 0u;
      impl_->source_ids_by_tag.clear();
      impl_->dismiss_current(true);
      return;
    }

    uint32_t activeDestId = 0u;
    uint32_t activeDestIdx = 0u;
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
      impl_->dismissed_by_os_id = 0u;
      impl_->dismiss_current(true);
      return;
    }
    if (impl_->dismissed_by_os_id == activeDestId) return;

    UIView *destView = impl_->callbacks.resolve_view ? impl_->callbacks.resolve_view(activeDestId) : nil;
    if (destView == nil) return;

    const NvLayoutRect *rectPtr = scene.rect(activeDestIdx);
    const CGRect surfaceRect = rectPtr != nullptr
        ? CGRectMake(rectPtr->x, rectPtr->y, rectPtr->width, rectPtr->height)
        : CGRectZero;

    if (impl_->presented_vc != nil && impl_->presented_dest_id == activeDestId && impl_->presented_tag == activeDestTag) {
      impl_->presented_vc.destSurfaceRect = surfaceRect;
      if (destView.superview != impl_->presented_vc.view) {
        [destView removeFromSuperview];
        [impl_->presented_vc.view addSubview:destView];
      }
      [impl_->presented_vc.view setNeedsLayout];
      if (impl_->presented_vc.pressRecognizer != nil && impl_->callbacks.update_press_recognizer_offset) {
        const CGPoint ho = destView.frame.origin;
        impl_->callbacks.update_press_recognizer_offset(
            impl_->presented_vc.pressRecognizer,
            static_cast<float>(surfaceRect.origin.x - ho.x),
            static_cast<float>(surfaceRect.origin.y - ho.y));
      }
      return;
    }

    impl_->dismiss_current(false);
    UIViewController *presenter = find_presenting_vc(root);
    if (presenter == nil) return;

    NvUiKitZoomViewController *vc = [[NvUiKitZoomViewController alloc] init];
    vc.destinationNodeId = activeDestId;
    vc.destSurfaceRect = surfaceRect;
    vc.modalPresentationStyle = UIModalPresentationFullScreen;
    vc.view.backgroundColor = root.window.backgroundColor ?: UIColor.systemBackgroundColor;
    vc.hostedView = destView;

    [destView removeFromSuperview];
    destView.autoresizingMask = UIViewAutoresizingNone;
    [vc.view addSubview:destView];

    std::weak_ptr<Impl> weakImpl = impl_;
    if (impl_->callbacks.make_press_recognizer) {
      UIGestureRecognizer *rec = impl_->callbacks.make_press_recognizer(
          static_cast<float>(surfaceRect.origin.x), static_cast<float>(surfaceRect.origin.y));
      if (rec != nil) {
        [vc.view addGestureRecognizer:rec];
        vc.pressRecognizer = rec;
      }
    }
    __weak NvUiKitZoomViewController *weakVc = vc;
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

    const std::string tagCopy = activeDestTag;
    UIZoomTransitionOptions *opts = [[UIZoomTransitionOptions alloc] init];
    opts.interactiveDismissShouldBegin = ^BOOL(UIZoomTransitionInteractionContext *ctx) {
      (void)ctx;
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

    vc.onOsDismiss = ^(uint32_t nid) {
      auto shared = weakImpl.lock();
      if (!shared) return;
      shared->presented_vc = nil;
      shared->presented_dest_id = 0u;
      shared->presented_tag.clear();
      shared->dismissed_by_os_id = nid;
      if (shared->callbacks.on_os_dismiss) shared->callbacks.on_os_dismiss(nid);
    };

    impl_->presented_vc = vc;
    impl_->presented_dest_id = activeDestId;
    impl_->presented_tag = activeDestTag;
    [presenter presentViewController:vc animated:YES completion:nil];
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
