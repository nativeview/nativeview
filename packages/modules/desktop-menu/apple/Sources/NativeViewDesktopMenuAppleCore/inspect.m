#import "internal.h"

#if TARGET_OS_OSX

void* nv_dm_apple_app_menu_handle(const NvDmAppleHost* host) {
  NvDmAppleHostState* st = nv_dm_state(host);
  if (st == nil) return NULL;
  pthread_mutex_lock(&st->mu);
  void* ptr = (__bridge void*)st->appMenu.root;
  pthread_mutex_unlock(&st->mu);
  return ptr;
}

void* nv_dm_apple_item_handle(const NvDmAppleHost* host, uint32_t item_id) {
  NvDmAppleHostState* st = nv_dm_state(host);
  if (st == nil) return NULL;
  pthread_mutex_lock(&st->mu);
  void* ptr = (__bridge void*)nv_dm_find_first_item_locked(st, item_id);
  pthread_mutex_unlock(&st->mu);
  return ptr;
}

void* nv_dm_apple_tray_item_handle(const NvDmAppleHost* host, uint32_t tray_id) {
  NvDmAppleHostState* st = nv_dm_state(host);
  if (st == nil) return NULL;
  pthread_mutex_lock(&st->mu);
  NvDmAppleOwnedTray* tray = st->trays[@(tray_id)];
  void* ptr = tray != nil ? (__bridge void*)tray.statusItem : NULL;
  pthread_mutex_unlock(&st->mu);
  return ptr;
}

uint8_t nv_dm_apple_inspect_item(
    const NvDmAppleHost* host,
    uint32_t item_id,
    uint8_t* out_enabled,
    uint8_t* out_checked,
    uint64_t* out_mod_mask,
    nv_dm_apple_str_cb on_title,
    void* title_ctx,
    nv_dm_apple_str_cb on_key_eq,
    void* key_ctx) {
  NvDmAppleHostState* st = nv_dm_state(host);
  if (st == nil) return 0u;
  __block uint8_t found = 0u;
  nv_dm_run_on_main_sync(^{
    @autoreleasepool {
      pthread_mutex_lock(&st->mu);
      NSMenuItem* item = nv_dm_find_first_item_locked(st, item_id);
      if (item != nil) {
        found = 1u;
        if (out_enabled != NULL) *out_enabled = item.enabled ? 1u : 0u;
        if (out_checked != NULL) *out_checked = (item.state == NSControlStateValueOn) ? 1u : 0u;
        if (out_mod_mask != NULL) *out_mod_mask = (uint64_t)item.keyEquivalentModifierMask;
        nv_dm_emit_nsstring(item.title, on_title, title_ctx);
        nv_dm_emit_nsstring(item.keyEquivalent, on_key_eq, key_ctx);
      }
      pthread_mutex_unlock(&st->mu);
    }
  });
  return found;
}

uint8_t nv_dm_apple_inspect_tray(
    const NvDmAppleHost* host,
    uint32_t tray_id,
    uint8_t* out_visible,
    uint8_t* out_menu_on_left_click,
    uint8_t* out_has_status_item_menu,
    size_t* out_rep_count,
    nv_dm_apple_str_cb on_title,
    void* title_ctx,
    nv_dm_apple_str_cb on_tooltip,
    void* tooltip_ctx) {
  NvDmAppleHostState* st = nv_dm_state(host);
  if (st == nil) return 0u;
  __block uint8_t found = 0u;
  nv_dm_run_on_main_sync(^{
    @autoreleasepool {
      pthread_mutex_lock(&st->mu);
      NvDmAppleOwnedTray* tray = st->trays[@(tray_id)];
      if (tray != nil && tray.statusItem != nil) {
        found = 1u;
        NSStatusBarButton* btn = tray.statusItem.button;
        if (out_visible != NULL) *out_visible = tray.statusItem.visible ? 1u : 0u;
        if (out_menu_on_left_click != NULL) {
          *out_menu_on_left_click = tray.menuOnLeftClick ? 1u : 0u;
        }
        if (out_has_status_item_menu != NULL) {
          *out_has_status_item_menu = (tray.statusItem.menu != nil) ? 1u : 0u;
        }
        if (out_rep_count != NULL) {
          *out_rep_count = (btn != nil && btn.image != nil) ? btn.image.representations.count : 0u;
        }
        nv_dm_emit_nsstring(btn != nil ? btn.title : @"", on_title, title_ctx);
        nv_dm_emit_nsstring(btn != nil ? btn.toolTip : @"", on_tooltip, tooltip_ctx);
      }
      pthread_mutex_unlock(&st->mu);
    }
  });
  return found;
}

uint8_t nv_dm_apple_inspect_tray_image_size(
    const NvDmAppleHost* host,
    uint32_t tray_id,
    double* out_width,
    double* out_height) {
  NvDmAppleHostState* st = nv_dm_state(host);
  if (st == nil) return 0u;
  __block uint8_t found = 0u;
  nv_dm_run_on_main_sync(^{
    @autoreleasepool {
      pthread_mutex_lock(&st->mu);
      NvDmAppleOwnedTray* tray = st->trays[@(tray_id)];
      NSImage* img = tray != nil ? tray.statusItem.button.image : nil;
      if (img != nil) {
        found = 1u;
        if (out_width != NULL) *out_width = (double)img.size.width;
        if (out_height != NULL) *out_height = (double)img.size.height;
      }
      pthread_mutex_unlock(&st->mu);
    }
  });
  return found;
}

uint8_t nv_dm_apple_has_tray_icon(const NvDmAppleHost* host, uint32_t tray_id) {
  NvDmAppleHostState* st = nv_dm_state(host);
  if (st == nil) return 0u;
  pthread_mutex_lock(&st->mu);
  uint8_t has = (st->trays[@(tray_id)] != nil) ? 1u : 0u;
  pthread_mutex_unlock(&st->mu);
  return has;
}

uint8_t nv_dm_apple_perform_item_action(NvDmAppleHost* host, uint32_t item_id) {
  NvDmAppleHostState* st = nv_dm_state(host);
  if (st == nil) return 0u;
  __block uint8_t fired = 0u;
  nv_dm_run_on_main_sync(^{
    @autoreleasepool {
      NSMenuItem* item = nil;
      NvDmAppleTarget* tgt = nil;
      pthread_mutex_lock(&st->mu);
      item = nv_dm_find_first_item_locked(st, item_id);
      tgt = st->target;
      pthread_mutex_unlock(&st->mu);
      if (item != nil && item.enabled && tgt != nil && item.target == tgt &&
          item.action == @selector(onMenuItem:)) {
        [tgt onMenuItem:item];
        fired = 1u;
      }
    }
  });
  return fired;
}

uint8_t nv_dm_apple_perform_tray_click(
    NvDmAppleHost* host,
    uint32_t tray_id,
    uint8_t trigger) {
  NvDmAppleHostState* st = nv_dm_state(host);
  if (st == nil) return 0u;
  __block uint8_t fired = 0u;
  nv_dm_run_on_main_sync(^{
    @autoreleasepool {
      NSStatusBarButton* btn = nil;
      NvDmAppleTarget* tgt = nil;
      BOOL blockedByMenu = NO;
      pthread_mutex_lock(&st->mu);
      NvDmAppleOwnedTray* tray = st->trays[@(tray_id)];
      if (tray != nil && tray.statusItem != nil) {
        btn = tray.statusItem.button;
        tgt = st->target;
        if (tray.statusItem.menu != nil) {
          blockedByMenu = YES;
        }
      }
      pthread_mutex_unlock(&st->mu);
      if (btn == nil || tgt == nil || blockedByMenu) return;
      if (btn.target != tgt || btn.action != @selector(onTrayButton:)) return;
      NvDmAppleTrayAnchorRect anchor = nv_dm_compute_tray_anchor_on_main(btn);
      [st emitTrayActivatedSurfaceId:tgt.surfaceId
                           reloadGen:tgt.reloadGen
                              trayId:tray_id
                             trigger:trigger
                              anchor:anchor];
      fired = 1u;
    }
  });
  return fired;
}

uint8_t nv_dm_apple_dispatch_tray_event_for_test(
    NvDmAppleHost* host,
    uint32_t tray_id,
    void* ns_event,
    uint8_t* out_would_pop_menu) {
  if (out_would_pop_menu != NULL) *out_would_pop_menu = 0u;
  NvDmAppleHostState* st = nv_dm_state(host);
  if (st == nil) return 0u;
  __block uint8_t handled = 0u;
  __block uint8_t would_pop = 0u;
  nv_dm_run_on_main_sync(^{
    @autoreleasepool {
      NSStatusBarButton* btn = nil;
      NvDmAppleTarget* tgt = nil;
      BOOL blockedByMenu = NO;
      pthread_mutex_lock(&st->mu);
      NvDmAppleOwnedTray* tray = st->trays[@(tray_id)];
      if (tray != nil && tray.statusItem != nil) {
        btn = tray.statusItem.button;
        tgt = st->target;
        if (tray.statusItem.menu != nil) {
          blockedByMenu = YES;
        }
      }
      pthread_mutex_unlock(&st->mu);
      if (btn == nil || tgt == nil || blockedByMenu) return;
      BOOL pop = NO;
      NSEvent* ev = ns_event != NULL ? (__bridge NSEvent*)ns_event : nil;
      if ([tgt dispatchTrayButton:btn event:ev allowPopup:NO wouldPopMenu:&pop]) {
        handled = 1u;
        would_pop = pop ? 1u : 0u;
      }
    }
  });
  if (out_would_pop_menu != NULL) *out_would_pop_menu = would_pop;
  return handled;
}

#else /* !TARGET_OS_OSX */

void* nv_dm_apple_app_menu_handle(const NvDmAppleHost* host) {
  (void)host;
  return NULL;
}

void* nv_dm_apple_item_handle(const NvDmAppleHost* host, uint32_t item_id) {
  (void)host;
  (void)item_id;
  return NULL;
}

void* nv_dm_apple_tray_item_handle(const NvDmAppleHost* host, uint32_t tray_id) {
  (void)host;
  (void)tray_id;
  return NULL;
}

uint8_t nv_dm_apple_inspect_item(
    const NvDmAppleHost* host,
    uint32_t item_id,
    uint8_t* out_enabled,
    uint8_t* out_checked,
    uint64_t* out_mod_mask,
    nv_dm_apple_str_cb on_title,
    void* title_ctx,
    nv_dm_apple_str_cb on_key_eq,
    void* key_ctx) {
  (void)host;
  (void)item_id;
  (void)out_enabled;
  (void)out_checked;
  (void)out_mod_mask;
  (void)on_title;
  (void)title_ctx;
  (void)on_key_eq;
  (void)key_ctx;
  return 0u;
}

uint8_t nv_dm_apple_inspect_tray(
    const NvDmAppleHost* host,
    uint32_t tray_id,
    uint8_t* out_visible,
    uint8_t* out_menu_on_left_click,
    uint8_t* out_has_status_item_menu,
    size_t* out_rep_count,
    nv_dm_apple_str_cb on_title,
    void* title_ctx,
    nv_dm_apple_str_cb on_tooltip,
    void* tooltip_ctx) {
  (void)host;
  (void)tray_id;
  (void)out_visible;
  (void)out_menu_on_left_click;
  (void)out_has_status_item_menu;
  (void)out_rep_count;
  (void)on_title;
  (void)title_ctx;
  (void)on_tooltip;
  (void)tooltip_ctx;
  return 0u;
}

uint8_t nv_dm_apple_inspect_tray_image_size(
    const NvDmAppleHost* host,
    uint32_t tray_id,
    double* out_width,
    double* out_height) {
  (void)host;
  (void)tray_id;
  (void)out_width;
  (void)out_height;
  return 0u;
}

uint8_t nv_dm_apple_has_tray_icon(const NvDmAppleHost* host, uint32_t tray_id) {
  (void)host;
  (void)tray_id;
  return 0u;
}

uint8_t nv_dm_apple_perform_item_action(NvDmAppleHost* host, uint32_t item_id) {
  (void)host;
  (void)item_id;
  return 0u;
}

uint8_t nv_dm_apple_perform_tray_click(
    NvDmAppleHost* host,
    uint32_t tray_id,
    uint8_t trigger) {
  (void)host;
  (void)tray_id;
  (void)trigger;
  return 0u;
}

uint8_t nv_dm_apple_dispatch_tray_event_for_test(
    NvDmAppleHost* host,
    uint32_t tray_id,
    void* ns_event,
    uint8_t* out_would_pop_menu) {
  (void)host;
  (void)tray_id;
  (void)ns_event;
  if (out_would_pop_menu != NULL) *out_would_pop_menu = 0u;
  return 0u;
}

#endif /* TARGET_OS_OSX */
