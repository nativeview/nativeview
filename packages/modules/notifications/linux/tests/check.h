/* Minimal always-on assertion helpers for the Linux notifications C tests. */
#ifndef NV_NOTIFICATIONS_LINUX_TESTS_CHECK_H
#define NV_NOTIFICATIONS_LINUX_TESTS_CHECK_H

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(cond)                                                              \
  do {                                                                           \
    if (!(cond)) {                                                               \
      fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #cond);  \
      exit(1);                                                                   \
    }                                                                            \
  } while (0)

#define CHECK_EQ_I64(a, b)                                                       \
  do {                                                                           \
    const long long va_ = (long long)(a);                                        \
    const long long vb_ = (long long)(b);                                        \
    if (va_ != vb_) {                                                            \
      fprintf(stderr, "%s:%d: CHECK_EQ failed: %s (%lld) != %s (%lld)\n",        \
              __FILE__, __LINE__, #a, va_, #b, vb_);                             \
      exit(1);                                                                   \
    }                                                                            \
  } while (0)

/* Compares a borrowed `NvNotifCStr` with a NUL-terminated literal (`NULL` = absent). */
#define CHECK_CSTR(s, lit)                                                       \
  do {                                                                           \
    const char* lit_ = (lit);                                                    \
    const size_t want_ = lit_ != NULL ? strlen(lit_) : 0u;                       \
    if ((s).len != want_ || (want_ > 0u && memcmp((s).ptr, lit_, want_) != 0)) { \
      fprintf(stderr, "%s:%d: CHECK_CSTR failed: %s != \"%s\" (got \"%.*s\")\n", \
              __FILE__, __LINE__, #s, lit_ != NULL ? lit_ : "<absent>",          \
              (int)(s).len, (s).ptr != NULL ? (const char*)(s).ptr : "");        \
      exit(1);                                                                   \
    }                                                                            \
  } while (0)

#define S(lit) ((NvNotifCStr){(const uint8_t*)(lit), sizeof(lit) - 1u})
/* Action with id/label literals and a `foreground` flag (reserved bytes zeroed). */
#define ACTION(id_lit, label_lit, fg) \
  ((NvNotifCAction){.id = S(id_lit), .label = S(label_lit), .foreground = (uint8_t)(fg)})
/* Inline-reply (`TextInput`) action. */
#define REPLY_ACTION(id_lit, label_lit, fg)                                    \
  ((NvNotifCAction){.id = S(id_lit), .label = S(label_lit), .foreground = (uint8_t)(fg), \
                    .kind = (uint8_t)NV_HYBRID_NOTIFICATION_ACTION_KIND_TEXT_INPUT})
#define S_NONE ((NvNotifCStr){NULL, 0u})

#endif /* NV_NOTIFICATIONS_LINUX_TESTS_CHECK_H */
