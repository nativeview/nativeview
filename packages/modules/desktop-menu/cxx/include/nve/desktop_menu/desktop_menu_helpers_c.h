/* Pure C11 shared desktop-menu constants, ingress DAG validator, predefined role labels,
 * and zero-alloc portable accelerator parser shared across Apple ObjC, Win32 C11, Linux C11,
 * and C++20 `nve-desktop-menu` cores. */
#ifndef NVE_DESKTOP_MENU_HELPERS_C_H
#define NVE_DESKTOP_MENU_HELPERS_C_H

#include <math.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NVE_DM_MAX_MENU_ITEMS 2048u
#define NVE_DM_MAX_MENU_DEPTH 16u
#define NVE_DM_MAX_TRAY_ICON_DIM 256u
#define NVE_DM_MAX_TRAY_ICON_FRAMES 4u
#define NVE_DM_MIN_TRAY_ICON_SCALE_X100 50u
#define NVE_DM_MAX_TRAY_ICON_SCALE_X100 1000u

/* Status codes matching `NveModStatus` (`NVE_MOD_*` in nve_abi.generated.h). */
#define NVE_DM_OK_NONE 1
#define NVE_DM_OK 0
#define NVE_DM_UNSUPPORTED -2
#define NVE_DM_INVALID_ARG -4
#define NVE_DM_NOT_FOUND -5
#define NVE_DM_CANCELLED -6
#define NVE_DM_INTERNAL_ERROR -8

/* MenuItemKind (`spec/desktop_menu.nve.rs`). */
#define NVE_DM_KIND_ACTION 1u
#define NVE_DM_KIND_SUBMENU 2u
#define NVE_DM_KIND_SEPARATOR 3u
#define NVE_DM_KIND_CHECKBOX 4u
#define NVE_DM_KIND_RADIO 5u
#define NVE_DM_KIND_PREDEFINED 6u

/* PredefinedMenuRole (`spec/desktop_menu.nve.rs`). */
#define NVE_DM_ROLE_NONE 0u
#define NVE_DM_ROLE_ABOUT 1u
#define NVE_DM_ROLE_HIDE 2u
#define NVE_DM_ROLE_HIDE_OTHERS 3u
#define NVE_DM_ROLE_SHOW_ALL 4u
#define NVE_DM_ROLE_QUIT 5u
#define NVE_DM_ROLE_UNDO 6u
#define NVE_DM_ROLE_REDO 7u
#define NVE_DM_ROLE_CUT 8u
#define NVE_DM_ROLE_COPY 9u
#define NVE_DM_ROLE_PASTE 10u
#define NVE_DM_ROLE_SELECT_ALL 11u
#define NVE_DM_ROLE_MINIMIZE 12u
#define NVE_DM_ROLE_ZOOM 13u
#define NVE_DM_ROLE_FULL_SCREEN 14u
#define NVE_DM_ROLE_CLOSE_WINDOW 15u

/* MenuEventSource (`spec/desktop_menu.nve.rs`). */
#define NVE_DM_SOURCE_APP_MENU_BAR 1u
#define NVE_DM_SOURCE_WINDOW_MENU_BAR 2u
#define NVE_DM_SOURCE_CONTEXT_MENU 3u
#define NVE_DM_SOURCE_TRAY_MENU 4u

/* TrayTrigger (`spec/desktop_menu.nve.rs`). */
#define NVE_DM_TRAY_LEFT_CLICK 1u
#define NVE_DM_TRAY_DOUBLE_CLICK 2u
#define NVE_DM_TRAY_RIGHT_CLICK 3u
#define NVE_DM_TRAY_MIDDLE_CLICK 4u

/* BarEdge (`spec/desktop_menu.nve.rs`). */
#define NVE_DM_BAR_EDGE_UNKNOWN 0u
#define NVE_DM_BAR_EDGE_TOP 1u
#define NVE_DM_BAR_EDGE_BOTTOM 2u
#define NVE_DM_BAR_EDGE_LEFT 3u
#define NVE_DM_BAR_EDGE_RIGHT 4u

typedef struct NveDmCCapabilities {
  uint8_t has_app_menu_bar;
  uint8_t has_window_menu_bar;
  uint8_t has_native_context_menu;
  uint8_t has_system_tray;
  uint8_t has_tray_title;
  uint8_t has_tray_anchor_rect;
  uint8_t has_tray_split_clicks;
  uint8_t reserved;
} NveDmCCapabilities;

typedef struct NveDmCTrayAnchorRect {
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
} NveDmCTrayAnchorRect;

typedef struct NveDmCTrayFrameView {
  uint32_t width;
  uint32_t height;
  uint16_t scale_x100;
  const uint8_t* rgba;
  size_t rgba_len;
} NveDmCTrayFrameView;

typedef struct NveDmCTrayPatchView {
  uint32_t tray_id;
  uint8_t has_title;
  uint8_t has_tooltip;
  uint8_t has_visible;
  uint8_t visible;
  const uint8_t* title;
  size_t title_len;
  const uint8_t* tooltip;
  size_t tooltip_len;
} NveDmCTrayPatchView;

typedef struct NveDmCItemView {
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
} NveDmCItemView;

typedef enum NveDmCAccelKeyKind {
  NVE_DM_KEY_NONE = 0,
  NVE_DM_KEY_ASCII = 1,
  NVE_DM_KEY_FUNCTION = 2,
  NVE_DM_KEY_ENTER = 3,
  NVE_DM_KEY_ESCAPE = 4,
  NVE_DM_KEY_TAB = 5,
  NVE_DM_KEY_SPACE = 6,
  NVE_DM_KEY_BACKSPACE = 7,
  NVE_DM_KEY_DELETE = 8,
  NVE_DM_KEY_INSERT = 9,
  NVE_DM_KEY_HOME = 10,
  NVE_DM_KEY_END = 11,
  NVE_DM_KEY_PAGE_UP = 12,
  NVE_DM_KEY_PAGE_DOWN = 13,
  NVE_DM_KEY_UP = 14,
  NVE_DM_KEY_DOWN = 15,
  NVE_DM_KEY_LEFT = 16,
  NVE_DM_KEY_RIGHT = 17,
} NveDmCAccelKeyKind;

typedef struct NveDmCParsedAccel {
  uint8_t ctrl;
  uint8_t shift;
  uint8_t alt;
  uint8_t meta;
  uint8_t cmd_or_ctrl;
  uint8_t key_kind;
  uint8_t key_value; /* Uppercase ASCII byte for ASCII, or 1..=24 for FUNCTION */
} NveDmCParsedAccel;

static inline uint8_t nve_dm_c_contains_nul(const uint8_t* ptr, size_t len) {
  if (len == 0u) return 0u;
  if (ptr == NULL) return 1u;
  return memchr(ptr, 0, len) != NULL ? 1u : 0u;
}

/* Linear scan over a dense array of structs keyed by a `uint32_t` field at `key_offset`. */
static inline void* nve_dm_c_find_u32_entry(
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
#define NVE_DM_CB_INLINE_SLOTS 16u

typedef struct NveDmCCbThreadSlot {
  uint64_t tid;
  uint32_t depth;
} NveDmCCbThreadSlot;

typedef struct NveDmCCbTracker {
  uint32_t in_flight;
  uint32_t slot_count;
  uint32_t heap_cap;
  NveDmCCbThreadSlot inline_slots[NVE_DM_CB_INLINE_SLOTS];
  NveDmCCbThreadSlot* heap_slots;
} NveDmCCbTracker;

static inline NveDmCCbThreadSlot* nve_dm_c_cb_slots_mut(NveDmCCbTracker* t) {
  return t->heap_slots != NULL ? t->heap_slots : t->inline_slots;
}

static inline const NveDmCCbThreadSlot* nve_dm_c_cb_slots_const(const NveDmCCbTracker* t) {
  return t->heap_slots != NULL ? t->heap_slots : t->inline_slots;
}

static inline void nve_dm_c_cb_tracker_destroy(NveDmCCbTracker* t) {
  if (t == NULL) return;
  free(t->heap_slots);
  t->heap_slots = NULL;
  t->heap_cap = 0u;
  t->slot_count = 0u;
  t->in_flight = 0u;
}

static inline void nve_dm_c_cb_enter(NveDmCCbTracker* t, uint64_t tid) {
  t->in_flight += 1u;
  NveDmCCbThreadSlot* slots = nve_dm_c_cb_slots_mut(t);
  for (uint32_t i = 0u; i < t->slot_count; ++i) {
    if (slots[i].tid == tid) {
      slots[i].depth += 1u;
      return;
    }
  }
  uint32_t cap = t->heap_slots != NULL ? t->heap_cap : NVE_DM_CB_INLINE_SLOTS;
  if (t->slot_count >= cap) {
    uint32_t next_cap = cap * 2u;
    if (next_cap > cap) {
      NveDmCCbThreadSlot* next = NULL;
      if (t->heap_slots != NULL) {
        next = (NveDmCCbThreadSlot*)realloc(
            t->heap_slots, (size_t)next_cap * sizeof(NveDmCCbThreadSlot));
      } else {
        next = (NveDmCCbThreadSlot*)malloc((size_t)next_cap * sizeof(NveDmCCbThreadSlot));
        if (next != NULL) {
          memcpy(next, t->inline_slots, (size_t)t->slot_count * sizeof(NveDmCCbThreadSlot));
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

static inline void nve_dm_c_cb_leave(NveDmCCbTracker* t, uint64_t tid) {
  if (t->in_flight > 0u) t->in_flight -= 1u;
  NveDmCCbThreadSlot* slots = nve_dm_c_cb_slots_mut(t);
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

static inline uint32_t nve_dm_c_cb_self_depth(const NveDmCCbTracker* t, uint64_t tid) {
  const NveDmCCbThreadSlot* slots = nve_dm_c_cb_slots_const(t);
  for (uint32_t i = 0u; i < t->slot_count; ++i) {
    if (slots[i].tid == tid) return slots[i].depth;
  }
  return 0u;
}

/* Allocates a NUL-terminated copy of `src[0..len)` with every `_` doubled to `__` for DBusMenu. */
static inline char* nve_dm_c_escape_underscore_alloc(const char* src, size_t len) {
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
static inline uint8_t nve_dm_c_win_classify_tray_msg(uint8_t v4_active, uint32_t ev_msg) {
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
    if (ev_msg == kNinSelect || ev_msg == kNinKeySelect) return NVE_DM_TRAY_LEFT_CLICK;
    if (ev_msg == kWmContextMenu) return NVE_DM_TRAY_RIGHT_CLICK;
    if (ev_msg == kWmLButtonDblClk) return NVE_DM_TRAY_DOUBLE_CLICK;
    if (ev_msg == kWmMButtonUp) return NVE_DM_TRAY_MIDDLE_CLICK;
    return 0u;
  }
  if (ev_msg == kWmLButtonUp) return NVE_DM_TRAY_LEFT_CLICK;
  if (ev_msg == kWmLButtonDblClk) return NVE_DM_TRAY_DOUBLE_CLICK;
  if (ev_msg == kWmRButtonUp) return NVE_DM_TRAY_RIGHT_CLICK;
  if (ev_msg == kWmMButtonUp) return NVE_DM_TRAY_MIDDLE_CLICK;
  return 0u;
}

static inline uint8_t nve_dm_c_ascii_upper(uint8_t c) {
  return (c >= 'a' && c <= 'z') ? (uint8_t)(c - ('a' - 'A')) : c;
}

static inline uint8_t nve_dm_c_ascii_lower(uint8_t c) {
  return (c >= 'A' && c <= 'Z') ? (uint8_t)(c + ('a' - 'A')) : c;
}

static inline uint8_t nve_dm_c_ascii_alpha(uint8_t c) {
  return (uint8_t)((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z'));
}

static inline uint8_t nve_dm_c_ascii_digit(uint8_t c) {
  return (uint8_t)(c >= '0' && c <= '9');
}

static inline uint8_t nve_dm_c_ascii_alnum(uint8_t c) {
  return (uint8_t)(nve_dm_c_ascii_alpha(c) || nve_dm_c_ascii_digit(c));
}

static inline uint8_t nve_dm_c_ascii_ws(uint8_t c) {
  return (uint8_t)(c == ' ' || c == '\t' || c == '\r' || c == '\n' || c == '\f' || c == '\v');
}

static inline uint8_t nve_dm_c_ieq(const uint8_t* s, size_t len, const char* lit) {
  size_t i = 0u;
  while (lit[i] != '\0') {
    if (i >= len) return 0u;
    if (nve_dm_c_ascii_upper(s[i]) != nve_dm_c_ascii_upper((uint8_t)lit[i])) return 0u;
    ++i;
  }
  return i == len ? 1u : 0u;
}

static inline const char* nve_dm_c_predefined_default_label(uint8_t role) {
  switch (role) {
    case NVE_DM_ROLE_ABOUT: return "About";
    case NVE_DM_ROLE_HIDE: return "Hide";
    case NVE_DM_ROLE_HIDE_OTHERS: return "Hide Others";
    case NVE_DM_ROLE_SHOW_ALL: return "Show All";
    case NVE_DM_ROLE_QUIT: return "Quit";
    case NVE_DM_ROLE_UNDO: return "Undo";
    case NVE_DM_ROLE_REDO: return "Redo";
    case NVE_DM_ROLE_CUT: return "Cut";
    case NVE_DM_ROLE_COPY: return "Copy";
    case NVE_DM_ROLE_PASTE: return "Paste";
    case NVE_DM_ROLE_SELECT_ALL: return "Select All";
    case NVE_DM_ROLE_MINIMIZE: return "Minimize";
    case NVE_DM_ROLE_ZOOM: return "Zoom";
    case NVE_DM_ROLE_FULL_SCREEN: return "Toggle Full Screen";
    case NVE_DM_ROLE_CLOSE_WINDOW: return "Close Window";
    default: return "";
  }
}

/* Zero-allocation O(N) DAG, depth, cardinality, and embedded-NUL validator. */
static inline int32_t nve_dm_c_validate_items(const NveDmCItemView* items, size_t count) {
  if (count > NVE_DM_MAX_MENU_ITEMS) return NVE_DM_INVALID_ARG;
  if (count == 0u) return NVE_DM_OK;
  if (items == NULL) return NVE_DM_INVALID_ARG;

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
    const NveDmCItemView* it = &items[i];
    if (it->id == 0u) return NVE_DM_INVALID_ARG;
    if (it->kind < NVE_DM_KIND_ACTION || it->kind > NVE_DM_KIND_PREDEFINED) {
      return NVE_DM_INVALID_ARG;
    }
    if (it->role > NVE_DM_ROLE_CLOSE_WINDOW) return NVE_DM_INVALID_ARG;
    if (nve_dm_c_contains_nul(it->label, it->label_len)) return NVE_DM_INVALID_ARG;
    if (nve_dm_c_contains_nul(it->accelerator, it->accelerator_len)) return NVE_DM_INVALID_ARG;

    uint8_t depth = 1u;
    if (it->parent_id != 0u) {
      uint32_t idx = (it->parent_id * 2654435761u) & kMask;
      uint8_t found = 0u;
      for (;;) {
        if (table[idx].id == 0u) break;
        if (table[idx].id == it->parent_id) {
          if (!table[idx].is_submenu) return NVE_DM_INVALID_ARG;
          if (table[idx].depth >= NVE_DM_MAX_MENU_DEPTH) return NVE_DM_INVALID_ARG;
          depth = (uint8_t)(table[idx].depth + 1u);
          found = 1u;
          break;
        }
        idx = (idx + 1u) & kMask;
      }
      if (!found) return NVE_DM_INVALID_ARG;
    }

    uint32_t slot = (it->id * 2654435761u) & kMask;
    for (;;) {
      if (table[slot].id == 0u) {
        table[slot].id = it->id;
        table[slot].depth = depth;
        table[slot].is_submenu = (it->kind == NVE_DM_KIND_SUBMENU) ? 1u : 0u;
        break;
      }
      if (table[slot].id == it->id) return NVE_DM_INVALID_ARG;
      slot = (slot + 1u) & kMask;
    }
  }
  return NVE_DM_OK;
}

static inline int32_t nve_dm_c_validate_patch(
    uint32_t item_id,
    uint8_t has_label,
    const uint8_t* label,
    size_t label_len) {
  if (item_id == 0u) return NVE_DM_INVALID_ARG;
  if (has_label != 0u && nve_dm_c_contains_nul(label, label_len)) return NVE_DM_INVALID_ARG;
  return NVE_DM_OK;
}

static inline int32_t nve_dm_c_validate_context_menu(
    uint64_t request_id,
    float x,
    float y,
    const NveDmCItemView* items,
    size_t count) {
  if (request_id == 0u || !isfinite(x) || !isfinite(y)) return NVE_DM_INVALID_ARG;
  return nve_dm_c_validate_items(items, count);
}

static inline int32_t nve_dm_c_validate_tray_spec(
    uint32_t tray_id,
    const uint8_t* title,
    size_t title_len,
    const uint8_t* tooltip,
    size_t tooltip_len,
    const uint8_t* accessible_label,
    size_t accessible_label_len,
    const NveDmCTrayFrameView* frames,
    size_t frame_count,
    const NveDmCItemView* menu_items,
    size_t menu_item_count) {
  if (tray_id == 0u || nve_dm_c_contains_nul(title, title_len) ||
      nve_dm_c_contains_nul(tooltip, tooltip_len) ||
      nve_dm_c_contains_nul(accessible_label, accessible_label_len)) {
    return NVE_DM_INVALID_ARG;
  }
  if (frame_count > NVE_DM_MAX_TRAY_ICON_FRAMES) return NVE_DM_INVALID_ARG;
  if (frame_count > 0u && frames == NULL) return NVE_DM_INVALID_ARG;
  for (size_t i = 0u; i < frame_count; ++i) {
    const NveDmCTrayFrameView* f = &frames[i];
    if (f->rgba == NULL || f->width == 0u || f->height == 0u ||
        f->width > NVE_DM_MAX_TRAY_ICON_DIM || f->height > NVE_DM_MAX_TRAY_ICON_DIM) {
      return NVE_DM_INVALID_ARG;
    }
    if (f->scale_x100 != 0u &&
        (f->scale_x100 < NVE_DM_MIN_TRAY_ICON_SCALE_X100 ||
         f->scale_x100 > NVE_DM_MAX_TRAY_ICON_SCALE_X100)) {
      return NVE_DM_INVALID_ARG;
    }
    uint64_t expected = (uint64_t)f->width * (uint64_t)f->height * 4ull;
    if ((uint64_t)f->rgba_len != expected) return NVE_DM_INVALID_ARG;
  }
  return nve_dm_c_validate_items(menu_items, menu_item_count);
}

static inline int32_t nve_dm_c_validate_tray_patch(const NveDmCTrayPatchView* patch) {
  if (patch == NULL || patch->tray_id == 0u) return NVE_DM_INVALID_ARG;
  if (patch->has_title != 0u && nve_dm_c_contains_nul(patch->title, patch->title_len)) {
    return NVE_DM_INVALID_ARG;
  }
  if (patch->has_tooltip != 0u && nve_dm_c_contains_nul(patch->tooltip, patch->tooltip_len)) {
    return NVE_DM_INVALID_ARG;
  }
  return NVE_DM_OK;
}

static inline uint8_t nve_dm_c_parse_key_token(
    const uint8_t* tok,
    size_t len,
    uint8_t* out_kind,
    uint8_t* out_val) {
  *out_kind = NVE_DM_KEY_NONE;
  *out_val = 0u;
  if (len == 0u) return 0u;
  if (len == 1u) {
    uint8_t ch = tok[0];
    if (nve_dm_c_ascii_alnum(ch)) {
      *out_kind = NVE_DM_KEY_ASCII;
      *out_val = nve_dm_c_ascii_upper(ch);
      return 1u;
    }
    if (ch == ',' || ch == '.' || ch == '/' || ch == ';' || ch == '\'' || ch == '[' ||
        ch == ']' || ch == '\\' || ch == '-' || ch == '=' || ch == '`' || ch == '+') {
      *out_kind = NVE_DM_KEY_ASCII;
      *out_val = ch;
      return 1u;
    }
    return 0u;
  }
  if (len == 4u && nve_dm_c_ieq(tok, 3u, "Key") && nve_dm_c_ascii_alpha(tok[3])) {
    *out_kind = NVE_DM_KEY_ASCII;
    *out_val = nve_dm_c_ascii_upper(tok[3]);
    return 1u;
  }
  if (len == 6u && nve_dm_c_ieq(tok, 5u, "Digit") && nve_dm_c_ascii_digit(tok[5])) {
    *out_kind = NVE_DM_KEY_ASCII;
    *out_val = tok[5];
    return 1u;
  }
  if ((len == 2u || len == 3u) && (tok[0] == 'F' || tok[0] == 'f') &&
      nve_dm_c_ascii_digit(tok[1]) && (len == 2u || nve_dm_c_ascii_digit(tok[2]))) {
    int n = (len == 2u) ? (int)(tok[1] - '0') : ((int)(tok[1] - '0') * 10 + (int)(tok[2] - '0'));
    if (n < 1 || n > 24) return 0u;
    *out_kind = NVE_DM_KEY_FUNCTION;
    *out_val = (uint8_t)n;
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "ENTER") || nve_dm_c_ieq(tok, len, "RETURN")) {
    *out_kind = NVE_DM_KEY_ENTER;
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "ESCAPE") || nve_dm_c_ieq(tok, len, "ESC")) {
    *out_kind = NVE_DM_KEY_ESCAPE;
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "TAB")) {
    *out_kind = NVE_DM_KEY_TAB;
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "SPACE") || nve_dm_c_ieq(tok, len, "SPACEBAR")) {
    *out_kind = NVE_DM_KEY_SPACE;
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "BACKSPACE")) {
    *out_kind = NVE_DM_KEY_BACKSPACE;
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "DELETE") || nve_dm_c_ieq(tok, len, "DEL")) {
    *out_kind = NVE_DM_KEY_DELETE;
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "INSERT") || nve_dm_c_ieq(tok, len, "INS")) {
    *out_kind = NVE_DM_KEY_INSERT;
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "HOME")) {
    *out_kind = NVE_DM_KEY_HOME;
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "END")) {
    *out_kind = NVE_DM_KEY_END;
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "PAGEUP") || nve_dm_c_ieq(tok, len, "PGUP")) {
    *out_kind = NVE_DM_KEY_PAGE_UP;
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "PAGEDOWN") || nve_dm_c_ieq(tok, len, "PGDN")) {
    *out_kind = NVE_DM_KEY_PAGE_DOWN;
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "UP") || nve_dm_c_ieq(tok, len, "ARROWUP")) {
    *out_kind = NVE_DM_KEY_UP;
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "DOWN") || nve_dm_c_ieq(tok, len, "ARROWDOWN")) {
    *out_kind = NVE_DM_KEY_DOWN;
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "LEFT") || nve_dm_c_ieq(tok, len, "ARROWLEFT")) {
    *out_kind = NVE_DM_KEY_LEFT;
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "RIGHT") || nve_dm_c_ieq(tok, len, "ARROWRIGHT")) {
    *out_kind = NVE_DM_KEY_RIGHT;
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "PLUS")) {
    *out_kind = NVE_DM_KEY_ASCII;
    *out_val = '+';
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "MINUS")) {
    *out_kind = NVE_DM_KEY_ASCII;
    *out_val = '-';
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "EQUAL") || nve_dm_c_ieq(tok, len, "EQUALS")) {
    *out_kind = NVE_DM_KEY_ASCII;
    *out_val = '=';
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "COMMA")) {
    *out_kind = NVE_DM_KEY_ASCII;
    *out_val = ',';
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "PERIOD") || nve_dm_c_ieq(tok, len, "DOT")) {
    *out_kind = NVE_DM_KEY_ASCII;
    *out_val = '.';
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "SLASH")) {
    *out_kind = NVE_DM_KEY_ASCII;
    *out_val = '/';
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "BACKSLASH")) {
    *out_kind = NVE_DM_KEY_ASCII;
    *out_val = '\\';
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "SEMICOLON")) {
    *out_kind = NVE_DM_KEY_ASCII;
    *out_val = ';';
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "QUOTE") || nve_dm_c_ieq(tok, len, "APOSTROPHE")) {
    *out_kind = NVE_DM_KEY_ASCII;
    *out_val = '\'';
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "BRACKETLEFT")) {
    *out_kind = NVE_DM_KEY_ASCII;
    *out_val = '[';
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "BRACKETRIGHT")) {
    *out_kind = NVE_DM_KEY_ASCII;
    *out_val = ']';
    return 1u;
  }
  if (nve_dm_c_ieq(tok, len, "BACKQUOTE") || nve_dm_c_ieq(tok, len, "GRAVE")) {
    *out_kind = NVE_DM_KEY_ASCII;
    *out_val = '`';
    return 1u;
  }
  return 0u;
}

static inline uint8_t nve_dm_c_parse_accelerator(
    const uint8_t* spec,
    size_t spec_len,
    NveDmCParsedAccel* out) {
  if (out == NULL) return 0u;
  memset(out, 0, sizeof(*out));
  if (spec == NULL || spec_len == 0u) return 0u;

  size_t s = 0u;
  size_t e = spec_len;
  while (s < e && nve_dm_c_ascii_ws(spec[s])) ++s;
  while (e > s && nve_dm_c_ascii_ws(spec[e - 1u])) --e;
  if (s >= e) return 0u;

  const uint8_t* cur = spec + s;
  size_t cur_len = e - s;
  uint8_t explicit_plus = 0u;
  size_t prefix_len = cur_len;
  if (cur_len == 1u && cur[0] == '+') {
    explicit_plus = 1u;
    prefix_len = 0u;
  } else if (cur_len >= 2u && cur[cur_len - 2u] == '+' && cur[cur_len - 1u] == '+') {
    explicit_plus = 1u;
    prefix_len = cur_len - 2u;
  }
  if (explicit_plus) {
    out->key_kind = NVE_DM_KEY_ASCII;
    out->key_value = '+';
  }

  size_t pos = 0u;
  while (pos < prefix_len) {
    size_t next = pos;
    while (next < prefix_len && cur[next] != '+') ++next;
    uint8_t is_last = (next == prefix_len && !explicit_plus) ? 1u : 0u;
    size_t ts = pos;
    size_t te = next;
    while (ts < te && nve_dm_c_ascii_ws(cur[ts])) ++ts;
    while (te > ts && nve_dm_c_ascii_ws(cur[te - 1u])) --te;
    if (ts >= te) return 0u;

    const uint8_t* tok = cur + ts;
    size_t tok_len = te - ts;
    if (is_last) {
      if (!nve_dm_c_parse_key_token(tok, tok_len, &out->key_kind, &out->key_value)) {
        return 0u;
      }
    } else if (nve_dm_c_ieq(tok, tok_len, "CmdOrCtrl") ||
               nve_dm_c_ieq(tok, tok_len, "CommandOrControl")) {
      if (out->cmd_or_ctrl) return 0u;
      out->cmd_or_ctrl = 1u;
    } else if (nve_dm_c_ieq(tok, tok_len, "Ctrl") || nve_dm_c_ieq(tok, tok_len, "Control")) {
      if (out->ctrl) return 0u;
      out->ctrl = 1u;
    } else if (nve_dm_c_ieq(tok, tok_len, "Shift")) {
      if (out->shift) return 0u;
      out->shift = 1u;
    } else if (nve_dm_c_ieq(tok, tok_len, "Alt") || nve_dm_c_ieq(tok, tok_len, "Option")) {
      if (out->alt) return 0u;
      out->alt = 1u;
    } else if (nve_dm_c_ieq(tok, tok_len, "Cmd") || nve_dm_c_ieq(tok, tok_len, "Command") ||
               nve_dm_c_ieq(tok, tok_len, "Meta") || nve_dm_c_ieq(tok, tok_len, "Super")) {
      if (out->meta) return 0u;
      out->meta = 1u;
    } else {
      return 0u;
    }

    if (next == prefix_len) break;
    pos = next + 1u;
  }

  return out->key_kind != NVE_DM_KEY_NONE ? 1u : 0u;
}

static inline uint16_t nve_dm_c_accel_win_vk(const NveDmCParsedAccel* acc) {
  if (acc == NULL) return 0u;
  switch (acc->key_kind) {
    case NVE_DM_KEY_ASCII: {
      uint8_t c = acc->key_value;
      if ((c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9')) return (uint16_t)c;
      switch (c) {
        case '+': return 0xBBu;
        case '-': return 0xBDu;
        case '=': return 0xBBu;
        case ',': return 0xBCu;
        case '.': return 0xBEu;
        case '/': return 0xBFu;
        case ';': return 0xBAu;
        case '[': return 0xDBu;
        case '\\': return 0xDCu;
        case ']': return 0xDDu;
        case '\'': return 0xDEu;
        case '`': return 0xC0u;
        default: return 0u;
      }
    }
    case NVE_DM_KEY_FUNCTION:
      if (acc->key_value >= 1u && acc->key_value <= 24u) {
        return (uint16_t)(0x70u + (unsigned)(acc->key_value - 1u));
      }
      return 0u;
    case NVE_DM_KEY_ENTER: return 0x0Du;
    case NVE_DM_KEY_ESCAPE: return 0x1Bu;
    case NVE_DM_KEY_TAB: return 0x09u;
    case NVE_DM_KEY_SPACE: return 0x20u;
    case NVE_DM_KEY_BACKSPACE: return 0x08u;
    case NVE_DM_KEY_DELETE: return 0x2Eu;
    case NVE_DM_KEY_INSERT: return 0x2Du;
    case NVE_DM_KEY_HOME: return 0x24u;
    case NVE_DM_KEY_END: return 0x23u;
    case NVE_DM_KEY_PAGE_UP: return 0x21u;
    case NVE_DM_KEY_PAGE_DOWN: return 0x22u;
    case NVE_DM_KEY_UP: return 0x26u;
    case NVE_DM_KEY_DOWN: return 0x28u;
    case NVE_DM_KEY_LEFT: return 0x25u;
    case NVE_DM_KEY_RIGHT: return 0x27u;
    default: return 0u;
  }
}

static inline size_t nve_dm_c_append_str(char* buf, size_t cap, size_t pos, const char* s) {
  while (*s != '\0' && pos + 1u < cap) {
    buf[pos++] = *s++;
  }
  if (cap > 0u) buf[pos] = '\0';
  return pos;
}

static inline size_t nve_dm_c_format_accel_non_macos(
    const NveDmCParsedAccel* acc,
    char* buf,
    size_t cap) {
  if (acc == NULL || buf == NULL || cap == 0u) return 0u;
  buf[0] = '\0';
  size_t pos = 0u;
  if (acc->ctrl || acc->cmd_or_ctrl) {
    pos = nve_dm_c_append_str(buf, cap, pos, "Ctrl");
  }
  if (acc->alt) {
    if (pos > 0u) pos = nve_dm_c_append_str(buf, cap, pos, "+");
    pos = nve_dm_c_append_str(buf, cap, pos, "Alt");
  }
  if (acc->shift) {
    if (pos > 0u) pos = nve_dm_c_append_str(buf, cap, pos, "+");
    pos = nve_dm_c_append_str(buf, cap, pos, "Shift");
  }
  if (acc->meta) {
    if (pos > 0u) pos = nve_dm_c_append_str(buf, cap, pos, "+");
    pos = nve_dm_c_append_str(buf, cap, pos, "Super");
  }
  if (pos > 0u) pos = nve_dm_c_append_str(buf, cap, pos, "+");
  switch (acc->key_kind) {
    case NVE_DM_KEY_ASCII: {
      char ch[2];
      ch[0] = (char)acc->key_value;
      ch[1] = '\0';
      pos = nve_dm_c_append_str(buf, cap, pos, ch);
      break;
    }
    case NVE_DM_KEY_FUNCTION: {
      char fn[5];
      fn[0] = 'F';
      if (acc->key_value >= 10u) {
        fn[1] = (char)('0' + (acc->key_value / 10u));
        fn[2] = (char)('0' + (acc->key_value % 10u));
        fn[3] = '\0';
      } else {
        fn[1] = (char)('0' + acc->key_value);
        fn[2] = '\0';
      }
      pos = nve_dm_c_append_str(buf, cap, pos, fn);
      break;
    }
    case NVE_DM_KEY_ENTER: pos = nve_dm_c_append_str(buf, cap, pos, "ENTER"); break;
    case NVE_DM_KEY_ESCAPE: pos = nve_dm_c_append_str(buf, cap, pos, "ESCAPE"); break;
    case NVE_DM_KEY_TAB: pos = nve_dm_c_append_str(buf, cap, pos, "TAB"); break;
    case NVE_DM_KEY_SPACE: pos = nve_dm_c_append_str(buf, cap, pos, "SPACE"); break;
    case NVE_DM_KEY_BACKSPACE: pos = nve_dm_c_append_str(buf, cap, pos, "BACKSPACE"); break;
    case NVE_DM_KEY_DELETE: pos = nve_dm_c_append_str(buf, cap, pos, "DELETE"); break;
    case NVE_DM_KEY_INSERT: pos = nve_dm_c_append_str(buf, cap, pos, "INSERT"); break;
    case NVE_DM_KEY_HOME: pos = nve_dm_c_append_str(buf, cap, pos, "HOME"); break;
    case NVE_DM_KEY_END: pos = nve_dm_c_append_str(buf, cap, pos, "END"); break;
    case NVE_DM_KEY_PAGE_UP: pos = nve_dm_c_append_str(buf, cap, pos, "PAGEUP"); break;
    case NVE_DM_KEY_PAGE_DOWN: pos = nve_dm_c_append_str(buf, cap, pos, "PAGEDOWN"); break;
    case NVE_DM_KEY_UP: pos = nve_dm_c_append_str(buf, cap, pos, "UP"); break;
    case NVE_DM_KEY_DOWN: pos = nve_dm_c_append_str(buf, cap, pos, "DOWN"); break;
    case NVE_DM_KEY_LEFT: pos = nve_dm_c_append_str(buf, cap, pos, "LEFT"); break;
    case NVE_DM_KEY_RIGHT: pos = nve_dm_c_append_str(buf, cap, pos, "RIGHT"); break;
    default: break;
  }
  return pos;
}

#ifdef __cplusplus
}
#endif

#endif /* NVE_DESKTOP_MENU_HELPERS_C_H */
