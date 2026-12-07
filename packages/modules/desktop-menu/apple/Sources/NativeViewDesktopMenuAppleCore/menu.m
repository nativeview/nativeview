#import "internal.h"

#if TARGET_OS_OSX

typedef struct NvDmPredefinedBinding {
  const char* default_title;
  const char* key_equiv;
  NSEventModifierFlags mods;
  SEL action;
} NvDmPredefinedBinding;

static NvDmPredefinedBinding nv_dm_resolve_predefined(uint8_t role) {
  switch (role) {
    case NV_DM_ROLE_ABOUT:
      return (NvDmPredefinedBinding){"About", "", 0, @selector(orderFrontStandardAboutPanel:)};
    case NV_DM_ROLE_HIDE:
      return (NvDmPredefinedBinding){"Hide", "h", NSEventModifierFlagCommand, @selector(hide:)};
    case NV_DM_ROLE_HIDE_OTHERS:
      return (NvDmPredefinedBinding){
          "Hide Others", "h", NSEventModifierFlagCommand | NSEventModifierFlagOption,
          @selector(hideOtherApplications:)};
    case NV_DM_ROLE_SHOW_ALL:
      return (NvDmPredefinedBinding){"Show All", "", 0, @selector(unhideAllApplications:)};
    case NV_DM_ROLE_QUIT:
      return (NvDmPredefinedBinding){"Quit", "q", NSEventModifierFlagCommand, @selector(terminate:)};
    case NV_DM_ROLE_UNDO:
      return (NvDmPredefinedBinding){"Undo", "z", NSEventModifierFlagCommand, @selector(undo:)};
    case NV_DM_ROLE_REDO:
      return (NvDmPredefinedBinding){
          "Redo", "z", NSEventModifierFlagCommand | NSEventModifierFlagShift, @selector(redo:)};
    case NV_DM_ROLE_CUT:
      return (NvDmPredefinedBinding){"Cut", "x", NSEventModifierFlagCommand, @selector(cut:)};
    case NV_DM_ROLE_COPY:
      return (NvDmPredefinedBinding){"Copy", "c", NSEventModifierFlagCommand, @selector(copy:)};
    case NV_DM_ROLE_PASTE:
      return (NvDmPredefinedBinding){"Paste", "v", NSEventModifierFlagCommand, @selector(paste:)};
    case NV_DM_ROLE_SELECT_ALL:
      return (NvDmPredefinedBinding){"Select All", "a", NSEventModifierFlagCommand, @selector(selectAll:)};
    case NV_DM_ROLE_MINIMIZE:
      return (NvDmPredefinedBinding){"Minimize", "m", NSEventModifierFlagCommand, @selector(performMiniaturize:)};
    case NV_DM_ROLE_ZOOM:
      return (NvDmPredefinedBinding){"Zoom", "", 0, @selector(performZoom:)};
    case NV_DM_ROLE_FULL_SCREEN:
      return (NvDmPredefinedBinding){
          "Toggle Full Screen", "f", NSEventModifierFlagCommand | NSEventModifierFlagControl,
          @selector(toggleFullScreen:)};
    case NV_DM_ROLE_CLOSE_WINDOW:
      return (NvDmPredefinedBinding){"Close Window", "w", NSEventModifierFlagCommand, @selector(performClose:)};
    default:
      return (NvDmPredefinedBinding){"", "", 0, nil};
  }
}

static NSString* nv_dm_unichar_str(unichar c) {
  return [NSString stringWithCharacters:&c length:1];
}

static void nv_dm_resolve_macos_accel(
    const uint8_t* spec,
    size_t spec_len,
    NSString* __autoreleasing* out_key,
    NSEventModifierFlags* out_mods) {
  *out_key = @"";
  *out_mods = 0;
  NvDmCParsedAccel parsed;
  if (!nv_dm_c_parse_accelerator(spec, spec_len, &parsed)) return;

  NSEventModifierFlags mods = 0;
  if (parsed.ctrl) mods |= NSEventModifierFlagControl;
  if (parsed.alt) mods |= NSEventModifierFlagOption;
  if (parsed.shift) mods |= NSEventModifierFlagShift;
  if (parsed.meta || parsed.cmd_or_ctrl) mods |= NSEventModifierFlagCommand;

  NSString* key = @"";
  switch (parsed.key_kind) {
    case NV_DM_KEY_ASCII: {
      char lower = (char)nv_dm_c_ascii_lower(parsed.key_value);
      key = [[NSString alloc] initWithBytes:&lower length:1 encoding:NSASCIIStringEncoding];
      break;
    }
    case NV_DM_KEY_FUNCTION:
      if (parsed.key_value >= 1u && parsed.key_value <= 24u) {
        key = nv_dm_unichar_str((unichar)(NSF1FunctionKey + (parsed.key_value - 1u)));
      }
      break;
    case NV_DM_KEY_ENTER: key = @"\r"; break;
    case NV_DM_KEY_ESCAPE: key = nv_dm_unichar_str(0x001B); break;
    case NV_DM_KEY_TAB: key = @"\t"; break;
    case NV_DM_KEY_SPACE: key = @" "; break;
    case NV_DM_KEY_BACKSPACE: key = nv_dm_unichar_str(0x0008); break;
    case NV_DM_KEY_DELETE: key = nv_dm_unichar_str(NSDeleteFunctionKey); break;
    case NV_DM_KEY_INSERT: key = nv_dm_unichar_str(NSInsertFunctionKey); break;
    case NV_DM_KEY_HOME: key = nv_dm_unichar_str(NSHomeFunctionKey); break;
    case NV_DM_KEY_END: key = nv_dm_unichar_str(NSEndFunctionKey); break;
    case NV_DM_KEY_PAGE_UP: key = nv_dm_unichar_str(NSPageUpFunctionKey); break;
    case NV_DM_KEY_PAGE_DOWN: key = nv_dm_unichar_str(NSPageDownFunctionKey); break;
    case NV_DM_KEY_UP: key = nv_dm_unichar_str(NSUpArrowFunctionKey); break;
    case NV_DM_KEY_DOWN: key = nv_dm_unichar_str(NSDownArrowFunctionKey); break;
    case NV_DM_KEY_LEFT: key = nv_dm_unichar_str(NSLeftArrowFunctionKey); break;
    case NV_DM_KEY_RIGHT: key = nv_dm_unichar_str(NSRightArrowFunctionKey); break;
    default: break;
  }
  if (key.length > 0u) {
    *out_key = key;
    *out_mods = mods;
  }
}

NvDmAppleOwnedMenu* nv_dm_build_menu_on_main(
    const NvDmAppleItem* items,
    size_t count,
    uint8_t source,
    uint32_t target_surface_id,
    NvDmAppleTarget* tgt,
    int32_t* out_status) {
  NvDmAppleOwnedMenu* out = [[NvDmAppleOwnedMenu alloc] init];
  out.root = [[NSMenu alloc] initWithTitle:@""];
  out.root.autoenablesItems = NO;

  NSMutableDictionary<NSNumber*, NSMenu*>* menusByParent = [NSMutableDictionary dictionary];
  menusByParent[@(0u)] = out.root;

  for (size_t i = 0u; i < count; ++i) {
    const NvDmAppleItem* spec = &items[i];
    NSMenu* parentMenu = menusByParent[@(spec->parent_id)];
    if (parentMenu == nil) {
      [out clearWithTarget:tgt];
      *out_status = NV_DM_APPLE_INVALID_ARG;
      return nil;
    }

    NSMenuItem* item = nil;
    if (spec->kind == NV_DM_KIND_SEPARATOR) {
      item = [NSMenuItem separatorItem];
    } else if (spec->kind == NV_DM_KIND_PREDEFINED) {
      NvDmPredefinedBinding bind = nv_dm_resolve_predefined(spec->role);
      NSString* title = (spec->label_len == 0u)
                            ? [NSString stringWithUTF8String:bind.default_title]
                            : nv_dm_nsstring(spec->label, spec->label_len);
      NSString* keyEq = [NSString stringWithUTF8String:bind.key_equiv];
      item = [[NSMenuItem alloc] initWithTitle:title action:bind.action keyEquivalent:keyEq];
      item.keyEquivalentModifierMask = bind.mods;
      item.target = nil;
      item.enabled = spec->enabled != 0u ? YES : NO;
      item.tag = (NSInteger)spec->id;
    } else {
      NSString* title = nv_dm_nsstring(spec->label, spec->label_len);
      NSString* keyEq = @"";
      NSEventModifierFlags mods = 0;
      if (spec->kind != NV_DM_KIND_SUBMENU) {
        nv_dm_resolve_macos_accel(spec->accelerator, spec->accelerator_len, &keyEq, &mods);
      }
      SEL action = (spec->kind == NV_DM_KIND_SUBMENU) ? nil : @selector(onMenuItem:);
      item = [[NSMenuItem alloc] initWithTitle:title action:action keyEquivalent:keyEq];
      /* Always set modifier mask (even when 0) to override AppKit's default Command mask. */
      item.keyEquivalentModifierMask = mods;
      item.target = (spec->kind == NV_DM_KIND_SUBMENU) ? nil : tgt;
      item.enabled = spec->enabled != 0u ? YES : NO;
      item.tag = (NSInteger)spec->id;
      if (spec->kind == NV_DM_KIND_CHECKBOX || spec->kind == NV_DM_KIND_RADIO) {
        item.state = spec->checked != 0u ? NSControlStateValueOn : NSControlStateValueOff;
      }
      if (spec->kind == NV_DM_KIND_SUBMENU) {
        NSMenu* sub = [[NSMenu alloc] initWithTitle:title];
        sub.autoenablesItems = NO;
        item.submenu = sub;
        menusByParent[@(spec->id)] = sub;
      } else {
        NvDmAppleItemMeta* meta = [[NvDmAppleItemMeta alloc] init];
        meta.source = source;
        meta.targetSurfaceId = target_surface_id;
        meta.itemId = spec->id;
        meta.kind = spec->kind;
        meta.radioGroup = spec->radio_group;
        meta.parentMenu = parentMenu;
        [tgt.itemMeta setObject:meta forKey:item];
        [out.registeredItems addObject:item];
      }
    }

    [parentMenu addItem:item];
    out.byId[@(spec->id)] = item;
  }

  *out_status = NV_DM_APPLE_OK;
  return out;
}

NSMenuItem* nv_dm_find_first_item_locked(NvDmAppleHostState* st, uint32_t item_id) {
  NSNumber* key = @(item_id);
  NSMenuItem* item = st->appMenu.byId[key];
  if (item != nil) return item;
  for (NvDmAppleOwnedTray* tray in st->trays.allValues) {
    item = tray.menu.byId[key];
    if (item != nil) return item;
  }
  return nil;
}

/* Deep-copied flat item storage for async `show_context_menu` main-queue dispatch. */
typedef struct NvDmOwnedItemSlice {
  NvDmAppleItem* items;
  size_t count;
  uint8_t* str_buf;
} NvDmOwnedItemSlice;

static void nv_dm_free_owned_slice(NvDmOwnedItemSlice* s) {
  if (s == NULL) return;
  free(s->items);
  free(s->str_buf);
  free(s);
}

static NvDmOwnedItemSlice* nv_dm_clone_items(const NvDmAppleItem* items, size_t count) {
  if (count > SIZE_MAX / sizeof(NvDmAppleItem)) return NULL;
  size_t total_bytes = 0u;
  for (size_t i = 0u; i < count; ++i) {
    if (items[i].label_len > SIZE_MAX - total_bytes) return NULL;
    total_bytes += items[i].label_len;
    if (items[i].accelerator_len > SIZE_MAX - total_bytes) return NULL;
    total_bytes += items[i].accelerator_len;
  }
  NvDmOwnedItemSlice* out = (NvDmOwnedItemSlice*)calloc(1u, sizeof(NvDmOwnedItemSlice));
  if (out == NULL) return NULL;
  if (count == 0u) return out;
  out->items = (NvDmAppleItem*)malloc(count * sizeof(NvDmAppleItem));
  if (out->items == NULL) {
    free(out);
    return NULL;
  }
  if (total_bytes > 0u) {
    out->str_buf = (uint8_t*)malloc(total_bytes);
    if (out->str_buf == NULL) {
      free(out->items);
      free(out);
      return NULL;
    }
  }
  size_t offset = 0u;
  for (size_t i = 0u; i < count; ++i) {
    out->items[i] = items[i];
    if (items[i].label_len > 0u && items[i].label != NULL) {
      memcpy(out->str_buf + offset, items[i].label, items[i].label_len);
      out->items[i].label = out->str_buf + offset;
      offset += items[i].label_len;
    } else {
      out->items[i].label = NULL;
      out->items[i].label_len = 0u;
    }
    if (items[i].accelerator_len > 0u && items[i].accelerator != NULL) {
      memcpy(out->str_buf + offset, items[i].accelerator, items[i].accelerator_len);
      out->items[i].accelerator = out->str_buf + offset;
      offset += items[i].accelerator_len;
    } else {
      out->items[i].accelerator = NULL;
      out->items[i].accelerator_len = 0u;
    }
  }
  out->count = count;
  return out;
}

int32_t nv_dm_apple_set_app_menu(
    NvDmAppleHost* host,
    const NvDmAppleItem* items,
    size_t item_count) {
  int32_t v = nv_dm_c_validate_items((const NvDmCItemView*)items, item_count);
  if (v != NV_DM_OK) return v;
  NvDmAppleHostState* st = nv_dm_state(host);
  if (st == nil) return NV_DM_APPLE_INVALID_ARG;

  __block int32_t status = NV_DM_APPLE_OK;
  nv_dm_run_on_main_sync(^{
    @autoreleasepool {
      pthread_mutex_lock(&st->mu);
      if (!st->alive) {
        pthread_mutex_unlock(&st->mu);
        status = NV_DM_APPLE_CANCELLED;
        return;
      }
      NSMenu* prevRoot = st->appMenu.root;
      [st->appMenu clearWithTarget:st->target];
      NvDmAppleOwnedMenu* built = nv_dm_build_menu_on_main(
          items, item_count, NV_DM_SOURCE_APP_MENU_BAR, 0u, st->target, &status);
      if (status == NV_DM_APPLE_OK && built != nil) {
        st->appMenu = built;
        if (st->applyToNsApp && NSApp != nil) {
          if (item_count == 0u && [NSApp mainMenu] == prevRoot) {
            [NSApp setMainMenu:nil];
          } else {
            [NSApp setMainMenu:built.root];
          }
        }
      }
      pthread_mutex_unlock(&st->mu);
    }
  });
  return status;
}

int32_t nv_dm_apple_set_window_menu(
    NvDmAppleHost* host,
    uint32_t surface_id,
    const NvDmAppleItem* items,
    size_t item_count) {
  (void)host;
  (void)surface_id;
  int32_t v = nv_dm_c_validate_items((const NvDmCItemView*)items, item_count);
  if (v != NV_DM_OK) return v;
  return NV_DM_APPLE_UNSUPPORTED;
}

int32_t nv_dm_apple_update_item(NvDmAppleHost* host, const NvDmApplePatch* patch) {
  if (patch == NULL) return NV_DM_APPLE_INVALID_ARG;
  int32_t v =
      nv_dm_c_validate_patch(patch->item_id, patch->has_label, patch->label, patch->label_len);
  if (v != NV_DM_OK) return v;
  NvDmAppleHostState* st = nv_dm_state(host);
  if (st == nil) return NV_DM_APPLE_INVALID_ARG;

  __block int32_t status = NV_DM_APPLE_OK;
  nv_dm_run_on_main_sync(^{
    @autoreleasepool {
      pthread_mutex_lock(&st->mu);
      if (!st->alive) {
        pthread_mutex_unlock(&st->mu);
        status = NV_DM_APPLE_CANCELLED;
        return;
      }
      NSMutableArray<NSMenuItem*>* matches = [NSMutableArray arrayWithCapacity:2u];
      NSNumber* key = @(patch->item_id);
      NSMenuItem* appItem = st->appMenu.byId[key];
      if (appItem != nil) [matches addObject:appItem];
      for (NvDmAppleOwnedTray* tray in st->trays.allValues) {
        NSMenuItem* tItem = tray.menu.byId[key];
        if (tItem != nil) [matches addObject:tItem];
      }
      if (matches.count == 0u) {
        pthread_mutex_unlock(&st->mu);
        status = NV_DM_APPLE_NOT_FOUND;
        return;
      }
      for (NSMenuItem* item in matches) {
        if (patch->has_label != 0u) {
          NSString* title = nv_dm_nsstring(patch->label, patch->label_len);
          item.title = title;
          if (item.submenu != nil) {
            item.submenu.title = title;
          }
        }
        if (patch->has_enabled != 0u) {
          item.enabled = patch->enabled != 0u ? YES : NO;
        }
        if (patch->has_checked != 0u) {
          item.state = patch->checked != 0u ? NSControlStateValueOn : NSControlStateValueOff;
        }
      }
      pthread_mutex_unlock(&st->mu);
    }
  });
  return status;
}

int32_t nv_dm_apple_show_context_menu(
    NvDmAppleHost* host,
    const NvDmAppleContextMenuReq* req) {
  if (req == NULL) return NV_DM_APPLE_INVALID_ARG;
  int32_t v = nv_dm_c_validate_context_menu(
      req->request_id, req->x, req->y, (const NvDmCItemView*)req->items, req->item_count);
  if (v != NV_DM_OK) return v;
  NvDmAppleHostState* st = nv_dm_state(host);
  if (st == nil) return NV_DM_APPLE_INVALID_ARG;
  if (![st isAlive]) return NV_DM_APPLE_CANCELLED;

  NvDmOwnedItemSlice* cloned = nv_dm_clone_items(req->items, req->item_count);
  if (cloned == NULL) return NV_DM_APPLE_INTERNAL_ERROR;

  uint64_t request_id = req->request_id;
  uint32_t target_surface_id = req->target_surface_id;
  uint32_t surface_id = req->surface_id;
  uint32_t reload_gen = req->reload_gen;
  CGFloat req_x = (CGFloat)req->x;
  CGFloat req_y = (CGFloat)req->y;

  dispatch_async(dispatch_get_main_queue(), ^{
    @autoreleasepool {
      if (![st isAlive]) {
        nv_dm_free_owned_slice(cloned);
        return;
      }
      NvDmAppleTarget* localTarget = [[NvDmAppleTarget alloc] initWithHostState:st];
      localTarget.surfaceId = surface_id;
      localTarget.reloadGen = reload_gen;

      int32_t build_status = NV_DM_APPLE_OK;
      NvDmAppleOwnedMenu* built = nv_dm_build_menu_on_main(
          cloned->items, cloned->count, NV_DM_SOURCE_CONTEXT_MENU, target_surface_id, localTarget,
          &build_status);
      nv_dm_free_owned_slice(cloned);

      if (build_status != NV_DM_APPLE_OK || built == nil || built.root == nil) {
        [st emitContextMenuClosedSurfaceId:surface_id reloadGen:reload_gen requestId:request_id];
        return;
      }

      NSWindow* targetWindow = nil;
      pthread_mutex_lock(&st->mu);
      if (!st->alive) {
        pthread_mutex_unlock(&st->mu);
        [built clearWithTarget:localTarget];
        return;
      }
      if (target_surface_id != 0u) {
        targetWindow = [st->boundWindows objectForKey:@(target_surface_id)];
      }
      [st->activePopups addPointer:(__bridge void*)built.root];
      pthread_mutex_unlock(&st->mu);

      /* When `target_surface_id == 0`, anchor at the pointer / Cocoa screen coordinates rather
       * than binding into an arbitrary background window's client space. */
      if (target_surface_id != 0u && targetWindow == nil && NSApp != nil) {
        targetWindow = [NSApp keyWindow] ?: [NSApp mainWindow];
      }
      NSView* view = (target_surface_id != 0u && targetWindow != nil) ? targetWindow.contentView
                                                                      : nil;
      NSPoint pt = NSMakePoint(req_x, req_y);
      if (view != nil) {
        if (![view isFlipped]) {
          CGFloat flippedY = view.bounds.size.height - pt.y;
          pt.y = flippedY > 0.0 ? flippedY : 0.0;
        }
      } else {
        /* Accessory / 0-window fallback: anchor safely in Cocoa screen coordinates. */
        if (req_x == 0.0 && req_y == 0.0) {
          pt = [NSEvent mouseLocation];
        } else {
          CGFloat primaryH = nv_dm_primary_screen_height();
          pt = NSMakePoint(req_x, primaryH - req_y);
        }
      }

      (void)[built.root popUpMenuPositioningItem:nil atLocation:pt inView:view];

      pthread_mutex_lock(&st->mu);
      for (NSUInteger i = st->activePopups.count; i > 0u; --i) {
        void* p = [st->activePopups pointerAtIndex:i - 1u];
        if (p == NULL || p == (__bridge void*)built.root) {
          [st->activePopups removePointerAtIndex:i - 1u];
        }
      }
      pthread_mutex_unlock(&st->mu);

      [built clearWithTarget:localTarget];
      [st emitContextMenuClosedSurfaceId:surface_id reloadGen:reload_gen requestId:request_id];
    }
  });
  return NV_DM_APPLE_OK;
}

#else /* !TARGET_OS_OSX */

int32_t nv_dm_apple_set_app_menu(
    NvDmAppleHost* host,
    const NvDmAppleItem* items,
    size_t item_count) {
  (void)host;
  int32_t v = nv_dm_c_validate_items((const NvDmCItemView*)items, item_count);
  return v != NV_DM_OK ? v : NV_DM_APPLE_UNSUPPORTED;
}

int32_t nv_dm_apple_set_window_menu(
    NvDmAppleHost* host,
    uint32_t surface_id,
    const NvDmAppleItem* items,
    size_t item_count) {
  (void)host;
  (void)surface_id;
  int32_t v = nv_dm_c_validate_items((const NvDmCItemView*)items, item_count);
  return v != NV_DM_OK ? v : NV_DM_APPLE_UNSUPPORTED;
}

int32_t nv_dm_apple_update_item(NvDmAppleHost* host, const NvDmApplePatch* patch) {
  (void)host;
  if (patch == NULL) return NV_DM_APPLE_INVALID_ARG;
  int32_t v =
      nv_dm_c_validate_patch(patch->item_id, patch->has_label, patch->label, patch->label_len);
  return v != NV_DM_OK ? v : NV_DM_APPLE_UNSUPPORTED;
}

int32_t nv_dm_apple_show_context_menu(
    NvDmAppleHost* host,
    const NvDmAppleContextMenuReq* req) {
  (void)host;
  if (req == NULL) return NV_DM_APPLE_INVALID_ARG;
  int32_t v = nv_dm_c_validate_context_menu(
      req->request_id, req->x, req->y, (const NvDmCItemView*)req->items, req->item_count);
  return v != NV_DM_OK ? v : NV_DM_APPLE_UNSUPPORTED;
}

#endif /* TARGET_OS_OSX */
