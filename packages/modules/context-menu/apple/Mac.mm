#import "Internal.hpp"

#if TARGET_OS_OSX

#include <unordered_set>

@implementation NvMacContextMenuTarget

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId {
  if ((self = [super init])) {
    _host = host;
    _nodeId = nodeId;
    _interactive = YES;
    _deferredPlaceholders = [NSMutableDictionary dictionary];
  }
  return self;
}

- (void)invalidate {
  _host = nil;
  _nodeId = 0u;
  _interactive = NO;
  _activeMenu.delegate = nil;
  _activeMenu = nil;
  [_deferredPlaceholders removeAllObjects];
  spec_ = {};
  deferred_ = {};
}

- (void)_dispatchEvent:(uint32_t)eventId word0:(uint32_t)w0 hasWord:(BOOL)hasWord {
  if (self.host == nil || self.nodeId == 0u) return;
  [self.host dispatchTableEvent:eventId
                       forTable:NV_TABLE_CONTEXT_MENU_KEY
                         nodeId:self.nodeId
                          flags:0u
                        payload:(hasWord ? &w0 : nullptr)
                   payloadCount:(hasWord ? 1u : 0u)
                          bytes:nil];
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
          [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_DEFERRED_REQUEST word0:it.id hasWord:YES];
        }
      }
    } else if (it.kind == nv::context_menu::kElementAction) {
      NSString *title = nv::context_menu::apple::nsstring_from_sv(it.title);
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
          mi.subtitle = nv::context_menu::apple::nsstring_from_sv(it.subtitle);
        } else {
          mi.toolTip = nv::context_menu::apple::nsstring_from_sv(it.subtitle);
        }
      }
      if (!it.icon.empty()) {
        NSString *sym = nv::context_menu::apple::nsstring_from_sv(it.icon);
        NSImage *img = [NSImage imageWithSystemSymbolName:sym accessibilityDescription:title];
        if (img != nil) {
          if (it.is_destructive()) {
            NSImageSymbolConfiguration *cfg =
                [NSImageSymbolConfiguration configurationWithHierarchicalColor:[NSColor systemRedColor]];
            img = [img imageWithSymbolConfiguration:cfg] ?: img;
          }
          mi.image = img;
        }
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
          NSString *hdr = nv::context_menu::apple::nsstring_from_sv(it.title);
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
        NSString *title = nv::context_menu::apple::nsstring_from_sv(it.title);
        NSMenuItem *subItem = [[NSMenuItem alloc] initWithTitle:title action:nil keyEquivalent:@""];
        if (!it.subtitle.empty()) {
          if (@available(macOS 14.4, *)) {
            subItem.subtitle = nv::context_menu::apple::nsstring_from_sv(it.subtitle);
          } else {
            subItem.toolTip = nv::context_menu::apple::nsstring_from_sv(it.subtitle);
          }
        }
        if (!it.icon.empty()) {
          subItem.image = [NSImage imageWithSystemSymbolName:nv::context_menu::apple::nsstring_from_sv(it.icon)
                                    accessibilityDescription:title];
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

- (nullable NSMenu *)buildContextMenu {
  if (!self.interactive || spec_.items.empty()) return nil;
  [self.deferredPlaceholders removeAllObjects];
  NSMenu *menu = [[NSMenu alloc] initWithTitle:nv::context_menu::apple::nsstring_from_sv(spec_.title)];
  menu.autoenablesItems = NO;
  menu.delegate = self;
  if (!spec_.title.empty()) {
    NSString *title = nv::context_menu::apple::nsstring_from_sv(spec_.title);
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
}

- (void)menuWillOpen:(NSMenu *)menu {
  (void)menu;
  [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_WILL_OPEN word0:0u hasWord:NO];
  [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_DID_OPEN word0:0u hasWord:NO];
}

- (void)menuDidClose:(NSMenu *)menu {
  if (menu == self.activeMenu) {
    self.activeMenu = nil;
    [self.deferredPlaceholders removeAllObjects];
  }
  [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_WILL_CLOSE word0:0u hasWord:NO];
  [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_DID_CLOSE word0:0u hasWord:NO];
}

@end

@implementation NvMacContextMenuContainerView

- (nullable NSMenu *)menuForEvent:(NSEvent *)event {
  (void)event;
  if (self.nvContextMenuTarget != nil) {
    NSMenu *m = [self.nvContextMenuTarget buildContextMenu];
    if (m != nil) return m;
  }
  return [super menuForEvent:event];
}

@end

#endif
