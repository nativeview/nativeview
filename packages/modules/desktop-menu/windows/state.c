#include "internal.h"

/* --- Owned item / vector utilities --- */

uint8_t* dm_dup_bytes(const uint8_t* src, size_t len) {
  if (src == NULL || len == 0u) return NULL;
  uint8_t* p = (uint8_t*)malloc(len + 1u);
  if (p == NULL) return NULL;
  memcpy(p, src, len);
  p[len] = 0u;
  return p;
}

static void dm_free_item(OwnedItem* it) {
  free(it->label);
  free(it->accelerator);
  it->label = NULL;
  it->accelerator = NULL;
  it->label_len = 0u;
  it->accelerator_len = 0u;
}

void dm_free_item_list(OwnedItemList* list) {
  if (list->items != NULL) {
    for (size_t i = 0u; i < list->count; ++i) {
      dm_free_item(&list->items[i]);
    }
    free(list->items);
  }
  list->items = NULL;
  list->count = 0u;
}

void dm_free_tray_strings(TrayEntry* t) {
  free(t->title);
  free(t->tooltip);
  free(t->accessible_label);
  t->title = NULL;
  t->title_len = 0u;
  t->tooltip = NULL;
  t->tooltip_len = 0u;
  t->accessible_label = NULL;
  t->accessible_label_len = 0u;
}

uint8_t dm_clone_raw_items(const NvDmCItemView* src, size_t count, OwnedItemList* out) {
  out->items = NULL;
  out->count = 0u;
  if (count == 0u) return 1u;
  OwnedItem* arr = (OwnedItem*)calloc(count, sizeof(OwnedItem));
  if (arr == NULL) return 0u;
  uint16_t next_cmd = 1u;
  for (size_t i = 0u; i < count; ++i) {
    arr[i].id = src[i].id;
    arr[i].parent_id = src[i].parent_id;
    arr[i].kind = src[i].kind;
    arr[i].role = src[i].role;
    arr[i].enabled = src[i].enabled != 0u ? 1u : 0u;
    arr[i].checked = src[i].checked != 0u ? 1u : 0u;
    arr[i].radio_group = src[i].radio_group;
    if (src[i].kind != NV_DM_KIND_SEPARATOR && src[i].kind != NV_DM_KIND_SUBMENU) {
      arr[i].cmd_id = next_cmd++;
    }
    if (src[i].label_len > 0u) {
      arr[i].label = dm_dup_bytes(src[i].label, src[i].label_len);
      if (arr[i].label == NULL) {
        out->items = arr;
        out->count = i + 1u;
        dm_free_item_list(out);
        return 0u;
      }
      arr[i].label_len = src[i].label_len;
    }
    if (src[i].accelerator_len > 0u) {
      arr[i].accelerator = dm_dup_bytes(src[i].accelerator, src[i].accelerator_len);
      if (arr[i].accelerator == NULL) {
        out->items = arr;
        out->count = i + 1u;
        dm_free_item_list(out);
        return 0u;
      }
      arr[i].accelerator_len = src[i].accelerator_len;
    }
  }
  out->items = arr;
  out->count = count;
  return 1u;
}

#ifdef _WIN32
uint8_t dm_clone_owned_items(const OwnedItemList* src, OwnedItemList* out) {
  out->items = NULL;
  out->count = 0u;
  if (src->count == 0u) return 1u;
  OwnedItem* arr = (OwnedItem*)calloc(src->count, sizeof(OwnedItem));
  if (arr == NULL) return 0u;
  for (size_t i = 0u; i < src->count; ++i) {
    arr[i] = src->items[i];
    arr[i].label = NULL;
    arr[i].accelerator = NULL;
    arr[i].sub_parent = NULL;
    arr[i].sub_position = 0u;
    if (src->items[i].label_len > 0u) {
      arr[i].label = dm_dup_bytes(src->items[i].label, src->items[i].label_len);
      if (arr[i].label == NULL) {
        out->items = arr;
        out->count = i + 1u;
        dm_free_item_list(out);
        return 0u;
      }
    }
    if (src->items[i].accelerator_len > 0u) {
      arr[i].accelerator = dm_dup_bytes(src->items[i].accelerator, src->items[i].accelerator_len);
      if (arr[i].accelerator == NULL) {
        out->items = arr;
        out->count = i + 1u;
        dm_free_item_list(out);
        return 0u;
      }
    }
  }
  out->items = arr;
  out->count = src->count;
  return 1u;
}
#endif

NvDmCItemView dm_item_view(const OwnedItem* it) {
  NvDmCItemView v;
  v.id = it->id;
  v.parent_id = it->parent_id;
  v.kind = it->kind;
  v.role = it->role;
  v.enabled = it->enabled;
  v.checked = it->checked;
  v.radio_group = it->radio_group;
  v.label = it->label;
  v.label_len = it->label_len;
  v.accelerator = it->accelerator;
  v.accelerator_len = it->accelerator_len;
  return v;
}

void dm_build_accels(const OwnedItemList* list, NvDmWinAccel** out_arr, size_t* out_count) {
  *out_arr = NULL;
  *out_count = 0u;
  if (list->count == 0u) return;
  NvDmWinAccel* arr = (NvDmWinAccel*)malloc(list->count * sizeof(NvDmWinAccel));
  if (arr == NULL) return;
  size_t n = 0u;
  for (size_t i = 0u; i < list->count; ++i) {
    const OwnedItem* it = &list->items[i];
    if (it->cmd_id == 0u || it->accelerator_len == 0u) continue;
    NvDmCParsedAccel parsed;
    if (!nv_dm_c_parse_accelerator(it->accelerator, it->accelerator_len, &parsed)) continue;
    uint16_t vk = nv_dm_c_accel_win_vk(&parsed);
    if (vk == 0u) continue;
    uint8_t flags = NV_WIN_VIRT_KEY;
    if (parsed.ctrl || parsed.cmd_or_ctrl) flags |= NV_WIN_VIRT_CONTROL;
    if (parsed.shift) flags |= NV_WIN_VIRT_SHIFT;
    if (parsed.alt) flags |= NV_WIN_VIRT_ALT;
    arr[n].virt_flags = flags;
    arr[n].vk_code = vk;
    arr[n].cmd_id = it->cmd_id;
    n += 1u;
  }
  if (n == 0u) {
    free(arr);
    return;
  }
  *out_arr = arr;
  *out_count = n;
}

WindowEntry* dm_find_window_locked(const NvDmWinHost* h, uint32_t sid) {
  return (WindowEntry*)nv_dm_c_find_u32_entry(
      h->windows, h->window_count, sizeof(WindowEntry), offsetof(WindowEntry, surface_id), sid);
}

WindowEntry* dm_get_or_add_window_locked(NvDmWinHost* h, uint32_t sid) {
  WindowEntry* e = dm_find_window_locked(h, sid);
  if (e != NULL) return e;
  if (h->window_count == h->window_cap) {
    size_t ncap = h->window_cap == 0u ? 4u : h->window_cap * 2u;
    WindowEntry* next = (WindowEntry*)realloc(h->windows, ncap * sizeof(WindowEntry));
    if (next == NULL) return NULL;
    h->windows = next;
    h->window_cap = ncap;
  }
  e = &h->windows[h->window_count++];
  memset(e, 0, sizeof(*e));
  e->surface_id = sid;
  return e;
}

TrayEntry* dm_find_tray_locked(const NvDmWinHost* h, uint32_t tid) {
  return (TrayEntry*)nv_dm_c_find_u32_entry(
      h->trays, h->tray_count, sizeof(TrayEntry), offsetof(TrayEntry, tray_id), tid);
}

TrayEntry* dm_find_tray_by_os_uid_locked(const NvDmWinHost* h, uint16_t os_uid) {
  if (os_uid == 0u) return NULL;
  for (size_t i = 0u; i < h->tray_count; ++i) {
    if (h->trays[i].os_uid == os_uid) return &h->trays[i];
  }
  return NULL;
}

uint16_t dm_alloc_os_uid_locked(NvDmWinHost* h) {
  uint32_t cand = h->next_os_uid != 0u ? (uint32_t)h->next_os_uid : 1u;
  for (uint32_t attempts = 0u; attempts < 65535u; ++attempts) {
    uint16_t uid = (uint16_t)cand;
    cand = (cand >= 65535u) ? 1u : (cand + 1u);
    if (dm_find_tray_by_os_uid_locked(h, uid) == NULL) {
      h->next_os_uid = (uint16_t)cand;
      return uid;
    }
  }
  return 0u;
}

#ifndef _WIN32
TrayEntry* dm_get_or_add_tray_locked(NvDmWinHost* h, uint32_t tid) {
  TrayEntry* e = dm_find_tray_locked(h, tid);
  if (e != NULL) return e;
  uint16_t os_uid = dm_alloc_os_uid_locked(h);
  if (os_uid == 0u) return NULL;
  if (h->tray_count == h->tray_cap) {
    size_t ncap = h->tray_cap == 0u ? 4u : h->tray_cap * 2u;
    TrayEntry* next = (TrayEntry*)realloc(h->trays, ncap * sizeof(TrayEntry));
    if (next == NULL) return NULL;
    h->trays = next;
    h->tray_cap = ncap;
  }
  e = &h->trays[h->tray_count++];
  memset(e, 0, sizeof(*e));
  e->tray_id = tid;
  e->os_uid = os_uid;
  e->visible = 1u;
  return e;
}
#endif

uint8_t dm_push_pending_ctx_locked(NvDmWinHost* h, const NvDmWinContextMenuReq* req) {
  if (h->pending_ctx_count == h->pending_ctx_cap) {
    size_t ncap = h->pending_ctx_cap == 0u ? 4u : h->pending_ctx_cap * 2u;
    PendingCtxEntry* next =
        (PendingCtxEntry*)realloc(h->pending_ctx, ncap * sizeof(PendingCtxEntry));
    if (next == NULL) return 0u;
    h->pending_ctx = next;
    h->pending_ctx_cap = ncap;
  }
  PendingCtxEntry* e = &h->pending_ctx[h->pending_ctx_count];
  memset(e, 0, sizeof(*e));
  e->request_id = req->request_id;
  e->target_surface_id = req->target_surface_id;
  e->surface_id = req->surface_id;
  e->reload_gen = req->reload_gen;
  e->x = req->x;
  e->y = req->y;
  if (!dm_clone_raw_items(req->items, req->item_count, &e->items)) return 0u;
  h->pending_ctx_count += 1u;
  return 1u;
}

uint8_t dm_take_pending_ctx_locked(
    NvDmWinHost* h,
    uint8_t match_id,
    uint64_t request_id,
    PendingCtxEntry* out) {
  for (size_t i = 0u; i < h->pending_ctx_count; ++i) {
    if (!match_id || h->pending_ctx[i].request_id == request_id) {
      *out = h->pending_ctx[i];
      if (i + 1u < h->pending_ctx_count) {
        memmove(&h->pending_ctx[i], &h->pending_ctx[i + 1u],
                (h->pending_ctx_count - i - 1u) * sizeof(PendingCtxEntry));
      }
      h->pending_ctx_count -= 1u;
      return 1u;
    }
  }
  return 0u;
}

void dm_free_pending_ctx(PendingCtxEntry* e) {
  dm_free_item_list(&e->items);
}

void dm_apply_patch_to_owned(OwnedItem* it, const NvDmWinPatch* patch) {
  if (patch->has_label != 0u) {
    free(it->label);
    it->label = dm_dup_bytes(patch->label, patch->label_len);
    it->label_len = it->label != NULL ? patch->label_len : 0u;
  }
  if (patch->has_enabled != 0u) it->enabled = patch->enabled != 0u ? 1u : 0u;
  if (patch->has_checked != 0u) it->checked = patch->checked != 0u ? 1u : 0u;
}

uint8_t dm_toggle_item_list(
    OwnedItemList* list,
    uint32_t item_id,
#ifdef _WIN32
    HMENU hmenu
#else
    void* hmenu
#endif
) {
#ifndef _WIN32
  (void)hmenu;
#endif
  for (size_t i = 0u; i < list->count; ++i) {
    OwnedItem* it = &list->items[i];
    if (it->id != item_id) continue;
    if (it->kind == NV_DM_KIND_CHECKBOX) {
      it->checked = it->checked ? 0u : 1u;
#ifdef _WIN32
      if (hmenu != NULL && it->cmd_id != 0u) {
        (void)CheckMenuItem(hmenu, it->cmd_id,
                            MF_BYCOMMAND | (it->checked ? MF_CHECKED : MF_UNCHECKED));
      }
#endif
    } else if (it->kind == NV_DM_KIND_RADIO) {
      uint32_t parent_id = it->parent_id;
      uint16_t group = it->radio_group;
      for (size_t j = 0u; j < list->count; ++j) {
        OwnedItem* sib = &list->items[j];
        if (sib->kind == NV_DM_KIND_RADIO && sib->parent_id == parent_id &&
            (group == 0u ? sib->id == item_id : sib->radio_group == group)) {
          sib->checked = (sib->id == item_id) ? 1u : 0u;
#ifdef _WIN32
          if (hmenu != NULL && sib->cmd_id != 0u) {
            (void)CheckMenuItem(hmenu, sib->cmd_id,
                                MF_BYCOMMAND | (sib->checked ? MF_CHECKED : MF_UNCHECKED));
          }
#endif
        }
      }
    }
    return 1u;
  }
  return 0u;
}
