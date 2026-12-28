#import "Internal.hpp"

#if TARGET_OS_OSX

#import <QuartzCore/QuartzCore.h>

#include <unordered_set>
#include <utility>
#include <vector>

@interface NvMacContextMenuAccessoryPanel : NSPanel
@end

@implementation NvMacContextMenuAccessoryPanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

@interface NvMacContextMenuAccessoryContentView : NSView
@end

@implementation NvMacContextMenuAccessoryContentView
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstMouse:(nullable NSEvent *)event {
  (void)event;
  return YES;
}
@end

namespace {

struct MountedNsViewRecord {
  uint32_t node_id = 0u;
  nv::context_menu::MenuAccessory accessory{};
  size_t resolved_visual_edge = 0u;
  __weak NSView *view = nil;
  __weak NSView *original_superview = nil;
  NSUInteger original_index = 0u;
  NSRect original_frame = NSZeroRect;
  BOOL original_hidden = NO;
  CGFloat original_alpha_value = 1.0;
  float original_layer_opacity = 1.0f;
  BOOL had_layer = NO;
  BOOL original_nv_pointer_events_none = NO;
  BOOL was_nv_container = NO;
  NSAutoresizingMaskOptions original_autoresizing = NSViewNotSizable;
  NvMacContextMenuAccessoryPanel *panel = nil;
};

NSColor *appkit_color_from_rgba(uint32_t c) {
  const auto u = nv::context_menu::apple::unpack_rgba(c);
  return [NSColor colorWithSRGBRed:u.r green:u.g blue:u.b alpha:u.a];
}

NSImage *_Nullable build_appkit_menu_icon(const nv::context_menu::MenuItem &it, NSString *title) {
  if (it.icon.empty()) return nil;
  NSString *sym = nv::host::apple::nsstring_from_utf8_or_empty(it.icon);
  NSImage *img = [NSImage imageWithSystemSymbolName:sym accessibilityDescription:title];
  if (img == nil) return nil;

  NSColor *tint = it.icon_color.has_value()
                      ? appkit_color_from_rgba(*it.icon_color)
                      : (it.is_destructive() ? [NSColor systemRedColor] : nil);
  NSImageSymbolConfiguration *cfg = nil;
  if (@available(macOS 12.0, *)) {
    switch (it.icon_rendering) {
      case nv::context_menu::MenuIconRenderingMode::Monochrome:
        if (tint != nil) {
          cfg = [NSImageSymbolConfiguration configurationWithPaletteColors:@[tint]];
        } else if (@available(macOS 13.0, *)) {
          cfg = [NSImageSymbolConfiguration configurationPreferringMonochrome];
        }
        break;
      case nv::context_menu::MenuIconRenderingMode::Hierarchical:
        cfg = [NSImageSymbolConfiguration configurationWithHierarchicalColor:(tint ?: [NSColor labelColor])];
        break;
      case nv::context_menu::MenuIconRenderingMode::Multicolor:
        cfg = [NSImageSymbolConfiguration configurationPreferringMulticolor];
        break;
      case nv::context_menu::MenuIconRenderingMode::Automatic:
        if (tint != nil) {
          cfg = [NSImageSymbolConfiguration configurationWithHierarchicalColor:tint];
        }
        break;
    }
  }
  if (cfg != nil) {
    img = [img imageWithSymbolConfiguration:cfg] ?: img;
  }
  return img;
}

CATransform3D centered_scale_transform(NSSize size, CGFloat scale) noexcept {
  const CGFloat cx = size.width * 0.5;
  const CGFloat cy = size.height * 0.5;
  CATransform3D t = CATransform3DMakeTranslation(cx, cy, 0.0);
  t = CATransform3DScale(t, scale, scale, 1.0);
  return CATransform3DTranslate(t, -cx, -cy, 0.0);
}

MountedNsViewRecord capture_ns_view_record(uint32_t node_id, NSView *view) {
  MountedNsViewRecord rec{};
  rec.node_id = node_id;
  rec.view = view;
  rec.original_superview = view.superview;
  if (view.superview != nil) {
    const NSUInteger idx = [view.superview.subviews indexOfObjectIdenticalTo:view];
    rec.original_index = (idx == NSNotFound) ? view.superview.subviews.count : idx;
  }
  rec.original_frame = view.frame;
  rec.original_hidden = view.hidden;
  rec.original_alpha_value = view.alphaValue;
  rec.had_layer = (view.layer != nil);
  rec.original_layer_opacity = view.layer != nil ? view.layer.opacity : 1.0f;
  rec.original_autoresizing = view.autoresizingMask;
  if ([view isKindOfClass:[NvAppleContainerView class]]) {
    rec.was_nv_container = YES;
    rec.original_nv_pointer_events_none = ((NvAppleContainerView *)view).nvPointerEventsNone;
  }
  return rec;
}

void restore_ns_view_record(MountedNsViewRecord &rec) {
  NSView *expectedHost = rec.panel.contentView;
  if (rec.panel != nil) {
    [rec.panel orderOut:nil];
  }
  NSView *v = rec.view;
  // Guard against zombie view resurrection: only restore if `v` is still mounted in our panel.
  if (v != nil && expectedHost != nil && v.superview == expectedHost) {
    NSView *origSuper = rec.original_superview;
    if (v.superview != origSuper) {
      [v removeFromSuperview];
      if (origSuper != nil) {
        NSArray<NSView *> *subs = origSuper.subviews;
        if (rec.original_index < subs.count) {
          [origSuper addSubview:v positioned:NSWindowBelow relativeTo:subs[rec.original_index]];
        } else {
          [origSuper addSubview:v];
        }
      }
    }
    v.autoresizingMask = rec.original_autoresizing;
    v.frame = rec.original_frame;
    v.hidden = rec.original_hidden;
    v.alphaValue = rec.original_alpha_value;
    if (rec.had_layer && v.layer != nil) {
      v.layer.opacity = rec.original_layer_opacity;
    }
    if (rec.was_nv_container && [v isKindOfClass:[NvAppleContainerView class]]) {
      ((NvAppleContainerView *)v).nvPointerEventsNone = rec.original_nv_pointer_events_none;
    }
  }
  rec.panel = nil;
}

CGRect appkit_screen_rect_to_top_down(NSRect r, CGFloat screen_max_y) noexcept {
  return CGRectMake(r.origin.x, screen_max_y - NSMaxY(r), r.size.width, r.size.height);
}

NSRect top_down_rect_to_appkit_screen(CGRect r, CGFloat screen_max_y) noexcept {
  return NSMakeRect(r.origin.x, screen_max_y - (r.origin.y + r.size.height), r.size.width, r.size.height);
}

}  // namespace

@implementation NvMacContextMenuTarget {
  std::vector<MountedNsViewRecord> mountedAccessories_;
  uint64_t presentationToken_;
  uint32_t lastDismissRevision_;
  BOOL hasDismissRevision_;
  NvMacMenuScrubber *scrubber_;
  NSView *activeScrubControl_;
  std::vector<uint32_t> deferredRequests_;
}

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId {
  if ((self = [super init])) {
    _host = host;
    _nodeId = nodeId;
    _interactive = YES;
    _deferredPlaceholders = [NSMutableDictionary dictionary];
    presentationToken_ = 0u;
    lastDismissRevision_ = 0u;
    hasDismissRevision_ = NO;
    scrubber_ = [[NvMacMenuScrubber alloc] init];
  }
  return self;
}

- (void)dealloc { [self _restoreAccessoriesNow]; }
- (NSUInteger)mountedAccessoryPanelCount { return mountedAccessories_.size(); }

- (uint32_t)_accessoryNodeAtScreenPoint:(NSPoint)point {
  for (auto it = mountedAccessories_.rbegin(); it != mountedAccessories_.rend(); ++it) {
    NSView *content = it->accessory.interactive ? it->panel.contentView : nil;
    if (content == nil || !NSPointInRect(point, it->panel.frame)) continue;
    const NSPoint local = [content convertPoint:[it->panel convertPointFromScreen:point] fromView:nil];
    const uint32_t node = nv::apple::scrub_target_in_view(content, local, self.host);
    if (node != 0u) return node;
  }
  return 0u;
}

- (BOOL)_driveAccessoryControlAtScreenPoint:(NSPoint)point kind:(NvInteractionEvent)kind {
  if (kind == NV_INTERACTION_EVENT_POINTER_CANCEL) {
    (void)nv::apple::scrub_drive_native_control(nil, CGPointZero, NV_INTERACTION_EVENT_POINTER_CANCEL, &activeScrubControl_);
    return NO;
  }
  for (auto it = mountedAccessories_.rbegin(); it != mountedAccessories_.rend(); ++it) {
    NSView *content = it->accessory.interactive ? it->panel.contentView : nil;
    if (content == nil || !NSPointInRect(point, it->panel.frame)) continue;
    const NSPoint local = [content convertPoint:[it->panel convertPointFromScreen:point] fromView:nil];
    return nv::apple::scrub_drive_native_control(content, local, kind, &activeScrubControl_) ? YES : NO;
  }
  (void)nv::apple::scrub_drive_native_control(nil, CGPointZero, NV_INTERACTION_EVENT_POINTER_CANCEL, &activeScrubControl_);
  return NO;
}

- (void)_restoreAccessoriesNow {
  [scrubber_ cancel];
  nv::apple::scrub_drive_native_control(nil, CGPointZero, NV_INTERACTION_EVENT_POINTER_CANCEL, &activeScrubControl_);
  ++presentationToken_;
  NvAppleComponentHost *host = self.host;
  // Restore in reverse order so original sibling indices remain exact.
  for (auto it = mountedAccessories_.rbegin(); it != mountedAccessories_.rend(); ++it) {
    if (host != nil && it->node_id != 0u) {
      [host setNodeId:it->node_id externallyHosted:NO];
    }
    restore_ns_view_record(*it);
  }
  mountedAccessories_.clear();
}

- (void)syncDismissRevision:(uint32_t)revision {
  if (nv::context_menu::apple::should_dismiss_for_revision(hasDismissRevision_, lastDismissRevision_, revision)) {
    [self dismissActiveMenu];
  }
}

- (void)dismissActiveMenu {
  [self _restoreAccessoriesNow];
  if (NSMenu *menu = self.activeMenu; menu != nil) [menu cancelTracking];
}

- (void)invalidate {
  [self _restoreAccessoriesNow];
  _host = nil; _anchorView = nil; _nodeId = 0u; _interactive = NO;
  NSMenu *menu = _activeMenu; _activeMenu = nil; menu.delegate = nil;
  if (menu != nil) [menu cancelTracking];
  [_deferredPlaceholders removeAllObjects];
  spec_ = {}; deferred_ = {};
}

- (void)_dispatchEvent:(uint32_t)eventId word0:(uint32_t)w0 hasWord:(BOOL)hasWord {
  nv::context_menu::apple::dispatch_event(self.host, self.nodeId, eventId, w0, hasWord);
}

- (void)handleMenuItemAction:(NSMenuItem *)sender {
  if (!self.interactive || self.nodeId == 0u) return;
  [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_ACTION word0:static_cast<uint32_t>(sender.tag) hasWord:YES];
}

- (NSArray<NSMenuItem *> *)_buildItemsFrom:(const std::vector<nv::context_menu::MenuItem> &)items
                                     depth:(size_t)depth
                                   visited:(std::unordered_set<uint32_t> &)visited {
  if (depth > nv::context_menu::kMaxDepth) return @[];
  NSMutableArray<NSMenuItem *> *out = [NSMutableArray arrayWithCapacity:items.size()];
  for (const auto &it : items) {
    if (it.kind == nv::context_menu::kElementSeparator) {
      [out addObject:[NSMenuItem separatorItem]];
    } else if (it.kind == nv::context_menu::kElementDeferred) {
      if (visited.contains(it.id)) continue;
      const auto *resolved = deferred_.find(it.id);
      if (resolved != nullptr) {
        visited.insert(it.id);
        [out addObjectsFromArray:[self _buildItemsFrom:*resolved depth:depth + 1u visited:visited]];
        visited.erase(it.id);
      } else {
        NSMenuItem *placeholder = [[NSMenuItem alloc] initWithTitle:@"Loading\u2026" action:nil keyEquivalent:@""];
        placeholder.enabled = NO;
        placeholder.tag = static_cast<NSInteger>(it.id);
        NSMutableArray<NSMenuItem *> *list = self.deferredPlaceholders[@(it.id)];
        const BOOL firstForId = (list == nil);
        if (list == nil) {
          list = [NSMutableArray array];
          self.deferredPlaceholders[@(it.id)] = list;
        }
        [list addObject:placeholder];
        [out addObject:placeholder];
        if (firstForId) {
          deferredRequests_.push_back(it.id);
        }
      }
    } else if (it.kind == nv::context_menu::kElementAction) {
      NSString *title = nv::host::apple::nsstring_from_utf8_or_empty(it.title);
      NSMenuItem *mi = [[NSMenuItem alloc] initWithTitle:title
                                                  action:@selector(handleMenuItemAction:)
                                           keyEquivalent:@""];
      mi.target = self;
      mi.tag = static_cast<NSInteger>(it.id);
      mi.enabled = it.is_disabled() ? NO : YES;
      mi.hidden = it.is_hidden() ? YES : NO;
      switch (it.state) {
        case nv::context_menu::MenuItemState::On: mi.state = NSControlStateValueOn; break;
        case nv::context_menu::MenuItemState::Mixed: mi.state = NSControlStateValueMixed; break;
        case nv::context_menu::MenuItemState::Off: mi.state = NSControlStateValueOff; break;
      }
      if (!it.subtitle.empty()) {
        if (@available(macOS 14.4, *)) {
          mi.subtitle = nv::host::apple::nsstring_from_utf8_or_empty(it.subtitle);
        } else {
          mi.toolTip = nv::host::apple::nsstring_from_utf8_or_empty(it.subtitle);
        }
      }
      if (NSImage *img = build_appkit_menu_icon(it, title)) {
        mi.image = img;
      }
      if (it.is_destructive()) {
        mi.attributedTitle = [[NSAttributedString alloc]
            initWithString:title
                attributes:@{NSForegroundColorAttributeName : [NSColor systemRedColor]}];
      }
      [out addObject:mi];
    } else if (it.kind == nv::context_menu::kElementSubmenu) {
      if (it.is_display_inline()) {
        if (out.count > 0u && !out.lastObject.isSeparatorItem) [out addObject:[NSMenuItem separatorItem]];
        if (!it.title.empty()) {
          NSString *hdr = nv::host::apple::nsstring_from_utf8_or_empty(it.title);
          if (@available(macOS 14.0, *)) {
            [out addObject:[NSMenuItem sectionHeaderWithTitle:hdr]];
          } else {
            NSMenuItem *lbl = [[NSMenuItem alloc] initWithTitle:hdr action:nil keyEquivalent:@""];
            lbl.enabled = NO;
            [out addObject:lbl];
          }
        }
        [out addObjectsFromArray:[self _buildItemsFrom:it.children depth:depth + 1u visited:visited]];
        [out addObject:[NSMenuItem separatorItem]];
      } else {
        NSString *title = nv::host::apple::nsstring_from_utf8_or_empty(it.title);
        NSMenuItem *subItem = [[NSMenuItem alloc] initWithTitle:title action:nil keyEquivalent:@""];
        if (!it.subtitle.empty()) {
          if (@available(macOS 14.4, *)) {
            subItem.subtitle = nv::host::apple::nsstring_from_utf8_or_empty(it.subtitle);
          } else {
            subItem.toolTip = nv::host::apple::nsstring_from_utf8_or_empty(it.subtitle);
          }
        }
        if (NSImage *img = build_appkit_menu_icon(it, title)) {
          subItem.image = img;
        }
        if (it.is_destructive()) {
          subItem.attributedTitle = [[NSAttributedString alloc]
              initWithString:title
                  attributes:@{NSForegroundColorAttributeName : [NSColor systemRedColor]}];
        }
        NSMenu *subMenu = [[NSMenu alloc] initWithTitle:title];
        subMenu.autoenablesItems = NO;
        for (NSMenuItem *child in [self _buildItemsFrom:it.children depth:depth + 1u visited:visited]) {
          [subMenu addItem:child];
        }
        subItem.submenu = subMenu;
        [out addObject:subItem];
      }
    }
  }
  while (out.count > 0u && out.lastObject.isSeparatorItem) [out removeLastObject];
  return out;
}

/// Requests the deferred items the last build met. The app may answer synchronously, which replaces
/// `spec_` and `deferred_`, so never while a build iterates them.
- (void)_sendDeferredRequests {
  for (const uint32_t id : std::exchange(deferredRequests_, {})) {
    [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_DEFERRED_REQUEST word0:id hasWord:YES];
  }
}

- (nullable NSMenu *)buildContextMenu {
  if (!self.interactive || spec_.items.empty()) return nil;
  [self.deferredPlaceholders removeAllObjects];
  NSMenu *menu = [[NSMenu alloc] initWithTitle:nv::host::apple::nsstring_from_utf8_or_empty(spec_.title)];
  menu.autoenablesItems = NO;
  menu.delegate = self;
  if (!spec_.title.empty()) {
    NSString *title = nv::host::apple::nsstring_from_utf8_or_empty(spec_.title);
    if (@available(macOS 14.0, *)) {
      [menu addItem:[NSMenuItem sectionHeaderWithTitle:title]];
    } else {
      NSMenuItem *hdr = [[NSMenuItem alloc] initWithTitle:title action:nil keyEquivalent:@""];
      hdr.enabled = NO;
      [menu addItem:hdr];
    }
  }
  std::unordered_set<uint32_t> visited;
  for (NSMenuItem *mi in [self _buildItemsFrom:spec_.items depth:0u visited:visited]) [menu addItem:mi];
  self.activeMenu = menu;
  [self _sendDeferredRequests];
  return menu;
}

- (void)applyDeferredResolutionsLive {
  if (self.activeMenu == nil || self.deferredPlaceholders.count == 0u) return;
  for (NSNumber *key in [self.deferredPlaceholders.allKeys copy]) {
    const uint32_t defId = key.unsignedIntValue;
    const auto *resolved = deferred_.find(defId);
    if (resolved == nullptr) continue;
    NSMutableArray<NSMenuItem *> *placeholders = self.deferredPlaceholders[key];
    [self.deferredPlaceholders removeObjectForKey:key];
    for (NSMenuItem *placeholder in placeholders) {
      NSMenu *parentMenu = placeholder.menu;
      if (parentMenu != nil) {
        const NSInteger idx = [parentMenu indexOfItem:placeholder];
        if (idx >= 0) {
          [parentMenu removeItemAtIndex:idx];
          NSInteger insertAt = idx;
          std::unordered_set<uint32_t> visited{defId};
          for (NSMenuItem *rep in [self _buildItemsFrom:*resolved depth:0u visited:visited]) {
            [parentMenu insertItem:rep atIndex:insertAt++];
          }
        }
      }
    }
  }
  [self _sendDeferredRequests];
}

- (void)syncMountedAccessoryBounds {
  for (const auto &rec : mountedAccessories_) {
    NSView *cv = rec.panel.contentView;
    NSView *v = rec.view;
    if (cv == nil || v == nil || v.superview != cv) continue;
    if (!NSEqualRects(v.frame, cv.bounds)) {
      v.frame = cv.bounds;
    }
  }
}

- (void)_mountAccessoryPanelsForMenu:(NSMenu *)menu {
  [self _restoreAccessoriesNow];
  if (spec_.accessories.empty() || self.host == nil) return;

  NSView *anchor = self.anchorView;
  NSScreen *screen = anchor.window.screen ?: [NSScreen mainScreen] ?: NSScreen.screens.firstObject;
  const NSRect screenFrame = screen != nil ? screen.frame : NSMakeRect(0.0, 0.0, 1440.0, 900.0);
  const NSRect visibleFrame = screen != nil ? screen.visibleFrame : screenFrame;
  const CGFloat screenMaxY = NSMaxY(screenFrame);
  const CGRect safeBounds = CGRectInset(appkit_screen_rect_to_top_down(visibleFrame, screenMaxY),
                                        nv::context_menu::apple::kAccessoryMargin,
                                        nv::context_menu::apple::kAccessoryMargin);

  // Estimate the open NSMenu bounding box in top-down screen coordinates anchored at the click point.
  const NSSize menuSize = menu.size;
  const CGFloat estW = menuSize.width > 1.0 ? menuSize.width : static_cast<CGFloat>(NV_CONTEXT_MENU_MIN_WIDTH_PX);
  const CGFloat estH = menuSize.height > 1.0
                           ? menuSize.height
                           : std::clamp(static_cast<CGFloat>(std::max<NSInteger>(menu.numberOfItems, 1)) *
                                                static_cast<CGFloat>(NV_CONTEXT_MENU_ITEM_HEIGHT_PX) + 12.0,
                                        44.0, 360.0);

  CGRect targetRectTopDown = CGRectZero;
  if (anchor != nil && anchor.window != nil) {
    const NSRect inWin = [anchor convertRect:anchor.bounds toView:nil];
    const NSRect inScreen = [anchor.window convertRectToScreen:inWin];
    targetRectTopDown = appkit_screen_rect_to_top_down(inScreen, screenMaxY);
  }

  CGPoint clickTopDown = CGPointZero;
  if (self.hasLastClickScreenPoint) {
    clickTopDown = CGPointMake(self.lastClickScreenPoint.x, screenMaxY - self.lastClickScreenPoint.y);
  } else if (targetRectTopDown.size.width > 0.0 || targetRectTopDown.size.height > 0.0) {
    clickTopDown = CGPointMake(CGRectGetMidX(targetRectTopDown) - estW * 0.5, CGRectGetMinY(targetRectTopDown));
  } else {
    const NSPoint mouse = [NSEvent mouseLocation];
    clickTopDown = CGPointMake(mouse.x, screenMaxY - mouse.y);
  }

  const CGRect menuRectTopDown = nv::context_menu::apple::clamp_rect_to_bounds(
      CGRectMake(clickTopDown.x, clickTopDown.y, estW, estH), safeBounds);
  const bool isRtl = (anchor != nil && anchor.userInterfaceLayoutDirection == NSUserInterfaceLayoutDirectionRightToLeft);

  std::vector<nv::context_menu::MenuAccessory> activeSpecs;
  std::vector<CGSize> activeSizes;
  std::vector<NSView *> activeViews;
  std::unordered_set<uint32_t> seenNodes;

  for (const auto &acc : spec_.accessories) {
    if (acc.node_id == 0u || !seenNodes.insert(acc.node_id).second) continue;
    NSView *src = [self.host nativeViewForNodeId:acc.node_id];
    if (src == nil || src == anchor || (anchor != nil && [anchor isDescendantOf:src])) continue;
    activeSpecs.push_back(acc);
    activeSizes.push_back(nv::context_menu::apple::sanitize_accessory_size(src.bounds.size));
    activeViews.push_back(src);
  }
  if (activeSpecs.empty()) return;

  std::vector<size_t> visualEdges;
  const std::vector<CGRect> framesTopDown = nv::context_menu::apple::compute_accessory_frames(
      activeSpecs, activeSizes, CGRectZero, menuRectTopDown, false, safeBounds, isRtl, &visualEdges);

  const uint64_t token = ++presentationToken_;
  __weak NvMacContextMenuTarget *weakSelf = self;
  NSAppearance *appearance = anchor.window.effectiveAppearance ?: anchor.effectiveAppearance;
  for (size_t i = 0u; i < activeSpecs.size() && i < framesTopDown.size(); ++i) {
    const auto &acc = activeSpecs[i];
    const size_t visualEdge = i < visualEdges.size() ? visualEdges[i] : 0u;
    NSView *src = activeViews[i];
    const NSRect panelFrame = top_down_rect_to_appkit_screen(framesTopDown[i], screenMaxY);

    MountedNsViewRecord rec = capture_ns_view_record(acc.node_id, src);
    rec.accessory = acc;
    rec.resolved_visual_edge = visualEdge;
    [self.host setNodeId:acc.node_id externallyHosted:YES];
    NvMacContextMenuAccessoryPanel *panel = [[NvMacContextMenuAccessoryPanel alloc]
        initWithContentRect:panelFrame
                  styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel)
                    backing:NSBackingStoreBuffered
                      defer:NO];
    panel.level = NSPopUpMenuWindowLevel; panel.backgroundColor = [NSColor clearColor];
    panel.opaque = NO; panel.hasShadow = YES; panel.hidesOnDeactivate = YES; panel.releasedWhenClosed = NO;
    panel.ignoresMouseEvents = acc.interactive ? NO : YES;
    panel.collectionBehavior = NSWindowCollectionBehaviorTransient | NSWindowCollectionBehaviorMoveToActiveSpace | NSWindowCollectionBehaviorIgnoresCycle;
    if (appearance != nil) panel.appearance = appearance;

    NvMacContextMenuAccessoryContentView *contentView = [[NvMacContextMenuAccessoryContentView alloc]
        initWithFrame:NSMakeRect(0.0, 0.0, panelFrame.size.width, panelFrame.size.height)];
    contentView.wantsLayer = YES; panel.contentView = contentView;

    [src removeFromSuperview];
    src.wantsLayer = YES; src.frame = contentView.bounds;
    src.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    src.hidden = NO; src.alphaValue = 1.0;
    if (src.layer != nil) src.layer.opacity = 1.0f;
    if ([src isKindOfClass:[NvAppleContainerView class]]) ((NvAppleContainerView *)src).nvPointerEventsNone = acc.interactive ? NO : YES;
    [contentView addSubview:src];

    const auto tr = acc.transition;
    const uint16_t delayMs = acc.transition_delay_ms;
    if (tr == nv::context_menu::AccessoryTransition::None && delayMs == 0u) {
      panel.alphaValue = 1.0;
      [panel orderFrontRegardless];
    } else {
      panel.alphaValue = 0.0;
      if (tr == nv::context_menu::AccessoryTransition::FadeScale && contentView.layer != nil) {
        contentView.layer.transform = centered_scale_transform(panelFrame.size, 0.92);
      } else if (tr == nv::context_menu::AccessoryTransition::Slide) {
        const CGPoint tdOff = nv::context_menu::apple::accessory_slide_offset_top_down(visualEdge);
        const NSRect startFrame = NSOffsetRect(panelFrame, tdOff.x, -tdOff.y);
        [panel setFrame:startFrame display:NO];
      }
      [panel orderFrontRegardless];

      __weak NvMacContextMenuAccessoryPanel *weakPanel = panel;
      __weak NSView *weakContent = contentView;
      void (^reveal)(void) = ^{
        NvMacContextMenuTarget *s = weakSelf;
        NvMacContextMenuAccessoryPanel *p = weakPanel;
        NSView *cv = weakContent;
        if (s == nil || s->presentationToken_ != token || p == nil) return;
        if (tr == nv::context_menu::AccessoryTransition::None) {
          p.alphaValue = 1.0;
          return;
        }
    [NSAnimationContext
        runAnimationGroup:^(NSAnimationContext *ctx) {
          ctx.duration = (tr == nv::context_menu::AccessoryTransition::Fade) ? 0.18 : 0.20;
          ctx.allowsImplicitAnimation = YES;
          ctx.timingFunction = [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionEaseOut];
          p.animator.alphaValue = 1.0;
          if (tr == nv::context_menu::AccessoryTransition::Slide) [p.animator setFrame:panelFrame display:YES];
          else if (tr == nv::context_menu::AccessoryTransition::FadeScale && cv.layer != nil) {
            CABasicAnimation *anim = [CABasicAnimation animationWithKeyPath:@"transform"];
            anim.fromValue = [NSValue valueWithCATransform3D:cv.layer.transform];
            anim.toValue = [NSValue valueWithCATransform3D:CATransform3DIdentity];
            anim.duration = ctx.duration; anim.timingFunction = ctx.timingFunction;
            cv.layer.transform = CATransform3DIdentity;
            [cv.layer addAnimation:anim forKey:@"nvAccessoryScale"];
          }
        }
        completionHandler:^{
          NvMacContextMenuTarget *s2 = weakSelf;
          NvMacContextMenuAccessoryPanel *p2 = weakPanel;
          if (s2 == nil || s2->presentationToken_ != token || p2 == nil) return;
          p2.alphaValue = 1.0;
          if (tr == nv::context_menu::AccessoryTransition::Slide) [p2 setFrame:panelFrame display:YES];
        }];
      };
      if (delayMs > 0u) {
        const int64_t delayNs = static_cast<int64_t>(delayMs) * static_cast<int64_t>(NSEC_PER_MSEC);
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, delayNs), dispatch_get_main_queue(), reveal);
      } else {
        reveal();
      }
    }

    rec.panel = panel;
    mountedAccessories_.push_back(std::move(rec));
  }
}

- (void)menuWillOpen:(NSMenu *)menu {
  [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_WILL_OPEN word0:0u hasWord:NO];
  [self _mountAccessoryPanelsForMenu:menu];
  if (!mountedAccessories_.empty()) {
    __weak NvMacContextMenuTarget *weakSelf = self;
    [scrubber_ beginWithHost:self.host
           nodeAtScreenPoint:^uint32_t(NSPoint point) { return [weakSelf _accessoryNodeAtScreenPoint:point]; }
           driveControlAtScreenPoint:^BOOL(NSPoint point, NvInteractionEvent kind) {
             return [weakSelf _driveAccessoryControlAtScreenPoint:point kind:kind];
           }];
  }
  [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_DID_OPEN word0:0u hasWord:NO];
}

- (void)menuDidClose:(NSMenu *)menu {
  [scrubber_ menuClosed];
  [self _restoreAccessoriesNow];
  self.hasLastClickScreenPoint = NO;
  if (menu == self.activeMenu) {
    self.activeMenu = nil;
    [self.deferredPlaceholders removeAllObjects];
  }
  [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_WILL_CLOSE word0:0u hasWord:NO];
  [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_DID_CLOSE word0:0u hasWord:NO];
}

@end

#endif
