#include "sni_internal.h"

#ifdef NV_DESKTOP_MENU_LINUX_HAS_GIO

static const char kSniIntrospectionXml[] =
    "<node>"
    "  <interface name='org.kde.StatusNotifierItem'>"
    "    <method name='Activate'>"
    "      <arg type='i' name='x' direction='in'/>"
    "      <arg type='i' name='y' direction='in'/>"
    "    </method>"
    "    <method name='SecondaryActivate'>"
    "      <arg type='i' name='x' direction='in'/>"
    "      <arg type='i' name='y' direction='in'/>"
    "    </method>"
    "    <method name='ContextMenu'>"
    "      <arg type='i' name='x' direction='in'/>"
    "      <arg type='i' name='y' direction='in'/>"
    "    </method>"
    "    <signal name='NewIcon'/>"
    "    <signal name='NewToolTip'/>"
    "    <signal name='NewTitle'/>"
    "    <signal name='NewStatus'>"
    "      <arg type='s' name='status'/>"
    "    </signal>"
    "    <signal name='X-Ayatana-NewLabel'>"
    "      <arg type='s' name='label'/>"
    "      <arg type='s' name='guide'/>"
    "    </signal>"
    "    <property name='Category' type='s' access='read'/>"
    "    <property name='Id' type='s' access='read'/>"
    "    <property name='Title' type='s' access='read'/>"
    "    <property name='Status' type='s' access='read'/>"
    "    <property name='ToolTip' type='(sa(iiay)ss)' access='read'/>"
    "    <property name='IconPixmap' type='a(iiay)' access='read'/>"
    "    <property name='ItemIsMenu' type='b' access='read'/>"
    "    <property name='Menu' type='o' access='read'/>"
    "    <property name='X-Ayatana-Label' type='s' access='read'/>"
    "    <property name='X-Ayatana-Label-Guide' type='s' access='read'/>"
    "  </interface>"
    "</node>";

static void sni_on_method_call(
    GDBusConnection* conn,
    const gchar* sender,
    const gchar* object_path,
    const gchar* interface_name,
    const gchar* method_name,
    GVariant* params,
    GDBusMethodInvocation* invocation,
    gpointer user_data) {
  (void)conn;
  (void)sender;
  (void)object_path;
  (void)interface_name;
  SniObjCtx* octx = (SniObjCtx*)user_data;
  gint32 x = 0;
  gint32 y = 0;
  if (params != NULL && g_variant_is_of_type(params, G_VARIANT_TYPE("(ii)"))) {
    g_variant_get(params, "(ii)", &x, &y);
  }
  uint8_t trigger = NV_DM_TRAY_LEFT_CLICK;
  if (g_strcmp0(method_name, "ContextMenu") == 0) {
    trigger = NV_DM_TRAY_RIGHT_CLICK;
  } else if (g_strcmp0(method_name, "SecondaryActivate") == 0) {
    trigger = NV_DM_TRAY_MIDDLE_CLICK;
  }
  NvDmLinuxSni* sni = octx != NULL ? octx->sni : NULL;
  uint32_t tray_id = octx != NULL ? octx->tray_id : 0u;

  NvDmLinuxSniTrayAnchorRect anchor;
  memset(&anchor, 0, sizeof(anchor));
  anchor.scale_factor = 1.0f;
  anchor.bar_edge = NV_DM_BAR_EDGE_UNKNOWN;
  anchor.is_exact = 0u;
  uint8_t is_wayland = nv_dm_sni_is_wayland_session();
  if (!is_wayland && (x != 0 || y != 0)) {
    anchor.x = (float)x;
    anchor.y = (float)y;
    anchor.width = 1.0f;
    anchor.height = 1.0f;
  }

  /* Return D-Bus reply before invoking user callback so panels never stall on user code. */
  g_dbus_method_invocation_return_value(invocation, NULL);

  if (sni != NULL) {
    uint64_t tid = nv_dm_sni_current_tid();
    g_mutex_lock(&sni->mu);
    if (!is_wayland && (x != 0 || y != 0)) {
      SniTrayEntry* e = nv_dm_sni_find_tray_locked(sni, tray_id);
      if (e != NULL) {
        e->has_last_pos = 1u;
        e->last_x = (float)x;
        e->last_y = (float)y;
      }
    }
    nv_dm_linux_sni_activated_cb fn = sni->alive ? sni->callbacks.on_activated : NULL;
    void* ctx = sni->callbacks.ctx;
    if (fn != NULL) {
      nv_dm_c_cb_enter(&sni->cb_tracker, tid);
    }
    g_mutex_unlock(&sni->mu);

    if (fn != NULL) {
      fn(ctx, tray_id, trigger, &anchor);
      g_mutex_lock(&sni->mu);
      nv_dm_c_cb_leave(&sni->cb_tracker, tid);
      g_cond_broadcast(&sni->cv);
      g_mutex_unlock(&sni->mu);
    }
  }
}

static GVariant* sni_on_get_property(
    GDBusConnection* conn,
    const gchar* sender,
    const gchar* object_path,
    const gchar* interface_name,
    const gchar* property_name,
    GError** error,
    gpointer user_data) {
  (void)conn;
  (void)sender;
  (void)object_path;
  (void)interface_name;
  (void)error;
  SniObjCtx* octx = (SniObjCtx*)user_data;
  if (octx == NULL || octx->sni == NULL) return NULL;

  NvDmLinuxSni* sni = octx->sni;
  g_mutex_lock(&sni->mu);
  SniTrayEntry* e = nv_dm_sni_find_tray_locked(sni, octx->tray_id);
  if (e == NULL) {
    g_mutex_unlock(&sni->mu);
    return NULL;
  }

  GVariant* result = NULL;
  const char* tip = e->tooltip != NULL ? e->tooltip : "";
  const char* title = (e->title != NULL && e->title[0] != '\0') ? e->title : tip;
  const char* ayatana_label = e->title != NULL ? e->title : "";
  if (g_strcmp0(property_name, "Category") == 0) {
    result = g_variant_new_string("ApplicationStatus");
  } else if (g_strcmp0(property_name, "Id") == 0) {
    char id_buf[48];
    snprintf(id_buf, sizeof(id_buf), "nv-tray-%u", e->tray_id);
    result = g_variant_new_string(id_buf);
  } else if (g_strcmp0(property_name, "Title") == 0) {
    result = g_variant_new_string(title);
  } else if (g_strcmp0(property_name, "Status") == 0) {
    result = g_variant_new_string(e->visible ? "Active" : "Passive");
  } else if (g_strcmp0(property_name, "ItemIsMenu") == 0) {
    result = g_variant_new_boolean((e->menu_on_left_click && e->menu_item_count > 0u) ? TRUE : FALSE);
  } else if (g_strcmp0(property_name, "Menu") == 0) {
    result = g_variant_new_object_path(
        (e->menu_reg_id != 0u && e->menu_item_count > 0u) ? e->menu_path : "/NO_DBUSMENU");
  } else if (g_strcmp0(property_name, "X-Ayatana-Label") == 0) {
    result = g_variant_new_string(ayatana_label);
  } else if (g_strcmp0(property_name, "X-Ayatana-Label-Guide") == 0) {
    result = g_variant_new_string(ayatana_label);
  } else if (g_strcmp0(property_name, "IconPixmap") == 0) {
    GVariantBuilder b;
    g_variant_builder_init(&b, G_VARIANT_TYPE("a(iiay)"));
    for (size_t f = 0u; f < e->frame_count; ++f) {
      const SniFrameOwned* fr = &e->frames[f];
      if (fr->rgba == NULL || fr->rgba_len < 4u || fr->width == 0u || fr->height == 0u) continue;
      uint8_t* argb = (uint8_t*)malloc(fr->rgba_len);
      if (argb == NULL) continue;
      for (size_t i = 0u; i + 3u < fr->rgba_len; i += 4u) {
        argb[i + 0u] = fr->rgba[i + 3u];
        argb[i + 1u] = fr->rgba[i + 0u];
        argb[i + 2u] = fr->rgba[i + 1u];
        argb[i + 3u] = fr->rgba[i + 2u];
      }
      GVariant* bytes = g_variant_new_fixed_array(G_VARIANT_TYPE_BYTE, argb, fr->rgba_len, 1u);
      g_variant_builder_add(&b, "(ii@ay)", (gint32)fr->width, (gint32)fr->height, bytes);
      free(argb);
    }
    result = g_variant_builder_end(&b);
  } else if (g_strcmp0(property_name, "ToolTip") == 0) {
    GVariantBuilder empty_pix;
    g_variant_builder_init(&empty_pix, G_VARIANT_TYPE("a(iiay)"));
    result = g_variant_new("(sa(iiay)ss)", "", &empty_pix, tip, "");
  }

  g_mutex_unlock(&sni->mu);
  return result;
}

static void sni_erase_tray_locked(NvDmLinuxSni* sni, uint32_t tray_id) {
  for (size_t i = 0u; i < sni->tray_count; ++i) {
    if (sni->trays[i].tray_id == tray_id) {
      nv_dm_sni_free_tray_payload(&sni->trays[i]);
      if (i + 1u < sni->tray_count) {
        memmove(&sni->trays[i], &sni->trays[i + 1u],
                (sni->tray_count - i - 1u) * sizeof(SniTrayEntry));
      }
      sni->tray_count -= 1u;
      return;
    }
  }
}

int32_t nv_dm_sni_set_tray_on_ctx(NvDmLinuxSni* sni, const NvDmLinuxSniTraySpec* spec) {
  nv_dm_sni_start_watch_on_ctx(sni);
  if (g_atomic_int_get(&sni->watcher_present) == 0) {
    return NV_DM_LINUX_UNSUPPORTED;
  }
  if (sni->dbus_conn == NULL) {
    GError* err = NULL;
    sni->dbus_conn = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, &err);
    if (err != NULL) g_error_free(err);
    if (sni->dbus_conn == NULL) return NV_DM_LINUX_UNSUPPORTED;
  }
  if (sni->sni_node_info == NULL) {
    GError* err = NULL;
    sni->sni_node_info = g_dbus_node_info_new_for_xml(kSniIntrospectionXml, &err);
    if (err != NULL) {
      g_error_free(err);
      return NV_DM_LINUX_INTERNAL_ERROR;
    }
  }
  if (sni->menu_node_info == NULL) {
    GError* err = NULL;
    sni->menu_node_info = g_dbus_node_info_new_for_xml(nv_dm_sni_dbusmenu_xml(), &err);
    if (err != NULL) {
      g_error_free(err);
      return NV_DM_LINUX_INTERNAL_ERROR;
    }
  }

  char* title_copy = nv_dm_sni_dup_cstr(spec->title, spec->title_len);
  char* tip_copy = nv_dm_sni_dup_cstr(spec->tooltip, spec->tooltip_len);
  char* a11y_copy = nv_dm_sni_dup_cstr(spec->accessible_label, spec->accessible_label_len);
  SniFrameOwned frames_copy[NV_DM_MAX_TRAY_ICON_FRAMES];
  memset(frames_copy, 0, sizeof(frames_copy));
  size_t frame_n = spec->frame_count <= NV_DM_MAX_TRAY_ICON_FRAMES
                       ? spec->frame_count
                       : NV_DM_MAX_TRAY_ICON_FRAMES;
  uint8_t alloc_ok = (title_copy != NULL && tip_copy != NULL && a11y_copy != NULL) ? 1u : 0u;
  for (size_t i = 0u; i < frame_n && alloc_ok; ++i) {
    frames_copy[i].width = spec->frames[i].width;
    frames_copy[i].height = spec->frames[i].height;
    frames_copy[i].scale_x100 = spec->frames[i].scale_x100;
    frames_copy[i].rgba_len = spec->frames[i].rgba_len;
    if (spec->frames[i].rgba_len > 0u && spec->frames[i].rgba != NULL) {
      frames_copy[i].rgba = (uint8_t*)malloc(spec->frames[i].rgba_len);
      if (frames_copy[i].rgba == NULL) {
        alloc_ok = 0u;
      } else {
        memcpy(frames_copy[i].rgba, spec->frames[i].rgba, spec->frames[i].rgba_len);
      }
    }
  }
  SniMenuItemOwned* menu_copy = NULL;
  if (alloc_ok && !nv_dm_sni_clone_menu_items(spec->menu_items, spec->menu_item_count, &menu_copy)) {
    alloc_ok = 0u;
  }
  if (!alloc_ok) {
    free(title_copy);
    free(tip_copy);
    free(a11y_copy);
    for (size_t i = 0u; i < frame_n; ++i) free(frames_copy[i].rgba);
    nv_dm_sni_free_menu_items(menu_copy, spec->menu_item_count);
    return NV_DM_LINUX_INTERNAL_ERROR;
  }

  char* lbl_snap = nv_dm_sni_dup_cstr(spec->title, spec->title_len);
  if (lbl_snap == NULL) {
    free(title_copy);
    free(tip_copy);
    free(a11y_copy);
    for (size_t i = 0u; i < frame_n; ++i) free(frames_copy[i].rgba);
    nv_dm_sni_free_menu_items(menu_copy, spec->menu_item_count);
    return NV_DM_LINUX_INTERNAL_ERROR;
  }

  char obj_path[64];
  char menu_path[80];
  uint8_t needs_register = 0u;
  uint8_t inserted_new = 0u;
  uint8_t old_item_is_menu = 0u;
  uint8_t new_item_is_menu = 0u;
  uint8_t old_has_menu = 0u;
  uint8_t new_has_menu = 0u;
  uint8_t has_menu_reg = 0u;
  uint32_t menu_rev = 0u;
  g_mutex_lock(&sni->mu);
  SniTrayEntry* e = nv_dm_sni_find_tray_locked(sni, spec->tray_id);
  if (e == NULL) {
    if (sni->tray_count == sni->tray_cap) {
      size_t ncap = sni->tray_cap == 0u ? 4u : sni->tray_cap * 2u;
      SniTrayEntry* next = (SniTrayEntry*)realloc(sni->trays, ncap * sizeof(SniTrayEntry));
      if (next == NULL) {
        g_mutex_unlock(&sni->mu);
        free(lbl_snap);
        free(title_copy);
        free(tip_copy);
        free(a11y_copy);
        for (size_t i = 0u; i < frame_n; ++i) free(frames_copy[i].rgba);
        nv_dm_sni_free_menu_items(menu_copy, spec->menu_item_count);
        return NV_DM_LINUX_INTERNAL_ERROR;
      }
      sni->trays = next;
      sni->tray_cap = ncap;
    }
    e = &sni->trays[sni->tray_count++];
    memset(e, 0, sizeof(*e));
    e->tray_id = spec->tray_id;
    snprintf(e->object_path, sizeof(e->object_path), "/StatusNotifierItem/nv_%u", spec->tray_id);
    snprintf(e->menu_path, sizeof(e->menu_path), "/StatusNotifierItem/nv_%u/Menu", spec->tray_id);
    inserted_new = 1u;
  } else {
    old_item_is_menu = (e->menu_on_left_click && e->menu_item_count > 0u) ? 1u : 0u;
    old_has_menu = (e->menu_reg_id != 0u && e->menu_item_count > 0u) ? 1u : 0u;
    nv_dm_sni_free_tray_payload(e);
  }
  e->title = title_copy;
  e->tooltip = tip_copy;
  e->accessible_label = a11y_copy;
  e->visible = spec->visible != 0u ? 1u : 0u;
  e->menu_on_left_click = spec->menu_on_left_click != 0u ? 1u : 0u;
  memcpy(e->frames, frames_copy, sizeof(frames_copy));
  e->frame_count = frame_n;
  e->menu_items = menu_copy;
  e->menu_item_count = spec->menu_item_count;
  e->menu_revision += 1u;
  menu_rev = e->menu_revision;
  memcpy(obj_path, e->object_path, sizeof(obj_path));
  memcpy(menu_path, e->menu_path, sizeof(menu_path));
  needs_register = (e->reg_id == 0u) ? 1u : 0u;
  has_menu_reg = (e->menu_reg_id != 0u) ? 1u : 0u;
  new_item_is_menu = (e->menu_on_left_click && e->menu_item_count > 0u) ? 1u : 0u;
  new_has_menu = (has_menu_reg && e->menu_item_count > 0u) ? 1u : 0u;
  g_mutex_unlock(&sni->mu);

  if (needs_register) {
    static const GDBusInterfaceVTable kSniVtable = {
        sni_on_method_call, sni_on_get_property, NULL, {NULL},
    };
    SniObjCtx* octx = (SniObjCtx*)malloc(sizeof(SniObjCtx));
    SniObjCtx* mctx = (SniObjCtx*)malloc(sizeof(SniObjCtx));
    if (octx == NULL || mctx == NULL) {
      free(octx);
      free(mctx);
      free(lbl_snap);
      if (inserted_new) {
        g_mutex_lock(&sni->mu);
        sni_erase_tray_locked(sni, spec->tray_id);
        g_mutex_unlock(&sni->mu);
      }
      return NV_DM_LINUX_INTERNAL_ERROR;
    }
    octx->sni = nv_dm_sni_ref(sni);
    octx->tray_id = spec->tray_id;
    mctx->sni = nv_dm_sni_ref(sni);
    mctx->tray_id = spec->tray_id;

    GError* err = NULL;
    guint menu_reg_id = g_dbus_connection_register_object(
        sni->dbus_conn, menu_path, sni->menu_node_info->interfaces[0],
        nv_dm_sni_dbusmenu_vtable(), mctx, nv_dm_sni_free_obj_ctx, &err);
    if (err != NULL || menu_reg_id == 0u) {
      if (err != NULL) g_error_free(err);
      nv_dm_sni_free_obj_ctx(mctx);
      menu_reg_id = 0u;
    }

    err = NULL;
    guint reg_id = g_dbus_connection_register_object(
        sni->dbus_conn, obj_path, sni->sni_node_info->interfaces[0],
        &kSniVtable, octx, nv_dm_sni_free_obj_ctx, &err);
    if (err != NULL || reg_id == 0u) {
      if (err != NULL) g_error_free(err);
      nv_dm_sni_free_obj_ctx(octx);
      if (menu_reg_id != 0u) {
        g_dbus_connection_unregister_object(sni->dbus_conn, menu_reg_id);
      }
      g_mutex_lock(&sni->mu);
      sni_erase_tray_locked(sni, spec->tray_id);
      g_mutex_unlock(&sni->mu);
      free(lbl_snap);
      return NV_DM_LINUX_INTERNAL_ERROR;
    }

    uint8_t still_present = 0u;
    g_mutex_lock(&sni->mu);
    SniTrayEntry* live = nv_dm_sni_find_tray_locked(sni, spec->tray_id);
    if (live != NULL && sni->alive) {
      live->reg_id = reg_id;
      live->menu_reg_id = menu_reg_id;
      still_present = 1u;
    }
    g_mutex_unlock(&sni->mu);

    if (!still_present) {
      g_dbus_connection_unregister_object(sni->dbus_conn, reg_id);
      if (menu_reg_id != 0u) {
        g_dbus_connection_unregister_object(sni->dbus_conn, menu_reg_id);
      }
      free(lbl_snap);
      return NV_DM_LINUX_CANCELLED;
    }

    nv_dm_sni_register_with_watcher(sni->dbus_conn, obj_path);
  } else {
    const char* status_str = spec->visible != 0u ? "Active" : "Passive";
    (void)g_dbus_connection_emit_signal(
        sni->dbus_conn, NULL, obj_path, "org.kde.StatusNotifierItem", "NewIcon", NULL, NULL);
    (void)g_dbus_connection_emit_signal(
        sni->dbus_conn, NULL, obj_path, "org.kde.StatusNotifierItem", "NewToolTip", NULL, NULL);
    (void)g_dbus_connection_emit_signal(
        sni->dbus_conn, NULL, obj_path, "org.kde.StatusNotifierItem", "NewTitle", NULL, NULL);
    (void)g_dbus_connection_emit_signal(
        sni->dbus_conn, NULL, obj_path, "org.kde.StatusNotifierItem", "NewStatus",
        g_variant_new("(s)", status_str), NULL);
    (void)g_dbus_connection_emit_signal(
        sni->dbus_conn, NULL, obj_path, "org.kde.StatusNotifierItem", "X-Ayatana-NewLabel",
        g_variant_new("(ss)", lbl_snap, lbl_snap), NULL);
    if (old_item_is_menu != new_item_is_menu || old_has_menu != new_has_menu) {
      GVariantBuilder changed, invalidated;
      g_variant_builder_init(&changed, G_VARIANT_TYPE("a{sv}"));
      g_variant_builder_init(&invalidated, G_VARIANT_TYPE("as"));
      if (old_item_is_menu != new_item_is_menu) {
        g_variant_builder_add(
            &changed, "{sv}", "ItemIsMenu", g_variant_new_boolean(new_item_is_menu ? TRUE : FALSE));
      }
      if (old_has_menu != new_has_menu) {
        g_variant_builder_add(
            &changed, "{sv}", "Menu",
            g_variant_new_object_path(new_has_menu ? menu_path : "/NO_DBUSMENU"));
      }
      (void)g_dbus_connection_emit_signal(
          sni->dbus_conn, NULL, obj_path, "org.freedesktop.DBus.Properties", "PropertiesChanged",
          g_variant_new("(s@a{sv}@as)", "org.kde.StatusNotifierItem",
                        g_variant_builder_end(&changed), g_variant_builder_end(&invalidated)),
          NULL);
    }
    if (has_menu_reg) {
      (void)g_dbus_connection_emit_signal(
          sni->dbus_conn, NULL, menu_path, "com.canonical.dbusmenu", "LayoutUpdated",
          g_variant_new("(ui)", (guint32)menu_rev, (gint32)0), NULL);
    }
  }
  free(lbl_snap);
  return NV_DM_LINUX_OK;
}

int32_t nv_dm_sni_update_tray_on_ctx(NvDmLinuxSni* sni, const NvDmLinuxSniTrayPatch* patch) {
  char* next_title =
      patch->has_title != 0u ? nv_dm_sni_dup_cstr(patch->title, patch->title_len) : NULL;
  char* next_tip =
      patch->has_tooltip != 0u ? nv_dm_sni_dup_cstr(patch->tooltip, patch->tooltip_len) : NULL;
  if ((patch->has_title != 0u && next_title == NULL) ||
      (patch->has_tooltip != 0u && next_tip == NULL)) {
    free(next_title);
    free(next_tip);
    return NV_DM_LINUX_INTERNAL_ERROR;
  }

  char obj_path[64];
  char* title_snap = NULL;
  uint8_t visible = 1u;
  g_mutex_lock(&sni->mu);
  SniTrayEntry* e = nv_dm_sni_find_tray_locked(sni, patch->tray_id);
  if (e == NULL) {
    g_mutex_unlock(&sni->mu);
    free(next_title);
    free(next_tip);
    return NV_DM_LINUX_NOT_FOUND;
  }
  if (patch->has_title != 0u) {
    free(e->title);
    e->title = next_title;
    next_title = NULL;
  }
  if (patch->has_tooltip != 0u) {
    free(e->tooltip);
    e->tooltip = next_tip;
    next_tip = NULL;
  }
  if (patch->has_visible != 0u) {
    e->visible = patch->visible != 0u ? 1u : 0u;
  }
  memcpy(obj_path, e->object_path, sizeof(obj_path));
  visible = e->visible;
  if (patch->has_title != 0u && e->title != NULL) {
    title_snap = nv_dm_sni_dup_cstr((const uint8_t*)e->title, strlen(e->title));
  }
  g_mutex_unlock(&sni->mu);
  free(next_title);
  free(next_tip);

  if (sni->dbus_conn != NULL) {
    if (patch->has_title != 0u) {
      const char* lbl = title_snap != NULL ? title_snap : "";
      (void)g_dbus_connection_emit_signal(
          sni->dbus_conn, NULL, obj_path, "org.kde.StatusNotifierItem", "NewTitle", NULL, NULL);
      (void)g_dbus_connection_emit_signal(
          sni->dbus_conn, NULL, obj_path, "org.kde.StatusNotifierItem", "X-Ayatana-NewLabel",
          g_variant_new("(ss)", lbl, lbl), NULL);
    }
    if (patch->has_tooltip != 0u) {
      (void)g_dbus_connection_emit_signal(
          sni->dbus_conn, NULL, obj_path, "org.kde.StatusNotifierItem", "NewToolTip", NULL, NULL);
    }
    if (patch->has_visible != 0u) {
      (void)g_dbus_connection_emit_signal(
          sni->dbus_conn, NULL, obj_path, "org.kde.StatusNotifierItem", "NewStatus",
          g_variant_new("(s)", visible ? "Active" : "Passive"), NULL);
    }
  }
  free(title_snap);
  return NV_DM_LINUX_OK;
}

int32_t nv_dm_sni_update_menu_item_on_ctx(
    NvDmLinuxSni* sni,
    const NvDmLinuxSniItemPatch* patch) {
  char (*updated_paths)[80] = NULL;
  uint32_t* updated_revs = NULL;
  size_t updated_n = 0u;
  uint8_t found = 0u;

  g_mutex_lock(&sni->mu);
  if (sni->tray_count > 0u) {
    updated_paths = (char (*)[80])malloc(sni->tray_count * sizeof(*updated_paths));
    updated_revs = (uint32_t*)malloc(sni->tray_count * sizeof(*updated_revs));
  }
  for (size_t i = 0u; i < sni->tray_count; ++i) {
    SniTrayEntry* e = &sni->trays[i];
    uint8_t mutated = 0u;
    for (size_t j = 0u; j < e->menu_item_count; ++j) {
      SniMenuItemOwned* it = &e->menu_items[j];
      if (it->id != patch->item_id) continue;
      if (patch->has_label != 0u) {
        char* nl = nv_dm_sni_dup_cstr(patch->label, patch->label_len);
        if (nl != NULL) {
          free(it->label);
          it->label = nl;
        }
      }
      if (patch->has_enabled != 0u) it->enabled = patch->enabled != 0u ? 1u : 0u;
      if (patch->has_checked != 0u) it->checked = patch->checked != 0u ? 1u : 0u;
      mutated = 1u;
      found = 1u;
    }
    if (mutated) {
      e->menu_revision += 1u;
      if (e->menu_reg_id != 0u && updated_paths != NULL && updated_revs != NULL) {
        memcpy(updated_paths[updated_n], e->menu_path, sizeof(e->menu_path));
        updated_revs[updated_n] = e->menu_revision;
        updated_n += 1u;
      }
    }
  }
  g_mutex_unlock(&sni->mu);

  if (sni->dbus_conn != NULL) {
    for (size_t i = 0u; i < updated_n; ++i) {
      (void)g_dbus_connection_emit_signal(
          sni->dbus_conn, NULL, updated_paths[i], "com.canonical.dbusmenu", "LayoutUpdated",
          g_variant_new("(ui)", (guint32)updated_revs[i], (gint32)0), NULL);
    }
  }
  free(updated_paths);
  free(updated_revs);
  return found ? NV_DM_LINUX_OK : NV_DM_LINUX_NOT_FOUND;
}

int32_t nv_dm_sni_remove_tray_on_ctx(NvDmLinuxSni* sni, uint32_t tray_id) {
  g_mutex_lock(&sni->mu);
  for (size_t i = 0u; i < sni->tray_count; ++i) {
    if (sni->trays[i].tray_id != tray_id) continue;
    if (sni->dbus_conn != NULL) {
      if (sni->trays[i].reg_id != 0u) {
        g_dbus_connection_unregister_object(sni->dbus_conn, sni->trays[i].reg_id);
      }
      if (sni->trays[i].menu_reg_id != 0u) {
        g_dbus_connection_unregister_object(sni->dbus_conn, sni->trays[i].menu_reg_id);
      }
    }
    nv_dm_sni_free_tray_payload(&sni->trays[i]);
    if (i + 1u < sni->tray_count) {
      memmove(&sni->trays[i], &sni->trays[i + 1u],
              (sni->tray_count - i - 1u) * sizeof(SniTrayEntry));
    }
    sni->tray_count -= 1u;
    g_mutex_unlock(&sni->mu);
    return NV_DM_LINUX_OK;
  }
  g_mutex_unlock(&sni->mu);
  return NV_DM_LINUX_NOT_FOUND;
}

#else

typedef int nv_dm_sni_tray_stub_tu;

#endif /* NV_DESKTOP_MENU_LINUX_HAS_GIO */
