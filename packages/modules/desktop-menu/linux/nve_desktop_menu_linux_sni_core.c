#include "nve_desktop_menu_linux_sni_core.h"
#include "../cxx/include/nve/desktop_menu/desktop_menu_helpers_c.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

_Static_assert(sizeof(NveDmLinuxSniTrayAnchorRect) == sizeof(NveDmCTrayAnchorRect),
               "NveDmLinuxSniTrayAnchorRect must match NveDmCTrayAnchorRect");
_Static_assert(sizeof(NveDmLinuxSniTrayFrame) == sizeof(NveDmCTrayFrameView),
               "NveDmLinuxSniTrayFrame must match NveDmCTrayFrameView");
_Static_assert(sizeof(NveDmLinuxSniItem) == sizeof(NveDmCItemView),
               "NveDmLinuxSniItem must match NveDmCItemView");
_Static_assert(sizeof(NveDmLinuxSniTrayPatch) == sizeof(NveDmCTrayPatchView),
               "NveDmLinuxSniTrayPatch must match NveDmCTrayPatchView");

#ifdef NVE_DESKTOP_MENU_LINUX_HAS_GIO

#include <gio/gio.h>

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

typedef struct SniFrameOwned {
  uint32_t width;
  uint32_t height;
  uint16_t scale_x100;
  uint8_t* rgba;
  size_t rgba_len;
} SniFrameOwned;

typedef struct SniMenuItemOwned {
  uint32_t id;
  uint32_t parent_id;
  uint8_t kind;
  uint8_t role;
  uint8_t enabled;
  uint8_t checked;
  uint16_t radio_group;
  char* label;
} SniMenuItemOwned;

typedef struct SniTrayEntry {
  uint32_t tray_id;
  guint reg_id;
  guint menu_reg_id;
  char object_path[64];
  char menu_path[80];
  char* title;
  char* tooltip;
  char* accessible_label;
  uint8_t visible;
  uint8_t menu_on_left_click;
  SniFrameOwned frames[NVE_DM_MAX_TRAY_ICON_FRAMES];
  size_t frame_count;
  SniMenuItemOwned* menu_items;
  size_t menu_item_count;
  uint32_t menu_revision;
  uint8_t has_last_pos;
  float last_x;
  float last_y;
} SniTrayEntry;

struct NveDmLinuxSni {
  GMutex mu;
  GCond cv;
  volatile gint refcount;
  volatile gint watcher_present;
  uint8_t own_main_loop;
  uint8_t alive;
  uint8_t loop_ready;
  NveDmCCbTracker cb_tracker;
  NveDmLinuxSniCallbacks callbacks;

  guint watch_id;
  GDBusConnection* dbus_conn;
  GDBusNodeInfo* sni_node_info;
  GDBusNodeInfo* menu_node_info;

  GMainContext* loop_ctx;
  GMainLoop* loop;
  GThread* loop_thread;

  SniTrayEntry* trays;
  size_t tray_count;
  size_t tray_cap;
};

typedef struct SniObjCtx {
  NveDmLinuxSni* sni;
  uint32_t tray_id;
} SniObjCtx;

static uint8_t sni_is_wayland_session(void) {
  const char* wd = getenv("WAYLAND_DISPLAY");
  if (wd != NULL && wd[0] != '\0') return 1u;
  const char* st = getenv("XDG_SESSION_TYPE");
  return (st != NULL && strcmp(st, "wayland") == 0) ? 1u : 0u;
}

static char* sni_dup_cstr(const uint8_t* ptr, size_t len) {
  char* out = (char*)malloc(len + 1u);
  if (out == NULL) return NULL;
  if (len > 0u && ptr != NULL) memcpy(out, ptr, len);
  out[len] = '\0';
  return out;
}

static void sni_free_frames(SniTrayEntry* e) {
  for (size_t i = 0u; i < e->frame_count; ++i) {
    free(e->frames[i].rgba);
    e->frames[i].rgba = NULL;
    e->frames[i].rgba_len = 0u;
  }
  e->frame_count = 0u;
}

static void sni_free_menu_items(SniMenuItemOwned* items, size_t count) {
  if (items == NULL) return;
  for (size_t i = 0u; i < count; ++i) {
    free(items[i].label);
  }
  free(items);
}

static void sni_free_tray_payload(SniTrayEntry* e) {
  free(e->title);
  free(e->tooltip);
  free(e->accessible_label);
  e->title = NULL;
  e->tooltip = NULL;
  e->accessible_label = NULL;
  sni_free_frames(e);
  sni_free_menu_items(e->menu_items, e->menu_item_count);
  e->menu_items = NULL;
  e->menu_item_count = 0u;
}

static uint8_t sni_clone_menu_items(
    const NveDmLinuxSniItem* src,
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
    if (lbl_len == 0u && src[i].kind == NVE_DM_KIND_PREDEFINED) {
      const char* def = nve_dm_c_predefined_default_label(src[i].role);
      lbl = (const uint8_t*)def;
      lbl_len = strlen(def);
    }
    arr[i].label = sni_dup_cstr(lbl, lbl_len);
    if (arr[i].label == NULL) {
      sni_free_menu_items(arr, i + 1u);
      return 0u;
    }
  }
  *out_items = arr;
  return 1u;
}

static NveDmLinuxSni* sni_ref(NveDmLinuxSni* sni) {
  if (sni != NULL) g_atomic_int_inc(&sni->refcount);
  return sni;
}

static uint64_t sni_current_tid(void) {
  return (uint64_t)(uintptr_t)g_thread_self();
}

static void sni_unref(NveDmLinuxSni* sni) {
  if (sni == NULL) return;
  if (!g_atomic_int_dec_and_test(&sni->refcount)) return;
  for (size_t i = 0u; i < sni->tray_count; ++i) {
    sni_free_tray_payload(&sni->trays[i]);
  }
  free(sni->trays);
  nve_dm_c_cb_tracker_destroy(&sni->cb_tracker);
  g_cond_clear(&sni->cv);
  g_mutex_clear(&sni->mu);
  free(sni);
}

static SniTrayEntry* sni_find_tray_locked(const NveDmLinuxSni* sni, uint32_t tray_id) {
  return (SniTrayEntry*)nve_dm_c_find_u32_entry(
      sni->trays, sni->tray_count, sizeof(SniTrayEntry), offsetof(SniTrayEntry, tray_id), tray_id);
}

static void sni_emit_availability(NveDmLinuxSni* sni, uint8_t available) {
  uint64_t tid = sni_current_tid();
  g_mutex_lock(&sni->mu);
  nve_dm_linux_sni_availability_cb fn =
      sni->alive ? sni->callbacks.on_availability_changed : NULL;
  void* ctx = sni->callbacks.ctx;
  if (fn != NULL) {
    nve_dm_c_cb_enter(&sni->cb_tracker, tid);
  }
  g_mutex_unlock(&sni->mu);
  if (fn != NULL) {
    fn(ctx, available);
    g_mutex_lock(&sni->mu);
    nve_dm_c_cb_leave(&sni->cb_tracker, tid);
    g_cond_broadcast(&sni->cv);
    g_mutex_unlock(&sni->mu);
  }
}

static void sni_emit_menu_action(NveDmLinuxSni* sni, uint32_t item_id) {
  uint64_t tid = sni_current_tid();
  g_mutex_lock(&sni->mu);
  nve_dm_linux_sni_menu_action_cb fn = sni->alive ? sni->callbacks.on_menu_action : NULL;
  void* ctx = sni->callbacks.ctx;
  if (fn != NULL) {
    nve_dm_c_cb_enter(&sni->cb_tracker, tid);
  }
  g_mutex_unlock(&sni->mu);
  if (fn != NULL) {
    fn(ctx, NVE_DM_SOURCE_TRAY_MENU, 0u, item_id);
    g_mutex_lock(&sni->mu);
    nve_dm_c_cb_leave(&sni->cb_tracker, tid);
    g_cond_broadcast(&sni->cv);
    g_mutex_unlock(&sni->mu);
  }
}

static void sni_register_with_watcher(GDBusConnection* conn, const char* obj_path) {
  if (conn == NULL || obj_path == NULL) return;
  g_dbus_connection_call(
      conn,
      "org.kde.StatusNotifierWatcher",
      "/StatusNotifierWatcher",
      "org.kde.StatusNotifierWatcher",
      "RegisterStatusNotifierItem",
      g_variant_new("(s)", obj_path),
      NULL,
      G_DBUS_CALL_FLAGS_NONE,
      200,
      NULL,
      NULL,
      NULL);
}

static void sni_on_watcher_appeared(
    GDBusConnection* conn,
    const gchar* name,
    const gchar* name_owner,
    gpointer user_data) {
  (void)name;
  (void)name_owner;
  NveDmLinuxSni* sni = (NveDmLinuxSni*)user_data;
  if (sni == NULL) return;
  g_atomic_int_set(&sni->watcher_present, 1);

  /* Re-register every active tray when the desktop panel/watcher (re)appears. */
  char (*paths)[64] = NULL;
  size_t path_count = 0u;
  g_mutex_lock(&sni->mu);
  GDBusConnection* c = sni->dbus_conn != NULL ? sni->dbus_conn : conn;
  if (c != NULL) g_object_ref(c);
  if (sni->tray_count > 0u) {
    paths = (char (*)[64])malloc(sni->tray_count * sizeof(*paths));
    if (paths != NULL) {
      for (size_t i = 0u; i < sni->tray_count; ++i) {
        if (sni->trays[i].reg_id != 0u) {
          memcpy(paths[path_count++], sni->trays[i].object_path, 64u);
        }
      }
    }
  }
  g_mutex_unlock(&sni->mu);

  if (c != NULL) {
    for (size_t i = 0u; i < path_count; ++i) {
      sni_register_with_watcher(c, paths[i]);
    }
    g_object_unref(c);
  }
  free(paths);
  sni_emit_availability(sni, 1u);
}

static void sni_on_watcher_vanished(
    GDBusConnection* conn,
    const gchar* name,
    gpointer user_data) {
  (void)conn;
  (void)name;
  NveDmLinuxSni* sni = (NveDmLinuxSni*)user_data;
  if (sni == NULL) return;
  g_atomic_int_set(&sni->watcher_present, 0);
  sni_emit_availability(sni, 0u);
}

/* --- com.canonical.dbusmenu helpers --- */

static GVariant* dbusmenu_escaped_label_variant(const char* label) {
  if (label == NULL || label[0] == '\0') {
    return g_variant_new_string("");
  }
  char* escaped = nve_dm_c_escape_underscore_alloc(label, strlen(label));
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
  if (it->kind == NVE_DM_KIND_SEPARATOR) {
    g_variant_builder_add(&props, "{sv}", "type", g_variant_new_string("separator"));
    return g_variant_builder_end(&props);
  }
  g_variant_builder_add(&props, "{sv}", "label", dbusmenu_escaped_label_variant(it->label));
  g_variant_builder_add(&props, "{sv}", "enabled", g_variant_new_boolean(it->enabled != 0u));
  g_variant_builder_add(&props, "{sv}", "visible", g_variant_new_boolean(TRUE));
  if (it->kind == NVE_DM_KIND_CHECKBOX) {
    g_variant_builder_add(&props, "{sv}", "toggle-type", g_variant_new_string("checkmark"));
    g_variant_builder_add(
        &props, "{sv}", "toggle-state", g_variant_new_int32(it->checked != 0u ? 1 : 0));
  } else if (it->kind == NVE_DM_KIND_RADIO) {
    g_variant_builder_add(&props, "{sv}", "toggle-type", g_variant_new_string("radio"));
    g_variant_builder_add(
        &props, "{sv}", "toggle-state", g_variant_new_int32(it->checked != 0u ? 1 : 0));
  } else if (it->kind == NVE_DM_KIND_SUBMENU || has_children) {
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
  (void)interface_name;
  SniObjCtx* octx = (SniObjCtx*)user_data;
  if (octx == NULL || octx->sni == NULL) {
    g_dbus_method_invocation_return_value(invocation, NULL);
    return;
  }
  NveDmLinuxSni* sni = octx->sni;

  if (g_strcmp0(method_name, "GetLayout") == 0) {
    gint32 parent_id = 0;
    gint32 depth = -1;
    GVariantIter* prop_iter = NULL;
    g_variant_get(params, "(iias)", &parent_id, &depth, &prop_iter);
    if (prop_iter != NULL) g_variant_iter_free(prop_iter);

    g_mutex_lock(&sni->mu);
    SniTrayEntry* e = sni_find_tray_locked(sni, octx->tray_id);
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
    SniTrayEntry* e = sni_find_tray_locked(sni, octx->tray_id);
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
    SniTrayEntry* e = sni_find_tray_locked(sni, octx->tray_id);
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
            if (it->kind == NVE_DM_KIND_CHECKBOX) {
              val = g_variant_new_string("checkmark");
            } else if (it->kind == NVE_DM_KIND_RADIO) {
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
            if (it->kind == NVE_DM_KIND_SUBMENU || has_kids) {
              val = g_variant_new_string("submenu");
            }
          } else if (g_strcmp0(prop_name, "type") == 0) {
            val =
                g_variant_new_string(it->kind == NVE_DM_KIND_SEPARATOR ? "separator" : "standard");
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
      SniTrayEntry* e = sni_find_tray_locked(sni, octx->tray_id);
      if (e != NULL) {
        memcpy(menu_path, e->menu_path, sizeof(menu_path));
        for (size_t i = 0u; i < e->menu_item_count; ++i) {
          SniMenuItemOwned* it = &e->menu_items[i];
          if (it->id != target_id) continue;
          if (it->enabled == 0u || it->kind == NVE_DM_KIND_SEPARATOR ||
              it->kind == NVE_DM_KIND_SUBMENU) {
            break;
          }
          hit = 1u;
          if (it->kind == NVE_DM_KIND_CHECKBOX) {
            it->checked = it->checked ? 0u : 1u;
            toggled = 1u;
          } else if (it->kind == NVE_DM_KIND_RADIO) {
            uint32_t pid = it->parent_id;
            uint16_t grp = it->radio_group;
            for (size_t j = 0u; j < e->menu_item_count; ++j) {
              SniMenuItemOwned* sib = &e->menu_items[j];
              if (sib->kind == NVE_DM_KIND_RADIO && sib->parent_id == pid &&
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
      sni_emit_menu_action(sni, target_id);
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

/* --- org.kde.StatusNotifierItem vtable --- */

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
  uint8_t trigger = NVE_DM_TRAY_LEFT_CLICK;
  if (g_strcmp0(method_name, "ContextMenu") == 0) {
    trigger = NVE_DM_TRAY_RIGHT_CLICK;
  } else if (g_strcmp0(method_name, "SecondaryActivate") == 0) {
    trigger = NVE_DM_TRAY_MIDDLE_CLICK;
  }
  NveDmLinuxSni* sni = octx != NULL ? octx->sni : NULL;
  uint32_t tray_id = octx != NULL ? octx->tray_id : 0u;

  NveDmLinuxSniTrayAnchorRect anchor;
  memset(&anchor, 0, sizeof(anchor));
  anchor.scale_factor = 1.0f;
  anchor.bar_edge = NVE_DM_BAR_EDGE_UNKNOWN;
  anchor.is_exact = 0u;
  uint8_t is_wayland = sni_is_wayland_session();
  if (!is_wayland && (x != 0 || y != 0)) {
    anchor.x = (float)x;
    anchor.y = (float)y;
    anchor.width = 1.0f;
    anchor.height = 1.0f;
  }

  /* Return D-Bus reply before invoking user callback so panels never stall on user code. */
  g_dbus_method_invocation_return_value(invocation, NULL);

  if (sni != NULL) {
    uint64_t tid = sni_current_tid();
    g_mutex_lock(&sni->mu);
    if (!is_wayland && (x != 0 || y != 0)) {
      SniTrayEntry* e = sni_find_tray_locked(sni, tray_id);
      if (e != NULL) {
        e->has_last_pos = 1u;
        e->last_x = (float)x;
        e->last_y = (float)y;
      }
    }
    nve_dm_linux_sni_activated_cb fn = sni->alive ? sni->callbacks.on_activated : NULL;
    void* ctx = sni->callbacks.ctx;
    if (fn != NULL) {
      nve_dm_c_cb_enter(&sni->cb_tracker, tid);
    }
    g_mutex_unlock(&sni->mu);

    if (fn != NULL) {
      fn(ctx, tray_id, trigger, &anchor);
      g_mutex_lock(&sni->mu);
      nve_dm_c_cb_leave(&sni->cb_tracker, tid);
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

  NveDmLinuxSni* sni = octx->sni;
  g_mutex_lock(&sni->mu);
  SniTrayEntry* e = sni_find_tray_locked(sni, octx->tray_id);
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
    snprintf(id_buf, sizeof(id_buf), "nve-tray-%u", e->tray_id);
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

static void sni_free_obj_ctx(gpointer p) {
  SniObjCtx* octx = (SniObjCtx*)p;
  if (octx != NULL) {
    sni_unref(octx->sni);
    free(octx);
  }
}

static void sni_unref_gpointer(gpointer p) {
  sni_unref((NveDmLinuxSni*)p);
}

static void sni_start_watch_on_ctx(NveDmLinuxSni* sni) {
  if (sni->watch_id != 0u) return;
  sni->watch_id = g_bus_watch_name(
      G_BUS_TYPE_SESSION,
      "org.kde.StatusNotifierWatcher",
      G_BUS_NAME_WATCHER_FLAGS_NONE,
      sni_on_watcher_appeared,
      sni_on_watcher_vanished,
      sni_ref(sni),
      sni_unref_gpointer);
}

static void sni_stop_on_ctx(NveDmLinuxSni* sni) {
  if (sni->watch_id != 0u) {
    g_bus_unwatch_name(sni->watch_id);
    sni->watch_id = 0u;
  }
  g_atomic_int_set(&sni->watcher_present, 0);

  g_mutex_lock(&sni->mu);
  if (sni->dbus_conn != NULL) {
    for (size_t i = 0u; i < sni->tray_count; ++i) {
      if (sni->trays[i].reg_id != 0u) {
        g_dbus_connection_unregister_object(sni->dbus_conn, sni->trays[i].reg_id);
        sni->trays[i].reg_id = 0u;
      }
      if (sni->trays[i].menu_reg_id != 0u) {
        g_dbus_connection_unregister_object(sni->dbus_conn, sni->trays[i].menu_reg_id);
        sni->trays[i].menu_reg_id = 0u;
      }
    }
  }
  for (size_t i = 0u; i < sni->tray_count; ++i) {
    sni_free_tray_payload(&sni->trays[i]);
  }
  sni->tray_count = 0u;
  if (sni->sni_node_info != NULL) {
    g_dbus_node_info_unref(sni->sni_node_info);
    sni->sni_node_info = NULL;
  }
  if (sni->menu_node_info != NULL) {
    g_dbus_node_info_unref(sni->menu_node_info);
    sni->menu_node_info = NULL;
  }
  if (sni->dbus_conn != NULL) {
    g_object_unref(sni->dbus_conn);
    sni->dbus_conn = NULL;
  }
  g_mutex_unlock(&sni->mu);
}

static int32_t sni_set_tray_on_ctx(NveDmLinuxSni* sni, const NveDmLinuxSniTraySpec* spec) {
  sni_start_watch_on_ctx(sni);
  if (g_atomic_int_get(&sni->watcher_present) == 0) {
    return NVE_DM_LINUX_UNSUPPORTED;
  }
  if (sni->dbus_conn == NULL) {
    GError* err = NULL;
    sni->dbus_conn = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, &err);
    if (err != NULL) g_error_free(err);
    if (sni->dbus_conn == NULL) return NVE_DM_LINUX_UNSUPPORTED;
  }
  if (sni->sni_node_info == NULL) {
    GError* err = NULL;
    sni->sni_node_info = g_dbus_node_info_new_for_xml(kSniIntrospectionXml, &err);
    if (err != NULL) {
      g_error_free(err);
      return NVE_DM_LINUX_INTERNAL_ERROR;
    }
  }
  if (sni->menu_node_info == NULL) {
    GError* err = NULL;
    sni->menu_node_info = g_dbus_node_info_new_for_xml(kDbusMenuIntrospectionXml, &err);
    if (err != NULL) {
      g_error_free(err);
      return NVE_DM_LINUX_INTERNAL_ERROR;
    }
  }

  char* title_copy = sni_dup_cstr(spec->title, spec->title_len);
  char* tip_copy = sni_dup_cstr(spec->tooltip, spec->tooltip_len);
  char* a11y_copy = sni_dup_cstr(spec->accessible_label, spec->accessible_label_len);
  SniFrameOwned frames_copy[NVE_DM_MAX_TRAY_ICON_FRAMES];
  memset(frames_copy, 0, sizeof(frames_copy));
  size_t frame_n = spec->frame_count <= NVE_DM_MAX_TRAY_ICON_FRAMES
                       ? spec->frame_count
                       : NVE_DM_MAX_TRAY_ICON_FRAMES;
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
  if (alloc_ok && !sni_clone_menu_items(spec->menu_items, spec->menu_item_count, &menu_copy)) {
    alloc_ok = 0u;
  }
  if (!alloc_ok) {
    free(title_copy);
    free(tip_copy);
    free(a11y_copy);
    for (size_t i = 0u; i < frame_n; ++i) free(frames_copy[i].rgba);
    sni_free_menu_items(menu_copy, spec->menu_item_count);
    return NVE_DM_LINUX_INTERNAL_ERROR;
  }

  char* lbl_snap = sni_dup_cstr(spec->title, spec->title_len);
  if (lbl_snap == NULL) {
    free(title_copy);
    free(tip_copy);
    free(a11y_copy);
    for (size_t i = 0u; i < frame_n; ++i) free(frames_copy[i].rgba);
    sni_free_menu_items(menu_copy, spec->menu_item_count);
    return NVE_DM_LINUX_INTERNAL_ERROR;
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
  SniTrayEntry* e = sni_find_tray_locked(sni, spec->tray_id);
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
        sni_free_menu_items(menu_copy, spec->menu_item_count);
        return NVE_DM_LINUX_INTERNAL_ERROR;
      }
      sni->trays = next;
      sni->tray_cap = ncap;
    }
    e = &sni->trays[sni->tray_count++];
    memset(e, 0, sizeof(*e));
    e->tray_id = spec->tray_id;
    snprintf(e->object_path, sizeof(e->object_path), "/StatusNotifierItem/nve_%u", spec->tray_id);
    snprintf(e->menu_path, sizeof(e->menu_path), "/StatusNotifierItem/nve_%u/Menu", spec->tray_id);
    inserted_new = 1u;
  } else {
    old_item_is_menu = (e->menu_on_left_click && e->menu_item_count > 0u) ? 1u : 0u;
    old_has_menu = (e->menu_reg_id != 0u && e->menu_item_count > 0u) ? 1u : 0u;
    sni_free_tray_payload(e);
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
    static const GDBusInterfaceVTable kMenuVtable = {
        dbusmenu_on_method_call, dbusmenu_on_get_property, NULL, {NULL},
    };
    SniObjCtx* octx = (SniObjCtx*)malloc(sizeof(SniObjCtx));
    SniObjCtx* mctx = (SniObjCtx*)malloc(sizeof(SniObjCtx));
    if (octx == NULL || mctx == NULL) {
      free(octx);
      free(mctx);
      free(lbl_snap);
      if (inserted_new) {
        g_mutex_lock(&sni->mu);
        for (size_t i = 0u; i < sni->tray_count; ++i) {
          if (sni->trays[i].tray_id == spec->tray_id) {
            sni_free_tray_payload(&sni->trays[i]);
            if (i + 1u < sni->tray_count) {
              memmove(&sni->trays[i], &sni->trays[i + 1u],
                      (sni->tray_count - i - 1u) * sizeof(SniTrayEntry));
            }
            sni->tray_count -= 1u;
            break;
          }
        }
        g_mutex_unlock(&sni->mu);
      }
      return NVE_DM_LINUX_INTERNAL_ERROR;
    }
    octx->sni = sni_ref(sni);
    octx->tray_id = spec->tray_id;
    mctx->sni = sni_ref(sni);
    mctx->tray_id = spec->tray_id;

    GError* err = NULL;
    guint menu_reg_id = g_dbus_connection_register_object(
        sni->dbus_conn, menu_path, sni->menu_node_info->interfaces[0],
        &kMenuVtable, mctx, sni_free_obj_ctx, &err);
    if (err != NULL || menu_reg_id == 0u) {
      if (err != NULL) g_error_free(err);
      sni_free_obj_ctx(mctx);
      menu_reg_id = 0u;
    }

    err = NULL;
    guint reg_id = g_dbus_connection_register_object(
        sni->dbus_conn, obj_path, sni->sni_node_info->interfaces[0],
        &kSniVtable, octx, sni_free_obj_ctx, &err);
    if (err != NULL || reg_id == 0u) {
      if (err != NULL) g_error_free(err);
      sni_free_obj_ctx(octx);
      if (menu_reg_id != 0u) {
        g_dbus_connection_unregister_object(sni->dbus_conn, menu_reg_id);
      }
      g_mutex_lock(&sni->mu);
      for (size_t i = 0u; i < sni->tray_count; ++i) {
        if (sni->trays[i].tray_id == spec->tray_id) {
          sni_free_tray_payload(&sni->trays[i]);
          if (i + 1u < sni->tray_count) {
            memmove(&sni->trays[i], &sni->trays[i + 1u],
                    (sni->tray_count - i - 1u) * sizeof(SniTrayEntry));
          }
          sni->tray_count -= 1u;
          break;
        }
      }
      g_mutex_unlock(&sni->mu);
      free(lbl_snap);
      return NVE_DM_LINUX_INTERNAL_ERROR;
    }

    uint8_t still_present = 0u;
    g_mutex_lock(&sni->mu);
    SniTrayEntry* live = sni_find_tray_locked(sni, spec->tray_id);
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
      return NVE_DM_LINUX_CANCELLED;
    }

    sni_register_with_watcher(sni->dbus_conn, obj_path);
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
  return NVE_DM_LINUX_OK;
}

static int32_t sni_update_tray_on_ctx(NveDmLinuxSni* sni, const NveDmLinuxSniTrayPatch* patch) {
  char* next_title = patch->has_title != 0u ? sni_dup_cstr(patch->title, patch->title_len) : NULL;
  char* next_tip =
      patch->has_tooltip != 0u ? sni_dup_cstr(patch->tooltip, patch->tooltip_len) : NULL;
  if ((patch->has_title != 0u && next_title == NULL) ||
      (patch->has_tooltip != 0u && next_tip == NULL)) {
    free(next_title);
    free(next_tip);
    return NVE_DM_LINUX_INTERNAL_ERROR;
  }

  char obj_path[64];
  char* title_snap = NULL;
  uint8_t visible = 1u;
  g_mutex_lock(&sni->mu);
  SniTrayEntry* e = sni_find_tray_locked(sni, patch->tray_id);
  if (e == NULL) {
    g_mutex_unlock(&sni->mu);
    free(next_title);
    free(next_tip);
    return NVE_DM_LINUX_NOT_FOUND;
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
    title_snap = sni_dup_cstr((const uint8_t*)e->title, strlen(e->title));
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
  return NVE_DM_LINUX_OK;
}

static int32_t sni_update_menu_item_on_ctx(
    NveDmLinuxSni* sni,
    const NveDmLinuxSniItemPatch* patch) {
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
        char* nl = sni_dup_cstr(patch->label, patch->label_len);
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
  return found ? NVE_DM_LINUX_OK : NVE_DM_LINUX_NOT_FOUND;
}

static int32_t sni_remove_tray_on_ctx(NveDmLinuxSni* sni, uint32_t tray_id) {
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
    sni_free_tray_payload(&sni->trays[i]);
    if (i + 1u < sni->tray_count) {
      memmove(&sni->trays[i], &sni->trays[i + 1u],
              (sni->tray_count - i - 1u) * sizeof(SniTrayEntry));
    }
    sni->tray_count -= 1u;
    g_mutex_unlock(&sni->mu);
    return NVE_DM_LINUX_OK;
  }
  g_mutex_unlock(&sni->mu);
  return NVE_DM_LINUX_NOT_FOUND;
}

static gpointer sni_loop_thread_main(gpointer user_data) {
  NveDmLinuxSni* sni = (NveDmLinuxSni*)user_data;
  g_mutex_lock(&sni->mu);
  GMainContext* ctx = sni->loop_ctx != NULL ? g_main_context_ref(sni->loop_ctx) : NULL;
  GMainLoop* loop = sni->loop != NULL ? g_main_loop_ref(sni->loop) : NULL;
  uint8_t alive = sni->alive;
  g_mutex_unlock(&sni->mu);

  if (ctx != NULL) {
    g_main_context_push_thread_default(ctx);
    if (alive) {
      sni_start_watch_on_ctx(sni);
    }
  }

  g_mutex_lock(&sni->mu);
  sni->loop_ready = 1u;
  uint8_t should_run = (sni->alive && loop != NULL) ? 1u : 0u;
  g_cond_broadcast(&sni->cv);
  g_mutex_unlock(&sni->mu);

  if (should_run) {
    g_main_loop_run(loop);
  }
  if (ctx != NULL) {
    /* Drain any sync calls attached under `sni->mu` before `alive` flipped to 0. */
    while (g_main_context_iteration(ctx, FALSE)) {
    }
  }
  sni_stop_on_ctx(sni);
  if (ctx != NULL) {
    g_main_context_pop_thread_default(ctx);
    g_main_context_unref(ctx);
  }
  if (loop != NULL) {
    g_main_loop_unref(loop);
  }
  return NULL;
}

typedef enum SniCallOp {
  SNI_OP_SET_TRAY = 0,
  SNI_OP_UPDATE_TRAY = 1,
  SNI_OP_UPDATE_ITEM = 2,
  SNI_OP_REMOVE_TRAY = 3,
} SniCallOp;

typedef struct SniSyncCall {
  NveDmLinuxSni* sni;
  SniCallOp op;
  const NveDmLinuxSniTraySpec* set_spec;
  const NveDmLinuxSniTrayPatch* tray_patch;
  const NveDmLinuxSniItemPatch* item_patch;
  uint32_t remove_id;
  int32_t rc;
  uint8_t done;
  GMutex mu;
  GCond cv;
} SniSyncCall;

static int32_t sni_dispatch_sync_op(NveDmLinuxSni* sni, const SniSyncCall* c) {
  switch (c->op) {
    case SNI_OP_SET_TRAY:
      return sni_set_tray_on_ctx(sni, c->set_spec);
    case SNI_OP_UPDATE_TRAY:
      return sni_update_tray_on_ctx(sni, c->tray_patch);
    case SNI_OP_UPDATE_ITEM:
      return sni_update_menu_item_on_ctx(sni, c->item_patch);
    case SNI_OP_REMOVE_TRAY:
      return sni_remove_tray_on_ctx(sni, c->remove_id);
  }
  return NVE_DM_LINUX_INTERNAL_ERROR;
}

static gboolean sni_invoke_sync_cb(gpointer user_data) {
  SniSyncCall* c = (SniSyncCall*)user_data;
  g_mutex_lock(&c->sni->mu);
  uint8_t alive = c->sni->alive;
  g_mutex_unlock(&c->sni->mu);
  if (alive) {
    c->rc = sni_dispatch_sync_op(c->sni, c);
  } else {
    c->rc = NVE_DM_LINUX_CANCELLED;
  }
  return G_SOURCE_REMOVE;
}

static void sni_invoke_sync_destroy(gpointer user_data) {
  SniSyncCall* c = (SniSyncCall*)user_data;
  g_mutex_lock(&c->mu);
  c->done = 1u;
  g_cond_signal(&c->cv);
  g_mutex_unlock(&c->mu);
}

static int32_t sni_call_on_loop_thread(NveDmLinuxSni* sni, SniSyncCall* call) {
  call->sni = sni;
  call->rc = NVE_DM_LINUX_CANCELLED;
  call->done = 0u;
  g_mutex_init(&call->mu);
  g_cond_init(&call->cv);

  g_mutex_lock(&sni->mu);
  if (!sni->alive || sni->loop_ctx == NULL) {
    g_mutex_unlock(&sni->mu);
    g_cond_clear(&call->cv);
    g_mutex_clear(&call->mu);
    return NVE_DM_LINUX_CANCELLED;
  }
  if (sni->loop_thread == g_thread_self()) {
    g_mutex_unlock(&sni->mu);
    g_cond_clear(&call->cv);
    g_mutex_clear(&call->mu);
    return sni_dispatch_sync_op(sni, call);
  }
  /* Attach while holding `sni->mu` so `sni_loop_thread_main`'s exit drain is guaranteed to
   * dispatch and destroy every attached source before the loop thread exits. */
  GSource* src = g_idle_source_new();
  g_source_set_priority(src, G_PRIORITY_DEFAULT);
  g_source_set_callback(src, sni_invoke_sync_cb, call, sni_invoke_sync_destroy);
  g_source_attach(src, sni->loop_ctx);
  g_source_unref(src);
  g_mutex_unlock(&sni->mu);

  g_mutex_lock(&call->mu);
  while (!call->done) {
    g_cond_wait(&call->cv, &call->mu);
  }
  g_mutex_unlock(&call->mu);
  g_cond_clear(&call->cv);
  g_mutex_clear(&call->mu);
  return call->rc;
}

NveDmLinuxSni* nve_dm_linux_sni_create(uint8_t own_main_loop, NveDmLinuxSniCallbacks callbacks) {
  NveDmLinuxSni* sni = (NveDmLinuxSni*)calloc(1u, sizeof(NveDmLinuxSni));
  if (sni == NULL) return NULL;
  g_mutex_init(&sni->mu);
  g_cond_init(&sni->cv);
  sni->refcount = 1;
  sni->own_main_loop = own_main_loop != 0u ? 1u : 0u;
  sni->alive = 1u;
  sni->callbacks = callbacks;

  if (sni->own_main_loop) {
    sni->loop_ctx = g_main_context_new();
    sni->loop = g_main_loop_new(sni->loop_ctx, FALSE);
    sni->loop_thread = g_thread_new("nve-sni-tray", sni_loop_thread_main, sni);
    if (sni->loop_thread != NULL) {
      g_mutex_lock(&sni->mu);
      while (!sni->loop_ready) {
        g_cond_wait(&sni->cv, &sni->mu);
      }
      g_mutex_unlock(&sni->mu);
    }
  }
  return sni;
}

void nve_dm_linux_sni_set_callbacks(NveDmLinuxSni* sni, NveDmLinuxSniCallbacks callbacks) {
  if (sni == NULL) return;
  uint8_t alive = 0u;
  g_mutex_lock(&sni->mu);
  if (sni->alive) {
    sni->callbacks = callbacks;
    alive = 1u;
  }
  g_mutex_unlock(&sni->mu);
  if (alive) {
    sni_emit_availability(sni, nve_dm_linux_sni_watcher_present(sni));
  }
}

void nve_dm_linux_sni_start_watch(NveDmLinuxSni* sni) {
  if (sni == NULL || sni->own_main_loop != 0u) return;
  sni_start_watch_on_ctx(sni);
}

void nve_dm_linux_sni_stop(NveDmLinuxSni* sni) {
  if (sni == NULL) return;
  uint64_t self_tid = sni_current_tid();
  g_mutex_lock(&sni->mu);
  sni->alive = 0u;
  memset(&sni->callbacks, 0, sizeof(sni->callbacks));
  while (sni->cb_tracker.in_flight > nve_dm_c_cb_self_depth(&sni->cb_tracker, self_tid)) {
    g_cond_wait(&sni->cv, &sni->mu);
  }
  GThread* join_thread = sni->loop_thread;
  GMainLoop* quit_loop = sni->loop;
  GMainContext* drop_ctx = sni->loop_ctx;
  sni->loop_thread = NULL;
  sni->loop = NULL;
  sni->loop_ctx = NULL;
  g_mutex_unlock(&sni->mu);

  if (sni->own_main_loop) {
    if (quit_loop != NULL) g_main_loop_quit(quit_loop);
    if (join_thread != NULL) {
      if (join_thread == g_thread_self()) {
        g_thread_unref(join_thread);
      } else {
        g_thread_join(join_thread);
      }
    }
    if (quit_loop != NULL) g_main_loop_unref(quit_loop);
    if (drop_ctx != NULL) g_main_context_unref(drop_ctx);
  } else {
    sni_stop_on_ctx(sni);
  }
}

void nve_dm_linux_sni_destroy(NveDmLinuxSni* sni) {
  if (sni == NULL) return;
  nve_dm_linux_sni_stop(sni);
  sni_unref(sni);
}

uint8_t nve_dm_linux_sni_watcher_present(const NveDmLinuxSni* sni) {
  if (sni == NULL) return 0u;
  return g_atomic_int_get(&((NveDmLinuxSni*)sni)->watcher_present) != 0 ? 1u : 0u;
}

int32_t nve_dm_linux_sni_set_tray_icon(NveDmLinuxSni* sni, const NveDmLinuxSniTraySpec* spec) {
  if (sni == NULL || spec == NULL) return NVE_DM_LINUX_INVALID_ARG;
  int32_t v = nve_dm_c_validate_tray_spec(
      spec->tray_id, spec->title, spec->title_len, spec->tooltip, spec->tooltip_len,
      spec->accessible_label, spec->accessible_label_len,
      (const NveDmCTrayFrameView*)spec->frames, spec->frame_count,
      (const NveDmCItemView*)spec->menu_items, spec->menu_item_count);
  if (v != NVE_DM_OK) return v;
  if (sni->own_main_loop) {
    SniSyncCall call;
    memset(&call, 0, sizeof(call));
    call.op = SNI_OP_SET_TRAY;
    call.set_spec = spec;
    return sni_call_on_loop_thread(sni, &call);
  }
  return sni_set_tray_on_ctx(sni, spec);
}

int32_t nve_dm_linux_sni_update_tray_icon(
    NveDmLinuxSni* sni,
    const NveDmLinuxSniTrayPatch* patch) {
  if (sni == NULL || patch == NULL) return NVE_DM_LINUX_INVALID_ARG;
  int32_t v = nve_dm_c_validate_tray_patch((const NveDmCTrayPatchView*)patch);
  if (v != NVE_DM_OK) return v;
  if (sni->own_main_loop) {
    SniSyncCall call;
    memset(&call, 0, sizeof(call));
    call.op = SNI_OP_UPDATE_TRAY;
    call.tray_patch = patch;
    return sni_call_on_loop_thread(sni, &call);
  }
  return sni_update_tray_on_ctx(sni, patch);
}

int32_t nve_dm_linux_sni_update_menu_item(
    NveDmLinuxSni* sni,
    const NveDmLinuxSniItemPatch* patch) {
  if (sni == NULL || patch == NULL) return NVE_DM_LINUX_INVALID_ARG;
  int32_t v =
      nve_dm_c_validate_patch(patch->item_id, patch->has_label, patch->label, patch->label_len);
  if (v != NVE_DM_OK) return v;
  if (sni->own_main_loop) {
    SniSyncCall call;
    memset(&call, 0, sizeof(call));
    call.op = SNI_OP_UPDATE_ITEM;
    call.item_patch = patch;
    return sni_call_on_loop_thread(sni, &call);
  }
  return sni_update_menu_item_on_ctx(sni, patch);
}

int32_t nve_dm_linux_sni_remove_tray_icon(NveDmLinuxSni* sni, uint32_t tray_id) {
  if (tray_id == 0u || sni == NULL) return NVE_DM_LINUX_INVALID_ARG;
  if (sni->own_main_loop) {
    SniSyncCall call;
    memset(&call, 0, sizeof(call));
    call.op = SNI_OP_REMOVE_TRAY;
    call.remove_id = tray_id;
    return sni_call_on_loop_thread(sni, &call);
  }
  return sni_remove_tray_on_ctx(sni, tray_id);
}

int32_t nve_dm_linux_sni_get_tray_anchor_rect(
    const NveDmLinuxSni* sni,
    uint32_t tray_id,
    NveDmLinuxSniTrayAnchorRect* out_rect) {
  if (tray_id == 0u || sni == NULL || out_rect == NULL) return NVE_DM_LINUX_INVALID_ARG;
  memset(out_rect, 0, sizeof(*out_rect));
  uint8_t found = 0u;
  uint8_t visible = 0u;
  uint8_t has_pos = 0u;
  float lx = 0.0f;
  float ly = 0.0f;
  g_mutex_lock(&((NveDmLinuxSni*)sni)->mu);
  SniTrayEntry* e = sni_find_tray_locked(sni, tray_id);
  if (e != NULL) {
    found = 1u;
    visible = e->visible;
    has_pos = e->has_last_pos;
    lx = e->last_x;
    ly = e->last_y;
  }
  g_mutex_unlock(&((NveDmLinuxSni*)sni)->mu);
  if (!found) return NVE_DM_LINUX_NOT_FOUND;
  if (!visible || !has_pos || sni_is_wayland_session()) return NVE_DM_LINUX_OK_NONE;
  out_rect->x = lx;
  out_rect->y = ly;
  out_rect->width = 1.0f;
  out_rect->height = 1.0f;
  out_rect->scale_factor = 1.0f;
  out_rect->bar_edge = NVE_DM_BAR_EDGE_UNKNOWN;
  out_rect->is_exact = 0u;
  return NVE_DM_LINUX_OK;
}

#else /* !NVE_DESKTOP_MENU_LINUX_HAS_GIO */

struct NveDmLinuxSni {
  uint8_t dummy;
};

NveDmLinuxSni* nve_dm_linux_sni_create(uint8_t own_main_loop, NveDmLinuxSniCallbacks callbacks) {
  (void)own_main_loop;
  (void)callbacks;
  return (NveDmLinuxSni*)calloc(1u, sizeof(NveDmLinuxSni));
}

void nve_dm_linux_sni_set_callbacks(NveDmLinuxSni* sni, NveDmLinuxSniCallbacks callbacks) {
  (void)sni;
  (void)callbacks;
}

void nve_dm_linux_sni_start_watch(NveDmLinuxSni* sni) {
  (void)sni;
}

void nve_dm_linux_sni_stop(NveDmLinuxSni* sni) {
  (void)sni;
}

void nve_dm_linux_sni_destroy(NveDmLinuxSni* sni) {
  free(sni);
}

uint8_t nve_dm_linux_sni_watcher_present(const NveDmLinuxSni* sni) {
  (void)sni;
  return 0u;
}

int32_t nve_dm_linux_sni_set_tray_icon(NveDmLinuxSni* sni, const NveDmLinuxSniTraySpec* spec) {
  (void)sni;
  if (spec == NULL) return NVE_DM_LINUX_INVALID_ARG;
  int32_t v = nve_dm_c_validate_tray_spec(
      spec->tray_id, spec->title, spec->title_len, spec->tooltip, spec->tooltip_len,
      spec->accessible_label, spec->accessible_label_len,
      (const NveDmCTrayFrameView*)spec->frames, spec->frame_count,
      (const NveDmCItemView*)spec->menu_items, spec->menu_item_count);
  return v != NVE_DM_OK ? v : NVE_DM_LINUX_UNSUPPORTED;
}

int32_t nve_dm_linux_sni_update_tray_icon(
    NveDmLinuxSni* sni,
    const NveDmLinuxSniTrayPatch* patch) {
  (void)sni;
  if (patch == NULL) return NVE_DM_LINUX_INVALID_ARG;
  int32_t v = nve_dm_c_validate_tray_patch((const NveDmCTrayPatchView*)patch);
  return v != NVE_DM_OK ? v : NVE_DM_LINUX_UNSUPPORTED;
}

int32_t nve_dm_linux_sni_update_menu_item(
    NveDmLinuxSni* sni,
    const NveDmLinuxSniItemPatch* patch) {
  (void)sni;
  if (patch == NULL) return NVE_DM_LINUX_INVALID_ARG;
  int32_t v =
      nve_dm_c_validate_patch(patch->item_id, patch->has_label, patch->label, patch->label_len);
  return v != NVE_DM_OK ? v : NVE_DM_LINUX_UNSUPPORTED;
}

int32_t nve_dm_linux_sni_remove_tray_icon(NveDmLinuxSni* sni, uint32_t tray_id) {
  (void)sni;
  return tray_id == 0u ? NVE_DM_LINUX_INVALID_ARG : NVE_DM_LINUX_UNSUPPORTED;
}

int32_t nve_dm_linux_sni_get_tray_anchor_rect(
    const NveDmLinuxSni* sni,
    uint32_t tray_id,
    NveDmLinuxSniTrayAnchorRect* out_rect) {
  (void)sni;
  if (tray_id == 0u || out_rect == NULL) return NVE_DM_LINUX_INVALID_ARG;
  return NVE_DM_LINUX_UNSUPPORTED;
}

#endif /* NVE_DESKTOP_MENU_LINUX_HAS_GIO */
