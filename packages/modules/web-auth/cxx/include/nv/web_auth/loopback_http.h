#ifndef NV_WEB_AUTH_LOOPBACK_HTTP_H
#define NV_WEB_AUTH_LOOPBACK_HTTP_H

#include <nv/web_auth/validation.h>

#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NV_WEB_AUTH_LOOPBACK_MAX_REJECTED_REQUESTS 32u
#define NV_WEB_AUTH_LOOPBACK_CLIENT_TIMEOUT_MS 5000

static const char kNvWebAuthLoopbackSuccessHtml[] =
    "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">"
    "<title>Authentication Complete</title></head>"
    "<body><h1>Authentication complete</h1>"
    "<p>You may close this window.</p></body></html>";

static inline int nv_web_auth_is_http_scheme(const uint8_t* scheme, size_t len) {
  return scheme != NULL && nv_web_auth_eq_ascii_ci(scheme, len, "http");
}

/* Rewrites RFC 8252 ephemeral port placeholders (`127.0.0.1:0` or percent-encoded
 * `127.0.0.1%3A0` / `127.0.0.1%3a0`) to the actual bound loopback port. */
static inline char* nv_web_auth_build_launch_url(const uint8_t* url, size_t url_len, uint16_t port) {
  char port_buf[16];
  int port_len = snprintf(port_buf, sizeof(port_buf), "%u", (unsigned)port);
  if (port_len <= 0) return NULL;

  /* Worst-case expansion: every ":0" (2 bytes) expands to ":65535" (+4 bytes). */
  size_t cap = url_len + (url_len / 2u + 1u) * 5u + 16u;
  char* out = (char*)malloc(cap);
  if (out == NULL) return NULL;

  size_t i = 0u;
  size_t w = 0u;
  while (i < url_len) {
    if (i + 11u <= url_len && memcmp(url + i, "127.0.0.1:0", 11u) == 0 &&
        (i + 11u == url_len || url[i + 11u] < (uint8_t)'0' || url[i + 11u] > (uint8_t)'9')) {
      memcpy(out + w, "127.0.0.1:", 10u);
      w += 10u;
      memcpy(out + w, port_buf, (size_t)port_len);
      w += (size_t)port_len;
      i += 11u;
      continue;
    }
    if (i + 13u <= url_len && memcmp(url + i, "127.0.0.1%3", 11u) == 0 &&
        (url[i + 11u] == (uint8_t)'A' || url[i + 11u] == (uint8_t)'a') &&
        url[i + 12u] == (uint8_t)'0' &&
        (i + 13u == url_len || url[i + 13u] < (uint8_t)'0' || url[i + 13u] > (uint8_t)'9')) {
      memcpy(out + w, url + i, 12u);
      w += 12u;
      memcpy(out + w, port_buf, (size_t)port_len);
      w += (size_t)port_len;
      i += 13u;
      continue;
    }
    out[w++] = (char)url[i++];
  }
  out[w] = '\0';
  return out;
}

/* Explicit byte-length scan for `\r\n\r\n` (safe against embedded NUL bytes). */
static inline int nv_web_auth_find_http_headers_end(const char* buf, size_t len) {
  if (buf == NULL || len < 4u) return 0;
  for (size_t i = 0u; i + 3u < len; ++i) {
    if (buf[i] == '\r' && buf[i + 1u] == '\n' && buf[i + 2u] == '\r' && buf[i + 3u] == '\n') {
      return 1;
    }
  }
  return 0;
}

/* Parses an HTTP/1.0 or HTTP/1.1 GET request target from `buf[0..len]`. */
static inline int nv_web_auth_parse_http_get_target(
    const char* buf,
    size_t len,
    const char** out_target,
    size_t* out_target_len) {
  const char* line_end = NULL;
  for (size_t i = 0u; i + 1u < len; ++i) {
    if (buf[i] == '\r' && buf[i + 1u] == '\n') {
      line_end = buf + i;
      break;
    }
  }
  if (line_end == NULL) return 0;
  size_t line_len = (size_t)(line_end - buf);
  /* Minimum: "GET / HTTP/1.0" = 14 bytes. */
  if (line_len < 14u || memcmp(buf, "GET ", 4u) != 0) return 0;

  const char* target = buf + 4u;
  const char* sp = (const char*)memchr(target, ' ', line_len - 4u);
  if (sp == NULL || sp == target) return 0;
  size_t target_len = (size_t)(sp - target);
  if (target[0] != '/') return 0;
  if (!nv_web_auth_has_valid_url_chars((const uint8_t*)target, target_len)) return 0;

  const char* ver = sp + 1;
  size_t ver_len = (size_t)(line_end - ver);
  if (ver_len != 8u ||
      (memcmp(ver, "HTTP/1.1", 8u) != 0 && memcmp(ver, "HTTP/1.0", 8u) != 0)) {
    return 0;
  }

  *out_target = target;
  *out_target_len = target_len;
  return 1;
}

static inline int nv_web_auth_format_http_header(
    char* header,
    size_t header_cap,
    int status_code,
    const char* reason,
    size_t body_len) {
  int hdr_len = snprintf(
      header,
      header_cap,
      "HTTP/1.1 %d %s\r\n"
      "Content-Type: text/html; charset=utf-8\r\n"
      "Content-Length: %zu\r\n"
      "Cache-Control: no-store\r\n"
      "Connection: close\r\n\r\n",
      status_code,
      reason,
      body_len);
  return (hdr_len > 0 && (size_t)hdr_len < header_cap) ? hdr_len : 0;
}

/* Builds and validates `http://127.0.0.1:<port><target>`. Returns HTTP status:
 * 200 on success (caller owns `*out_url`), 414 if too long, 400 if invalid, 500 on OOM. */
static inline int nv_web_auth_build_callback_url(
    uint16_t port,
    const char* target,
    size_t target_len,
    char** out_url,
    size_t* out_len) {
  *out_url = NULL;
  *out_len = 0u;
  size_t cb_cap = 32u + target_len;
  if (cb_cap > (size_t)NV_MAX_WEB_AUTH_CALLBACK_URL_BYTES + 1u) {
    return 414;
  }
  char* buf = (char*)malloc(cb_cap);
  if (buf == NULL) return 500;
  int prefix_len = snprintf(buf, cb_cap, "http://127.0.0.1:%u", (unsigned)port);
  if (prefix_len <= 0 ||
      (size_t)prefix_len + target_len > (size_t)NV_MAX_WEB_AUTH_CALLBACK_URL_BYTES) {
    free(buf);
    return 414;
  }
  memcpy(buf + prefix_len, target, target_len);
  size_t total = (size_t)prefix_len + target_len;
  buf[total] = '\0';
  if (!nv_web_auth_validate_callback_url(
          (const uint8_t*)buf, total, (const uint8_t*)"http", 4u)) {
    free(buf);
    return 400;
  }
  *out_url = buf;
  *out_len = total;
  return 200;
}

#ifdef __cplusplus
}
#endif

#endif /* NV_WEB_AUTH_LOOPBACK_HTTP_H */
