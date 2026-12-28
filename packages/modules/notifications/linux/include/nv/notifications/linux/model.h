/* Pure-C11 (libc only) state model of the Linux notifications core: owned request copies, the
 * delivered-notification tracker, and the trigger scheduler table plus calendar math. Kept free of
 * GLib so the logic is unit-tested on every POSIX host. */
#ifndef NV_NOTIFICATIONS_LINUX_MODEL_H
#define NV_NOTIFICATIONS_LINUX_MODEL_H

#include <nv/notifications/NotificationsHybridAbi.generated.h>
#include <nv/notifications/nv_notifications_core_abi.generated.h>
#include <nv/notifications/validation.h>

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ---- Owned request (request.c) ------------------------------------------------------------- */

/* Deep, sanitized copy of a show request. `req` views point into the single heap `blob`, so the
 * struct itself may be moved freely (tables `memmove` entries). */
typedef struct NvLinuxOwnedRequest {
  NvNotifCShowRequest req;
  void* blob;
} NvLinuxOwnedRequest;

static inline int nv_linux_trigger_valid(const NvNotifCTrigger* t) {
  return nv_notif_validate_trigger(t->kind, t->value_i64, t->hour, t->minute, t->weekday,
                                   t->repeats != 0u);
}

/* Full v2 validation (mirrors Rust `validate_notification_request` for every field the C ABI
 * carries). Returns 1 when valid. */
int nv_linux_request_validate(const NvNotifCShowRequest* req);

/* Validates, sanitizes (control/Bidi stripping, invisible subtitle -> absent), and deep-copies
 * `src`. Returns 1 on success; `out` is zeroed on failure. */
int nv_linux_request_clone(const NvNotifCShowRequest* src, NvLinuxOwnedRequest* out);

/* Deep-copies an already-owned request (no re-validation). */
int nv_linux_request_dup(const NvLinuxOwnedRequest* src, NvLinuxOwnedRequest* out);

void nv_linux_request_free(NvLinuxOwnedRequest* r);

static inline int nv_linux_str_eq(NvNotifCStr a, const uint8_t* ptr, size_t len) {
  return a.len == len && (len == 0u || memcmp(a.ptr, ptr, len) == 0);
}

/* Strided walk over `count` `NvLinuxOwnedRequest` fields `stride` bytes apart (the delivered
 * tracker and the schedule). `find` returns the index of the entry whose request id is `id`, or
 * -1; `free_all` releases every entry's request. */
long nv_linux_owned_find(const NvLinuxOwnedRequest* first, size_t count, size_t stride,
                         const uint8_t* id, size_t id_len);
void nv_linux_owned_free_all(NvLinuxOwnedRequest* first, size_t count, size_t stride);

#define NV_LINUX_OWNED_FIND(tbl, id, id_len) \
  nv_linux_owned_find(&(tbl)->entries[0].owned, (tbl)->count, sizeof((tbl)->entries[0]), (id), (id_len))
#define NV_LINUX_OWNED_CLEAR(tbl)                                                                 \
  do {                                                                                            \
    nv_linux_owned_free_all(&(tbl)->entries[0].owned, (tbl)->count, sizeof((tbl)->entries[0]));  \
    (tbl)->count = 0u;                                                                            \
  } while (0)

/* ---- Delivered tracker (tracker.c) --------------------------------------------------------- */

#define NV_LINUX_TRACKER_CAP ((size_t)NV_MAX_NOTIFICATION_PENDING_LIST)
#define NV_LINUX_ACTION_PREFIX "nv.action."
#define NV_LINUX_DEFAULT_ACTION "default"

typedef struct NvLinuxTracked {
  NvLinuxOwnedRequest owned;
  uint32_t server_id;  /* `org.freedesktop.Notifications` id (0 on the portal). */
  uint8_t via_portal;
  uint8_t activated;   /* An action fired: suppress the follow-up close -> `Dismissed`. */
} NvLinuxTracked;

typedef struct NvLinuxTracker {
  NvLinuxTracked entries[NV_LINUX_TRACKER_CAP];
  size_t count;
} NvLinuxTracker;

/* Index of `id`, or -1. */
long nv_linux_tracker_find(const NvLinuxTracker* t, const uint8_t* id, size_t id_len);
/* Index of the freedesktop `server_id`, or -1 (`server_id == 0` never matches). */
long nv_linux_tracker_find_server(const NvLinuxTracker* t, uint32_t server_id);
/* 1 when `req` is a live notification whose `rev` is strictly older than the tracked live
 * notification for the same id. */
int nv_linux_tracker_is_stale_live(const NvLinuxTracker* t, const NvNotifCShowRequest* req);
/* Takes ownership of `owned`, replacing any entry with the same id. When full, the oldest entry
 * is evicted: it is moved into `*out_evicted` (the caller frees `out_evicted->owned`; the server
 * notification stays visible, it is only no longer tracked) and 1 is returned, else 0. */
int nv_linux_tracker_upsert(
    NvLinuxTracker* t, NvLinuxOwnedRequest* owned, uint32_t server_id, uint8_t via_portal,
    NvLinuxTracked* out_evicted);
/* Moves entry `idx` out into `out` (caller frees `out->owned`). */
void nv_linux_tracker_take(NvLinuxTracker* t, size_t idx, NvLinuxTracked* out);
void nv_linux_tracker_clear(NvLinuxTracker* t);

/* Formats the action key `nv.action.<index>` into `buf`; returns the length (0 on overflow). */
size_t nv_linux_action_key(size_t index, char* buf, size_t cap);
/* Parses an action key: returns 1 and sets `*out_index` when `key` is `default` (body click,
 * `NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX`) or an in-range `nv.action.<n>` without leading
 * zeros; returns 0 for anything else. */
int nv_linux_parse_action_key(const char* key, size_t action_count, uint32_t* out_index);

/* Fills `out` with a v2 event (`NV_HYBRID_NOTIFICATION_EVENT_KIND_*`) for tracked request `r`.
 * Slices borrow from `r`. */
void nv_linux_make_event(
    const NvLinuxOwnedRequest* r, uint8_t kind, uint32_t action_index, NvNotifCEvent* out);

/* Capacity of the buffer `nv_linux_reply_clean` writes. */
#define NV_LINUX_REPLY_CAP ((size_t)NV_MAX_NOTIFICATION_REPLY_BYTES)
/* Bounds OS-provided inline-reply text to `NV_MAX_NOTIFICATION_REPLY_BYTES` (on a UTF-8 boundary)
 * and strips control / Bidi characters like any body text into `dst` (`NV_LINUX_REPLY_CAP`
 * bytes). Returns the cleaned length; 0 for empty, invalid UTF-8, or all-invisible input. */
size_t nv_linux_reply_clean(const uint8_t* src, size_t len, uint8_t* dst);

/* Fills `out` for an activation of `action_index` (from `nv_linux_parse_action_key` against `r`)
 * on tracked request `r`: `Replied` with `reply` (cleaned into `reply_buf`, `NV_LINUX_REPLY_CAP`
 * bytes) when the index names a `TextInput` action and the cleaned reply has visible content,
 * else `Clicked`. `reply` may be NULL. */
void nv_linux_make_activation(const NvLinuxOwnedRequest* r, uint32_t action_index,
                              const uint8_t* reply, size_t reply_len, uint8_t* reply_buf,
                              NvNotifCEvent* out);

/* ---- Scheduler (scheduler.c) ---------------------------------------------------------------- */

#define NV_LINUX_SCHEDULE_CAP ((size_t)NV_MAX_NOTIFICATION_PENDING_LIST)
/* Each armed timer waits at most this long before re-reading the wall clock, so suspend/resume
 * and wall-clock changes never delay a fire by more than one slice. */
#define NV_LINUX_SCHEDULE_MAX_SLICE_MS 60000

typedef struct NvLinuxPending {
  NvLinuxOwnedRequest owned;
  int64_t next_fire_ms;
} NvLinuxPending;

typedef struct NvLinuxSchedule {
  NvLinuxPending entries[NV_LINUX_SCHEDULE_CAP];
  size_t count;
} NvLinuxSchedule;

/* Unix epoch milliseconds of the first fire strictly after `now_ms` for `trigger` (local time for
 * calendar kinds, DST-normalized via `mktime`). `DelaySeconds` fires at `now + value * 1000`,
 * `UnixTimestampMs` at `max(value, now)`, `Immediate` at `now`. Returns -1 when invalid. */
int64_t nv_linux_schedule_first_fire(const NvNotifCTrigger* trigger, int64_t now_ms);
/* Next fire of a repeating trigger after it fired at `fired_ms`, skipping occurrences that are
 * already in the past at `now_ms` (e.g. after suspend). Returns -1 for one-shot triggers. */
int64_t nv_linux_schedule_next_fire(const NvNotifCTrigger* trigger, int64_t fired_ms, int64_t now_ms);
/* 1 when the request must be scheduled instead of shown immediately. */
int nv_linux_schedule_is_deferred(const NvNotifCShowRequest* req);

long nv_linux_schedule_find(const NvLinuxSchedule* s, const uint8_t* id, size_t id_len);
/* Takes ownership of `owned`; replaces the same id or evicts the oldest-inserted when full. */
void nv_linux_schedule_upsert(NvLinuxSchedule* s, NvLinuxOwnedRequest* owned, int64_t next_fire_ms);
/* Removes and frees `id`; returns 1 if it existed. */
int nv_linux_schedule_remove(NvLinuxSchedule* s, const uint8_t* id, size_t id_len);
void nv_linux_schedule_clear(NvLinuxSchedule* s);
/* Earliest `next_fire_ms`, or -1 when empty. */
int64_t nv_linux_schedule_earliest(const NvLinuxSchedule* s);
/* Milliseconds to arm the next timer for: `clamp(earliest - now, 0, MAX_SLICE)`, -1 when empty. */
int64_t nv_linux_schedule_arm_delay(const NvLinuxSchedule* s, int64_t now_ms);
/* Pops every entry due at `now_ms` into `out` (deep copies, caller frees each); repeating entries
 * stay scheduled with their next fire, one-shot entries are removed. Returns the count. */
size_t nv_linux_schedule_pop_due(
    NvLinuxSchedule* s, int64_t now_ms, NvLinuxOwnedRequest* out, size_t out_cap);
/* Fills `out` (borrowing from entry `idx`) for `list_pending`. */
void nv_linux_schedule_info(const NvLinuxSchedule* s, size_t idx, NvNotifCPendingInfo* out);

#ifdef __cplusplus
}
#endif

#endif /* NV_NOTIFICATIONS_LINUX_MODEL_H */
