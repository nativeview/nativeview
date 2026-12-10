/* Portable (libc-only) tests for the Linux notifications state model: request validation and
 * sanitization, the delivered tracker, action keys, and the scheduler's calendar math + table. */
#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif

#include <nv/notifications/linux/core.h>
#include <nv/notifications/linux/model.h>

#include <stdint.h>
#include <stdlib.h>
#include <time.h>

#include "check.h"

static const int64_t kHour = 3600000;
static const int64_t kDay = 86400000;

/* Unix ms of a UTC civil time (Howard Hinnant's days_from_civil). */
static int64_t utc_ms(int y, int m, int d, int hh, int mm) {
  y -= m <= 2;
  const int64_t era = (y >= 0 ? y : y - 399) / 400;
  const int64_t yoe = y - era * 400;
  const int64_t doy = (153 * (m + (m > 2 ? -3 : 9)) + 2) / 5 + d - 1;
  const int64_t doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
  const int64_t days = era * 146097 + doe - 719468;
  return ((days * 24 + hh) * 60 + mm) * 60000;
}

static void set_tz(const char* tz) {
  setenv("TZ", tz, 1);
  tzset();
}

static NvNotifCShowRequest base_request(void) {
  NvNotifCShowRequest r;
  memset(&r, 0, sizeof(r));
  r.id = S("order-42");
  r.title = S("Order shipped");
  r.body = S("Your parcel left the warehouse.");
  r.urgency = 1u;
  return r;
}

static NvNotifCTrigger trigger(uint8_t kind, int64_t value, uint8_t hour, uint8_t minute,
                               uint8_t weekday, uint8_t repeats) {
  NvNotifCTrigger t;
  memset(&t, 0, sizeof(t));
  t.kind = kind;
  t.value_i64 = value;
  t.hour = hour;
  t.minute = minute;
  t.weekday = weekday;
  t.repeats = repeats;
  return t;
}

static int valid_with(void (*mutate)(NvNotifCShowRequest*)) {
  NvNotifCShowRequest r = base_request();
  mutate(&r);
  return nv_linux_request_validate(&r);
}

static void m_empty_id(NvNotifCShowRequest* r) { r->id = S_NONE; }
static void m_space_id(NvNotifCShowRequest* r) { r->id = S("bad id"); }
static void m_blank_title(NvNotifCShowRequest* r) { r->title = S(" \t "); }
static void m_js_url(NvNotifCShowRequest* r) { r->url = S("JavaScript:alert(1)"); }
static void m_data_url(NvNotifCShowRequest* r) { r->url = S("data:text/html,x"); }
static void m_ctrl_url(NvNotifCShowRequest* r) { r->url = S("myapp://a\x01"); }
static void m_ok_url(NvNotifCShowRequest* r) { r->url = S("myapp://orders/42"); }
static void m_http_image(NvNotifCShowRequest* r) { r->image_uri = S("http://cdn/x.png"); }
static void m_file_image(NvNotifCShowRequest* r) { r->image_uri = S("file:///tmp/x.png"); }
static void m_urgency(NvNotifCShowRequest* r) { r->urgency = 3u; }
static void m_bad_utf8(NvNotifCShowRequest* r) { r->body = S("\xC3\x28"); }
static void m_nul_body(NvNotifCShowRequest* r) { r->body = (NvNotifCStr){(const uint8_t*)"a\0b", 3u}; }

static NvNotifCAction g_actions[5];
static NvNotifCDataEntry g_data[17];

static void m_five_actions(NvNotifCShowRequest* r) {
  static const char* ids[] = {"a", "b", "c", "d", "e"};
  for (size_t i = 0u; i < 5u; ++i) {
    g_actions[i] = (NvNotifCAction){.id = {(const uint8_t*)ids[i], 1u}, .label = S("Go")};
  }
  r->actions = g_actions;
  r->action_count = 5u;
}
static void m_dup_actions(NvNotifCShowRequest* r) {
  g_actions[0] = ACTION("open", "Open", 1);
  g_actions[1] = ACTION("open", "Again", 1);
  r->actions = g_actions;
  r->action_count = 2u;
}
static void m_blank_label(NvNotifCShowRequest* r) {
  g_actions[0] = ACTION("open", "  ", 1);
  r->actions = g_actions;
  r->action_count = 1u;
}
static void m_null_actions(NvNotifCShowRequest* r) { r->action_count = 1u; }
static void m_reply_action(NvNotifCShowRequest* r) {
  g_actions[0] = REPLY_ACTION("reply", "Reply", 0);
  r->actions = g_actions;
  r->action_count = 1u;
}
static void m_bad_kind(NvNotifCShowRequest* r) {
  m_reply_action(r);
  g_actions[0].kind = 2u;
}
static void m_seventeen_data(NvNotifCShowRequest* r) {
  for (size_t i = 0u; i < 17u; ++i) g_data[i] = (NvNotifCDataEntry){S("k"), S("v")};
  r->data = g_data;
  r->data_count = 17u;
}
static void m_space_key(NvNotifCShowRequest* r) {
  g_data[0] = (NvNotifCDataEntry){S("a key"), S("v")};
  r->data = g_data;
  r->data_count = 1u;
}

static NvNotifCTrigger g_trigger;
static void m_trigger(NvNotifCShowRequest* r) {
  r->has_trigger = 1u;
  r->trigger = g_trigger;
}

static int trigger_valid(NvNotifCTrigger t) {
  g_trigger = t;
  return valid_with(m_trigger);
}

static void test_validation(void) {
  NvNotifCShowRequest r = base_request();
  CHECK(nv_linux_request_validate(&r));
  CHECK(!nv_linux_request_validate(NULL));
  CHECK(!valid_with(m_empty_id));
  CHECK(!valid_with(m_space_id));
  CHECK(!valid_with(m_blank_title));
  CHECK(!valid_with(m_js_url));
  CHECK(!valid_with(m_data_url));
  CHECK(!valid_with(m_ctrl_url));
  CHECK(valid_with(m_ok_url));
  CHECK(!valid_with(m_http_image));
  CHECK(valid_with(m_file_image));
  CHECK(!valid_with(m_urgency));
  CHECK(!valid_with(m_bad_utf8));
  CHECK(!valid_with(m_nul_body));
  CHECK(!valid_with(m_five_actions));
  CHECK(!valid_with(m_dup_actions));
  CHECK(!valid_with(m_blank_label));
  CHECK(!valid_with(m_null_actions));
  CHECK(valid_with(m_reply_action));
  CHECK(!valid_with(m_bad_kind));
  CHECK(!valid_with(m_seventeen_data));
  CHECK(!valid_with(m_space_key));

  const uint8_t delay = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_DELAY_SECONDS;
  const uint8_t stamp = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_UNIX_TIMESTAMP_MS;
  const uint8_t daily = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_CALENDAR_DAILY;
  const uint8_t weekly = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_CALENDAR_WEEKLY;
  CHECK(trigger_valid(trigger(delay, 1, 0, 0, 0, 0)));
  CHECK(!trigger_valid(trigger(delay, 0, 0, 0, 0, 0)));
  CHECK(!trigger_valid(trigger(delay, 59, 0, 0, 0, 1)));
  CHECK(trigger_valid(trigger(delay, 60, 0, 0, 0, 1)));
  CHECK(!trigger_valid(trigger(stamp, 1000, 0, 0, 0, 1)));
  CHECK(!trigger_valid(trigger(stamp, -5, 0, 0, 0, 0)));
  CHECK(trigger_valid(trigger(daily, 0, 23, 59, 0, 1)));
  CHECK(!trigger_valid(trigger(daily, 0, 24, 0, 0, 1)));
  CHECK(!trigger_valid(trigger(daily, 0, 9, 60, 0, 1)));
  CHECK(!trigger_valid(trigger(weekly, 0, 9, 0, 0, 1)));
  CHECK(!trigger_valid(trigger(weekly, 0, 9, 0, 8, 1)));
  CHECK(trigger_valid(trigger(weekly, 0, 9, 0, 7, 1)));
  CHECK(!trigger_valid(trigger(9u, 0, 0, 0, 0, 0)));
}

static void test_clone_sanitizes(void) {
  NvNotifCAction actions[2] = {ACTION("open", "Op\x07" "en", 1), ACTION("snooze", "Snooze", 0)};
  NvNotifCDataEntry data[1] = {{S("order"), S("42\x01\n")}};
  NvNotifCShowRequest r = base_request();
  r.title = S("Ti\x1btle\xE2\x80\xAE!");             /* ESC + U+202E RLO stripped. */
  r.body = S("line1\nline2\x7f\tend");               /* DEL stripped, \n \t kept. */
  r.subtitle = S("\xE2\x80\x8B");                    /* Zero-width only -> absent. */
  r.url = S("myapp://orders/42");
  r.actions = actions;
  r.action_count = 2u;
  r.data = data;
  r.data_count = 1u;

  NvLinuxOwnedRequest owned;
  CHECK(nv_linux_request_clone(&r, &owned));
  NvLinuxOwnedRequest moved = owned; /* Owned requests must survive being moved. */
  memset(&owned, 0xAB, sizeof(owned));
  CHECK_CSTR(moved.req.id, "order-42");
  CHECK_CSTR(moved.req.title, "Title!");
  CHECK_CSTR(moved.req.body, "line1\nline2\tend");
  CHECK_CSTR(moved.req.subtitle, NULL);
  CHECK_CSTR(moved.req.url, "myapp://orders/42");
  CHECK_EQ_I64(moved.req.action_count, 2);
  CHECK_CSTR(moved.req.actions[0].label, "Open");
  CHECK_CSTR(moved.req.actions[1].id, "snooze");
  CHECK_CSTR(moved.req.data[0].value, "42\n");

  NvLinuxOwnedRequest copy;
  CHECK(nv_linux_request_dup(&moved, &copy));
  nv_linux_request_free(&moved);
  CHECK_CSTR(copy.req.actions[0].label, "Open");
  CHECK_CSTR(copy.req.data[0].key, "order");
  nv_linux_request_free(&copy);
  nv_linux_request_free(&copy); /* Double free is a no-op. */

  r.id = S("bad id");
  CHECK(!nv_linux_request_clone(&r, &owned));
  CHECK(owned.blob == NULL);
}

static NvLinuxOwnedRequest owned_with_id(const char* id) {
  NvNotifCShowRequest r = base_request();
  r.id = (NvNotifCStr){(const uint8_t*)id, strlen(id)};
  NvLinuxOwnedRequest o;
  CHECK(nv_linux_request_clone(&r, &o));
  return o;
}

static void test_tracker(void) {
  static NvLinuxTracker t;
  NvLinuxTracked evicted;
  memset(&t, 0, sizeof(t));
  char id[32];
  for (uint32_t i = 0u; i < NV_LINUX_TRACKER_CAP; ++i) {
    snprintf(id, sizeof(id), "n%u", i);
    NvLinuxOwnedRequest o = owned_with_id(id);
    CHECK(!nv_linux_tracker_upsert(&t, &o, 100u + i, 0u, &evicted));
    CHECK(o.blob == NULL); /* Ownership moved into the tracker. */
  }
  CHECK_EQ_I64(t.count, NV_LINUX_TRACKER_CAP);
  CHECK_EQ_I64(nv_linux_tracker_find_server(&t, 103u), 3);
  CHECK_EQ_I64(nv_linux_tracker_find_server(&t, 0u), -1);
  CHECK_EQ_I64(nv_linux_tracker_find(&t, (const uint8_t*)"n5", 2u), 5);

  /* Replacing an id keeps the count and updates the server id. */
  NvLinuxOwnedRequest again = owned_with_id("n5");
  CHECK(!nv_linux_tracker_upsert(&t, &again, 999u, 0u, &evicted));
  CHECK_EQ_I64(t.count, NV_LINUX_TRACKER_CAP);
  CHECK_EQ_I64(nv_linux_tracker_find_server(&t, 105u), -1);
  CHECK(nv_linux_tracker_find_server(&t, 999u) >= 0);

  /* A new id at capacity evicts the oldest entry. */
  NvLinuxOwnedRequest extra = owned_with_id("extra");
  CHECK(nv_linux_tracker_upsert(&t, &extra, 7u, 1u, &evicted));
  CHECK_CSTR(evicted.owned.req.id, "n0");
  nv_linux_request_free(&evicted.owned);
  CHECK_EQ_I64(nv_linux_tracker_find(&t, (const uint8_t*)"n0", 2u), -1);
  /* Portal entries never match freedesktop server ids. */
  CHECK_EQ_I64(nv_linux_tracker_find_server(&t, 7u), -1);

  NvLinuxTracked taken;
  const long idx = nv_linux_tracker_find(&t, (const uint8_t*)"n1", 2u);
  nv_linux_tracker_take(&t, (size_t)idx, &taken);
  CHECK_CSTR(taken.owned.req.id, "n1");
  nv_linux_request_free(&taken.owned);
  CHECK_CSTR(t.entries[0].owned.req.id, "n2"); /* Order preserved. */
  nv_linux_tracker_clear(&t);
  CHECK_EQ_I64(t.count, 0);
}

static void test_action_keys(void) {
  char buf[32];
  CHECK_EQ_I64(nv_linux_action_key(2u, buf, sizeof(buf)), 11);
  CHECK(strcmp(buf, "nv.action.2") == 0);
  CHECK_EQ_I64(nv_linux_action_key(2u, buf, 4u), 0);
  uint32_t idx = 0u;
  CHECK(nv_linux_parse_action_key("default", 0u, &idx) && idx == NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX);
  CHECK(nv_linux_parse_action_key("nv.action.1", 2u, &idx) && idx == 1u);
  CHECK(!nv_linux_parse_action_key("nv.action.2", 2u, &idx));
  CHECK(!nv_linux_parse_action_key("nv.action.01", 4u, &idx));
  CHECK(!nv_linux_parse_action_key("nv.action.", 4u, &idx));
  CHECK(!nv_linux_parse_action_key("nv.action.-1", 4u, &idx));
  CHECK(!nv_linux_parse_action_key("nv.action.99999999999999999999999", 4u, &idx));
  CHECK(!nv_linux_parse_action_key("app.open", 4u, &idx));
  CHECK(!nv_linux_parse_action_key(NULL, 4u, &idx));
}

static void test_make_event(void) {
  NvNotifCAction actions[2] = {ACTION("open", "Open", 1), ACTION("archive", "Archive", 0)};
  actions[1].reserved1 = 7u;
  NvNotifCDataEntry data[2] = {{S("order"), S("42")}, {S("tab"), S("shipping")}};
  NvNotifCShowRequest r = base_request();
  r.url = S("myapp://orders/42");
  r.actions = actions;
  r.action_count = 2u;
  r.data = data;
  r.data_count = 2u;
  NvLinuxOwnedRequest o;
  CHECK(nv_linux_request_clone(&r, &o));

  NvNotifCEvent ev;
  nv_linux_make_event(&o, NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED, 1u, &ev);
  CHECK_EQ_I64(ev.kind, NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED);
  CHECK_CSTR(ev.id, "order-42");
  CHECK_CSTR(ev.action_id, "archive");
  CHECK_EQ_I64(ev.action_index, 1);
  CHECK_EQ_I64(ev.foreground, 0); /* Background action; garbage reserved bytes are not copied. */
  CHECK_EQ_I64(o.req.actions[1].reserved1, 0);

  nv_linux_make_event(&o, NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED, 0u, &ev);
  CHECK_CSTR(ev.action_id, "open");
  CHECK_EQ_I64(ev.foreground, 1);
  CHECK_CSTR(ev.url, "myapp://orders/42");
  CHECK_EQ_I64(ev.data_count, 2);
  CHECK_CSTR(ev.data[1].value, "shipping");

  nv_linux_make_event(&o, NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED,
                      NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX, &ev);
  CHECK_CSTR(ev.action_id, NULL);
  CHECK_EQ_I64(ev.action_index, NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX);
  CHECK_CSTR(ev.url, "myapp://orders/42");
  CHECK_EQ_I64(ev.foreground, 1); /* Body click. */

  nv_linux_make_event(&o, NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED, 7u, &ev);
  CHECK_CSTR(ev.action_id, NULL);

  nv_linux_make_event(&o, NV_HYBRID_NOTIFICATION_EVENT_KIND_DISMISSED, 1u, &ev);
  CHECK_CSTR(ev.action_id, NULL);
  CHECK_EQ_I64(ev.foreground, 0);
  CHECK_CSTR(ev.url, NULL);
  CHECK_EQ_I64(ev.data_count, 0);
  nv_linux_request_free(&o);
}

static void test_reply_clean(void) {
  uint8_t buf[NV_LINUX_REPLY_CAP];
  CHECK_EQ_I64(nv_linux_reply_clean(NULL, 0u, buf), 0);
  CHECK_EQ_I64(nv_linux_reply_clean((const uint8_t*)"", 0u, buf), 0);
  /* Control and Bidi characters are stripped; line breaks and tabs survive like body text. */
  const char dirty[] = "On\x1b my\xE2\x80\xAE way\n\tsoon\x7f";
  const size_t n = nv_linux_reply_clean((const uint8_t*)dirty, sizeof(dirty) - 1u, buf);
  CHECK(n == strlen("On my way\n\tsoon") && memcmp(buf, "On my way\n\tsoon", n) == 0);
  /* Nothing visible left (only controls / whitespace / Bidi): no reply. */
  CHECK_EQ_I64(nv_linux_reply_clean((const uint8_t*)" \x01\xE2\x80\x8F\n", 6u, buf), 0);
  /* Invalid UTF-8 is rejected rather than forwarded. */
  CHECK_EQ_I64(nv_linux_reply_clean((const uint8_t*)"ok\xC3\x28", 4u, buf), 0);
  /* Bounded on a UTF-8 boundary: 1023 ASCII bytes + a 2-byte `é` straddling the cap. */
  uint8_t* big = (uint8_t*)malloc(NV_LINUX_REPLY_CAP + 64u);
  CHECK(big != NULL);
  memset(big, 'a', NV_LINUX_REPLY_CAP + 64u);
  big[NV_LINUX_REPLY_CAP - 1u] = 0xC3u;
  big[NV_LINUX_REPLY_CAP] = 0xA9u;
  CHECK_EQ_I64(nv_linux_reply_clean(big, NV_LINUX_REPLY_CAP + 64u, buf), NV_LINUX_REPLY_CAP - 1u);
  big[NV_LINUX_REPLY_CAP - 1u] = 'a';
  big[NV_LINUX_REPLY_CAP] = 'a';
  CHECK_EQ_I64(nv_linux_reply_clean(big, NV_LINUX_REPLY_CAP + 64u, buf), NV_LINUX_REPLY_CAP);
  free(big);
}

static void test_make_activation(void) {
  NvNotifCAction actions[3] = {ACTION("open", "Open", 1), REPLY_ACTION("reply", "Reply", 0),
                               REPLY_ACTION("compose", "Compose", 1)};
  NvNotifCDataEntry data[1] = {{S("thread"), S("7")}};
  NvNotifCShowRequest r = base_request();
  r.url = S("chat://7");
  r.actions = actions;
  r.action_count = 3u;
  r.data = data;
  r.data_count = 1u;
  NvLinuxOwnedRequest o;
  CHECK(nv_linux_request_clone(&r, &o));
  CHECK_EQ_I64(o.req.actions[1].kind, NV_HYBRID_NOTIFICATION_ACTION_KIND_TEXT_INPUT);
  CHECK_EQ_I64(o.req.actions[0].kind, NV_HYBRID_NOTIFICATION_ACTION_KIND_BUTTON);

  uint8_t buf[NV_LINUX_REPLY_CAP];
  NvNotifCEvent ev;
  const char hi[] = "hi\x1b there";
  nv_linux_make_activation(&o, 1u, (const uint8_t*)hi, sizeof(hi) - 1u, buf, &ev);
  CHECK_EQ_I64(ev.kind, NV_HYBRID_NOTIFICATION_EVENT_KIND_REPLIED);
  CHECK_CSTR(ev.action_id, "reply");
  CHECK_EQ_I64(ev.action_index, 1);
  CHECK_CSTR(ev.reply, "hi there");
  CHECK_EQ_I64(ev.foreground, 0);
  CHECK_CSTR(ev.url, "chat://7");
  CHECK_EQ_I64(ev.data_count, 1);

  nv_linux_make_activation(&o, 2u, (const uint8_t*)"ok", 2u, buf, &ev);
  CHECK_EQ_I64(ev.kind, NV_HYBRID_NOTIFICATION_EVENT_KIND_REPLIED);
  CHECK_EQ_I64(ev.foreground, 1);

  /* A text action without (visible) text, e.g. on a server that showed a plain button: click. */
  nv_linux_make_activation(&o, 1u, NULL, 0u, buf, &ev);
  CHECK_EQ_I64(ev.kind, NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED);
  CHECK_CSTR(ev.action_id, "reply");
  CHECK_CSTR(ev.reply, NULL);
  nv_linux_make_activation(&o, 1u, (const uint8_t*)" \x01", 2u, buf, &ev);
  CHECK_EQ_I64(ev.kind, NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED);

  /* Text on a button or the body is never a reply. */
  nv_linux_make_activation(&o, 0u, (const uint8_t*)"x", 1u, buf, &ev);
  CHECK_EQ_I64(ev.kind, NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED);
  CHECK_CSTR(ev.reply, NULL);
  nv_linux_make_activation(&o, NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX, (const uint8_t*)"x", 1u, buf,
                           &ev);
  CHECK_EQ_I64(ev.kind, NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED);
  CHECK_EQ_I64(ev.action_index, NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX);
  CHECK_CSTR(ev.reply, NULL);
  /* Out-of-range indices (never produced by `nv_linux_parse_action_key`) stay plain body clicks. */
  nv_linux_make_activation(&o, 3u, (const uint8_t*)"x", 1u, buf, &ev);
  CHECK_EQ_I64(ev.kind, NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED);
  CHECK_CSTR(ev.action_id, NULL);
  CHECK_CSTR(ev.reply, NULL);
  nv_linux_request_free(&o);
}

static void test_calendar_utc(void) {
  set_tz("UTC");
  const uint8_t daily = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_CALENDAR_DAILY;
  const uint8_t weekly = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_CALENDAR_WEEKLY;
  const int64_t now = utc_ms(2026, 12, 10, 10, 0); /* Thursday (ISO 4). */
  NvNotifCTrigger t = trigger(daily, 0, 9, 30, 0, 1);
  CHECK_EQ_I64(nv_linux_schedule_first_fire(&t, now), utc_ms(2026, 12, 11, 9, 30));
  t = trigger(daily, 0, 10, 0, 0, 1); /* Exactly now -> strictly after -> tomorrow. */
  CHECK_EQ_I64(nv_linux_schedule_first_fire(&t, now), utc_ms(2026, 12, 11, 10, 0));
  t = trigger(daily, 0, 10, 1, 0, 0);
  CHECK_EQ_I64(nv_linux_schedule_first_fire(&t, now), utc_ms(2026, 12, 10, 10, 1));
  t = trigger(daily, 0, 0, 0, 0, 1); /* Month/year rollover. */
  CHECK_EQ_I64(nv_linux_schedule_first_fire(&t, utc_ms(2026, 12, 31, 23, 59)),
               utc_ms(2027, 1, 1, 0, 0));

  t = trigger(weekly, 0, 9, 0, 4, 1); /* Thursday 09:00 passed -> next week. */
  CHECK_EQ_I64(nv_linux_schedule_first_fire(&t, now), utc_ms(2026, 12, 17, 9, 0));
  t = trigger(weekly, 0, 11, 0, 4, 1); /* Thursday 11:00 later today. */
  CHECK_EQ_I64(nv_linux_schedule_first_fire(&t, now), utc_ms(2026, 12, 10, 11, 0));
  t = trigger(weekly, 0, 8, 15, 1, 1); /* Monday. */
  CHECK_EQ_I64(nv_linux_schedule_first_fire(&t, now), utc_ms(2026, 12, 14, 8, 15));
  t = trigger(weekly, 0, 0, 0, 7, 1); /* Sunday. */
  CHECK_EQ_I64(nv_linux_schedule_first_fire(&t, now), utc_ms(2026, 12, 13, 0, 0));
  /* Repeating weekly advances exactly one week from the previous fire. */
  CHECK_EQ_I64(nv_linux_schedule_next_fire(&t, utc_ms(2026, 12, 13, 0, 0), utc_ms(2026, 12, 13, 0, 0)),
               utc_ms(2026, 12, 20, 0, 0));
  /* After a long suspend the next fire is the first future occurrence, not a backlog. */
  t = trigger(daily, 0, 9, 30, 0, 1);
  CHECK_EQ_I64(nv_linux_schedule_next_fire(&t, utc_ms(2026, 12, 1, 9, 30), now),
               utc_ms(2026, 12, 11, 9, 30));
  t.repeats = 0u;
  CHECK_EQ_I64(nv_linux_schedule_next_fire(&t, now, now), -1);
}

static void test_calendar_dst(void) {
  set_tz("Europe/Berlin");
  const uint8_t daily = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_CALENDAR_DAILY;
  /* Spring forward (2026-03-29 02:00 CET -> 03:00 CEST): 09:00 local is only 22 h later. */
  NvNotifCTrigger t = trigger(daily, 0, 9, 0, 0, 1);
  const int64_t before_spring = utc_ms(2026, 3, 28, 9, 0); /* 10:00 CET. */
  CHECK_EQ_I64(nv_linux_schedule_first_fire(&t, before_spring), utc_ms(2026, 3, 29, 7, 0));
  CHECK_EQ_I64(nv_linux_schedule_first_fire(&t, before_spring) - before_spring, 22 * kHour);
  /* Fall back (2026-10-25 03:00 CEST -> 02:00 CET): 09:00 local stays 09:00 local. */
  const int64_t before_fall = utc_ms(2026, 10, 24, 8, 0); /* 10:00 CEST. */
  CHECK_EQ_I64(nv_linux_schedule_first_fire(&t, before_fall), utc_ms(2026, 10, 25, 8, 0));
  /* A wall time inside the spring gap (02:30) still fires once on that day, never skipped. */
  t = trigger(daily, 0, 2, 30, 0, 1);
  const int64_t gap = nv_linux_schedule_first_fire(&t, utc_ms(2026, 3, 28, 12, 0));
  CHECK(gap > utc_ms(2026, 3, 28, 23, 0) && gap <= utc_ms(2026, 3, 29, 2, 0));
  set_tz("UTC");
}

static void test_relative_triggers(void) {
  const int64_t now = utc_ms(2026, 12, 10, 10, 0);
  NvNotifCTrigger t = trigger(NV_HYBRID_NOTIFICATION_TRIGGER_KIND_DELAY_SECONDS, 90, 0, 0, 0, 1);
  CHECK_EQ_I64(nv_linux_schedule_first_fire(&t, now), now + 90000);
  CHECK_EQ_I64(nv_linux_schedule_next_fire(&t, now, now), now + 90000);
  CHECK_EQ_I64(nv_linux_schedule_next_fire(&t, now, now + 200000), now + 270000);
  /* Extreme clocks never overflow (UBSan): the catch-up step count is computed unsigned. */
  CHECK_EQ_I64(nv_linux_schedule_next_fire(&t, INT64_MIN + 1, INT64_MAX), -1);
  CHECK(nv_linux_schedule_next_fire(&t, -1000, 1000) == 89000);
  t.value_i64 = INT64_MAX / 10;
  CHECK_EQ_I64(nv_linux_schedule_first_fire(&t, now), -1); /* Overflow is rejected. */

  t = trigger(NV_HYBRID_NOTIFICATION_TRIGGER_KIND_UNIX_TIMESTAMP_MS, now + 5000, 0, 0, 0, 0);
  CHECK_EQ_I64(nv_linux_schedule_first_fire(&t, now), now + 5000);
  t.value_i64 = now - 5000; /* Past timestamps fire immediately. */
  CHECK_EQ_I64(nv_linux_schedule_first_fire(&t, now), now);
  CHECK_EQ_I64(nv_linux_schedule_next_fire(&t, now, now), -1);

  t = trigger(NV_HYBRID_NOTIFICATION_TRIGGER_KIND_IMMEDIATE, 0, 0, 0, 0, 0);
  CHECK_EQ_I64(nv_linux_schedule_first_fire(&t, now), now);
  t.kind = 42u;
  CHECK_EQ_I64(nv_linux_schedule_first_fire(&t, now), -1);
  CHECK_EQ_I64(nv_linux_schedule_first_fire(NULL, now), -1);

  NvNotifCShowRequest r = base_request();
  CHECK(!nv_linux_schedule_is_deferred(&r));
  r.has_trigger = 1u;
  CHECK(!nv_linux_schedule_is_deferred(&r)); /* Immediate trigger. */
  r.trigger.kind = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_DELAY_SECONDS;
  CHECK(nv_linux_schedule_is_deferred(&r));
}

static NvLinuxOwnedRequest scheduled(const char* id, NvNotifCTrigger t) {
  NvNotifCShowRequest r = base_request();
  r.id = (NvNotifCStr){(const uint8_t*)id, strlen(id)};
  r.has_trigger = 1u;
  r.trigger = t;
  NvLinuxOwnedRequest o;
  CHECK(nv_linux_request_clone(&r, &o));
  return o;
}

static void test_schedule_table(void) {
  static NvLinuxSchedule s;
  memset(&s, 0, sizeof(s));
  const int64_t now = utc_ms(2026, 12, 10, 10, 0);
  CHECK_EQ_I64(nv_linux_schedule_arm_delay(&s, now), -1);

  NvLinuxOwnedRequest once =
      scheduled("once", trigger(NV_HYBRID_NOTIFICATION_TRIGGER_KIND_DELAY_SECONDS, 5, 0, 0, 0, 0));
  NvLinuxOwnedRequest rep =
      scheduled("rep", trigger(NV_HYBRID_NOTIFICATION_TRIGGER_KIND_DELAY_SECONDS, 60, 0, 0, 0, 1));
  NvLinuxOwnedRequest late = scheduled(
      "late", trigger(NV_HYBRID_NOTIFICATION_TRIGGER_KIND_CALENDAR_DAILY, 0, 9, 0, 0, 1));
  nv_linux_schedule_upsert(&s, &once, now + 5000);
  nv_linux_schedule_upsert(&s, &rep, now + 60000);
  nv_linux_schedule_upsert(&s, &late, now + kDay);
  CHECK(once.blob == NULL);
  CHECK_EQ_I64(s.count, 3);
  CHECK_EQ_I64(nv_linux_schedule_earliest(&s), now + 5000);
  CHECK_EQ_I64(nv_linux_schedule_arm_delay(&s, now), 5000);
  CHECK_EQ_I64(nv_linux_schedule_arm_delay(&s, now + 10000), 0);

  /* Re-scheduling an id replaces it in place. */
  NvLinuxOwnedRequest once2 =
      scheduled("once", trigger(NV_HYBRID_NOTIFICATION_TRIGGER_KIND_DELAY_SECONDS, 7, 0, 0, 0, 0));
  nv_linux_schedule_upsert(&s, &once2, now + 7000);
  CHECK_EQ_I64(s.count, 3);
  CHECK_EQ_I64(nv_linux_schedule_earliest(&s), now + 7000);

  NvNotifCPendingInfo info;
  nv_linux_schedule_info(&s, 1u, &info);
  CHECK_CSTR(info.id, "rep");
  CHECK_CSTR(info.title, "Order shipped");
  CHECK(info.has_next_fire && info.repeats);
  CHECK_EQ_I64(info.next_fire_unix_ms, now + 60000);

  /* Nothing due yet. */
  NvLinuxOwnedRequest due[4];
  CHECK_EQ_I64(nv_linux_schedule_pop_due(&s, now, due, 4u), 0);
  /* Both short timers due: one-shot removed, repeating re-armed one interval later. */
  CHECK_EQ_I64(nv_linux_schedule_pop_due(&s, now + 60000, due, 4u), 2);
  CHECK_CSTR(due[0].req.id, "once");
  CHECK_CSTR(due[1].req.id, "rep");
  nv_linux_request_free(&due[0]);
  nv_linux_request_free(&due[1]);
  CHECK_EQ_I64(s.count, 2);
  CHECK_EQ_I64(nv_linux_schedule_find(&s, (const uint8_t*)"once", 4u), -1);
  CHECK_EQ_I64(nv_linux_schedule_earliest(&s), now + 120000);
  /* Long slices are clamped so wall-clock jumps are re-checked at least once a minute. */
  CHECK_EQ_I64(nv_linux_schedule_arm_delay(&s, now + 60000), 60000);
  s.entries[0].next_fire_ms = now + kDay;
  CHECK_EQ_I64(nv_linux_schedule_arm_delay(&s, now), NV_LINUX_SCHEDULE_MAX_SLICE_MS);

  s.entries[0].next_fire_ms = INT64_MAX;
  CHECK_EQ_I64(nv_linux_schedule_arm_delay(&s, INT64_MIN), NV_LINUX_SCHEDULE_MAX_SLICE_MS);
  CHECK(nv_linux_schedule_remove(&s, (const uint8_t*)"rep", 3u));
  CHECK(!nv_linux_schedule_remove(&s, (const uint8_t*)"rep", 3u));

  /* Capacity evicts the oldest-inserted entry. */
  char id[32];
  for (uint32_t i = 0u; i < NV_LINUX_SCHEDULE_CAP; ++i) {
    snprintf(id, sizeof(id), "p%u", i);
    NvLinuxOwnedRequest o =
        scheduled(id, trigger(NV_HYBRID_NOTIFICATION_TRIGGER_KIND_DELAY_SECONDS, 5, 0, 0, 0, 0));
    nv_linux_schedule_upsert(&s, &o, now + 5000 + (int64_t)i);
  }
  CHECK_EQ_I64(s.count, NV_LINUX_SCHEDULE_CAP);
  CHECK_EQ_I64(nv_linux_schedule_find(&s, (const uint8_t*)"late", 4u), -1);
  /* `out_cap` bounds a single pop; the rest stays due for the next tick. */
  CHECK_EQ_I64(nv_linux_schedule_pop_due(&s, now + kDay, due, 4u), 4);
  for (size_t i = 0u; i < 4u; ++i) nv_linux_request_free(&due[i]);
  CHECK_EQ_I64(s.count, NV_LINUX_SCHEDULE_CAP - 4u);
  CHECK_EQ_I64(nv_linux_schedule_arm_delay(&s, now + kDay), 0);
  nv_linux_schedule_clear(&s);
  CHECK_EQ_I64(s.count, 0);
}

int main(void) {
  test_validation();
  test_clone_sanitizes();
  test_tracker();
  test_action_keys();
  test_make_event();
  test_reply_clean();
  test_make_activation();
  test_calendar_utc();
  test_calendar_dst();
  test_relative_triggers();
  test_schedule_table();
  puts("PASS: notifications_linux_model");
  return 0;
}
