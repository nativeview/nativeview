#import "internal.h"

#if TARGET_OS_OSX

@implementation NvDmAppleItemMeta
@end

@implementation NvDmAppleOwnedMenu
- (instancetype)init {
  if ((self = [super init])) {
    _byId = [NSMutableDictionary dictionary];
    _registeredItems = [NSMutableArray array];
  }
  return self;
}
- (void)clearWithTarget:(NvDmAppleTarget*)tgt {
  for (NSMenuItem* item in _byId.allValues) {
    if (tgt != nil && item.target == tgt) {
      item.target = nil;
      item.action = nil;
    }
  }
  if (tgt != nil) {
    for (NSMenuItem* item in _registeredItems) {
      [tgt.itemMeta removeObjectForKey:item];
    }
  }
  [_registeredItems removeAllObjects];
  [_byId removeAllObjects];
  _root = nil;
}
@end

@implementation NvDmAppleOwnedTray
@end

@implementation NvDmAppleTarget

- (instancetype)initWithHostState:(NvDmAppleHostState*)state {
  if ((self = [super init])) {
    _hostState = state;
    _surfaceId = 0u;
    _reloadGen = 0u;
    _itemMeta = [NSMapTable mapTableWithKeyOptions:(NSPointerFunctionsOpaqueMemory |
                                                    NSPointerFunctionsObjectPointerPersonality)
                                      valueOptions:NSPointerFunctionsStrongMemory];
  }
  return self;
}

- (void)onMenuItem:(NSMenuItem*)sender {
  if (sender == nil) return;
  NvDmAppleItemMeta* meta = [_itemMeta objectForKey:sender];
  if (meta == nil) return;
  if (meta.kind == NV_DM_KIND_CHECKBOX) {
    sender.state = (sender.state == NSControlStateValueOn) ? NSControlStateValueOff
                                                           : NSControlStateValueOn;
  } else if (meta.kind == NV_DM_KIND_RADIO && meta.radioGroup != 0u) {
    NSMenu* parent = meta.parentMenu;
    if (parent != nil) {
      for (NSMenuItem* sibling in parent.itemArray) {
        NvDmAppleItemMeta* sm = [_itemMeta objectForKey:sibling];
        if (sm != nil && sm.kind == NV_DM_KIND_RADIO && sm.radioGroup == meta.radioGroup) {
          sibling.state = (sibling == sender) ? NSControlStateValueOn : NSControlStateValueOff;
        }
      }
    }
  }
  NvDmAppleHostState* state = _hostState;
  if (state != nil) {
    [state emitMenuActionSurfaceId:_surfaceId
                         reloadGen:_reloadGen
                            source:meta.source
                   targetSurfaceId:meta.targetSurfaceId
                            itemId:meta.itemId];
  }
}

- (void)onTrayButton:(NSStatusBarButton*)sender {
  (void)[self dispatchTrayButton:sender
                           event:[NSApp currentEvent]
                      allowPopup:YES
                    wouldPopMenu:NULL];
}

- (BOOL)dispatchTrayButton:(NSStatusBarButton*)sender
                     event:(NSEvent*)ev
                allowPopup:(BOOL)allowPopup
              wouldPopMenu:(BOOL*)outWouldPopMenu {
  if (outWouldPopMenu != NULL) *outWouldPopMenu = NO;
  if (sender == nil) return NO;
  uint32_t tray_id = sender.tag > 0 ? (uint32_t)sender.tag : 0u;
  if (tray_id == 0u) return NO;

  uint8_t trigger = NV_DM_TRAY_LEFT_CLICK;
  if (ev != nil) {
    if (ev.type == NSEventTypeRightMouseUp || ev.type == NSEventTypeRightMouseDown) {
      trigger = NV_DM_TRAY_RIGHT_CLICK;
    } else if ((ev.type == NSEventTypeLeftMouseUp || ev.type == NSEventTypeLeftMouseDown) &&
               (ev.modifierFlags & NSEventModifierFlagControl) != 0) {
      trigger = NV_DM_TRAY_RIGHT_CLICK;
    } else if (ev.type == NSEventTypeOtherMouseUp || ev.type == NSEventTypeOtherMouseDown) {
      if (ev.buttonNumber != 2) return NO;
      trigger = NV_DM_TRAY_MIDDLE_CLICK;
    } else if (ev.clickCount >= 2) {
      trigger = NV_DM_TRAY_DOUBLE_CLICK;
    }
  }

  NvDmAppleHostState* state = _hostState;
  if (state == nil) return NO;

  NSMenu* popupMenu = nil;
  if (trigger == NV_DM_TRAY_RIGHT_CLICK) {
    pthread_mutex_lock(&state->mu);
    NvDmAppleOwnedTray* tray = state->trays[@(tray_id)];
    if (tray != nil && tray.menu != nil && tray.menu.root != nil &&
        tray.menu.root.numberOfItems > 0) {
      popupMenu = tray.menu.root;
    }
    pthread_mutex_unlock(&state->mu);
  }

  /* Parity with Win32/Qt/Linux: when a tray menu is attached, right-click / Ctrl+LeftClick opens
   * the native menu instead of also emitting `TrayActivated(RightClick)`. */
  if (popupMenu != nil) {
    if (outWouldPopMenu != NULL) *outWouldPopMenu = YES;
    if (allowPopup) {
      [state popTrayMenuOnMain:popupMenu fromButton:sender];
    }
    return YES;
  }

  NvDmAppleTrayAnchorRect anchor = nv_dm_compute_tray_anchor_on_main(sender);
  [state emitTrayActivatedSurfaceId:_surfaceId
                          reloadGen:_reloadGen
                             trayId:tray_id
                            trigger:trigger
                             anchor:anchor];
  return YES;
}

@end

#endif /* TARGET_OS_OSX */
