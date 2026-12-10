/* In-process trigger scheduler: next-fire math (calendar kinds via the shared `calendar.h`)
 * and the bounded pending table driven by one re-armed timer on the core's worker loop (pure C11
 * plus POSIX time functions). */
#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif

#include <nv/notifications/calendar.h>
#include <nv/notifications/linux/model.h>

#include <stdlib.h>
#include <string.h>

static int64_t nv_linux_add_ms(int64_t base, int64_t delta) {
  if (delta > 0 && base > INT64_MAX - delta) return -1;
  return base + delta;
}

int64_t nv_linux_schedule_first_fire(const NvNotifCTrigger* t, int64_t now_ms) {
  if (t == NULL || !nv_linux_trigger_valid(t)) return -1;
  switch (t->kind) {
    case NV_HYBRID_NOTIFICATION_TRIGGER_KIND_IMMEDIATE:
      return now_ms;
    case NV_HYBRID_NOTIFICATION_TRIGGER_KIND_DELAY_SECONDS:
      if (t->value_i64 > INT64_MAX / 1000) return -1;
      return nv_linux_add_ms(now_ms, t->value_i64 * 1000);
    case NV_HYBRID_NOTIFICATION_TRIGGER_KIND_UNIX_TIMESTAMP_MS:
      return t->value_i64 > now_ms ? t->value_i64 : now_ms;
    case NV_HYBRID_NOTIFICATION_TRIGGER_KIND_CALENDAR_DAILY:
      return nv_notif_calendar_after(t->hour, t->minute, 0u, now_ms);
    default:
      return nv_notif_calendar_after(t->hour, t->minute, t->weekday, now_ms);
  }
}

int64_t nv_linux_schedule_next_fire(const NvNotifCTrigger* t, int64_t fired_ms, int64_t now_ms) {
  if (t == NULL || t->repeats == 0u) return -1;
  switch (t->kind) {
    case NV_HYBRID_NOTIFICATION_TRIGGER_KIND_DELAY_SECONDS: {
      if (t->value_i64 <= 0 || t->value_i64 > INT64_MAX / 1000) return -1;
      const int64_t interval = t->value_i64 * 1000;
      int64_t steps = 1;
      if (now_ms >= fired_ms) {
        /* The unsigned difference cannot overflow even for extreme inputs. */
        const uint64_t behind = (uint64_t)now_ms - (uint64_t)fired_ms;
        const uint64_t more = behind / (uint64_t)interval + 1u;
        if (more > (uint64_t)(INT64_MAX / interval)) return -1;
        steps = (int64_t)more;
      }
      return nv_linux_add_ms(fired_ms, steps * interval);
    }
    case NV_HYBRID_NOTIFICATION_TRIGGER_KIND_CALENDAR_DAILY:
      return nv_notif_calendar_after(t->hour, t->minute, 0u,
                                     fired_ms > now_ms ? fired_ms : now_ms);
    case NV_HYBRID_NOTIFICATION_TRIGGER_KIND_CALENDAR_WEEKLY:
      return nv_notif_calendar_after(t->hour, t->minute, t->weekday,
                                     fired_ms > now_ms ? fired_ms : now_ms);
    default:
      return -1;
  }
}

int nv_linux_schedule_is_deferred(const NvNotifCShowRequest* req) {
  return req != NULL && req->has_trigger != 0u && req->trigger.kind != NV_HYBRID_NOTIFICATION_TRIGGER_KIND_IMMEDIATE;
}

long nv_linux_schedule_find(const NvLinuxSchedule* s, const uint8_t* id, size_t id_len) {
  for (size_t i = 0u; i < s->count; ++i) {
    if (nv_linux_str_eq(s->entries[i].owned.req.id, id, id_len)) return (long)i;
  }
  return -1;
}

static void nv_linux_schedule_erase(NvLinuxSchedule* s, size_t idx) {
  nv_linux_request_free(&s->entries[idx].owned);
  if (idx + 1u < s->count) {
    memmove(&s->entries[idx], &s->entries[idx + 1u], (s->count - idx - 1u) * sizeof(NvLinuxPending));
  }
  s->count -= 1u;
  memset(&s->entries[s->count], 0, sizeof(NvLinuxPending));
}

void nv_linux_schedule_upsert(NvLinuxSchedule* s, NvLinuxOwnedRequest* owned, int64_t next_fire_ms) {
  const long existing = nv_linux_schedule_find(s, owned->req.id.ptr, owned->req.id.len);
  NvLinuxPending* slot = NULL;
  if (existing >= 0) {
    slot = &s->entries[existing];
    nv_linux_request_free(&slot->owned);
  } else {
    if (s->count >= NV_LINUX_SCHEDULE_CAP) nv_linux_schedule_erase(s, 0u);
    slot = &s->entries[s->count++];
  }
  slot->owned = *owned;
  slot->next_fire_ms = next_fire_ms;
  memset(owned, 0, sizeof(*owned));
}

int nv_linux_schedule_remove(NvLinuxSchedule* s, const uint8_t* id, size_t id_len) {
  const long idx = nv_linux_schedule_find(s, id, id_len);
  if (idx < 0) return 0;
  nv_linux_schedule_erase(s, (size_t)idx);
  return 1;
}

void nv_linux_schedule_clear(NvLinuxSchedule* s) {
  for (size_t i = 0u; i < s->count; ++i) nv_linux_request_free(&s->entries[i].owned);
  s->count = 0u;
}

int64_t nv_linux_schedule_earliest(const NvLinuxSchedule* s) {
  int64_t best = -1;
  for (size_t i = 0u; i < s->count; ++i) {
    if (best < 0 || s->entries[i].next_fire_ms < best) best = s->entries[i].next_fire_ms;
  }
  return best;
}

int64_t nv_linux_schedule_arm_delay(const NvLinuxSchedule* s, int64_t now_ms) {
  const int64_t earliest = nv_linux_schedule_earliest(s);
  if (earliest < 0) return -1;
  if (earliest <= now_ms) return 0;
  const uint64_t delta = (uint64_t)earliest - (uint64_t)now_ms;
  return delta > (uint64_t)NV_LINUX_SCHEDULE_MAX_SLICE_MS ? NV_LINUX_SCHEDULE_MAX_SLICE_MS
                                                          : (int64_t)delta;
}

size_t nv_linux_schedule_pop_due(
    NvLinuxSchedule* s, int64_t now_ms, NvLinuxOwnedRequest* out, size_t out_cap) {
  size_t n = 0u;
  size_t i = 0u;
  while (i < s->count && n < out_cap) {
    NvLinuxPending* e = &s->entries[i];
    if (e->next_fire_ms > now_ms) {
      ++i;
      continue;
    }
    if (nv_linux_request_dup(&e->owned, &out[n])) ++n;
    const int64_t next = nv_linux_schedule_next_fire(&e->owned.req.trigger, e->next_fire_ms, now_ms);
    if (next < 0) {
      nv_linux_schedule_erase(s, i);
    } else {
      e->next_fire_ms = next;
      ++i;
    }
  }
  return n;
}

void nv_linux_schedule_info(const NvLinuxSchedule* s, size_t idx, NvNotifCPendingInfo* out) {
  memset(out, 0, sizeof(*out));
  const NvLinuxPending* e = &s->entries[idx];
  out->id = e->owned.req.id;
  out->title = e->owned.req.title;
  out->next_fire_unix_ms = e->next_fire_ms;
  out->has_next_fire = 1u;
  out->repeats = e->owned.req.trigger.repeats != 0u ? 1u : 0u;
}
