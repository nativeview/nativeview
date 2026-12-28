/* Single-source C11 guest proxy URI parser, hostname guard, and WebRTC-disable script shared by
 * C++20 desktop leaves (GTK/Qt/Windows) and Apple Objective-C core (`NativeViewWebViewAppleCore`). */
#ifndef NV_WEBVIEW_PROXY_C_H
#define NV_WEBVIEW_PROXY_C_H

#include "nv_webview_policy.generated.h"

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>

/* Removes/freezes WebRTC constructors on `globalThis` so guests cannot bypass HTTP CONNECT. */
#define NV_WEBVIEW_DISABLE_WEBRTC_JS \
  "(function(){'use strict';var g=globalThis;" \
  "['RTCPeerConnection','webkitRTCPeerConnection','mozRTCPeerConnection'," \
  "'RTCSessionDescription','RTCIceCandidate'].forEach(function(k){" \
  "try{Object.defineProperty(g,k,{value:undefined,writable:false,configurable:false});}" \
  "catch(_){try{delete g[k];}catch(__){}}});})();"

typedef struct NvWebViewProxyParts {
  const char* user;
  size_t user_len;
  const char* password;
  size_t password_len;
  uint16_t port;
  const char* realm;
  size_t realm_len;
  const char* partition;
  size_t partition_len;
} NvWebViewProxyParts;

static inline bool nv_webview_is_valid_partition_part(const char* s, size_t len) {
  if (s == NULL || len == 0u || len > (size_t)NV_WEBVIEW_MAX_DATA_PARTITION_BYTES) return false;
  if (len == 1u && s[0] == '.') return false;
  bool prev_dot = false;
  for (size_t i = 0u; i < len; ++i) {
    const unsigned char c = (unsigned char)s[i];
    const bool alnum = (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') ||
                       (c >= '0' && c <= '9');
    if (!(alnum || c == '.' || c == '_' || c == '-')) return false;
    if (c == '.') {
      if (prev_dot) return false;
      prev_dot = true;
    } else {
      prev_dot = false;
    }
  }
  return true;
}

static inline bool nv_webview_parse_proxy_uri(const char* s, size_t len, NvWebViewProxyParts* out) {
  static const char kScheme[] = "http://";
  static const char kHost[] = "@127.0.0.1:";
  const size_t kSchemeLen = sizeof(kScheme) - 1u;
  const size_t kHostLen = sizeof(kHost) - 1u;
  if (s == NULL || out == NULL || len <= kSchemeLen + kHostLen ||
      len > (size_t)NV_WEBVIEW_MAX_DATA_PARTITION_BYTES || memcmp(s, kScheme, kSchemeLen) != 0) {
    return false;
  }
  const char* p = s + kSchemeLen;
  const size_t n = len - kSchemeLen;
  size_t colon = 0u;
  while (colon < n && p[colon] != ':') ++colon;
  size_t at = colon + 1u;
  while (at + kHostLen <= n && memcmp(p + at, kHost, kHostLen) != 0) ++at;
  if (colon == 0u || at + kHostLen >= n) return false;
  size_t slash = at + kHostLen;
  while (slash < n && p[slash] != '/') ++slash;
  if (slash == at + kHostLen || slash >= n) return false;

  uint32_t port = 0u;
  for (size_t i = at + kHostLen; i < slash; ++i) {
    const unsigned char c = (unsigned char)p[i];
    if (c < '0' || c > '9') return false;
    port = port * 10u + (uint32_t)(c - '0');
    if (port > 65535u) return false;
  }
  if (port == 0u) return false;

  const char* tail = p + slash + 1u;
  const size_t tail_len = n - slash - 1u;
  size_t sep = 0u;
  while (sep < tail_len && tail[sep] != '/') ++sep;
  if (sep == 0u || sep + 1u >= tail_len) return false;

  const char* user = p;
  const size_t user_len = colon;
  const char* pass = p + colon + 1u;
  const size_t pass_len = at - colon - 1u;
  const char* realm = tail;
  const size_t realm_len = sep;
  const char* part = tail + sep + 1u;
  const size_t part_len = tail_len - sep - 1u;
  if (!nv_webview_is_valid_partition_part(user, user_len) ||
      !nv_webview_is_valid_partition_part(pass, pass_len) ||
      !nv_webview_is_valid_partition_part(realm, realm_len) ||
      !nv_webview_is_valid_partition_part(part, part_len)) {
    return false;
  }
  out->user = user;
  out->user_len = user_len;
  out->password = pass;
  out->password_len = pass_len;
  out->port = (uint16_t)port;
  out->realm = realm;
  out->realm_len = realm_len;
  out->partition = part;
  out->partition_len = part_len;
  return true;
}

/* Defense-in-depth host allowlist for guest WebViews: requires a multi-label ASCII DNS name
 * (`[A-Za-z0-9.-]`), rejects `:`, `[`, `]`, `localhost`, `.localhost`, empty labels, and any
 * numeric/hex/octal IPv4 literal (whose final label starts with an ASCII digit). */
static inline bool nv_webview_is_guest_allowed_hostname(const char* host, size_t len) {
  if (host == NULL) return false;
  while (len > 0u && host[len - 1u] == '.') --len;
  if (len == 0u || host[0] == '.') return false;
  size_t last_dot = len;
  bool prev_dot = false;
  for (size_t i = 0u; i < len; ++i) {
    const unsigned char c = (unsigned char)host[i];
    const bool ok = (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') ||
                    (c >= '0' && c <= '9') || c == '.' || c == '-';
    if (!ok) return false;
    if (c == '.') {
      if (prev_dot) return false;
      prev_dot = true;
      last_dot = i;
    } else {
      prev_dot = false;
    }
  }
  if (last_dot == len || last_dot + 1u >= len) return false;
  const char* tld = host + last_dot + 1u;
  const size_t tld_len = len - last_dot - 1u;
  const unsigned char first = (unsigned char)tld[0];
  if (!((first >= 'A' && first <= 'Z') || (first >= 'a' && first <= 'z'))) {
    return false;
  }
  if (tld_len == 9u) {
    static const char kLocal[] = "localhost";
    bool match = true;
    for (size_t i = 0u; i < 9u; ++i) {
      unsigned char c = (unsigned char)tld[i];
      if (c >= 'A' && c <= 'Z') c = (unsigned char)(c + ('a' - 'A'));
      if (c != (unsigned char)kLocal[i]) {
        match = false;
        break;
      }
    }
    if (match) return false;
  }
  return true;
}

static inline bool nv_webview_ascii_starts_with_ci(const char* s, size_t len, const char* prefix,
                                                   size_t prefix_len) {
  if (len < prefix_len) return false;
  for (size_t i = 0u; i < prefix_len; ++i) {
    unsigned char a = (unsigned char)s[i];
    unsigned char b = (unsigned char)prefix[i];
    if (a >= 'A' && a <= 'Z') a = (unsigned char)(a + ('a' - 'A'));
    if (b >= 'A' && b <= 'Z') b = (unsigned char)(b + ('a' - 'A'));
    if (a != b) return false;
  }
  return true;
}

/* Defense-in-depth guest resource URL allowlist: allows `about:blank`, `data:text/html*`, or
 * `http(s)`/`ws(s)` URLs whose authority host passes `nv_webview_is_guest_allowed_hostname`. */
static inline bool nv_webview_is_allowed_guest_resource_url(const char* url, size_t len) {
  if (url == NULL || len == 0u) return false;
  if (len == 11u && nv_webview_ascii_starts_with_ci(url, len, "about:blank", 11u)) return true;
  if (nv_webview_ascii_starts_with_ci(url, len, "data:text/html", 14u)) return true;
  size_t off = 0u;
  if (nv_webview_ascii_starts_with_ci(url, len, "https://", 8u)) off = 8u;
  else if (nv_webview_ascii_starts_with_ci(url, len, "wss://", 6u)) off = 6u;
  else if (nv_webview_ascii_starts_with_ci(url, len, "http://", 7u)) off = 7u;
  else if (nv_webview_ascii_starts_with_ci(url, len, "ws://", 5u)) off = 5u;
  else return false;
  const char* rest = url + off;
  const size_t rest_len = len - off;
  size_t auth_end = 0u;
  while (auth_end < rest_len && rest[auth_end] != '/' && rest[auth_end] != '?' &&
         rest[auth_end] != '#') {
    ++auth_end;
  }
  size_t host_start = 0u;
  for (size_t i = 0u; i < auth_end; ++i) {
    if (rest[i] == '@') host_start = i + 1u;
  }
  if (host_start >= auth_end || rest[host_start] == '[') return false;
  size_t host_end = auth_end;
  for (size_t i = auth_end; i > host_start; --i) {
    if (rest[i - 1u] == ':') {
      host_end = i - 1u;
      break;
    }
  }
  return nv_webview_is_guest_allowed_hostname(rest + host_start, host_end - host_start);
}

#endif
