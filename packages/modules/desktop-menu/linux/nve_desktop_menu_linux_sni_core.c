#include "nve_desktop_menu_linux_sni_core.h"
#include "../cxx/include/nve/desktop_menu/desktop_menu_helpers_c.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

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
    "    <property name='Category' type='s' access='read'/>"
    "    <property name='Id' type='s' access='read'/>"
    "    <property name='Title' type='s' access='read'/>"
    "    <property name='Status' type='s' access='read'/>"
    "    <property name='ToolTip' type='(sa(iiay)ss)' access='read'/>"
    "    <property name='IconPixmap' type='a(iiay)' access='read'/>"
    "    <property name='ItemIsMenu' type='b' access='read'/>"
    "  </interface>"
    "</node>";

typedef struct SniTrayEntry {
  uint32_t tray_id;
  guint reg_id;
  char object_path[64];
  char* tooltip;
  uint32_t icon_width;
  uint32_t icon_height;
  uint8_t* icon_rgba;
  size_t icon_rgba_len;
} SniTrayEntry;

struct NveDmLinuxSni {
  GMutex mu;
  GCond cv;
  volatile gint refcount;
  volatile gint watcher_present;
  uint8_t own_main_loop;
  uint8_t alive;
  uint8_t loop_ready;
  uint32_t in_flight;
  GThread* cb_thread;
  nve_dm_linux_sni_activated_cb on_activated;
  void* cb_ctx;

  guint watch_id;
  GDBusConnection* dbus_conn;
  GDBusNodeInfo* node_info;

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

static NveDmLinuxSni* sni_ref(NveDmLinuxSni* sni) {
  if (sni != NULL) g_atomic_int_inc(&sni->refcount);
  return sni;
}

static void sni_unref(NveDmLinuxSni* sni) {
  if (sni == NULL) return;
  if (!g_atomic_int_dec_and_test(&sni->refcount)) return;
  for (size_t i = 0u; i < sni->tray_count; ++i) {
    free(sni->trays[i].tooltip);
    free(sni->trays[i].icon_rgba);
  }
  free(sni->trays);
  g_cond_clear(&sni->cv);
  g_mutex_clear(&sni->mu);
  free(sni);
}

static SniTrayEntry* sni_find_tray_locked(NveDmLinuxSni* sni, uint32_t tray_id) {
  for (size_t i = 0u; i < sni->tray_count; ++i) {
    if (sni->trays[i].tray_id == tray_id) return &sni->trays[i];
  }
  return NULL;
}

static void sni_on_watcher_appeared(
    GDBusConnection* conn,
    const gchar* name,
    const gchar* name_owner,
    gpointer user_data) {
  (void)conn;
  (void)name;
  (void)name_owner;
  NveDmLinuxSni* sni = (NveDmLinuxSni*)user_data;
  if (sni != NULL) g_atomic_int_set(&sni->watcher_present, 1);
}

static void sni_on_watcher_vanished(
    GDBusConnection* conn,
    const gchar* name,
    gpointer user_data) {
  (void)conn;
  (void)name;
  NveDmLinuxSni* sni = (NveDmLinuxSni*)user_data;
  if (sni != NULL) g_atomic_int_set(&sni->watcher_present, 0);
}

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
  if (octx != NULL && octx->sni != NULL) {
    NveDmLinuxSni* sni = octx->sni;
    g_mutex_lock(&sni->mu);
    nve_dm_linux_sni_activated_cb fn = sni->alive ? sni->on_activated : NULL;
    void* ctx = sni->cb_ctx;
    if (fn != NULL) {
      sni->in_flight += 1u;
      sni->cb_thread = g_thread_self();
    }
    g_mutex_unlock(&sni->mu);

    if (fn != NULL) {
      uint8_t trigger = NVE_DM_TRAY_LEFT_CLICK;
      if (g_strcmp0(method_name, "ContextMenu") == 0 ||
          g_strcmp0(method_name, "SecondaryActivate") == 0) {
        trigger = NVE_DM_TRAY_RIGHT_CLICK;
      }
      fn(ctx, octx->tray_id, trigger, (float)x, (float)y);

      g_mutex_lock(&sni->mu);
      sni->in_flight -= 1u;
      if (sni->in_flight == 0u) g_cond_broadcast(&sni->cv);
      g_mutex_unlock(&sni->mu);
    }
  }
  g_dbus_method_invocation_return_value(invocation, NULL);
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
  if (g_strcmp0(property_name, "Category") == 0) {
    result = g_variant_new_string("ApplicationStatus");
  } else if (g_strcmp0(property_name, "Id") == 0) {
    char id_buf[48];
    snprintf(id_buf, sizeof(id_buf), "nve-tray-%u", e->tray_id);
    result = g_variant_new_string(id_buf);
  } else if (g_strcmp0(property_name, "Title") == 0) {
    result = g_variant_new_string(tip);
  } else if (g_strcmp0(property_name, "Status") == 0) {
    result = g_variant_new_string("Active");
  } else if (g_strcmp0(property_name, "ItemIsMenu") == 0) {
    result = g_variant_new_boolean(FALSE);
  } else if (g_strcmp0(property_name, "IconPixmap") == 0) {
    GVariantBuilder b;
    g_variant_builder_init(&b, G_VARIANT_TYPE("a(iiay)"));
    if (e->icon_rgba != NULL && e->icon_rgba_len >= 4u && e->icon_width > 0u &&
        e->icon_height > 0u) {
      uint8_t* argb = (uint8_t*)malloc(e->icon_rgba_len);
      if (argb != NULL) {
        for (size_t i = 0u; i + 3u < e->icon_rgba_len; i += 4u) {
          argb[i + 0u] = e->icon_rgba[i + 3u];
          argb[i + 1u] = e->icon_rgba[i + 0u];
          argb[i + 2u] = e->icon_rgba[i + 1u];
          argb[i + 3u] = e->icon_rgba[i + 2u];
        }
        GVariant* bytes =
            g_variant_new_fixed_array(G_VARIANT_TYPE_BYTE, argb, e->icon_rgba_len, 1u);
        g_variant_builder_add(&b, "(ii@ay)", (gint32)e->icon_width, (gint32)e->icon_height, bytes);
        free(argb);
      }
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
    }
  }
  for (size_t i = 0u; i < sni->tray_count; ++i) {
    free(sni->trays[i].tooltip);
    free(sni->trays[i].icon_rgba);
  }
  sni->tray_count = 0u;
  if (sni->node_info != NULL) {
    g_dbus_node_info_unref(sni->node_info);
    sni->node_info = NULL;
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
  if (sni->node_info == NULL) {
    GError* err = NULL;
    sni->node_info = g_dbus_node_info_new_for_xml(kSniIntrospectionXml, &err);
    if (err != NULL) {
      g_error_free(err);
      return NVE_DM_LINUX_INTERNAL_ERROR;
    }
  }

  char* tip_copy = (char*)malloc(spec->tooltip_len + 1u);
  if (tip_copy == NULL) return NVE_DM_LINUX_INTERNAL_ERROR;
  if (spec->tooltip_len > 0u && spec->tooltip != NULL) {
    memcpy(tip_copy, spec->tooltip, spec->tooltip_len);
  }
  tip_copy[spec->tooltip_len] = '\0';

  uint8_t* rgba_copy = NULL;
  if (spec->icon_rgba_len > 0u && spec->icon_rgba != NULL) {
    rgba_copy = (uint8_t*)malloc(spec->icon_rgba_len);
    if (rgba_copy == NULL) {
      free(tip_copy);
      return NVE_DM_LINUX_INTERNAL_ERROR;
    }
    memcpy(rgba_copy, spec->icon_rgba, spec->icon_rgba_len);
  }

  char obj_path[64];
  uint8_t needs_register = 0u;
  g_mutex_lock(&sni->mu);
  SniTrayEntry* e = sni_find_tray_locked(sni, spec->tray_id);
  if (e == NULL) {
    if (sni->tray_count == sni->tray_cap) {
      size_t ncap = sni->tray_cap == 0u ? 4u : sni->tray_cap * 2u;
      SniTrayEntry* next = (SniTrayEntry*)realloc(sni->trays, ncap * sizeof(SniTrayEntry));
      if (next == NULL) {
        g_mutex_unlock(&sni->mu);
        free(tip_copy);
        free(rgba_copy);
        return NVE_DM_LINUX_INTERNAL_ERROR;
      }
      sni->trays = next;
      sni->tray_cap = ncap;
    }
    e = &sni->trays[sni->tray_count++];
    memset(e, 0, sizeof(*e));
    e->tray_id = spec->tray_id;
    snprintf(e->object_path, sizeof(e->object_path), "/StatusNotifierItem/nve_%u", spec->tray_id);
  } else {
    free(e->tooltip);
    free(e->icon_rgba);
  }
  e->tooltip = tip_copy;
  e->icon_width = spec->icon_width;
  e->icon_height = spec->icon_height;
  e->icon_rgba = rgba_copy;
  e->icon_rgba_len = spec->icon_rgba_len;
  memcpy(obj_path, e->object_path, sizeof(obj_path));
  needs_register = (e->reg_id == 0u) ? 1u : 0u;
  g_mutex_unlock(&sni->mu);

  if (needs_register) {
    static const GDBusInterfaceVTable kVtable = {
        sni_on_method_call,
        sni_on_get_property,
        NULL,
        {NULL},
    };
    SniObjCtx* octx = (SniObjCtx*)malloc(sizeof(SniObjCtx));
    if (octx == NULL) return NVE_DM_LINUX_INTERNAL_ERROR;
    octx->sni = sni_ref(sni);
    octx->tray_id = spec->tray_id;

    GError* err = NULL;
    guint reg_id = g_dbus_connection_register_object(
        sni->dbus_conn,
        obj_path,
        sni->node_info->interfaces[0],
        &kVtable,
        octx,
        sni_free_obj_ctx,
        &err);
    if (err != NULL || reg_id == 0u) {
      if (err != NULL) g_error_free(err);
      sni_free_obj_ctx(octx);
      g_mutex_lock(&sni->mu);
      for (size_t i = 0u; i < sni->tray_count; ++i) {
        if (sni->trays[i].tray_id == spec->tray_id) {
          free(sni->trays[i].tooltip);
          free(sni->trays[i].icon_rgba);
          if (i + 1u < sni->tray_count) {
            memmove(&sni->trays[i], &sni->trays[i + 1u],
                    (sni->tray_count - i - 1u) * sizeof(SniTrayEntry));
          }
          sni->tray_count -= 1u;
          break;
        }
      }
      g_mutex_unlock(&sni->mu);
      return NVE_DM_LINUX_INTERNAL_ERROR;
    }
    g_mutex_lock(&sni->mu);
    SniTrayEntry* live = sni_find_tray_locked(sni, spec->tray_id);
    if (live != NULL) live->reg_id = reg_id;
    g_mutex_unlock(&sni->mu);

    g_dbus_connection_call(
        sni->dbus_conn,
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
  } else {
    (void)g_dbus_connection_emit_signal(
        sni->dbus_conn, NULL, obj_path, "org.kde.StatusNotifierItem", "NewIcon", NULL, NULL);
    (void)g_dbus_connection_emit_signal(
        sni->dbus_conn, NULL, obj_path, "org.kde.StatusNotifierItem", "NewToolTip", NULL, NULL);
    (void)g_dbus_connection_emit_signal(
        sni->dbus_conn, NULL, obj_path, "org.kde.StatusNotifierItem", "NewTitle", NULL, NULL);
  }
  return NVE_DM_LINUX_OK;
}

static int32_t sni_remove_tray_on_ctx(NveDmLinuxSni* sni, uint32_t tray_id) {
  g_mutex_lock(&sni->mu);
  for (size_t i = 0u; i < sni->tray_count; ++i) {
    if (sni->trays[i].tray_id != tray_id) continue;
    if (sni->dbus_conn != NULL && sni->trays[i].reg_id != 0u) {
      g_dbus_connection_unregister_object(sni->dbus_conn, sni->trays[i].reg_id);
    }
    free(sni->trays[i].tooltip);
    free(sni->trays[i].icon_rgba);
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
  g_main_context_push_thread_default(sni->loop_ctx);
  sni_start_watch_on_ctx(sni);

  g_mutex_lock(&sni->mu);
  sni->loop_ready = 1u;
  g_cond_broadcast(&sni->cv);
  g_mutex_unlock(&sni->mu);

  g_main_loop_run(sni->loop);
  sni_stop_on_ctx(sni);
  g_main_context_pop_thread_default(sni->loop_ctx);
  return NULL;
}

typedef struct SniSyncCall {
  NveDmLinuxSni* sni;
  const NveDmLinuxSniTraySpec* set_spec;
  uint32_t remove_id;
  int32_t rc;
  uint8_t done;
  GMutex mu;
  GCond cv;
} SniSyncCall;

static gboolean sni_invoke_sync_cb(gpointer user_data) {
  SniSyncCall* c = (SniSyncCall*)user_data;
  if (c->set_spec != NULL) {
    c->rc = sni_set_tray_on_ctx(c->sni, c->set_spec);
  } else {
    c->rc = sni_remove_tray_on_ctx(c->sni, c->remove_id);
  }
  g_mutex_lock(&c->mu);
  c->done = 1u;
  g_cond_signal(&c->cv);
  g_mutex_unlock(&c->mu);
  return G_SOURCE_REMOVE;
}

static int32_t sni_call_on_loop_thread(
    NveDmLinuxSni* sni,
    const NveDmLinuxSniTraySpec* set_spec,
    uint32_t remove_id) {
  g_mutex_lock(&sni->mu);
  if (!sni->alive || sni->loop_ctx == NULL) {
    g_mutex_unlock(&sni->mu);
    return NVE_DM_LINUX_CANCELLED;
  }
  GMainContext* ctx = g_main_context_ref(sni->loop_ctx);
  g_mutex_unlock(&sni->mu);

  SniSyncCall call;
  memset(&call, 0, sizeof(call));
  call.sni = sni;
  call.set_spec = set_spec;
  call.remove_id = remove_id;
  call.rc = NVE_DM_LINUX_CANCELLED;
  g_mutex_init(&call.mu);
  g_cond_init(&call.cv);

  g_main_context_invoke_full(ctx, G_PRIORITY_DEFAULT, sni_invoke_sync_cb, &call, NULL);

  g_mutex_lock(&call.mu);
  while (!call.done) {
    g_cond_wait(&call.cv, &call.mu);
  }
  g_mutex_unlock(&call.mu);
  g_cond_clear(&call.cv);
  g_mutex_clear(&call.mu);
  g_main_context_unref(ctx);
  return call.rc;
}

NveDmLinuxSni* nve_dm_linux_sni_create(
    uint8_t own_main_loop,
    nve_dm_linux_sni_activated_cb on_activated,
    void* ctx) {
  NveDmLinuxSni* sni = (NveDmLinuxSni*)calloc(1u, sizeof(NveDmLinuxSni));
  if (sni == NULL) return NULL;
  g_mutex_init(&sni->mu);
  g_cond_init(&sni->cv);
  sni->refcount = 1;
  sni->own_main_loop = own_main_loop != 0u ? 1u : 0u;
  sni->alive = 1u;
  sni->on_activated = on_activated;
  sni->cb_ctx = ctx;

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

void nve_dm_linux_sni_start_watch(NveDmLinuxSni* sni) {
  if (sni == NULL || sni->own_main_loop != 0u) return;
  sni_start_watch_on_ctx(sni);
}

void nve_dm_linux_sni_stop(NveDmLinuxSni* sni) {
  if (sni == NULL) return;
  g_mutex_lock(&sni->mu);
  sni->alive = 0u;
  sni->on_activated = NULL;
  sni->cb_ctx = NULL;
  while (sni->in_flight > 0u && sni->cb_thread != g_thread_self()) {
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
    if (join_thread != NULL) g_thread_join(join_thread);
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
      spec->tray_id, spec->tooltip, spec->tooltip_len, spec->icon_width, spec->icon_height,
      spec->icon_rgba, spec->icon_rgba_len, NULL, 0u);
  if (v != NVE_DM_OK) return v;
  if (sni->own_main_loop) {
    return sni_call_on_loop_thread(sni, spec, 0u);
  }
  return sni_set_tray_on_ctx(sni, spec);
}

int32_t nve_dm_linux_sni_remove_tray_icon(NveDmLinuxSni* sni, uint32_t tray_id) {
  if (tray_id == 0u) return NVE_DM_LINUX_INVALID_ARG;
  if (sni == NULL) return NVE_DM_LINUX_INVALID_ARG;
  if (sni->own_main_loop) {
    return sni_call_on_loop_thread(sni, NULL, tray_id);
  }
  return sni_remove_tray_on_ctx(sni, tray_id);
}

#else /* !NVE_DESKTOP_MENU_LINUX_HAS_GIO */

struct NveDmLinuxSni {
  uint8_t dummy;
};

NveDmLinuxSni* nve_dm_linux_sni_create(
    uint8_t own_main_loop,
    nve_dm_linux_sni_activated_cb on_activated,
    void* ctx) {
  (void)own_main_loop;
  (void)on_activated;
  (void)ctx;
  return (NveDmLinuxSni*)calloc(1u, sizeof(NveDmLinuxSni));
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
      spec->tray_id, spec->tooltip, spec->tooltip_len, spec->icon_width, spec->icon_height,
      spec->icon_rgba, spec->icon_rgba_len, NULL, 0u);
  return v != NVE_DM_OK ? v : NVE_DM_LINUX_UNSUPPORTED;
}

int32_t nve_dm_linux_sni_remove_tray_icon(NveDmLinuxSni* sni, uint32_t tray_id) {
  (void)sni;
  return tray_id == 0u ? NVE_DM_LINUX_INVALID_ARG : NVE_DM_LINUX_UNSUPPORTED;
}

#endif /* NVE_DESKTOP_MENU_LINUX_HAS_GIO */
