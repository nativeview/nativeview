/* Pure C11 shared desktop-menu constants, ingress DAG validator, predefined role labels,
 * and zero-alloc portable accelerator parser shared across Apple ObjC, Win32 C11, Linux C11,
 * and C++20 `nativeview-desktop-menu` cores. */
#ifndef NV_DESKTOP_MENU_HELPERS_C_H
#define NV_DESKTOP_MENU_HELPERS_C_H

#include <math.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NV_DM_MAX_MENU_ITEMS 2048u
#define NV_DM_MAX_MENU_DEPTH 16u
#define NV_DM_MAX_TRAY_ICON_DIM 256u
#define NV_DM_MAX_TRAY_ICON_FRAMES 4u
#define NV_DM_MIN_TRAY_ICON_SCALE_X100 50u
#define NV_DM_MAX_TRAY_ICON_SCALE_X100 1000u

/* Status codes matching `NvModStatus` (`NV_MOD_*` in nv_abi.generated.h). */
#define NV_DM_OK_NONE 1
#define NV_DM_OK 0
#define NV_DM_UNSUPPORTED -2
#define NV_DM_INVALID_ARG -4
#define NV_DM_NOT_FOUND -5
#define NV_DM_CANCELLED -6
#define NV_DM_INTERNAL_ERROR -8

/* MenuItemKind (`spec/desktop_menu.nv.rs`). */
#define NV_DM_KIND_ACTION 1u
#define NV_DM_KIND_SUBMENU 2u
#define NV_DM_KIND_SEPARATOR 3u
#define NV_DM_KIND_CHECKBOX 4u
#define NV_DM_KIND_RADIO 5u
#define NV_DM_KIND_PREDEFINED 6u

/* PredefinedMenuRole (`spec/desktop_menu.nv.rs`). */
#define NV_DM_ROLE_NONE 0u
#define NV_DM_ROLE_ABOUT 1u
#define NV_DM_ROLE_HIDE 2u
#define NV_DM_ROLE_HIDE_OTHERS 3u
#define NV_DM_ROLE_SHOW_ALL 4u
#define NV_DM_ROLE_QUIT 5u
#define NV_DM_ROLE_UNDO 6u
#define NV_DM_ROLE_REDO 7u
#define NV_DM_ROLE_CUT 8u
#define NV_DM_ROLE_COPY 9u
#define NV_DM_ROLE_PASTE 10u
#define NV_DM_ROLE_SELECT_ALL 11u
#define NV_DM_ROLE_MINIMIZE 12u
#define NV_DM_ROLE_ZOOM 13u
#define NV_DM_ROLE_FULL_SCREEN 14u
#define NV_DM_ROLE_CLOSE_WINDOW 15u

/* MenuEventSource (`spec/desktop_menu.nv.rs`). */
#define NV_DM_SOURCE_APP_MENU_BAR 1u
#define NV_DM_SOURCE_WINDOW_MENU_BAR 2u
#define NV_DM_SOURCE_CONTEXT_MENU 3u
#define NV_DM_SOURCE_TRAY_MENU 4u

/* TrayTrigger (`spec/desktop_menu.nv.rs`). */
#define NV_DM_TRAY_LEFT_CLICK 1u
#define NV_DM_TRAY_DOUBLE_CLICK 2u
#define NV_DM_TRAY_RIGHT_CLICK 3u
#define NV_DM_TRAY_MIDDLE_CLICK 4u

/* BarEdge (`spec/desktop_menu.nv.rs`). */
#define NV_DM_BAR_EDGE_UNKNOWN 0u
#define NV_DM_BAR_EDGE_TOP 1u
#define NV_DM_BAR_EDGE_BOTTOM 2u
#define NV_DM_BAR_EDGE_LEFT 3u
#define NV_DM_BAR_EDGE_RIGHT 4u

typedef struct NvDmCCapabilities {
  uint8_t has_app_menu_bar;
  uint8_t has_window_menu_bar;
  uint8_t has_native_context_menu;
  uint8_t has_system_tray;
  uint8_t has_tray_title;
  uint8_t has_tray_anchor_rect;
  uint8_t has_tray_split_clicks;
  uint8_t reserved;
} NvDmCCapabilities;

typedef struct NvDmCTrayAnchorRect {
  float x;
  float y;
  float width;
  float height;
  float scale_factor;
  uint32_t display_id;
  uint8_t bar_edge;
  uint8_t is_exact;
  uint8_t reserved0;
  uint8_t reserved1;
} NvDmCTrayAnchorRect;

typedef struct NvDmCTrayFrameView {
  uint32_t width;
  uint32_t height;
  uint16_t scale_x100;
  const uint8_t* rgba;
  size_t rgba_len;
} NvDmCTrayFrameView;

typedef struct NvDmCTrayPatchView {
  uint32_t tray_id;
  uint8_t has_title;
  uint8_t has_tooltip;
  uint8_t has_visible;
  uint8_t visible;
  const uint8_t* title;
  size_t title_len;
  const uint8_t* tooltip;
  size_t tooltip_len;
} NvDmCTrayPatchView;

typedef struct NvDmCItemView {
  uint32_t id;
  uint32_t parent_id;
  uint8_t kind;
  uint8_t role;
  uint8_t enabled;
  uint8_t checked;
  uint16_t radio_group;
  const uint8_t* label;
  size_t label_len;
  const uint8_t* accelerator;
  size_t accelerator_len;
} NvDmCItemView;

typedef enum NvDmCAccelKeyKind {
  NV_DM_KEY_NONE = 0,
  NV_DM_KEY_ASCII = 1,
  NV_DM_KEY_FUNCTION = 2,
  NV_DM_KEY_ENTER = 3,
  NV_DM_KEY_ESCAPE = 4,
  NV_DM_KEY_TAB = 5,
  NV_DM_KEY_SPACE = 6,
  NV_DM_KEY_BACKSPACE = 7,
  NV_DM_KEY_DELETE = 8,
  NV_DM_KEY_INSERT = 9,
  NV_DM_KEY_HOME = 10,
  NV_DM_KEY_END = 11,
  NV_DM_KEY_PAGE_UP = 12,
  NV_DM_KEY_PAGE_DOWN = 13,
  NV_DM_KEY_UP = 14,
  NV_DM_KEY_DOWN = 15,
  NV_DM_KEY_LEFT = 16,
  NV_DM_KEY_RIGHT = 17,
} NvDmCAccelKeyKind;

typedef struct NvDmCParsedAccel {
  uint8_t ctrl;
  uint8_t shift;
  uint8_t alt;
  uint8_t meta;
  uint8_t cmd_or_ctrl;
  uint8_t key_kind;
  uint8_t key_value; /* Uppercase ASCII byte for ASCII, or 1..=24 for FUNCTION */
} NvDmCParsedAccel;

static inline uint8_t nv_dm_c_contains_nul(const uint8_t* ptr, size_t len) {
  if (len == 0u) return 0u;
  if (ptr == NULL) return 1u;
  return memchr(ptr, 0, len) != NULL ? 1u : 0u;
}

/* Linear scan over a dense array of structs keyed by a `uint32_t` field at `key_offset`. */
static inline void* nv_dm_c_find_u32_entry(
    const void* base,
    size_t count,
    size_t stride,
    size_t key_offset,
    uint32_t key) {
  const uint8_t* bytes = (const uint8_t*)base;
  for (size_t i = 0u; i < count; ++i) {
    uint32_t cur = 0u;
    memcpy(&cur, bytes + i * stride + key_offset, sizeof(cur));
    if (cur == key) return (void*)(bytes + i * stride);
  }
  return NULL;
}

/* Per-thread active callback depth tracker (protected by the host's mutex) so teardown waits
 * strictly until `in_flight == self_depth` without self-deadlock or cross-thread UAF. */
#define NV_DM_CB_INLINE_SLOTS 16u

typedef struct NvDmCCbThreadSlot {
  uint64_t tid;
  uint32_t depth;
} NvDmCCbThreadSlot;

typedef struct NvDmCCbTracker {
  uint32_t in_flight;
  uint32_t slot_count;
  uint32_t heap_cap;
  NvDmCCbThreadSlot inline_slots[NV_DM_CB_INLINE_SLOTS];
  NvDmCCbThreadSlot* heap_slots;
} NvDmCCbTracker;

static inline NvDmCCbThreadSlot* nv_dm_c_cb_slots_mut(NvDmCCbTracker* t) {
  return t->heap_slots != NULL ? t->heap_slots : t->inline_slots;
}

static inline const NvDmCCbThreadSlot* nv_dm_c_cb_slots_const(const NvDmCCbTracker* t) {
  return t->heap_slots != NULL ? t->heap_slots : t->inline_slots;
}

static inline void nv_dm_c_cb_tracker_destroy(NvDmCCbTracker* t) {
  if (t == NULL) return;
  free(t->heap_slots);
  t->heap_slots = NULL;
  t->heap_cap = 0u;
  t->slot_count = 0u;
  t->in_flight = 0u;
}

static inline void nv_dm_c_cb_enter(NvDmCCbTracker* t, uint64_t tid) {
  t->in_flight += 1u;
  NvDmCCbThreadSlot* slots = nv_dm_c_cb_slots_mut(t);
  for (uint32_t i = 0u; i < t->slot_count; ++i) {
    if (slots[i].tid == tid) {
      slots[i].depth += 1u;
      return;
    }
  }
  uint32_t cap = t->heap_slots != NULL ? t->heap_cap : NV_DM_CB_INLINE_SLOTS;
  if (t->slot_count >= cap) {
    uint32_t next_cap = cap * 2u;
    if (next_cap > cap) {
      NvDmCCbThreadSlot* next = NULL;
      if (t->heap_slots != NULL) {
        next = (NvDmCCbThreadSlot*)realloc(
            t->heap_slots, (size_t)next_cap * sizeof(NvDmCCbThreadSlot));
      } else {
        next = (NvDmCCbThreadSlot*)malloc((size_t)next_cap * sizeof(NvDmCCbThreadSlot));
        if (next != NULL) {
          memcpy(next, t->inline_slots, (size_t)t->slot_count * sizeof(NvDmCCbThreadSlot));
        }
      }
      if (next != NULL) {
        t->heap_slots = next;
        t->heap_cap = next_cap;
        slots = next;
        cap = next_cap;
      }
    }
  }
  if (t->slot_count < cap) {
    slots[t->slot_count].tid = tid;
    slots[t->slot_count].depth = 1u;
    t->slot_count += 1u;
  }
}

static inline void nv_dm_c_cb_leave(NvDmCCbTracker* t, uint64_t tid) {
  if (t->in_flight > 0u) t->in_flight -= 1u;
  NvDmCCbThreadSlot* slots = nv_dm_c_cb_slots_mut(t);
  for (uint32_t i = 0u; i < t->slot_count; ++i) {
    if (slots[i].tid == tid) {
      if (slots[i].depth > 1u) {
        slots[i].depth -= 1u;
      } else {
        t->slot_count -= 1u;
        slots[i] = slots[t->slot_count];
        slots[t->slot_count].tid = 0u;
        slots[t->slot_count].depth = 0u;
      }
      return;
    }
  }
}

static inline uint32_t nv_dm_c_cb_self_depth(const NvDmCCbTracker* t, uint64_t tid) {
  const NvDmCCbThreadSlot* slots = nv_dm_c_cb_slots_const(t);
  for (uint32_t i = 0u; i < t->slot_count; ++i) {
    if (slots[i].tid == tid) return slots[i].depth;
  }
  return 0u;
}

/* Allocates a NUL-terminated copy of `src[0..len)` with every `_` doubled to `__` for DBusMenu. */
static inline char* nv_dm_c_escape_underscore_alloc(const char* src, size_t len) {
  size_t underscores = 0u;
  for (size_t i = 0u; i < len; ++i) {
    if (src != NULL && src[i] == '_') ++underscores;
  }
  if (len > SIZE_MAX - underscores - 1u) return NULL;
  char* out = (char*)malloc(len + underscores + 1u);
  if (out == NULL) return NULL;
  size_t pos = 0u;
  for (size_t i = 0u; i < len; ++i) {
    char c = src[i];
    if (c == '_') out[pos++] = '_';
    out[pos++] = c;
  }
  out[pos] = '\0';
  return out;
}

/* Portable Win32 Shell_NotifyIcon callback message classifier.
 * Under NOTIFYICON_VERSION_4 (`v4_active != 0`), handles ONLY v4 notifications
 * (`NIN_SELECT`, `NIN_KEYSELECT`, `WM_CONTEXTMENU`, `WM_LBUTTONDBLCLK`, `WM_MBUTTONUP`) so
 * paired legacy `WM_LBUTTONUP`/`WM_RBUTTONUP` messages never double-fire. */
static inline uint8_t nv_dm_c_win_classify_tray_msg(uint8_t v4_active, uint32_t ev_msg) {
  enum {
    kWmContextMenu = 0x007Bu,
    kWmLButtonUp = 0x0202u,
    kWmLButtonDblClk = 0x0203u,
    kWmRButtonUp = 0x0205u,
    kWmMButtonUp = 0x0208u,
    kNinSelect = 0x0400u,
    kNinKeySelect = 0x0401u
  };
  if (v4_active != 0u) {
    if (ev_msg == kNinSelect || ev_msg == kNinKeySelect) return NV_DM_TRAY_LEFT_CLICK;
    if (ev_msg == kWmContextMenu) return NV_DM_TRAY_RIGHT_CLICK;
    if (ev_msg == kWmLButtonDblClk) return NV_DM_TRAY_DOUBLE_CLICK;
    if (ev_msg == kWmMButtonUp) return NV_DM_TRAY_MIDDLE_CLICK;
    return 0u;
  }
  if (ev_msg == kWmLButtonUp) return NV_DM_TRAY_LEFT_CLICK;
  if (ev_msg == kWmLButtonDblClk) return NV_DM_TRAY_DOUBLE_CLICK;
  if (ev_msg == kWmRButtonUp) return NV_DM_TRAY_RIGHT_CLICK;
  if (ev_msg == kWmMButtonUp) return NV_DM_TRAY_MIDDLE_CLICK;
  return 0u;
}

static inline uint8_t nv_dm_c_ascii_upper(uint8_t c) {
  return (c >= 'a' && c <= 'z') ? (uint8_t)(c - ('a' - 'A')) : c;
}

static inline uint8_t nv_dm_c_ascii_lower(uint8_t c) {
  return (c >= 'A' && c <= 'Z') ? (uint8_t)(c + ('a' - 'A')) : c;
}

static inline uint8_t nv_dm_c_ascii_alpha(uint8_t c) {
  return (uint8_t)((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z'));
}

static inline uint8_t nv_dm_c_ascii_digit(uint8_t c) {
  return (uint8_t)(c >= '0' && c <= '9');
}

static inline uint8_t nv_dm_c_ascii_alnum(uint8_t c) {
  return (uint8_t)(nv_dm_c_ascii_alpha(c) || nv_dm_c_ascii_digit(c));
}

static inline uint8_t nv_dm_c_ascii_ws(uint8_t c) {
  return (uint8_t)(c == ' ' || c == '\t' || c == '\r' || c == '\n' || c == '\f' || c == '\v');
}

static inline uint8_t nv_dm_c_ieq(const uint8_t* s, size_t len, const char* lit) {
  size_t i = 0u;
  while (lit[i] != '\0') {
    if (i >= len) return 0u;
    if (nv_dm_c_ascii_upper(s[i]) != nv_dm_c_ascii_upper((uint8_t)lit[i])) return 0u;
    ++i;
  }
  return i == len ? 1u : 0u;
}

static inline const char* nv_dm_c_predefined_default_label(uint8_t role) {
  switch (role) {
    case NV_DM_ROLE_ABOUT: return "About";
    case NV_DM_ROLE_HIDE: return "Hide";
    case NV_DM_ROLE_HIDE_OTHERS: return "Hide Others";
    case NV_DM_ROLE_SHOW_ALL: return "Show All";
    case NV_DM_ROLE_QUIT: return "Quit";
    case NV_DM_ROLE_UNDO: return "Undo";
    case NV_DM_ROLE_REDO: return "Redo";
    case NV_DM_ROLE_CUT: return "Cut";
    case NV_DM_ROLE_COPY: return "Copy";
    case NV_DM_ROLE_PASTE: return "Paste";
    case NV_DM_ROLE_SELECT_ALL: return "Select All";
    case NV_DM_ROLE_MINIMIZE: return "Minimize";
    case NV_DM_ROLE_ZOOM: return "Zoom";
    case NV_DM_ROLE_FULL_SCREEN: return "Toggle Full Screen";
    case NV_DM_ROLE_CLOSE_WINDOW: return "Close Window";
    default: return "";
  }
}

/* Zero-allocation O(N) DAG, depth, cardinality, and embedded-NUL validator. */
static inline int32_t nv_dm_c_validate_items(const NvDmCItemView* items, size_t count) {
  if (count > NV_DM_MAX_MENU_ITEMS) return NV_DM_INVALID_ARG;
  if (count == 0u) return NV_DM_OK;
  if (items == NULL) return NV_DM_INVALID_ARG;

  /* 4096-slot open-addressed table (load factor <= 0.5 for count <= 2048). */
  enum { kSlots = 4096u, kMask = 4095u };
  struct Slot {
    uint32_t id;
    uint8_t depth;
    uint8_t is_submenu;
  };
  struct Slot table[kSlots];
  memset(table, 0, sizeof(table));

  for (size_t i = 0u; i < count; ++i) {
    const NvDmCItemView* it = &items[i];
    if (it->id == 0u) return NV_DM_INVALID_ARG;
    if (it->kind < NV_DM_KIND_ACTION || it->kind > NV_DM_KIND_PREDEFINED) {
      return NV_DM_INVALID_ARG;
    }
    if (it->role > NV_DM_ROLE_CLOSE_WINDOW) return NV_DM_INVALID_ARG;
    if (nv_dm_c_contains_nul(it->label, it->label_len)) return NV_DM_INVALID_ARG;
    if (nv_dm_c_contains_nul(it->accelerator, it->accelerator_len)) return NV_DM_INVALID_ARG;

    uint8_t depth = 1u;
    if (it->parent_id != 0u) {
      uint32_t idx = (it->parent_id * 2654435761u) & kMask;
      uint8_t found = 0u;
      for (;;) {
        if (table[idx].id == 0u) break;
        if (table[idx].id == it->parent_id) {
          if (!table[idx].is_submenu) return NV_DM_INVALID_ARG;
          if (table[idx].depth >= NV_DM_MAX_MENU_DEPTH) return NV_DM_INVALID_ARG;
          depth = (uint8_t)(table[idx].depth + 1u);
          found = 1u;
          break;
        }
        idx = (idx + 1u) & kMask;
      }
      if (!found) return NV_DM_INVALID_ARG;
    }

    uint32_t slot = (it->id * 2654435761u) & kMask;
    for (;;) {
      if (table[slot].id == 0u) {
        table[slot].id = it->id;
        table[slot].depth = depth;
        table[slot].is_submenu = (it->kind == NV_DM_KIND_SUBMENU) ? 1u : 0u;
        break;
      }
      if (table[slot].id == it->id) return NV_DM_INVALID_ARG;
      slot = (slot + 1u) & kMask;
    }
  }
  return NV_DM_OK;
}

static inline int32_t nv_dm_c_validate_patch(
    uint32_t item_id,
    uint8_t has_label,
    const uint8_t* label,
    size_t label_len) {
  if (item_id == 0u) return NV_DM_INVALID_ARG;
  if (has_label != 0u && nv_dm_c_contains_nul(label, label_len)) return NV_DM_INVALID_ARG;
  return NV_DM_OK;
}

static inline int32_t nv_dm_c_validate_context_menu(
    uint64_t request_id,
    float x,
    float y,
    const NvDmCItemView* items,
    size_t count) {
  if (request_id == 0u || !isfinite(x) || !isfinite(y)) return NV_DM_INVALID_ARG;
  return nv_dm_c_validate_items(items, count);
}

static inline int32_t nv_dm_c_validate_tray_spec(
    uint32_t tray_id,
    const uint8_t* title,
    size_t title_len,
    const uint8_t* tooltip,
    size_t tooltip_len,
    const uint8_t* accessible_label,
    size_t accessible_label_len,
    const NvDmCTrayFrameView* frames,
    size_t frame_count,
    const NvDmCItemView* menu_items,
    size_t menu_item_count) {
  if (tray_id == 0u || nv_dm_c_contains_nul(title, title_len) ||
      nv_dm_c_contains_nul(tooltip, tooltip_len) ||
      nv_dm_c_contains_nul(accessible_label, accessible_label_len)) {
    return NV_DM_INVALID_ARG;
  }
  if (frame_count > NV_DM_MAX_TRAY_ICON_FRAMES) return NV_DM_INVALID_ARG;
  if (frame_count > 0u && frames == NULL) return NV_DM_INVALID_ARG;
  for (size_t i = 0u; i < frame_count; ++i) {
    const NvDmCTrayFrameView* f = &frames[i];
    if (f->rgba == NULL || f->width == 0u || f->height == 0u ||
        f->width > NV_DM_MAX_TRAY_ICON_DIM || f->height > NV_DM_MAX_TRAY_ICON_DIM) {
      return NV_DM_INVALID_ARG;
    }
    if (f->scale_x100 != 0u &&
        (f->scale_x100 < NV_DM_MIN_TRAY_ICON_SCALE_X100 ||
         f->scale_x100 > NV_DM_MAX_TRAY_ICON_SCALE_X100)) {
      return NV_DM_INVALID_ARG;
    }
    uint64_t expected = (uint64_t)f->width * (uint64_t)f->height * 4ull;
    if ((uint64_t)f->rgba_len != expected) return NV_DM_INVALID_ARG;
  }
  return nv_dm_c_validate_items(menu_items, menu_item_count);
}

static inline int32_t nv_dm_c_validate_tray_patch(const NvDmCTrayPatchView* patch) {
  if (patch == NULL || patch->tray_id == 0u) return NV_DM_INVALID_ARG;
  if (patch->has_title != 0u && nv_dm_c_contains_nul(patch->title, patch->title_len)) {
    return NV_DM_INVALID_ARG;
  }
  if (patch->has_tooltip != 0u && nv_dm_c_contains_nul(patch->tooltip, patch->tooltip_len)) {
    return NV_DM_INVALID_ARG;
  }
  return NV_DM_OK;
}

#ifdef __cplusplus
}
#endif

#include "accel_c.h"

#endif /* NV_DESKTOP_MENU_HELPERS_C_H */
