/* NV host runtime: single-source compile-time + runtime gate for private OS APIs.
 *
 * Every private OS API call site across Apple backends, modules, and fast-launch helpers checks
 * `#if NV_ALLOW_PRIVATE_APIS` (compile-time strip for App Store / strict-public builds via
 * `-DNV_ALLOW_PRIVATE_APIS=0`) and `nv_private_apis_allowed()` (runtime opt-out via
 * `NV_ALLOW_PRIVATE_APIS=0|false|no|off`).
 */
#ifndef NV_HOST_PRIVATE_API_H
#define NV_HOST_PRIVATE_API_H

#include <stdbool.h>
#include <stdlib.h>

#ifndef NV_ALLOW_PRIVATE_APIS
#define NV_ALLOW_PRIVATE_APIS 1
#endif

#define NV_ALLOW_PRIVATE_APIS_ENV "NV_ALLOW_PRIVATE_APIS"

static inline bool nv_private_api_ascii_eq_ci(const char* a, const char* b) {
  for (; *a != '\0' && *b != '\0'; ++a, ++b) {
    unsigned char ca = (unsigned char)*a;
    unsigned char cb = (unsigned char)*b;
    if (ca >= 'A' && ca <= 'Z') ca = (unsigned char)(ca + ('a' - 'A'));
    if (cb >= 'A' && cb <= 'Z') cb = (unsigned char)(cb + ('a' - 'A'));
    if (ca != cb) return false;
  }
  return *a == '\0' && *b == '\0';
}

/* Returns `true` when private OS APIs may be probed/called, or `false` when disabled at compile
 * time (`-DNV_ALLOW_PRIVATE_APIS=0`) or runtime (`NV_ALLOW_PRIVATE_APIS=0|false|no|off`). */
static inline bool nv_private_apis_allowed(void) {
#if !NV_ALLOW_PRIVATE_APIS
  return false;
#else
  const char* env = getenv(NV_ALLOW_PRIVATE_APIS_ENV);
  if (env == NULL || env[0] == '\0') return true;
  if (nv_private_api_ascii_eq_ci(env, "0") || nv_private_api_ascii_eq_ci(env, "false") ||
      nv_private_api_ascii_eq_ci(env, "no") || nv_private_api_ascii_eq_ci(env, "off")) {
    return false;
  }
  return true;
#endif
}

#endif /* NV_HOST_PRIVATE_API_H */
