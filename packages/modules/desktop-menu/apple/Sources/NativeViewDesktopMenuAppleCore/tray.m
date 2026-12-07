#import "internal.h"

#if TARGET_OS_OSX

static NSImage* nv_dm_image_from_frames(
    const NvDmAppleTrayFrame* frames,
    size_t frame_count,
    uint8_t is_template) {
  if (frames == NULL || frame_count == 0u) return nil;

  /* Determine canonical logical point size: prefer explicit 1x frame, else divide by scale_x100
   * (or clamp oversized auto-scale icons to 18pt for macOS menu-bar ergonomics). */
  const NvDmAppleTrayFrame* base = &frames[0];
  for (size_t i = 0u; i < frame_count; ++i) {
    if (frames[i].scale_x100 == 100u) {
      base = &frames[i];
      break;
    }
  }
  CGFloat pt_w = (CGFloat)base->width;
  CGFloat pt_h = (CGFloat)base->height;
  if (base->scale_x100 > 0u) {
    CGFloat div = (CGFloat)base->scale_x100 / 100.0;
    pt_w /= div;
    pt_h /= div;
  } else {
    CGFloat max_dim = pt_w > pt_h ? pt_w : pt_h;
    if (max_dim > 22.0) {
      CGFloat scale = 18.0 / max_dim;
      pt_w *= scale;
      pt_h *= scale;
    }
  }
  NSSize logical_size = NSMakeSize(pt_w, pt_h);
  NSImage* img = [[NSImage alloc] initWithSize:logical_size];
  NSUInteger added = 0u;

  for (size_t i = 0u; i < frame_count; ++i) {
    const NvDmAppleTrayFrame* f = &frames[i];
    if (f->rgba == NULL || f->rgba_len == 0u || f->width == 0u || f->height == 0u) continue;
    NSBitmapImageRep* rep = [[NSBitmapImageRep alloc]
        initWithBitmapDataPlanes:NULL
                      pixelsWide:(NSInteger)f->width
                      pixelsHigh:(NSInteger)f->height
                   bitsPerSample:8
                 samplesPerPixel:4
                        hasAlpha:YES
                        isPlanar:NO
                  colorSpaceName:NSCalibratedRGBColorSpace
                    bitmapFormat:NSBitmapFormatAlphaNonpremultiplied
                     bytesPerRow:(NSInteger)(f->width * 4u)
                    bitsPerPixel:32];
    if (rep == nil || rep.bitmapData == NULL) continue;
    memcpy(rep.bitmapData, f->rgba, f->rgba_len);
    rep.size = logical_size;
    [img addRepresentation:rep];
    added += 1u;
  }
  if (added == 0u) return nil;
  [img setTemplate:(is_template != 0u ? YES : NO)];
  return img;
}

static void nv_dm_apply_button_title_and_pos(NSStatusBarButton* btn, NSString* title) {
  if (btn == nil) return;
  btn.title = title != nil ? title : @"";
  if (btn.image != nil && btn.title.length > 0u) {
    btn.imagePosition = NSImageLeading;
  } else if (btn.image != nil) {
    btn.imagePosition = NSImageOnly;
  } else {
    btn.imagePosition = NSNoImage;
  }
}

NvDmAppleTrayAnchorRect nv_dm_compute_tray_anchor_on_main(NSStatusBarButton* btn) {
  NvDmAppleTrayAnchorRect out;
  memset(&out, 0, sizeof(out));
  out.scale_factor = 1.0f;
  out.bar_edge = NV_DM_BAR_EDGE_TOP;
  if (btn == nil) return out;
  NSWindow* win = btn.window;
  if (win == nil) return out;

  NSRect rectInWin = [btn convertRect:btn.bounds toView:nil];
  NSRect screenRect = [win convertRectToScreen:rectInWin];
  CGFloat primaryH = nv_dm_primary_screen_height();

  nv_dm_apple_flip_screen_rect(
      (double)screenRect.origin.x, (double)screenRect.origin.y,
      (double)screenRect.size.width, (double)screenRect.size.height,
      (double)primaryH, &out.x, &out.y, &out.width, &out.height);

  NSScreen* scr = win.screen ?: [NSScreen screens].firstObject ?: [NSScreen mainScreen];
  if (scr != nil) {
    out.scale_factor = scr.backingScaleFactor > 0.0 ? (float)scr.backingScaleFactor : 1.0f;
    NSNumber* screenNum = scr.deviceDescription[@"NSScreenNumber"];
    out.display_id = screenNum != nil ? [screenNum unsignedIntValue] : 0u;
  }
  out.bar_edge = NV_DM_BAR_EDGE_TOP;
  out.is_exact = (screenRect.size.width > 0.0 && screenRect.size.height > 0.0) ? 1u : 0u;
  return out;
}

int32_t nv_dm_apple_set_tray_icon(NvDmAppleHost* host, const NvDmAppleTraySpec* spec) {
  if (spec == NULL) return NV_DM_APPLE_INVALID_ARG;
  int32_t v = nv_dm_c_validate_tray_spec(
      spec->tray_id, spec->title, spec->title_len, spec->tooltip, spec->tooltip_len,
      spec->accessible_label, spec->accessible_label_len,
      (const NvDmCTrayFrameView*)spec->frames, spec->frame_count,
      (const NvDmCItemView*)spec->menu_items, spec->menu_item_count);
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
      /* Build menu BEFORE creating/mutating any NSStatusItem so failures leave zero partial state. */
      NvDmAppleOwnedMenu* builtMenu = nil;
      if (spec->menu_item_count > 0u) {
        int32_t build_status = NV_DM_APPLE_OK;
        builtMenu = nv_dm_build_menu_on_main(
            spec->menu_items, spec->menu_item_count, NV_DM_SOURCE_TRAY_MENU, 0u, st->target,
            &build_status);
        if (build_status != NV_DM_APPLE_OK) {
          pthread_mutex_unlock(&st->mu);
          status = build_status;
          return;
        }
      }

      NSNumber* key = @(spec->tray_id);
      NvDmAppleOwnedTray* tray = st->trays[key];
      if (tray == nil) {
        NSStatusItem* si =
            [[NSStatusBar systemStatusBar] statusItemWithLength:NSVariableStatusItemLength];
        if (si == nil) {
          [builtMenu clearWithTarget:st->target];
          pthread_mutex_unlock(&st->mu);
          status = NV_DM_APPLE_UNSUPPORTED;
          return;
        }
        tray = [[NvDmAppleOwnedTray alloc] init];
        tray.statusItem = si;
        st->trays[key] = tray;
      }
      [tray.menu clearWithTarget:st->target];
      tray.menu = builtMenu;
      tray.menuOnLeftClick = (spec->menu_on_left_click != 0u) ? YES : NO;
      tray.hasCustomA11y = (spec->accessible_label_len > 0u) ? YES : NO;

      NSStatusBarButton* btn = tray.statusItem.button;
      if (btn != nil) {
        NSString* tipStr = nv_dm_nsstring(spec->tooltip, spec->tooltip_len);
        NSString* titleStr = nv_dm_nsstring(spec->title, spec->title_len);
        btn.toolTip = tipStr;
        btn.tag = (NSInteger)spec->tray_id;
        btn.image = nv_dm_image_from_frames(spec->frames, spec->frame_count, spec->is_template);
        nv_dm_apply_button_title_and_pos(btn, titleStr);

        if (tray.hasCustomA11y) {
          [btn setAccessibilityLabel:nv_dm_nsstring(spec->accessible_label,
                                                     spec->accessible_label_len)];
        } else if (tipStr.length > 0u) {
          [btn setAccessibilityLabel:tipStr];
        } else {
          [btn setAccessibilityLabel:nil];
        }

        if (tray.menuOnLeftClick && tray.menu != nil && tray.menu.root != nil) {
          btn.target = nil;
          btn.action = nil;
          tray.statusItem.menu = tray.menu.root;
        } else {
          /* Keep statusItem.menu nil so left-clicks emit LeftClick while right-click / Ctrl+LeftClick
           * manually pops tray.menu.root. */
          tray.statusItem.menu = nil;
          btn.target = st->target;
          btn.action = @selector(onTrayButton:);
          [btn sendActionOn:(NSEventMaskLeftMouseUp | NSEventMaskRightMouseUp |
                             NSEventMaskOtherMouseUp)];
        }
      }
      tray.statusItem.visible = (spec->visible != 0u) ? YES : NO;
      pthread_mutex_unlock(&st->mu);
    }
  });
  return status;
}

int32_t nv_dm_apple_update_tray_icon(NvDmAppleHost* host, const NvDmAppleTrayPatch* patch) {
  int32_t v = nv_dm_c_validate_tray_patch((const NvDmCTrayPatchView*)patch);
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
      NvDmAppleOwnedTray* tray = st->trays[@(patch->tray_id)];
      if (tray == nil || tray.statusItem == nil) {
        pthread_mutex_unlock(&st->mu);
        status = NV_DM_APPLE_NOT_FOUND;
        return;
      }
      NSStatusBarButton* btn = tray.statusItem.button;
      if (btn != nil) {
        if (patch->has_title != 0u) {
          nv_dm_apply_button_title_and_pos(btn, nv_dm_nsstring(patch->title, patch->title_len));
        }
        if (patch->has_tooltip != 0u) {
          NSString* tipStr = nv_dm_nsstring(patch->tooltip, patch->tooltip_len);
          btn.toolTip = tipStr;
          if (!tray.hasCustomA11y) {
            [btn setAccessibilityLabel:(tipStr.length > 0u ? tipStr : nil)];
          }
        }
      }
      if (patch->has_visible != 0u) {
        tray.statusItem.visible = (patch->visible != 0u) ? YES : NO;
      }
      pthread_mutex_unlock(&st->mu);
    }
  });
  return status;
}

int32_t nv_dm_apple_remove_tray_icon(NvDmAppleHost* host, uint32_t tray_id) {
  if (tray_id == 0u) return NV_DM_APPLE_INVALID_ARG;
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
      NSNumber* key = @(tray_id);
      NvDmAppleOwnedTray* tray = st->trays[key];
      if (tray == nil) {
        pthread_mutex_unlock(&st->mu);
        status = NV_DM_APPLE_NOT_FOUND;
        return;
      }
      [st->trays removeObjectForKey:key];
      [tray.menu clearWithTarget:st->target];
      if (tray.statusItem != nil) {
        NSStatusBarButton* btn = tray.statusItem.button;
        if (btn != nil) {
          btn.target = nil;
          btn.action = nil;
        }
        tray.statusItem.menu = nil;
        [[NSStatusBar systemStatusBar] removeStatusItem:tray.statusItem];
        tray.statusItem = nil;
      }
      pthread_mutex_unlock(&st->mu);
    }
  });
  return status;
}

int32_t nv_dm_apple_get_tray_anchor_rect(
    const NvDmAppleHost* host,
    uint32_t tray_id,
    NvDmAppleTrayAnchorRect* out_rect) {
  if (tray_id == 0u || out_rect == NULL) return NV_DM_APPLE_INVALID_ARG;
  NvDmAppleHostState* st = nv_dm_state(host);
  if (st == nil) return NV_DM_APPLE_INVALID_ARG;

  __block int32_t status = NV_DM_APPLE_OK;
  __block NvDmAppleTrayAnchorRect rect;
  memset(&rect, 0, sizeof(rect));
  nv_dm_run_on_main_sync(^{
    @autoreleasepool {
      pthread_mutex_lock(&st->mu);
      if (!st->alive) {
        pthread_mutex_unlock(&st->mu);
        status = NV_DM_APPLE_CANCELLED;
        return;
      }
      NvDmAppleOwnedTray* tray = st->trays[@(tray_id)];
      if (tray == nil || tray.statusItem == nil) {
        pthread_mutex_unlock(&st->mu);
        status = NV_DM_APPLE_NOT_FOUND;
        return;
      }
      if (!tray.statusItem.visible || tray.statusItem.button == nil ||
          tray.statusItem.button.window == nil) {
        pthread_mutex_unlock(&st->mu);
        status = NV_DM_APPLE_OK_NONE;
        return;
      }
      rect = nv_dm_compute_tray_anchor_on_main(tray.statusItem.button);
      pthread_mutex_unlock(&st->mu);
      status = (rect.is_exact != 0u) ? NV_DM_APPLE_OK : NV_DM_APPLE_OK_NONE;
    }
  });
  if (status == NV_DM_APPLE_OK) {
    *out_rect = rect;
  }
  return status;
}

#else /* !TARGET_OS_OSX */

int32_t nv_dm_apple_set_tray_icon(NvDmAppleHost* host, const NvDmAppleTraySpec* spec) {
  (void)host;
  if (spec == NULL) return NV_DM_APPLE_INVALID_ARG;
  int32_t v = nv_dm_c_validate_tray_spec(
      spec->tray_id, spec->title, spec->title_len, spec->tooltip, spec->tooltip_len,
      spec->accessible_label, spec->accessible_label_len,
      (const NvDmCTrayFrameView*)spec->frames, spec->frame_count,
      (const NvDmCItemView*)spec->menu_items, spec->menu_item_count);
  return v != NV_DM_OK ? v : NV_DM_APPLE_UNSUPPORTED;
}

int32_t nv_dm_apple_update_tray_icon(NvDmAppleHost* host, const NvDmAppleTrayPatch* patch) {
  (void)host;
  int32_t v = nv_dm_c_validate_tray_patch((const NvDmCTrayPatchView*)patch);
  return v != NV_DM_OK ? v : NV_DM_APPLE_UNSUPPORTED;
}

int32_t nv_dm_apple_remove_tray_icon(NvDmAppleHost* host, uint32_t tray_id) {
  (void)host;
  return tray_id == 0u ? NV_DM_APPLE_INVALID_ARG : NV_DM_APPLE_UNSUPPORTED;
}

int32_t nv_dm_apple_get_tray_anchor_rect(
    const NvDmAppleHost* host,
    uint32_t tray_id,
    NvDmAppleTrayAnchorRect* out_rect) {
  (void)host;
  if (tray_id == 0u || out_rect == NULL) return NV_DM_APPLE_INVALID_ARG;
  return NV_DM_APPLE_UNSUPPORTED;
}

#endif /* TARGET_OS_OSX */
