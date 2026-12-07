/* Zero-alloc portable accelerator parser, Win32 VK mapper, and non-macOS formatter
 * for `nativeview-desktop-menu` C11/ObjC/C++20 cores. */
#ifndef NV_DESKTOP_MENU_ACCEL_C_H
#define NV_DESKTOP_MENU_ACCEL_C_H

#include "helpers_c.h"

#ifdef __cplusplus
extern "C" {
#endif

static inline uint8_t nv_dm_c_parse_key_token(
    const uint8_t* tok,
    size_t len,
    uint8_t* out_kind,
    uint8_t* out_val) {
  *out_kind = NV_DM_KEY_NONE;
  *out_val = 0u;
  if (len == 0u) return 0u;
  if (len == 1u) {
    uint8_t ch = tok[0];
    if (nv_dm_c_ascii_alnum(ch)) {
      *out_kind = NV_DM_KEY_ASCII;
      *out_val = nv_dm_c_ascii_upper(ch);
      return 1u;
    }
    if (ch == ',' || ch == '.' || ch == '/' || ch == ';' || ch == '\'' || ch == '[' ||
        ch == ']' || ch == '\\' || ch == '-' || ch == '=' || ch == '`' || ch == '+') {
      *out_kind = NV_DM_KEY_ASCII;
      *out_val = ch;
      return 1u;
    }
    return 0u;
  }
  if (len == 4u && nv_dm_c_ieq(tok, 3u, "Key") && nv_dm_c_ascii_alpha(tok[3])) {
    *out_kind = NV_DM_KEY_ASCII;
    *out_val = nv_dm_c_ascii_upper(tok[3]);
    return 1u;
  }
  if (len == 6u && nv_dm_c_ieq(tok, 5u, "Digit") && nv_dm_c_ascii_digit(tok[5])) {
    *out_kind = NV_DM_KEY_ASCII;
    *out_val = tok[5];
    return 1u;
  }
  if ((len == 2u || len == 3u) && (tok[0] == 'F' || tok[0] == 'f') &&
      nv_dm_c_ascii_digit(tok[1]) && (len == 2u || nv_dm_c_ascii_digit(tok[2]))) {
    int n = (len == 2u) ? (int)(tok[1] - '0') : ((int)(tok[1] - '0') * 10 + (int)(tok[2] - '0'));
    if (n < 1 || n > 24) return 0u;
    *out_kind = NV_DM_KEY_FUNCTION;
    *out_val = (uint8_t)n;
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "ENTER") || nv_dm_c_ieq(tok, len, "RETURN")) {
    *out_kind = NV_DM_KEY_ENTER;
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "ESCAPE") || nv_dm_c_ieq(tok, len, "ESC")) {
    *out_kind = NV_DM_KEY_ESCAPE;
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "TAB")) {
    *out_kind = NV_DM_KEY_TAB;
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "SPACE") || nv_dm_c_ieq(tok, len, "SPACEBAR")) {
    *out_kind = NV_DM_KEY_SPACE;
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "BACKSPACE")) {
    *out_kind = NV_DM_KEY_BACKSPACE;
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "DELETE") || nv_dm_c_ieq(tok, len, "DEL")) {
    *out_kind = NV_DM_KEY_DELETE;
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "INSERT") || nv_dm_c_ieq(tok, len, "INS")) {
    *out_kind = NV_DM_KEY_INSERT;
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "HOME")) {
    *out_kind = NV_DM_KEY_HOME;
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "END")) {
    *out_kind = NV_DM_KEY_END;
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "PAGEUP") || nv_dm_c_ieq(tok, len, "PGUP")) {
    *out_kind = NV_DM_KEY_PAGE_UP;
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "PAGEDOWN") || nv_dm_c_ieq(tok, len, "PGDN")) {
    *out_kind = NV_DM_KEY_PAGE_DOWN;
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "UP") || nv_dm_c_ieq(tok, len, "ARROWUP")) {
    *out_kind = NV_DM_KEY_UP;
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "DOWN") || nv_dm_c_ieq(tok, len, "ARROWDOWN")) {
    *out_kind = NV_DM_KEY_DOWN;
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "LEFT") || nv_dm_c_ieq(tok, len, "ARROWLEFT")) {
    *out_kind = NV_DM_KEY_LEFT;
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "RIGHT") || nv_dm_c_ieq(tok, len, "ARROWRIGHT")) {
    *out_kind = NV_DM_KEY_RIGHT;
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "PLUS")) {
    *out_kind = NV_DM_KEY_ASCII;
    *out_val = '+';
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "MINUS")) {
    *out_kind = NV_DM_KEY_ASCII;
    *out_val = '-';
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "EQUAL") || nv_dm_c_ieq(tok, len, "EQUALS")) {
    *out_kind = NV_DM_KEY_ASCII;
    *out_val = '=';
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "COMMA")) {
    *out_kind = NV_DM_KEY_ASCII;
    *out_val = ',';
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "PERIOD") || nv_dm_c_ieq(tok, len, "DOT")) {
    *out_kind = NV_DM_KEY_ASCII;
    *out_val = '.';
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "SLASH")) {
    *out_kind = NV_DM_KEY_ASCII;
    *out_val = '/';
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "BACKSLASH")) {
    *out_kind = NV_DM_KEY_ASCII;
    *out_val = '\\';
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "SEMICOLON")) {
    *out_kind = NV_DM_KEY_ASCII;
    *out_val = ';';
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "QUOTE") || nv_dm_c_ieq(tok, len, "APOSTROPHE")) {
    *out_kind = NV_DM_KEY_ASCII;
    *out_val = '\'';
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "BRACKETLEFT")) {
    *out_kind = NV_DM_KEY_ASCII;
    *out_val = '[';
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "BRACKETRIGHT")) {
    *out_kind = NV_DM_KEY_ASCII;
    *out_val = ']';
    return 1u;
  }
  if (nv_dm_c_ieq(tok, len, "BACKQUOTE") || nv_dm_c_ieq(tok, len, "GRAVE")) {
    *out_kind = NV_DM_KEY_ASCII;
    *out_val = '`';
    return 1u;
  }
  return 0u;
}

static inline uint8_t nv_dm_c_parse_accelerator(
    const uint8_t* spec,
    size_t spec_len,
    NvDmCParsedAccel* out) {
  if (out == NULL) return 0u;
  memset(out, 0, sizeof(*out));
  if (spec == NULL || spec_len == 0u) return 0u;

  size_t s = 0u;
  size_t e = spec_len;
  while (s < e && nv_dm_c_ascii_ws(spec[s])) ++s;
  while (e > s && nv_dm_c_ascii_ws(spec[e - 1u])) --e;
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
    out->key_kind = NV_DM_KEY_ASCII;
    out->key_value = '+';
  }

  size_t pos = 0u;
  while (pos < prefix_len) {
    size_t next = pos;
    while (next < prefix_len && cur[next] != '+') ++next;
    uint8_t is_last = (next == prefix_len && !explicit_plus) ? 1u : 0u;
    size_t ts = pos;
    size_t te = next;
    while (ts < te && nv_dm_c_ascii_ws(cur[ts])) ++ts;
    while (te > ts && nv_dm_c_ascii_ws(cur[te - 1u])) --te;
    if (ts >= te) return 0u;

    const uint8_t* tok = cur + ts;
    size_t tok_len = te - ts;
    if (is_last) {
      if (!nv_dm_c_parse_key_token(tok, tok_len, &out->key_kind, &out->key_value)) {
        return 0u;
      }
    } else if (nv_dm_c_ieq(tok, tok_len, "CmdOrCtrl") ||
               nv_dm_c_ieq(tok, tok_len, "CommandOrControl")) {
      if (out->cmd_or_ctrl) return 0u;
      out->cmd_or_ctrl = 1u;
    } else if (nv_dm_c_ieq(tok, tok_len, "Ctrl") || nv_dm_c_ieq(tok, tok_len, "Control")) {
      if (out->ctrl) return 0u;
      out->ctrl = 1u;
    } else if (nv_dm_c_ieq(tok, tok_len, "Shift")) {
      if (out->shift) return 0u;
      out->shift = 1u;
    } else if (nv_dm_c_ieq(tok, tok_len, "Alt") || nv_dm_c_ieq(tok, tok_len, "Option")) {
      if (out->alt) return 0u;
      out->alt = 1u;
    } else if (nv_dm_c_ieq(tok, tok_len, "Cmd") || nv_dm_c_ieq(tok, tok_len, "Command") ||
               nv_dm_c_ieq(tok, tok_len, "Meta") || nv_dm_c_ieq(tok, tok_len, "Super")) {
      if (out->meta) return 0u;
      out->meta = 1u;
    } else {
      return 0u;
    }

    if (next == prefix_len) break;
    pos = next + 1u;
  }

  return out->key_kind != NV_DM_KEY_NONE ? 1u : 0u;
}

static inline uint16_t nv_dm_c_accel_win_vk(const NvDmCParsedAccel* acc) {
  if (acc == NULL) return 0u;
  switch (acc->key_kind) {
    case NV_DM_KEY_ASCII: {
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
    case NV_DM_KEY_FUNCTION:
      if (acc->key_value >= 1u && acc->key_value <= 24u) {
        return (uint16_t)(0x70u + (unsigned)(acc->key_value - 1u));
      }
      return 0u;
    case NV_DM_KEY_ENTER: return 0x0Du;
    case NV_DM_KEY_ESCAPE: return 0x1Bu;
    case NV_DM_KEY_TAB: return 0x09u;
    case NV_DM_KEY_SPACE: return 0x20u;
    case NV_DM_KEY_BACKSPACE: return 0x08u;
    case NV_DM_KEY_DELETE: return 0x2Eu;
    case NV_DM_KEY_INSERT: return 0x2Du;
    case NV_DM_KEY_HOME: return 0x24u;
    case NV_DM_KEY_END: return 0x23u;
    case NV_DM_KEY_PAGE_UP: return 0x21u;
    case NV_DM_KEY_PAGE_DOWN: return 0x22u;
    case NV_DM_KEY_UP: return 0x26u;
    case NV_DM_KEY_DOWN: return 0x28u;
    case NV_DM_KEY_LEFT: return 0x25u;
    case NV_DM_KEY_RIGHT: return 0x27u;
    default: return 0u;
  }
}

static inline size_t nv_dm_c_append_str(char* buf, size_t cap, size_t pos, const char* s) {
  while (*s != '\0' && pos + 1u < cap) {
    buf[pos++] = *s++;
  }
  if (cap > 0u) buf[pos] = '\0';
  return pos;
}

static inline size_t nv_dm_c_format_accel_non_macos(
    const NvDmCParsedAccel* acc,
    char* buf,
    size_t cap) {
  if (acc == NULL || buf == NULL || cap == 0u) return 0u;
  buf[0] = '\0';
  size_t pos = 0u;
  if (acc->ctrl || acc->cmd_or_ctrl) {
    pos = nv_dm_c_append_str(buf, cap, pos, "Ctrl");
  }
  if (acc->alt) {
    if (pos > 0u) pos = nv_dm_c_append_str(buf, cap, pos, "+");
    pos = nv_dm_c_append_str(buf, cap, pos, "Alt");
  }
  if (acc->shift) {
    if (pos > 0u) pos = nv_dm_c_append_str(buf, cap, pos, "+");
    pos = nv_dm_c_append_str(buf, cap, pos, "Shift");
  }
  if (acc->meta) {
    if (pos > 0u) pos = nv_dm_c_append_str(buf, cap, pos, "+");
    pos = nv_dm_c_append_str(buf, cap, pos, "Super");
  }
  if (pos > 0u) pos = nv_dm_c_append_str(buf, cap, pos, "+");
  switch (acc->key_kind) {
    case NV_DM_KEY_ASCII: {
      char ch[2];
      ch[0] = (char)acc->key_value;
      ch[1] = '\0';
      pos = nv_dm_c_append_str(buf, cap, pos, ch);
      break;
    }
    case NV_DM_KEY_FUNCTION: {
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
      pos = nv_dm_c_append_str(buf, cap, pos, fn);
      break;
    }
    case NV_DM_KEY_ENTER: pos = nv_dm_c_append_str(buf, cap, pos, "ENTER"); break;
    case NV_DM_KEY_ESCAPE: pos = nv_dm_c_append_str(buf, cap, pos, "ESCAPE"); break;
    case NV_DM_KEY_TAB: pos = nv_dm_c_append_str(buf, cap, pos, "TAB"); break;
    case NV_DM_KEY_SPACE: pos = nv_dm_c_append_str(buf, cap, pos, "SPACE"); break;
    case NV_DM_KEY_BACKSPACE: pos = nv_dm_c_append_str(buf, cap, pos, "BACKSPACE"); break;
    case NV_DM_KEY_DELETE: pos = nv_dm_c_append_str(buf, cap, pos, "DELETE"); break;
    case NV_DM_KEY_INSERT: pos = nv_dm_c_append_str(buf, cap, pos, "INSERT"); break;
    case NV_DM_KEY_HOME: pos = nv_dm_c_append_str(buf, cap, pos, "HOME"); break;
    case NV_DM_KEY_END: pos = nv_dm_c_append_str(buf, cap, pos, "END"); break;
    case NV_DM_KEY_PAGE_UP: pos = nv_dm_c_append_str(buf, cap, pos, "PAGEUP"); break;
    case NV_DM_KEY_PAGE_DOWN: pos = nv_dm_c_append_str(buf, cap, pos, "PAGEDOWN"); break;
    case NV_DM_KEY_UP: pos = nv_dm_c_append_str(buf, cap, pos, "UP"); break;
    case NV_DM_KEY_DOWN: pos = nv_dm_c_append_str(buf, cap, pos, "DOWN"); break;
    case NV_DM_KEY_LEFT: pos = nv_dm_c_append_str(buf, cap, pos, "LEFT"); break;
    case NV_DM_KEY_RIGHT: pos = nv_dm_c_append_str(buf, cap, pos, "RIGHT"); break;
    default: break;
  }
  return pos;
}

#ifdef __cplusplus
}
#endif

#endif /* NV_DESKTOP_MENU_ACCEL_C_H */
