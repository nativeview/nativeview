#if defined(_WIN32)

#include "balloon.h"

#ifndef _WIN32_IE
#define _WIN32_IE 0x0600
#endif
#include <shellapi.h>

#include <stdlib.h>
#include <string.h>

void nv_balloon_init(NvBalloon* b, nv_notifications_win_event_cb on_event, void* ctx) {
  memset(b, 0, sizeof(*b));
  InitializeCriticalSection(&b->icon_cs);
  InitializeCriticalSection(&b->cs);
  b->on_event = on_event;
  b->ctx = ctx;
}

void nv_balloon_deinit(NvBalloon* b) {
  DeleteCriticalSection(&b->cs);
  DeleteCriticalSection(&b->icon_cs);
}

static size_t utf8_trunc_len(const uint8_t* bytes, size_t len, size_t max_bytes) {
  if (len <= max_bytes) return len;
  size_t n = max_bytes;
  while (n > 0u && (bytes[n] & 0xC0u) == 0x80u) n -= 1u;
  return n;
}

/* UTF-8 -> UTF-16 into a fixed `NOTIFYICONDATAW` field, never splitting a surrogate pair. */
static void copy_utf8_to_wide(const uint8_t* src, size_t src_len, wchar_t* dst, size_t dst_cap) {
  dst[0] = L'\0';
  if (src == NULL || src_len == 0u || dst_cap <= 1u || src_len > 0x7FFFFFFFu) return;
  int needed = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char*)src, (int)src_len,
                                   NULL, 0);
  if (needed <= 0) return;
  wchar_t* tmp = (wchar_t*)malloc(((size_t)needed + 1u) * sizeof(wchar_t));
  if (tmp == NULL) return;
  int written = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char*)src,
                                    (int)src_len, tmp, needed);
  if (written > 0) {
    size_t copy_len = (size_t)written < dst_cap - 1u ? (size_t)written : dst_cap - 1u;
    if (copy_len < (size_t)written && copy_len > 0u && tmp[copy_len - 1u] >= 0xD800u &&
        tmp[copy_len - 1u] <= 0xDBFFu) {
      copy_len -= 1u;
    }
    memcpy(dst, tmp, copy_len * sizeof(wchar_t));
    dst[copy_len] = L'\0';
  }
  free(tmp);
}

static void delete_icon(HWND hwnd, uint16_t uid) {
  if (hwnd == NULL || uid == 0u) return;
  NOTIFYICONDATAW nid;
  memset(&nid, 0, sizeof(nid));
  nid.cbSize = sizeof(nid);
  nid.hWnd = hwnd;
  nid.uID = (UINT)uid;
  (void)Shell_NotifyIconW(NIM_DELETE, &nid);
}

void nv_balloon_shutdown(NvBalloon* b) {
  EnterCriticalSection(&b->icon_cs);
  EnterCriticalSection(&b->cs);
  b->on_event = NULL;
  b->ctx = NULL;
  b->stopping = 1;
  HWND hwnd = b->hwnd;
  uint16_t old_uid = b->active_uid;
  b->active_uid = 0u;
  for (size_t i = 0u; i < (size_t)NV_MAX_NOTIFICATION_PENDING_EVENTS; ++i) {
    b->slots[i].active = 0u;
  }
  LeaveCriticalSection(&b->cs);
  delete_icon(hwnd, old_uid);
  LeaveCriticalSection(&b->icon_cs);
}

void nv_balloon_on_notify(NvBalloon* b, LPARAM lparam) {
  UINT ev = LOWORD((DWORD)lparam);
  uint16_t ev_uid = (uint16_t)HIWORD((DWORD)lparam);
  uint8_t kind = 0u;
  if (ev == NIN_BALLOONUSERCLICK) {
    kind = NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED;
  } else if (ev == NIN_BALLOONTIMEOUT) {
    kind = NV_HYBRID_NOTIFICATION_EVENT_KIND_DISMISSED;
  } else {
    return;
  }
  char id_copy[NV_MAX_NOTIFICATION_ID_BYTES + 1u];
  size_t id_len = 0u;
  EnterCriticalSection(&b->cs);
  nv_notifications_win_event_cb cb = b->on_event;
  void* ctx = b->ctx;
  uint16_t match_uid = (uint16_t)(ev_uid != 0u ? ev_uid : b->active_uid);
  if (match_uid != 0u && match_uid == b->active_uid) {
    for (size_t i = 0u; i < (size_t)NV_MAX_NOTIFICATION_PENDING_EVENTS; ++i) {
      if (b->slots[i].active && b->slots[i].uid == match_uid) {
        id_len = b->slots[i].id_len;
        memcpy(id_copy, b->slots[i].id, id_len);
        b->slots[i].active = 0u;
        b->active_uid = 0u;
        break;
      }
    }
  }
  LeaveCriticalSection(&b->cs);
  if (cb != NULL && id_len > 0u) {
    NvNotificationsWinEvent event;
    memset(&event, 0, sizeof(event));
    event.kind = kind;
    event.id.ptr = (const uint8_t*)id_copy;
    event.id.len = id_len;
    event.action_index = NV_NOTIFICATIONS_WIN_NO_ACTION_INDEX;
    event.foreground = (uint8_t)(kind == NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED);
    cb(ctx, &event);
  }
}

int32_t nv_balloon_show(NvBalloon* b, const NvNotificationsWinShowRequest* req) {
  if (req->trigger.kind != NV_HYBRID_NOTIFICATION_TRIGGER_KIND_IMMEDIATE) {
    return NV_MOD_UNSUPPORTED;
  }
  uint8_t title_buf[NV_MAX_NOTIFICATION_TITLE_BYTES];
  uint8_t body_buf[NV_MAX_NOTIFICATION_SUBTITLE_BYTES + 1u + NV_MAX_NOTIFICATION_BODY_BYTES];
  size_t title_len = 0u, sub_len = 0u, body_len = 0u;
  if (!nv_notif_sanitize_single_line(req->title.ptr, req->title.len, title_buf,
                                     sizeof(title_buf), &title_len) ||
      !nv_notif_sanitize_single_line(req->subtitle.ptr, req->subtitle.len, body_buf,
                                     NV_MAX_NOTIFICATION_SUBTITLE_BYTES, &sub_len)) {
    return NV_MOD_INVALID_ARG;
  }
  if (!nv_notif_has_visible_content(body_buf, sub_len)) sub_len = 0u;
  /* Balloons have no subtitle slot: prefix it as the first body line. */
  size_t body_off = sub_len > 0u && req->body.len > 0u ? sub_len + 1u : sub_len;
  if (!nv_notif_sanitize_body(req->body.ptr, req->body.len, body_buf + body_off,
                              NV_MAX_NOTIFICATION_BODY_BYTES, &body_len)) {
    return NV_MOD_INVALID_ARG;
  }
  if (body_off > sub_len) body_buf[sub_len] = '\n';
  body_len += body_off;

  NOTIFYICONDATAW nid;
  memset(&nid, 0, sizeof(nid));
  nid.cbSize = sizeof(nid);
  nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_INFO;
  nid.uCallbackMessage = NV_BALLOON_NOTIFY_MSG;
  nid.hIcon = LoadIconW(NULL, MAKEINTRESOURCEW(32512));
  memcpy(nid.szTip, L"NativeView", sizeof(L"NativeView"));
  copy_utf8_to_wide(title_buf, title_len, nid.szInfoTitle,
                    sizeof(nid.szInfoTitle) / sizeof(nid.szInfoTitle[0]));
  copy_utf8_to_wide(body_buf, body_len, nid.szInfo, sizeof(nid.szInfo) / sizeof(nid.szInfo[0]));
  /* `Shell_NotifyIconW` ignores `NIF_INFO` when `szInfo` is empty. */
  if (nid.szInfo[0] == L'\0') {
    nid.szInfo[0] = L' ';
    nid.szInfo[1] = L'\0';
  }
  DWORD info_flags = NIIF_INFO;
  if (req->urgency == NV_HYBRID_NOTIFICATION_URGENCY_LOW) {
    info_flags = NIIF_NONE;
  } else if (req->urgency == NV_HYBRID_NOTIFICATION_URGENCY_CRITICAL) {
    info_flags = NIIF_WARNING;
  }
  if (req->silent) info_flags |= NIIF_NOSOUND;
  nid.dwInfoFlags = info_flags;
  size_t id_len = utf8_trunc_len(req->id.ptr, req->id.len, NV_MAX_NOTIFICATION_ID_BYTES);

  EnterCriticalSection(&b->icon_cs);
  EnterCriticalSection(&b->cs);
  if (b->stopping || b->hwnd == NULL) {
    LeaveCriticalSection(&b->cs);
    LeaveCriticalSection(&b->icon_cs);
    return NV_MOD_UNSUPPORTED;
  }
  HWND hwnd = b->hwnd;
  uint16_t prev_uid = b->active_uid;
  uint16_t new_uid = (uint16_t)(b->next_uid == 0u || b->next_uid >= 0xFFFEu ? 1u
                                                                             : b->next_uid + 1u);
  b->next_uid = new_uid;
  /* Supersede before removing the old icon so its queued timeout is ignored. */
  for (size_t i = 0u; i < (size_t)NV_MAX_NOTIFICATION_PENDING_EVENTS; ++i) {
    if (b->slots[i].active && b->slots[i].uid == prev_uid) b->slots[i].active = 0u;
  }
  size_t slot = b->slot_cursor % (size_t)NV_MAX_NOTIFICATION_PENDING_EVENTS;
  b->slot_cursor += 1u;
  b->slots[slot].uid = new_uid;
  b->slots[slot].active = 1u;
  memcpy(b->slots[slot].id, req->id.ptr, id_len);
  b->slots[slot].id[id_len] = '\0';
  b->slots[slot].id_len = id_len;
  b->active_uid = new_uid;
  LeaveCriticalSection(&b->cs);

  delete_icon(hwnd, prev_uid);
  nid.hWnd = hwnd;
  nid.uID = (UINT)new_uid;
  BOOL ok = Shell_NotifyIconW(NIM_ADD, &nid);
  if (ok) {
    NOTIFYICONDATAW ver;
    memset(&ver, 0, sizeof(ver));
    ver.cbSize = sizeof(ver);
    ver.hWnd = hwnd;
    ver.uID = (UINT)new_uid;
    ver.uVersion = NOTIFYICON_VERSION_4;
    (void)Shell_NotifyIconW(NIM_SETVERSION, &ver);
  } else {
    EnterCriticalSection(&b->cs);
    if (b->active_uid == new_uid) b->active_uid = 0u;
    b->slots[slot].active = 0u;
    LeaveCriticalSection(&b->cs);
  }
  LeaveCriticalSection(&b->icon_cs);
  return ok ? NV_MOD_OK : NV_MOD_IO_ERROR;
}

int32_t nv_balloon_clear(NvBalloon* b, const uint8_t* id, size_t id_len) {
  EnterCriticalSection(&b->icon_cs);
  EnterCriticalSection(&b->cs);
  HWND hwnd = b->hwnd;
  uint16_t delete_uid = 0u;
  if (hwnd != NULL && b->active_uid != 0u) {
    int clear = id == NULL;
    for (size_t i = 0u; !clear && i < (size_t)NV_MAX_NOTIFICATION_PENDING_EVENTS; ++i) {
      clear = b->slots[i].active && b->slots[i].uid == b->active_uid &&
              b->slots[i].id_len == id_len && memcmp(b->slots[i].id, id, id_len) == 0;
    }
    if (clear) {
      delete_uid = b->active_uid;
      b->active_uid = 0u;
      for (size_t i = 0u; i < (size_t)NV_MAX_NOTIFICATION_PENDING_EVENTS; ++i) {
        if (b->slots[i].active && b->slots[i].uid == delete_uid) b->slots[i].active = 0u;
      }
    }
  }
  LeaveCriticalSection(&b->cs);
  delete_icon(hwnd, delete_uid);
  LeaveCriticalSection(&b->icon_cs);
  return NV_MOD_OK;
}

int32_t nv_balloon_list_active(NvBalloon* b, nv_notifications_win_id_cb cb, void* ctx) {
  char id_copy[NV_MAX_NOTIFICATION_ID_BYTES + 1u];
  size_t id_len = 0u;
  EnterCriticalSection(&b->cs);
  for (size_t i = 0u; b->active_uid != 0u && i < (size_t)NV_MAX_NOTIFICATION_PENDING_EVENTS; ++i) {
    if (b->slots[i].active && b->slots[i].uid == b->active_uid) {
      id_len = b->slots[i].id_len;
      memcpy(id_copy, b->slots[i].id, id_len);
      break;
    }
  }
  LeaveCriticalSection(&b->cs);
  if (id_len > 0u) cb(ctx, (const uint8_t*)id_copy, id_len);
  return NV_MOD_OK;
}

#else
typedef int nv_notifications_win_balloon_unused;
#endif /* _WIN32 */
