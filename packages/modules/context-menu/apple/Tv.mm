#import "Internal.hpp"

#if TARGET_OS_TV

#include <unordered_set>
#include <vector>

namespace {

struct TvSubmenuHop {
  uint32_t id = 0u;
  size_t index = 0u;
};

UIViewController *_Nullable tv_presenting_view_controller(UIView *_Nullable view) {
  UIViewController *vc = nil;
  for (UIResponder *r = view.nextResponder; r != nil; r = r.nextResponder) {
    if ([r isKindOfClass:[UIViewController class]]) {
      vc = (UIViewController *)r;
      break;
    }
  }
  if (vc == nil) {
    vc = view.window.rootViewController;
  }
  while (vc.presentedViewController != nil && !vc.presentedViewController.isBeingDismissed) {
    vc = vc.presentedViewController;
  }
  return vc;
}

NSString *tv_format_action_title(const nv::context_menu::MenuItem &it) {
  NSMutableString *buf = [NSMutableString string];
  switch (it.state) {
    case nv::context_menu::MenuItemState::On: [buf appendString:@"\u2713 "]; break;
    case nv::context_menu::MenuItemState::Mixed: [buf appendString:@"\u2212 "]; break;
    case nv::context_menu::MenuItemState::Off: break;
  }
  [buf appendString:nv::host::apple::nsstring_from_utf8_or_empty(it.title)];
  if (!it.subtitle.empty()) {
    [buf appendString:@" \u2014 "];
    [buf appendString:nv::host::apple::nsstring_from_utf8_or_empty(it.subtitle)];
  }
  return buf;
}

NSString *tv_format_submenu_title(const nv::context_menu::MenuItem &it) {
  NSMutableString *buf = [NSMutableString stringWithString:nv::host::apple::nsstring_from_utf8_or_empty(it.title)];
  if (!it.subtitle.empty()) {
    [buf appendString:@" \u2014 "];
    [buf appendString:nv::host::apple::nsstring_from_utf8_or_empty(it.subtitle)];
  }
  [buf appendString:@" \u203A"];
  return buf;
}

void tv_collect_level_items(const std::vector<nv::context_menu::MenuItem> &items,
                            const nv::context_menu::DeferredPayload &deferred,
                            size_t depth,
                            std::unordered_set<uint32_t> &visited,
                            std::vector<const nv::context_menu::MenuItem *> &out) {
  if (depth > nv::context_menu::kMaxDepth) return;
  for (const auto &it : items) {
    if (it.kind == nv::context_menu::kElementSeparator) {
      continue;
    }
    if (it.kind == nv::context_menu::kElementAction) {
      if (!it.is_hidden()) out.push_back(&it);
    } else if (it.kind == nv::context_menu::kElementSubmenu) {
      if (it.is_display_inline()) {
        tv_collect_level_items(it.children, deferred, depth + 1u, visited, out);
      } else {
        out.push_back(&it);
      }
    } else if (it.kind == nv::context_menu::kElementDeferred) {
      if (visited.contains(it.id)) continue;
      if (const auto *resolved = deferred.find(it.id); resolved != nullptr) {
        visited.insert(it.id);
        tv_collect_level_items(*resolved, deferred, depth + 1u, visited, out);
        visited.erase(it.id);
      } else {
        out.push_back(&it);
      }
    }
  }
}

struct TvResolvedLevel {
  NSString *_Nullable title = nil;
  NSString *_Nullable message = nil;
  std::vector<const nv::context_menu::MenuItem *> items;
  size_t depth = 0u;
};

TvResolvedLevel tv_resolve_level(const nv::context_menu::MenuSpec &spec,
                                 const nv::context_menu::DeferredPayload &deferred,
                                 std::vector<TvSubmenuHop> &path) {
  TvResolvedLevel level{};
  level.title = !spec.title.empty() ? nv::host::apple::nsstring_from_utf8_or_empty(spec.title) : nil;
  std::unordered_set<uint32_t> visited;
  tv_collect_level_items(spec.items, deferred, 0u, visited, level.items);

  for (size_t hopIdx = 0u; hopIdx < path.size(); ++hopIdx) {
    const auto &hop = path[hopIdx];
    const nv::context_menu::MenuItem *matched = nullptr;
    if (hop.id != 0u) {
      for (const auto *cand : level.items) {
        if (cand->kind == nv::context_menu::kElementSubmenu && cand->id == hop.id) {
          matched = cand;
          break;
        }
      }
    }
    if (matched == nullptr && hop.index < level.items.size() &&
        level.items[hop.index]->kind == nv::context_menu::kElementSubmenu) {
      matched = level.items[hop.index];
    }
    if (matched == nullptr) {
      path.resize(hopIdx);
      break;
    }
    level.title = !matched->title.empty() ? nv::host::apple::nsstring_from_utf8_or_empty(matched->title) : nil;
    level.message = !matched->subtitle.empty() ? nv::host::apple::nsstring_from_utf8_or_empty(matched->subtitle) : nil;
    level.depth = hopIdx + 1u;
    std::vector<const nv::context_menu::MenuItem *> nextItems;
    std::unordered_set<uint32_t> childVisited;
    tv_collect_level_items(matched->children, deferred, level.depth, childVisited, nextItems);
    level.items = std::move(nextItems);
  }
  return level;
}

}  // namespace

@implementation NvTvContextMenuTarget {
  std::vector<TvSubmenuHop> submenuPath_;
  std::unordered_set<uint32_t> pendingDeferredIds_;
  std::unordered_set<uint32_t> requestedDeferredIds_;
  uint64_t presentationEpoch_;
  uint32_t lastDismissRevision_;
  BOOL hasDismissRevision_;
  BOOL isMenuOpen_;
  __weak UIAlertController *activeAlert_;
}

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId {
  if ((self = [super init])) {
    _host = host;
    _nodeId = nodeId;
    _interactive = YES;
    presentationEpoch_ = 0u;
    lastDismissRevision_ = 0u;
    hasDismissRevision_ = NO;
    isMenuOpen_ = NO;
  }
  return self;
}

- (void)syncDismissRevision:(uint32_t)revision {
  if (!hasDismissRevision_) {
    hasDismissRevision_ = YES;
    lastDismissRevision_ = revision;
    return;
  }
  if (revision > lastDismissRevision_) {
    lastDismissRevision_ = revision;
    [self dismissActiveMenu];
  } else if (revision < lastDismissRevision_) {
    lastDismissRevision_ = revision;
  }
}

- (void)dismissActiveMenu {
  if (!isMenuOpen_) return;
  ++presentationEpoch_;
  UIAlertController *alert = activeAlert_;
  activeAlert_ = nil;
  if (alert != nil && alert.presentingViewController != nil) {
    [alert dismissViewControllerAnimated:NO completion:nil];
  }
  [self _finishClose];
}

- (void)setInteractive:(BOOL)interactive {
  _interactive = interactive;
  if (!interactive && isMenuOpen_) {
    [self dismissActiveMenu];
  }
}

- (void)invalidate {
  ++presentationEpoch_;
  isMenuOpen_ = NO;
  submenuPath_.clear();
  pendingDeferredIds_.clear();
  requestedDeferredIds_.clear();
  UIAlertController *alert = activeAlert_;
  activeAlert_ = nil;
  if (alert != nil && alert.presentingViewController != nil) {
    [alert dismissViewControllerAnimated:NO completion:nil];
  }
  _host = nil;
  _anchorView = nil;
  _nodeId = 0u;
  _interactive = NO;
  spec_ = {};
  deferred_ = {};
}

- (void)_dispatchEvent:(uint32_t)eventId word0:(uint32_t)w0 hasWord:(BOOL)hasWord {
  nv::context_menu::apple::dispatch_event(self.host, self.nodeId, eventId, w0, hasWord);
}

- (void)_finishClose {
  if (!isMenuOpen_) return;
  isMenuOpen_ = NO;
  activeAlert_ = nil;
  submenuPath_.clear();
  pendingDeferredIds_.clear();
  requestedDeferredIds_.clear();
  [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_WILL_CLOSE word0:0u hasWord:NO];
  [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_DID_CLOSE word0:0u hasWord:NO];
}

- (void)_presentCurrentLevelAnimated:(BOOL)animated isInitialOpen:(BOOL)isInitialOpen {
  if (!self.interactive || spec_.items.empty()) {
    if (isMenuOpen_) [self _finishClose];
    return;
  }
  UIViewController *presenter = tv_presenting_view_controller(self.anchorView);
  if (presenter == nil) {
    if (isMenuOpen_) [self _finishClose];
    return;
  }

  const uint64_t epoch = ++presentationEpoch_;
  pendingDeferredIds_.clear();
  TvResolvedLevel level = tv_resolve_level(spec_, deferred_, submenuPath_);
  if (level.items.empty() && submenuPath_.empty()) {
    if (isMenuOpen_) [self _finishClose];
    return;
  }

  if (isInitialOpen) {
    isMenuOpen_ = YES;
    [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_WILL_OPEN word0:0u hasWord:NO];
  }

  UIAlertController *sheet = [UIAlertController alertControllerWithTitle:level.title
                                                                 message:level.message
                                                          preferredStyle:UIAlertControllerStyleActionSheet];
  __weak NvTvContextMenuTarget *weakSelf = self;

  for (size_t i = 0u; i < level.items.size(); ++i) {
    const auto *it = level.items[i];
    if (it->kind == nv::context_menu::kElementAction) {
      const uint32_t actId = it->id;
      const BOOL disabled = it->is_disabled() ? YES : NO;
      const BOOL keepsPresented = it->keeps_menu_presented() ? YES : NO;
      const UIAlertActionStyle style =
          it->is_destructive() ? UIAlertActionStyleDestructive : UIAlertActionStyleDefault;
      UIAlertAction *act = [UIAlertAction
          actionWithTitle:tv_format_action_title(*it)
                    style:style
                  handler:^(UIAlertAction *action) {
                    (void)action;
                    NvTvContextMenuTarget *s = weakSelf;
                    if (s == nil || s->presentationEpoch_ != epoch) return;
                    s->activeAlert_ = nil;
                    if (s.interactive && !disabled) {
                      [s _dispatchEvent:NV_CONTEXT_MENU_EVENT_ACTION word0:actId hasWord:YES];
                    }
                    if (keepsPresented && s.interactive) {
                      dispatch_async(dispatch_get_main_queue(), ^{
                        NvTvContextMenuTarget *strong = weakSelf;
                        if (strong == nil || strong->presentationEpoch_ != epoch || !strong->isMenuOpen_) return;
                        [strong _presentCurrentLevelAnimated:NO isInitialOpen:NO];
                      });
                    } else {
                      [s _finishClose];
                    }
                  }];
      act.enabled = !disabled;
      [sheet addAction:act];
    } else if (it->kind == nv::context_menu::kElementSubmenu) {
      const TvSubmenuHop hop{it->id, i};
      const UIAlertActionStyle style =
          it->is_destructive() ? UIAlertActionStyleDestructive : UIAlertActionStyleDefault;
      UIAlertAction *subAct = [UIAlertAction
          actionWithTitle:tv_format_submenu_title(*it)
                    style:style
                  handler:^(UIAlertAction *action) {
                    (void)action;
                    NvTvContextMenuTarget *s = weakSelf;
                    if (s == nil || s->presentationEpoch_ != epoch) return;
                    s->activeAlert_ = nil;
                    if (s->submenuPath_.size() < nv::context_menu::kMaxDepth) {
                      s->submenuPath_.push_back(hop);
                    }
                    dispatch_async(dispatch_get_main_queue(), ^{
                      NvTvContextMenuTarget *strong = weakSelf;
                      if (strong == nil || strong->presentationEpoch_ != epoch || !strong->isMenuOpen_) return;
                      [strong _presentCurrentLevelAnimated:YES isInitialOpen:NO];
                    });
                  }];
      [sheet addAction:subAct];
    } else if (it->kind == nv::context_menu::kElementDeferred) {
      const uint32_t defId = it->id;
      pendingDeferredIds_.insert(defId);
      const bool firstRequest = requestedDeferredIds_.insert(defId).second;
      UIAlertAction *loading = [UIAlertAction actionWithTitle:@"Loading\u2026"
                                                        style:UIAlertActionStyleDefault
                                                      handler:nil];
      loading.enabled = NO;
      [sheet addAction:loading];
      if (firstRequest) {
        [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_DEFERRED_REQUEST word0:defId hasWord:YES];
      }
    }
  }

  const BOOL atSubmenu = !submenuPath_.empty();
  UIAlertAction *cancelAct = [UIAlertAction
      actionWithTitle:(atSubmenu ? @"Back" : @"Cancel")
                style:UIAlertActionStyleCancel
              handler:^(UIAlertAction *action) {
                (void)action;
                NvTvContextMenuTarget *s = weakSelf;
                if (s == nil || s->presentationEpoch_ != epoch) return;
                s->activeAlert_ = nil;
                if (atSubmenu && !s->submenuPath_.empty()) {
                  s->submenuPath_.pop_back();
                  dispatch_async(dispatch_get_main_queue(), ^{
                    NvTvContextMenuTarget *strong = weakSelf;
                    if (strong == nil || strong->presentationEpoch_ != epoch || !strong->isMenuOpen_) return;
                    [strong _presentCurrentLevelAnimated:YES isInitialOpen:NO];
                  });
                } else {
                  [s _finishClose];
                }
              }];
  [sheet addAction:cancelAct];

  activeAlert_ = sheet;
  [presenter presentViewController:sheet
                          animated:animated
                        completion:^{
                          NvTvContextMenuTarget *s = weakSelf;
                          if (s == nil || s->presentationEpoch_ != epoch) return;
                          if (isInitialOpen) {
                            [s _dispatchEvent:NV_CONTEXT_MENU_EVENT_DID_OPEN word0:0u hasWord:NO];
                          }
                        }];
}

- (void)handleLongPress:(UILongPressGestureRecognizer *)recognizer {
  if (recognizer.state != UIGestureRecognizerStateBegan) return;
  if (isMenuOpen_ && activeAlert_ == nil) {
    [self _finishClose];
  }
  if (isMenuOpen_ || !self.interactive || spec_.items.empty()) return;
  submenuPath_.clear();
  pendingDeferredIds_.clear();
  requestedDeferredIds_.clear();
  [self _presentCurrentLevelAnimated:YES isInitialOpen:YES];
}

- (void)resolvePendingDeferredElements {
  if (!isMenuOpen_ || pendingDeferredIds_.empty()) return;
  bool anyResolved = false;
  for (uint32_t defId : pendingDeferredIds_) {
    if (deferred_.find(defId) != nullptr) {
      anyResolved = true;
      break;
    }
  }
  if (!anyResolved) return;

  UIAlertController *current = activeAlert_;
  activeAlert_ = nil;
  const uint64_t epoch = ++presentationEpoch_;
  __weak NvTvContextMenuTarget *weakSelf = self;
  if (current != nil && current.presentingViewController != nil) {
    [current dismissViewControllerAnimated:NO
                                completion:^{
                                  NvTvContextMenuTarget *s = weakSelf;
                                  if (s == nil || s->presentationEpoch_ != epoch || !s->isMenuOpen_) return;
                                  [s _presentCurrentLevelAnimated:NO isInitialOpen:NO];
                                }];
  } else {
    [self _presentCurrentLevelAnimated:NO isInitialOpen:NO];
  }
}

@end

#endif
