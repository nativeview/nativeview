#include "sni_internal.h"

#ifdef NV_DESKTOP_MENU_LINUX_HAS_GIO

static const char kDbusMenuIntrospectionXml[] =
    "<node>"
    "  <interface name='com.canonical.dbusmenu'>"
    "    <method name='GetLayout'>"
    "      <arg type='i' name='parentId' direction='in'/>"
    "      <arg type='i' name='recursionDepth' direction='in'/>"
    "      <arg type='as' name='propertyNames' direction='in'/>"
    "      <arg type='u' name='revision' direction='out'/>"
    "      <arg type='(ia{sv}av)' name='layout' direction='out'/>"
    "    </method>"
    "    <method name='GetGroupProperties'>"
    "      <arg type='ai' name='ids' direction='in'/>"
    "      <arg type='as' name='propertyNames' direction='in'/>"
    "      <arg type='a(ia{sv})' name='properties' direction='out'/>"
    "    </method>"
    "    <method name='GetProperty'>"
    "      <arg type='i' name='id' direction='in'/>"
    "      <arg type='s' name='name' direction='in'/>"
    "      <arg type='v' name='value' direction='out'/>"
    "    </method>"
    "    <method name='Event'>"
    "      <arg type='i' name='id' direction='in'/>"
    "      <arg type='s' name='eventId' direction='in'/>"
    "      <arg type='v' name='data' direction='in'/>"
    "      <arg type='u' name='timestamp' direction='in'/>"
    "    </method>"
    "    <method name='AboutToShow'>"
    "      <arg type='i' name='id' direction='in'/>"
    "      <arg type='b' name='needUpdate' direction='out'/>"
    "    </method>"
    "    <signal name='LayoutUpdated'>"
    "      <arg type='u' name='revision'/>"
    "      <arg type='i' name='parent'/>"
    "    </signal>"
    "    <property name='Version' type='u' access='read'/>"
    "    <property name='TextDirection' type='s' access='read'/>"
    "    <property name='Status' type='s' access='read'/>"
    "  </interface>"
    "</node>";

void nv_dm_sni_free_menu_items(SniMenuItemOwned* items, size_t count) {
  if (items == NULL) return;
  for (size_t i = 0u; i < count; ++i) {
    free(items[i].label);
  }
  free(items);
}

uint8_t nv_dm_sni_clone_menu_items(
    const NvDmLinuxSniItem* src,
    size_t count,
    SniMenuItemOwned** out_items) {
  *out_items = NULL;
  if (count == 0u) return 1u;
  SniMenuItemOwned* arr = (SniMenuItemOwned*)calloc(count, sizeof(SniMenuItemOwned));
  if (arr == NULL) return 0u;
  for (size_t i = 0u; i < count; ++i) {
    arr[i].id = src[i].id;
    arr[i].parent_id = src[i].parent_id;
    arr[i].kind = src[i].kind;
    arr[i].role = src[i].role;
    arr[i].enabled = src[i].enabled != 0u ? 1u : 0u;
    arr[i].checked = src[i].checked != 0u ? 1u : 0u;
    arr[i].radio_group = src[i].radio_group;
    const uint8_t* lbl = src[i].label;
    size_t lbl_len = src[i].label_len;
    if (lbl_len == 0u && src[i].kind == NV_DM_KIND_PREDEFINED) {
      const char* def = nv_dm_c_predefined_default_label(src[i].role);
      lbl = (const uint8_t*)def;
      lbl_len = strlen(def);
    }
    arr[i].label = nv_dm_sni_dup_cstr(lbl, lbl_len);
    if (arr[i].label == NULL) {
      nv_dm_sni_free_menu_items(arr, i + 1u);
      return 0u;
    }
  }
  *out_items = arr;
  return 1u;
}

void nv_dm_sni_emit_menu_action(NvDmLinuxSni* sni, uint32_t item_id) {
  uint64_t tid = nv_dm_sni_current_tid();
  g_mutex_lock(&sni->mu);
  nv_dm_linux_sni_menu_action_cb fn = sni->alive ? sni->callbacks.on_menu_action : NULL;
  void* ctx = sni->callbacks.ctx;
  if (fn != NULL) {
    nv_dm_c_cb_enter(&sni->cb_tracker, tid);
  }
  g_mutex_unlock(&sni->mu);
  if (fn != NULL) {
    fn(ctx, NV_DM_SOURCE_TRAY_MENU, 0u, item_id);
    g_mutex_lock(&sni->mu);
    nv_dm_c_cb_leave(&sni->cb_tracker, tid);
    g_cond_broadcast(&sni->cv);
    g_mutex_unlock(&sni->mu);
  }
}

static GVariant* dbusmenu_escaped_label_variant(const char* label) {
  if (label == NULL || label[0] == '\0') {
    return g_variant_new_string("");
  }
  char* escaped = nv_dm_c_escape_underscore_alloc(label, strlen(label));
  if (escaped == NULL) {
    return g_variant_new_string(label);
  }
  GVariant* v = g_variant_new_string(escaped);
  free(escaped);
  return v;
}

static GVariant* dbusmenu_build_item_props(const SniMenuItemOwned* it, uint8_t has_children) {
  GVariantBuilder props;
  g_variant_builder_init(&props, G_VARIANT_TYPE("a{sv}"));
  if (it == NULL) {
    g_variant_builder_add(&props, "{sv}", "children-display", g_variant_new_string("submenu"));
    return g_variant_builder_end(&props);
  }
  if (it->kind == NV_DM_KIND_SEPARATOR) {
    g_variant_builder_add(&props, "{sv}", "type", g_variant_new_string("separator"));
    return g_variant_builder_end(&props);
  }
  g_variant_builder_add(&props, "{sv}", "label", dbusmenu_escaped_label_variant(it->label));
  g_variant_builder_add(&props, "{sv}", "enabled", g_variant_new_boolean(it->enabled != 0u));
  g_variant_builder_add(&props, "{sv}", "visible", g_variant_new_boolean(TRUE));
  if (it->kind == NV_DM_KIND_CHECKBOX) {
    g_variant_builder_add(&props, "{sv}", "toggle-type", g_variant_new_string("checkmark"));
    g_variant_builder_add(
        &props, "{sv}", "toggle-state", g_variant_new_int32(it->checked != 0u ? 1 : 0));
  } else if (it->kind == NV_DM_KIND_RADIO) {
    g_variant_builder_add(&props, "{sv}", "toggle-type", g_variant_new_string("radio"));
    g_variant_builder_add(
        &props, "{sv}", "toggle-state", g_variant_new_int32(it->checked != 0u ? 1 : 0));
  } else if (it->kind == NV_DM_KIND_SUBMENU || has_children) {
    g_variant_builder_add(&props, "{sv}", "children-display", g_variant_new_string("submenu"));
  }
  return g_variant_builder_end(&props);
}

static GVariant* dbusmenu_build_empty_layout(gint32 node_id) {
  GVariantBuilder empty_props, empty_kids;
  g_variant_builder_init(&empty_props, G_VARIANT_TYPE("a{sv}"));
  g_variant_builder_init(&empty_kids, G_VARIANT_TYPE("av"));
  return g_variant_new(
      "(i@a{sv}@av)", node_id, g_variant_builder_end(&empty_props), g_variant_builder_end(&empty_kids));
}

static GVariant* dbusmenu_build_layout_node(
    const SniTrayEntry* e,
    gint32 node_id,
    gint32 depth_left) {
  uint32_t target_id = (uint32_t)node_id;
  const SniMenuItemOwned* self_item = NULL;
  if (target_id != 0u) {
    for (size_t i = 0u; i < e->menu_item_count; ++i) {
      if (e->menu_items[i].id == target_id) {
        self_item = &e->menu_items[i];
        break;
      }
    }
    if (self_item == NULL) {
      return dbusmenu_build_empty_layout(node_id);
    }
  }

  uint8_t has_children = 0u;
  for (size_t i = 0u; i < e->menu_item_count; ++i) {
    if (e->menu_items[i].parent_id == target_id) {
      has_children = 1u;
      break;
    }
  }

  GVariant* props = dbusmenu_build_item_props(self_item, has_children);
  GVariantBuilder children;
  g_variant_builder_init(&children, G_VARIANT_TYPE("av"));
  if (depth_left != 0) {
    gint32 next_depth = depth_left > 0 ? (depth_left - 1) : -1;
    for (size_t i = 0u; i < e->menu_item_count; ++i) {
      if (e->menu_items[i].parent_id == target_id) {
        GVariant* child = dbusmenu_build_layout_node(e, (gint32)e->menu_items[i].id, next_depth);
        g_variant_builder_add(&children, "v", child);
      }
    }
  }
  return g_variant_new("(i@a{sv}@av)", node_id, props, g_variant_builder_end(&children));
}

static void dbusmenu_on_method_call(
    GDBusConnection* conn,
    const gchar* sender,
    const gchar* object_path,
    const gchar* interface_name,
    const gchar* method_name,
    GVariant* params,
    GDBusMethodInvocation* invocation,
    gpointer user_data) {
  (void)sender;
  (void)object_path;
  (void)interface_name;
  SniObjCtx* octx = (SniObjCtx*)user_data;
  if (octx == NULL || octx->sni == NULL) {
    g_dbus_method_invocation_return_value(invocation, NULL);
    return;
  }
  NvDmLinuxSni* sni = octx->sni;

  if (g_strcmp0(method_name, "GetLayout") == 0) {
    gint32 parent_id = 0;
    gint32 depth = -1;
    GVariantIter* prop_iter = NULL;
    g_variant_get(params, "(iias)", &parent_id, &depth, &prop_iter);
    if (prop_iter != NULL) g_variant_iter_free(prop_iter);

    g_mutex_lock(&sni->mu);
    SniTrayEntry* e = nv_dm_sni_find_tray_locked(sni, octx->tray_id);
    GVariant* reply = NULL;
    if (e != NULL) {
      GVariant* layout = dbusmenu_build_layout_node(e, parent_id, depth);
      reply = g_variant_new("(u@(ia{sv}av))", (guint32)e->menu_revision, layout);
    } else {
      reply = g_variant_new("(u@(ia{sv}av))", (guint32)0u, dbusmenu_build_empty_layout(parent_id));
    }
    g_mutex_unlock(&sni->mu);
    g_dbus_method_invocation_return_value(invocation, reply);
    return;
  }

  if (g_strcmp0(method_name, "GetGroupProperties") == 0) {
    GVariantIter* id_iter = NULL;
    GVariantIter* prop_iter = NULL;
    g_variant_get(params, "(aias)", &id_iter, &prop_iter);
    if (prop_iter != NULL) g_variant_iter_free(prop_iter);

    GVariantBuilder out;
    g_variant_builder_init(&out, G_VARIANT_TYPE("a(ia{sv})"));
    g_mutex_lock(&sni->mu);
    SniTrayEntry* e = nv_dm_sni_find_tray_locked(sni, octx->tray_id);
    gint32 id = 0;
    while (id_iter != NULL && g_variant_iter_loop(id_iter, "i", &id)) {
      if (e == NULL) continue;
      if (id == 0) {
        g_variant_builder_add(&out, "(i@a{sv})", 0, dbusmenu_build_item_props(NULL, 1u));
        continue;
      }
      for (size_t i = 0u; i < e->menu_item_count; ++i) {
        if ((gint32)e->menu_items[i].id == id) {
          uint8_t has_kids = 0u;
          for (size_t j = 0u; j < e->menu_item_count; ++j) {
            if (e->menu_items[j].parent_id == e->menu_items[i].id) {
              has_kids = 1u;
              break;
            }
          }
          g_variant_builder_add(
              &out, "(i@a{sv})", id, dbusmenu_build_item_props(&e->menu_items[i], has_kids));
          break;
        }
      }
    }
    g_mutex_unlock(&sni->mu);
    if (id_iter != NULL) g_variant_iter_free(id_iter);
    g_dbus_method_invocation_return_value(
        invocation, g_variant_new("(@a(ia{sv}))", g_variant_builder_end(&out)));
    return;
  }

  if (g_strcmp0(method_name, "GetProperty") == 0) {
    gint32 id = 0;
    const gchar* prop_name = NULL;
    g_variant_get(params, "(i&s)", &id, &prop_name);
    uint32_t target_id = (uint32_t)id;
    GVariant* val = NULL;
    g_mutex_lock(&sni->mu);
    SniTrayEntry* e = nv_dm_sni_find_tray_locked(sni, octx->tray_id);
    if (e != NULL) {
      if (target_id == 0u) {
        if (g_strcmp0(prop_name, "children-display") == 0) {
          val = g_variant_new_string("submenu");
        }
      } else {
        for (size_t i = 0u; i < e->menu_item_count; ++i) {
          const SniMenuItemOwned* it = &e->menu_items[i];
          if (it->id != target_id) continue;
          if (g_strcmp0(prop_name, "label") == 0) {
            val = dbusmenu_escaped_label_variant(it->label);
          } else if (g_strcmp0(prop_name, "enabled") == 0) {
            val = g_variant_new_boolean(it->enabled != 0u);
          } else if (g_strcmp0(prop_name, "visible") == 0) {
            val = g_variant_new_boolean(TRUE);
          } else if (g_strcmp0(prop_name, "toggle-type") == 0) {
            if (it->kind == NV_DM_KIND_CHECKBOX) {
              val = g_variant_new_string("checkmark");
            } else if (it->kind == NV_DM_KIND_RADIO) {
              val = g_variant_new_string("radio");
            } else {
              val = g_variant_new_string("");
            }
          } else if (g_strcmp0(prop_name, "toggle-state") == 0) {
            val = g_variant_new_int32(it->checked != 0u ? 1 : 0);
          } else if (g_strcmp0(prop_name, "children-display") == 0) {
            uint8_t has_kids = 0u;
            for (size_t j = 0u; j < e->menu_item_count; ++j) {
              if (e->menu_items[j].parent_id == it->id) {
                has_kids = 1u;
                break;
              }
            }
            if (it->kind == NV_DM_KIND_SUBMENU || has_kids) {
              val = g_variant_new_string("submenu");
            }
          } else if (g_strcmp0(prop_name, "type") == 0) {
            val =
                g_variant_new_string(it->kind == NV_DM_KIND_SEPARATOR ? "separator" : "standard");
          }
          break;
        }
      }
    }
    g_mutex_unlock(&sni->mu);
    if (val == NULL) val = g_variant_new_string("");
    g_dbus_method_invocation_return_value(invocation, g_variant_new("(v)", val));
    return;
  }

  if (g_strcmp0(method_name, "AboutToShow") == 0) {
    g_dbus_method_invocation_return_value(invocation, g_variant_new("(b)", FALSE));
    return;
  }

  if (g_strcmp0(method_name, "Event") == 0) {
    gint32 id = 0;
    const gchar* event_id = NULL;
    GVariant* data = NULL;
    guint32 ts = 0u;
    g_variant_get(params, "(i&svu)", &id, &event_id, &data, &ts);
    if (data != NULL) g_variant_unref(data);
    uint32_t target_id = (uint32_t)id;
    uint8_t is_clicked = (g_strcmp0(event_id, "clicked") == 0) ? 1u : 0u;

    uint8_t hit = 0u;
    uint8_t toggled = 0u;
    uint32_t rev = 0u;
    char menu_path[80];
    menu_path[0] = '\0';
    if (target_id != 0u && is_clicked != 0u) {
      g_mutex_lock(&sni->mu);
      SniTrayEntry* e = nv_dm_sni_find_tray_locked(sni, octx->tray_id);
      if (e != NULL) {
        memcpy(menu_path, e->menu_path, sizeof(menu_path));
        for (size_t i = 0u; i < e->menu_item_count; ++i) {
          SniMenuItemOwned* it = &e->menu_items[i];
          if (it->id != target_id) continue;
          if (it->enabled == 0u || it->kind == NV_DM_KIND_SEPARATOR ||
              it->kind == NV_DM_KIND_SUBMENU) {
            break;
          }
          hit = 1u;
          if (it->kind == NV_DM_KIND_CHECKBOX) {
            it->checked = it->checked ? 0u : 1u;
            toggled = 1u;
          } else if (it->kind == NV_DM_KIND_RADIO) {
            uint32_t pid = it->parent_id;
            uint16_t grp = it->radio_group;
            for (size_t j = 0u; j < e->menu_item_count; ++j) {
              SniMenuItemOwned* sib = &e->menu_items[j];
              if (sib->kind == NV_DM_KIND_RADIO && sib->parent_id == pid &&
                  (grp == 0u ? sib->id == target_id : sib->radio_group == grp)) {
                sib->checked = (sib->id == target_id) ? 1u : 0u;
              }
            }
            toggled = 1u;
          }
          if (toggled) {
            e->menu_revision += 1u;
            rev = e->menu_revision;
          }
          break;
        }
      }
      g_mutex_unlock(&sni->mu);
    }

    /* Reply before emitting signals or user callbacks (returning frees `invocation`/`params`). */
    g_dbus_method_invocation_return_value(invocation, NULL);

    if (toggled && conn != NULL && menu_path[0] != '\0') {
      (void)g_dbus_connection_emit_signal(
          conn, NULL, menu_path, "com.canonical.dbusmenu", "LayoutUpdated",
          g_variant_new("(ui)", (guint32)rev, (gint32)0), NULL);
    }
    if (hit) {
      nv_dm_sni_emit_menu_action(sni, target_id);
    }
    return;
  }

  g_dbus_method_invocation_return_value(invocation, NULL);
}

static GVariant* dbusmenu_on_get_property(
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
  (void)user_data;
  if (g_strcmp0(property_name, "Version") == 0) return g_variant_new_uint32(2u);
  if (g_strcmp0(property_name, "TextDirection") == 0) return g_variant_new_string("ltr");
  if (g_strcmp0(property_name, "Status") == 0) return g_variant_new_string("normal");
  return NULL;
}

const char* nv_dm_sni_dbusmenu_xml(void) {
  return kDbusMenuIntrospectionXml;
}

const GDBusInterfaceVTable* nv_dm_sni_dbusmenu_vtable(void) {
  static const GDBusInterfaceVTable kMenuVtable = {
      dbusmenu_on_method_call, dbusmenu_on_get_property, NULL, {NULL},
  };
  return &kMenuVtable;
}

#else

typedef int nv_dm_sni_dbusmenu_stub_tu;

#endif /* NV_DESKTOP_MENU_LINUX_HAS_GIO */
