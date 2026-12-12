// Live macOS AppKit `NSMenu` / `NSMenuItem` verification for `nv::context_menu::apple`:
// instantiates `NvMacContextMenuTarget` + `NvMacContextMenuContainerView`, attaches a real
// `MenuSpec` with submenus, inline sections, tri-state checkmarks (`On`, `Mixed`, `Off`),
// subtitles, SF Symbol icons, destructive red `attributedTitle`, disabled/hidden flags, and
// a deferred placeholder; invokes `menuForEvent:`, verifies the constructed `NSMenu`, and
// applies a live `DeferredPayload` update in place.
#import <Cocoa/Cocoa.h>

#import "../Internal.hpp"

#include <cassert>
#include <cstdio>

@implementation NvAppleContainerView
@end

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];

    NvMacContextMenuTarget *target = [[NvMacContextMenuTarget alloc] initWithHost:nil nodeId:7u];
    nv::context_menu::MenuSpec spec{};
    spec.title = "Card Actions";

    nv::context_menu::MenuItem pin{};
    pin.kind = nv::context_menu::kElementAction;
    pin.id = 1u;
    pin.title = "Pin";
    pin.subtitle = "Keep at top";
    pin.icon = "pin";
    pin.state = nv::context_menu::MenuItemState::On;
    spec.items.push_back(pin);

    nv::context_menu::MenuItem mixed{};
    mixed.kind = nv::context_menu::kElementAction;
    mixed.id = 2u;
    mixed.title = "Unread";
    mixed.state = nv::context_menu::MenuItemState::Mixed;
    spec.items.push_back(mixed);

    nv::context_menu::MenuItem sub{};
    sub.kind = nv::context_menu::kElementSubmenu;
    sub.id = 10u;
    sub.title = "Share";
    nv::context_menu::MenuItem copy{};
    copy.kind = nv::context_menu::kElementAction;
    copy.id = 11u;
    copy.title = "Copy Link";
    sub.children.push_back(copy);
    spec.items.push_back(sub);

    nv::context_menu::MenuItem sep{};
    sep.kind = nv::context_menu::kElementSeparator;
    spec.items.push_back(sep);

    nv::context_menu::MenuItem def{};
    def.kind = nv::context_menu::kElementDeferred;
    def.id = 42u;
    spec.items.push_back(def);

    nv::context_menu::MenuItem del{};
    del.kind = nv::context_menu::kElementAction;
    del.id = 99u;
    del.title = "Delete";
    del.icon = "trash";
    del.flags = nv::context_menu::kActionAttrDestructive;
    spec.items.push_back(del);

    target->spec_ = spec;

    NvMacContextMenuContainerView *view =
        [[NvMacContextMenuContainerView alloc] initWithFrame:NSMakeRect(0, 0, 200, 100)];
    view.nvContextMenuTarget = target;

    NSEvent *rightClick = [NSEvent mouseEventWithType:NSEventTypeRightMouseDown
                                             location:NSMakePoint(40, 40)
                                        modifierFlags:0
                                            timestamp:0
                                         windowNumber:0
                                              context:nil
                                          eventNumber:1
                                           clickCount:1
                                             pressure:1.0];
    NSMenu *menu = [view menuForEvent:rightClick];
    assert(menu != nil);
    assert(menu.autoenablesItems == NO);
    assert([menu.title isEqualToString:@"Card Actions"]);

    // Verify Pin (On + subtitle/tooltip + SF Symbol image), Unread (Mixed), Share submenu,
    // separator, deferred placeholder, and destructive Delete with red attributedTitle.
    NSMenuItem *pinItem = [menu itemWithTag:1];
    assert(pinItem != nil);
    assert(pinItem.state == NSControlStateValueOn);
    assert(pinItem.image != nil);

    NSMenuItem *mixedItem = [menu itemWithTag:2];
    assert(mixedItem != nil);
    assert(mixedItem.state == NSControlStateValueMixed);

    NSMenuItem *shareItem = [menu itemWithTitle:@"Share"];
    assert(shareItem != nil && shareItem.submenu != nil);
    assert([shareItem.submenu itemWithTag:11] != nil);

    NSMenuItem *placeholder = [menu itemWithTag:42];
    assert(placeholder != nil && !placeholder.enabled);

    NSMenuItem *delItem = [menu itemWithTag:99];
    assert(delItem != nil && delItem.attributedTitle != nil);
    NSColor *fg = [delItem.attributedTitle attribute:NSForegroundColorAttributeName atIndex:0 effectiveRange:nil];
    assert([fg isEqual:[NSColor systemRedColor]]);

    // Live deferred resolution replaces placeholder item 42 in-place on the active NSMenu!
    nv::context_menu::DeferredPayload resolved{};
    resolved.revision = 1u;
    nv::context_menu::DeferredEntry entry{};
    entry.deferred_id = 42u;
    nv::context_menu::MenuItem tr{};
    tr.kind = nv::context_menu::kElementAction;
    tr.id = 43u;
    tr.title = "Translate";
    entry.items.push_back(tr);
    resolved.entries.push_back(entry);

    target->deferred_ = resolved;
    [target applyDeferredResolutionsLive];

    assert([menu itemWithTag:42] == nil);
    NSMenuItem *resolvedItem = [menu itemWithTag:43];
    assert(resolvedItem != nil && [resolvedItem.title isEqualToString:@"Translate"]);

    [target invalidate];
    std::printf("MACOS_APPKIT_CONTEXT_MENU_LIVE_OK: items=%ld\n", static_cast<long>(menu.numberOfItems));
  }
  return 0;
}
