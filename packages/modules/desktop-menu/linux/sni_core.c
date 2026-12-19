#include "sni_internal.h"

_Static_assert(sizeof(NvDmLinuxSniTrayAnchorRect) == sizeof(NvDmCTrayAnchorRect),
               "NvDmLinuxSniTrayAnchorRect must match NvDmCTrayAnchorRect");
_Static_assert(sizeof(NvDmLinuxSniTrayFrame) == sizeof(NvDmCTrayFrameView),
               "NvDmLinuxSniTrayFrame must match NvDmCTrayFrameView");
_Static_assert(sizeof(NvDmLinuxSniItem) == sizeof(NvDmCItemView),
               "NvDmLinuxSniItem must match NvDmCItemView");
_Static_assert(sizeof(NvDmLinuxSniTrayPatch) == sizeof(NvDmCTrayPatchView),
               "NvDmLinuxSniTrayPatch must match NvDmCTrayPatchView");

#ifdef NV_DESKTOP_MENU_LINUX_HAS_GIO

uint8_t nv_dm_sni_is_wayland_session(void) {
  const char* wd = getenv("WAYLAND_DISPLAY");
  if (wd != NULL && wd[0] != '\0') return 1u;
  const char* st = getenv("XDG_SESSION_TYPE");
  return (st != NULL && strcmp(st, "wayland") == 0) ? 1u : 0u;
}

char* nv_dm_sni_dup_cstr(const uint8_t* ptr, size_t len) {
  char* out = (char*)malloc(len + 1u);
  if (out == NULL) return NULL;
  if (len > 0u && ptr != NULL) memcpy(out, ptr, len);
  out[len] = '\0';
  return out;
}

void nv_dm_sni_free_frames(SniTrayEntry* e) {
  for (size_t i = 0u; i < e->frame_count; ++i) {
    free(e->frames[i].rgba);
    e->frames[i].rgba = NULL;
    e->frames[i].rgba_len = 0u;
  }
  e->frame_count = 0u;
}

void nv_dm_sni_free_tray_payload(SniTrayEntry* e) {
  free(e->title);
  free(e->tooltip);
  free(e->accessible_label);
  e->title = NULL;
  e->tooltip = NULL;
  e->accessible_label = NULL;
  nv_dm_sni_free_frames(e);
  nv_dm_sni_free_menu_items(e->menu_items, e->menu_item_count);
  e->menu_items = NULL;
  e->menu_item_count = 0u;
}

NvDmLinuxSni* nv_dm_sni_ref(NvDmLinuxSni* sni) {
  if (sni != NULL) g_atomic_int_inc(&sni->refcount);
  return sni;
}

uint64_t nv_dm_sni_current_tid(void) {
  return (uint64_t)(uintptr_t)g_thread_self();
}

void nv_dm_sni_unref(NvDmLinuxSni* sni) {
  if (sni == NULL) return;
  if (!g_atomic_int_dec_and_test(&sni->refcount)) return;
  for (size_t i = 0u; i < sni->tray_count; ++i) {
    nv_dm_sni_free_tray_payload(&sni->trays[i]);
  }
  free(sni->trays);
  nv_dm_c_cb_tracker_destroy(&sni->cb_tracker);
  g_cond_clear(&sni->cv);
  g_mutex_clear(&sni->mu);
  free(sni);
}

SniTrayEntry* nv_dm_sni_find_tray_locked(const NvDmLinuxSni* sni, uint32_t tray_id) {
  return (SniTrayEntry*)nv_dm_c_find_u32_entry(
      sni->trays, sni->tray_count, sizeof(SniTrayEntry), offsetof(SniTrayEntry, tray_id), tray_id);
}

static void sni_emit_availability(NvDmLinuxSni* sni, uint8_t available) {
  uint64_t tid = nv_dm_sni_current_tid();
  g_mutex_lock(&sni->mu);
  nv_dm_linux_sni_availability_cb fn =
      sni->alive ? sni->callbacks.on_availability_changed : NULL;
  void* ctx = sni->callbacks.ctx;
  if (fn != NULL) {
    nv_dm_c_cb_enter(&sni->cb_tracker, tid);
  }
  g_mutex_unlock(&sni->mu);
  if (fn != NULL) {
    fn(ctx, available);
    g_mutex_lock(&sni->mu);
    nv_dm_c_cb_leave(&sni->cb_tracker, tid);
    g_cond_broadcast(&sni->cv);
    g_mutex_unlock(&sni->mu);
  }
}

void nv_dm_sni_register_with_watcher(GDBusConnection* conn, const char* obj_path) {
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
  NvDmLinuxSni* sni = (NvDmLinuxSni*)user_data;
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
      nv_dm_sni_register_with_watcher(c, paths[i]);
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
  NvDmLinuxSni* sni = (NvDmLinuxSni*)user_data;
  if (sni == NULL) return;
  g_atomic_int_set(&sni->watcher_present, 0);
  sni_emit_availability(sni, 0u);
}

void nv_dm_sni_free_obj_ctx(gpointer p) {
  SniObjCtx* octx = (SniObjCtx*)p;
  if (octx != NULL) {
    nv_dm_sni_unref(octx->sni);
    free(octx);
  }
}

static void sni_unref_gpointer(gpointer p) {
  nv_dm_sni_unref((NvDmLinuxSni*)p);
}

void nv_dm_sni_start_watch_on_ctx(NvDmLinuxSni* sni) {
  if (sni->watch_id != 0u) return;
  sni->watch_id = g_bus_watch_name(
      G_BUS_TYPE_SESSION,
      "org.kde.StatusNotifierWatcher",
      G_BUS_NAME_WATCHER_FLAGS_NONE,
      sni_on_watcher_appeared,
      sni_on_watcher_vanished,
      nv_dm_sni_ref(sni),
      sni_unref_gpointer);
}

static void sni_stop_on_ctx(NvDmLinuxSni* sni) {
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
    nv_dm_sni_free_tray_payload(&sni->trays[i]);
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

static gpointer sni_loop_thread_main(gpointer user_data) {
  NvDmLinuxSni* sni = (NvDmLinuxSni*)user_data;
  g_mutex_lock(&sni->mu);
  GMainContext* ctx = sni->loop_ctx != NULL ? g_main_context_ref(sni->loop_ctx) : NULL;
  GMainLoop* loop = sni->loop != NULL ? g_main_loop_ref(sni->loop) : NULL;
  uint8_t alive = sni->alive;
  g_mutex_unlock(&sni->mu);

  if (ctx != NULL) {
    g_main_context_push_thread_default(ctx);
    if (alive) {
      nv_dm_sni_start_watch_on_ctx(sni);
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
  NvDmLinuxSni* sni;
  SniCallOp op;
  const NvDmLinuxSniTraySpec* set_spec;
  const NvDmLinuxSniTrayPatch* tray_patch;
  const NvDmLinuxSniItemPatch* item_patch;
  uint32_t remove_id;
  int32_t rc;
  uint8_t done;
  GMutex mu;
  GCond cv;
} SniSyncCall;

static int32_t sni_dispatch_sync_op(NvDmLinuxSni* sni, const SniSyncCall* c) {
  switch (c->op) {
    case SNI_OP_SET_TRAY:
      return nv_dm_sni_set_tray_on_ctx(sni, c->set_spec);
    case SNI_OP_UPDATE_TRAY:
      return nv_dm_sni_update_tray_on_ctx(sni, c->tray_patch);
    case SNI_OP_UPDATE_ITEM:
      return nv_dm_sni_update_menu_item_on_ctx(sni, c->item_patch);
    case SNI_OP_REMOVE_TRAY:
      return nv_dm_sni_remove_tray_on_ctx(sni, c->remove_id);
  }
  return NV_DM_LINUX_INTERNAL_ERROR;
}

static gboolean sni_invoke_sync_cb(gpointer user_data) {
  SniSyncCall* c = (SniSyncCall*)user_data;
  g_mutex_lock(&c->sni->mu);
  uint8_t alive = c->sni->alive;
  g_mutex_unlock(&c->sni->mu);
  if (alive) {
    c->rc = sni_dispatch_sync_op(c->sni, c);
  } else {
    c->rc = NV_DM_LINUX_CANCELLED;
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

static int32_t sni_call_on_loop_thread(NvDmLinuxSni* sni, SniSyncCall* call) {
  call->sni = sni;
  call->rc = NV_DM_LINUX_CANCELLED;
  call->done = 0u;
  g_mutex_init(&call->mu);
  g_cond_init(&call->cv);

  g_mutex_lock(&sni->mu);
  if (!sni->alive || sni->loop_ctx == NULL) {
    g_mutex_unlock(&sni->mu);
    g_cond_clear(&call->cv);
    g_mutex_clear(&call->mu);
    return NV_DM_LINUX_CANCELLED;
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

NvDmLinuxSni* nv_dm_linux_sni_create(uint8_t own_main_loop, NvDmLinuxSniCallbacks callbacks) {
  NvDmLinuxSni* sni = (NvDmLinuxSni*)calloc(1u, sizeof(NvDmLinuxSni));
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
    sni->loop_thread = g_thread_new("nv-sni-tray", sni_loop_thread_main, sni);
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

void nv_dm_linux_sni_set_callbacks(NvDmLinuxSni* sni, NvDmLinuxSniCallbacks callbacks) {
  if (sni == NULL) return;
  uint8_t alive = 0u;
  g_mutex_lock(&sni->mu);
  if (sni->alive) {
    sni->callbacks = callbacks;
    alive = 1u;
  }
  g_mutex_unlock(&sni->mu);
  if (alive) {
    sni_emit_availability(sni, nv_dm_linux_sni_watcher_present(sni));
  }
}

void nv_dm_linux_sni_start_watch(NvDmLinuxSni* sni) {
  if (sni == NULL || sni->own_main_loop != 0u) return;
  nv_dm_sni_start_watch_on_ctx(sni);
}

void nv_dm_linux_sni_stop(NvDmLinuxSni* sni) {
  if (sni == NULL) return;
  uint64_t self_tid = nv_dm_sni_current_tid();
  g_mutex_lock(&sni->mu);
  sni->alive = 0u;
  memset(&sni->callbacks, 0, sizeof(sni->callbacks));
  while (sni->cb_tracker.in_flight > nv_dm_c_cb_self_depth(&sni->cb_tracker, self_tid)) {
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

void nv_dm_linux_sni_destroy(NvDmLinuxSni* sni) {
  if (sni == NULL) return;
  nv_dm_linux_sni_stop(sni);
  nv_dm_sni_unref(sni);
}

uint8_t nv_dm_linux_sni_watcher_present(const NvDmLinuxSni* sni) {
  if (sni == NULL) return 0u;
  return g_atomic_int_get(&((NvDmLinuxSni*)sni)->watcher_present) != 0 ? 1u : 0u;
}

int32_t nv_dm_linux_sni_set_tray_icon(NvDmLinuxSni* sni, const NvDmLinuxSniTraySpec* spec) {
  if (sni == NULL || spec == NULL) return NV_DM_LINUX_INVALID_ARG;
  int32_t v = nv_dm_c_validate_tray_spec(
      spec->tray_id, spec->title, spec->title_len, spec->tooltip, spec->tooltip_len,
      spec->accessible_label, spec->accessible_label_len,
      (const NvDmCTrayFrameView*)spec->frames, spec->frame_count,
      (const NvDmCItemView*)spec->menu_items, spec->menu_item_count);
  if (v != NV_DM_OK) return v;
  if (sni->own_main_loop) {
    SniSyncCall call;
    memset(&call, 0, sizeof(call));
    call.op = SNI_OP_SET_TRAY;
    call.set_spec = spec;
    return sni_call_on_loop_thread(sni, &call);
  }
  return nv_dm_sni_set_tray_on_ctx(sni, spec);
}

int32_t nv_dm_linux_sni_update_tray_icon(
    NvDmLinuxSni* sni,
    const NvDmLinuxSniTrayPatch* patch) {
  if (sni == NULL || patch == NULL) return NV_DM_LINUX_INVALID_ARG;
  int32_t v = nv_dm_c_validate_tray_patch((const NvDmCTrayPatchView*)patch);
  if (v != NV_DM_OK) return v;
  if (sni->own_main_loop) {
    SniSyncCall call;
    memset(&call, 0, sizeof(call));
    call.op = SNI_OP_UPDATE_TRAY;
    call.tray_patch = patch;
    return sni_call_on_loop_thread(sni, &call);
  }
  return nv_dm_sni_update_tray_on_ctx(sni, patch);
}

int32_t nv_dm_linux_sni_update_menu_item(
    NvDmLinuxSni* sni,
    const NvDmLinuxSniItemPatch* patch) {
  if (sni == NULL || patch == NULL) return NV_DM_LINUX_INVALID_ARG;
  int32_t v =
      nv_dm_c_validate_patch(patch->item_id, patch->has_label, patch->label, patch->label_len);
  if (v != NV_DM_OK) return v;
  if (sni->own_main_loop) {
    SniSyncCall call;
    memset(&call, 0, sizeof(call));
    call.op = SNI_OP_UPDATE_ITEM;
    call.item_patch = patch;
    return sni_call_on_loop_thread(sni, &call);
  }
  return nv_dm_sni_update_menu_item_on_ctx(sni, patch);
}

int32_t nv_dm_linux_sni_remove_tray_icon(NvDmLinuxSni* sni, uint32_t tray_id) {
  if (tray_id == 0u || sni == NULL) return NV_DM_LINUX_INVALID_ARG;
  if (sni->own_main_loop) {
    SniSyncCall call;
    memset(&call, 0, sizeof(call));
    call.op = SNI_OP_REMOVE_TRAY;
    call.remove_id = tray_id;
    return sni_call_on_loop_thread(sni, &call);
  }
  return nv_dm_sni_remove_tray_on_ctx(sni, tray_id);
}

int32_t nv_dm_linux_sni_get_tray_anchor_rect(
    const NvDmLinuxSni* sni,
    uint32_t tray_id,
    NvDmLinuxSniTrayAnchorRect* out_rect) {
  if (tray_id == 0u || sni == NULL || out_rect == NULL) return NV_DM_LINUX_INVALID_ARG;
  memset(out_rect, 0, sizeof(*out_rect));
  uint8_t found = 0u;
  uint8_t visible = 0u;
  uint8_t has_pos = 0u;
  float lx = 0.0f;
  float ly = 0.0f;
  g_mutex_lock(&((NvDmLinuxSni*)sni)->mu);
  SniTrayEntry* e = nv_dm_sni_find_tray_locked(sni, tray_id);
  if (e != NULL) {
    found = 1u;
    visible = e->visible;
    has_pos = e->has_last_pos;
    lx = e->last_x;
    ly = e->last_y;
  }
  g_mutex_unlock(&((NvDmLinuxSni*)sni)->mu);
  if (!found) return NV_DM_LINUX_NOT_FOUND;
  if (!visible || !has_pos || nv_dm_sni_is_wayland_session()) return NV_DM_LINUX_OK_NONE;
  out_rect->x = lx;
  out_rect->y = ly;
  out_rect->width = 1.0f;
  out_rect->height = 1.0f;
  out_rect->scale_factor = 1.0f;
  out_rect->bar_edge = NV_DM_BAR_EDGE_UNKNOWN;
  out_rect->is_exact = 0u;
  return NV_DM_LINUX_OK;
}

#else /* !NV_DESKTOP_MENU_LINUX_HAS_GIO */

struct NvDmLinuxSni {
  uint8_t dummy;
};

NvDmLinuxSni* nv_dm_linux_sni_create(uint8_t own_main_loop, NvDmLinuxSniCallbacks callbacks) {
  (void)own_main_loop;
  (void)callbacks;
  return (NvDmLinuxSni*)calloc(1u, sizeof(NvDmLinuxSni));
}

void nv_dm_linux_sni_set_callbacks(NvDmLinuxSni* sni, NvDmLinuxSniCallbacks callbacks) {
  (void)sni;
  (void)callbacks;
}

void nv_dm_linux_sni_start_watch(NvDmLinuxSni* sni) {
  (void)sni;
}

void nv_dm_linux_sni_stop(NvDmLinuxSni* sni) {
  (void)sni;
}

void nv_dm_linux_sni_destroy(NvDmLinuxSni* sni) {
  free(sni);
}

uint8_t nv_dm_linux_sni_watcher_present(const NvDmLinuxSni* sni) {
  (void)sni;
  return 0u;
}

int32_t nv_dm_linux_sni_set_tray_icon(NvDmLinuxSni* sni, const NvDmLinuxSniTraySpec* spec) {
  (void)sni;
  if (spec == NULL) return NV_DM_LINUX_INVALID_ARG;
  int32_t v = nv_dm_c_validate_tray_spec(
      spec->tray_id, spec->title, spec->title_len, spec->tooltip, spec->tooltip_len,
      spec->accessible_label, spec->accessible_label_len,
      (const NvDmCTrayFrameView*)spec->frames, spec->frame_count,
      (const NvDmCItemView*)spec->menu_items, spec->menu_item_count);
  return v != NV_DM_OK ? v : NV_DM_LINUX_UNSUPPORTED;
}

int32_t nv_dm_linux_sni_update_tray_icon(
    NvDmLinuxSni* sni,
    const NvDmLinuxSniTrayPatch* patch) {
  (void)sni;
  if (patch == NULL) return NV_DM_LINUX_INVALID_ARG;
  int32_t v = nv_dm_c_validate_tray_patch((const NvDmCTrayPatchView*)patch);
  return v != NV_DM_OK ? v : NV_DM_LINUX_UNSUPPORTED;
}

int32_t nv_dm_linux_sni_update_menu_item(
    NvDmLinuxSni* sni,
    const NvDmLinuxSniItemPatch* patch) {
  (void)sni;
  if (patch == NULL) return NV_DM_LINUX_INVALID_ARG;
  int32_t v =
      nv_dm_c_validate_patch(patch->item_id, patch->has_label, patch->label, patch->label_len);
  return v != NV_DM_OK ? v : NV_DM_LINUX_UNSUPPORTED;
}

int32_t nv_dm_linux_sni_remove_tray_icon(NvDmLinuxSni* sni, uint32_t tray_id) {
  (void)sni;
  return tray_id == 0u ? NV_DM_LINUX_INVALID_ARG : NV_DM_LINUX_UNSUPPORTED;
}

int32_t nv_dm_linux_sni_get_tray_anchor_rect(
    const NvDmLinuxSni* sni,
    uint32_t tray_id,
    NvDmLinuxSniTrayAnchorRect* out_rect) {
  (void)sni;
  if (tray_id == 0u || out_rect == NULL) return NV_DM_LINUX_INVALID_ARG;
  return NV_DM_LINUX_UNSUPPORTED;
}

#endif /* NV_DESKTOP_MENU_LINUX_HAS_GIO */

void nv_desktop_menu_linux_autoregister_anchor(void) {}
