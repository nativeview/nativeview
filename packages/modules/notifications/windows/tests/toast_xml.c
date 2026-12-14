/* Portable unit tests for the toast XML builder, activation-argument codec, history extraction,
 * tag hashing, and trigger resolution (`windows/toast_xml.c`, `windows/toast_args.c`). */
#if !defined(_WIN32) && !defined(_POSIX_C_SOURCE)
#define _POSIX_C_SOURCE 200809L
#endif

#include "../toast_xml.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

static int g_failures = 0;

static void check_impl(int ok, const char* file, int line, const char* expr) {
  if (!ok) {
    fprintf(stderr, "%s:%d: CHECK failed: %s\n", file, line, expr);
    g_failures += 1;
  }
}

#define CHECK(cond) check_impl((cond) != 0, __FILE__, __LINE__, #cond)

static NvNotificationsWinStr SN(const char* s, size_t n) {
  NvNotificationsWinStr out;
  out.ptr = (const uint8_t*)s;
  out.len = n;
  return out;
}

static NvNotificationsWinStr S(const char* s) { return SN(s, s != NULL ? strlen(s) : 0u); }

static int str_eq(NvNotificationsWinStr a, const char* b) {
  return a.len == strlen(b) && (a.len == 0u || memcmp(a.ptr, b, a.len) == 0);
}

static int contains(const NvToastBuf* buf, const char* needle) {
  return buf->data != NULL && strstr(buf->data, needle) != NULL;
}

static NvNotificationsWinShowRequest base_request(void) {
  NvNotificationsWinShowRequest req;
  memset(&req, 0, sizeof(req));
  req.id = S("order-42");
  req.title = S("Order shipped");
  req.body = S("Your parcel is on its way");
  req.urgency = NV_HYBRID_NOTIFICATION_URGENCY_NORMAL;
  return req;
}

static void test_minimal_payload(void) {
  NvNotificationsWinShowRequest req = base_request();
  NvToastBuf xml = {0};
  CHECK(nv_toast_xml_build(&req, 1, &xml));
  CHECK(strcmp(xml.data,
               "<toast launch=\"id=order-42\"><visual><binding template=\"ToastGeneric\">"
               "<text>Order shipped</text><text>Your parcel is on its way</text>"
               "</binding></visual></toast>") == 0);
  nv_toast_buf_free(&xml);

  req.body = S("");
  CHECK(nv_toast_xml_build(&req, 0, &xml));
  CHECK(!contains(&xml, "<text></text>"));
  nv_toast_buf_free(&xml);

  req.title = S("");
  CHECK(!nv_toast_xml_build(&req, 0, &xml));
  nv_toast_buf_free(&xml);
  CHECK(!nv_toast_xml_build(NULL, 0, &xml));
}

static void test_escaping_and_injection(void) {
  NvNotificationsWinShowRequest req = base_request();
  req.title = S("A & B <script>\"x\" 'y'");
  req.subtitle = S("</text></binding><actions>");
  req.body = S("line1\nline2\ttab\r");
  NvToastBuf xml = {0};
  CHECK(nv_toast_xml_build(&req, 0, &xml));
  CHECK(contains(&xml, "<text>A &amp; B &lt;script&gt;&quot;x&quot; &apos;y&apos;</text>"));
  CHECK(contains(&xml, "<text>&lt;/text&gt;&lt;/binding&gt;&lt;actions&gt;</text>"));
  CHECK(contains(&xml, "<text>line1\nline2\ttab</text>")); /* body keeps tab/LF, drops CR */
  CHECK(!contains(&xml, "<actions>"));
  nv_toast_buf_free(&xml);

  /* XML 1.0-invalid controls, U+FFFE/U+FFFF, and bidi overrides are stripped. */
  static const char kDirty[] = "a\x01" "b\x1f" "c\x7f" "d\xEF\xBF\xBE" "e\xEF\xBF\xBF" "f\xE2\x80\xAE" "g";
  req.title = SN(kDirty, sizeof(kDirty) - 1u);
  req.subtitle = S("");
  req.body = S("");
  CHECK(nv_toast_xml_build(&req, 0, &xml));
  CHECK(contains(&xml, "<text>abcdefg</text>"));
  nv_toast_buf_free(&xml);

  /* Non-ASCII text passes through verbatim. */
  req.title = S("Grüße \xF0\x9F\x93\xA6");
  CHECK(nv_toast_xml_build(&req, 0, &xml));
  CHECK(contains(&xml, "<text>Grüße \xF0\x9F\x93\xA6</text>"));
  nv_toast_buf_free(&xml);

  /* Invalid UTF-8 fails the build instead of emitting malformed XML. */
  static const char kBad[] = "bad\xC3\x28";
  req.title = SN(kBad, sizeof(kBad) - 1u);
  CHECK(!nv_toast_xml_build(&req, 0, &xml));
  nv_toast_buf_free(&xml);
}

static void test_actions_reply_image_audio_scenario(void) {
  NvNotificationsWinShowRequest req = base_request();
  NvNotificationsWinAction actions[3];
  memset(actions, 0, sizeof(actions));
  actions[0].id = S("open");
  actions[0].label = S("Open \"now\"");
  actions[0].foreground = 1u;
  actions[1].id = S("reply");
  actions[1].label = S("Reply");
  actions[1].kind = NV_HYBRID_NOTIFICATION_ACTION_KIND_TEXT_INPUT;
  actions[1].placeholder = S("Type <here>");
  actions[1].submit_label = S("Send");
  actions[2].id = S("delete");
  actions[2].label = S("Delete");
  actions[2].destructive = 1u;
  req.actions = actions;
  req.action_count = 3u;
  NvNotificationsWinAttachment atts[3];
  memset(atts, 0, sizeof(atts));
  atts[0].uri = S("https://example.com/remote.png");
  atts[0].kind = NV_HYBRID_NOTIFICATION_ATTACHMENT_KIND_IMAGE;
  atts[1].uri = S("file:///C:/tmp/clip.mp4");
  atts[1].kind = NV_HYBRID_NOTIFICATION_ATTACHMENT_KIND_VIDEO;
  atts[2].uri = S("file:///C:/Assets/hero%20image.png");
  atts[2].kind = NV_HYBRID_NOTIFICATION_ATTACHMENT_KIND_IMAGE;
  req.attachments = atts;
  req.attachment_count = 3u;
  req.silent = 1u;
  req.urgency = NV_HYBRID_NOTIFICATION_URGENCY_CRITICAL;

  NvToastBuf xml = {0};
  CHECK(nv_toast_xml_build(&req, 1, &xml));
  CHECK(contains(&xml, " scenario=\"urgent\""));
  CHECK(contains(&xml, " useButtonStyle=\"true\""));
  CHECK(contains(&xml,
                 "<image placement=\"hero\" src=\"file:///C:/Assets/hero%20image.png\"/>"));
  CHECK(!contains(&xml, "remote.png"));
  CHECK(!contains(&xml, "clip.mp4"));
  CHECK(contains(&xml,
                 "<actions><input id=\"nv_reply\" type=\"text\" "
                 "placeHolderContent=\"Type &lt;here&gt;\"/>"));
  CHECK(contains(&xml,
                 "<action content=\"Open &quot;now&quot;\" arguments=\"id=order-42&amp;a=open&amp;"
                 "i=0\" activationType=\"foreground\"/>"));
  CHECK(contains(&xml,
                 "<action content=\"Send\" arguments=\"id=order-42&amp;a=reply&amp;i=1&amp;r=1&amp;b=1\" "
                 "activationType=\"background\" hint-inputId=\"nv_reply\"/>"));
  CHECK(contains(&xml,
                 "<action content=\"Delete\" arguments=\"id=order-42&amp;a=delete&amp;i=2&amp;b=1\" "
                 "activationType=\"background\" hint-buttonStyle=\"Critical\"/>"));
  CHECK(contains(&xml, "</actions><audio silent=\"true\"/></toast>"));
  nv_toast_buf_free(&xml);

  /* Urgent scenario is gated by the caller (pre-22H2 shells). */
  CHECK(nv_toast_xml_build(&req, 0, &xml));
  CHECK(!contains(&xml, "scenario="));
  nv_toast_buf_free(&xml);

  req.action_count = NV_MAX_NOTIFICATION_ACTIONS + 1u;
  CHECK(!nv_toast_xml_build(&req, 0, &xml));
  nv_toast_buf_free(&xml);
}

static void test_args_roundtrip(void) {
  NvNotificationsWinShowRequest req = base_request();
  req.id = S("id+plus&=:%/\xC3\xA9");
  req.url = S("myapp://orders/42?x=1&y=2");
  NvNotificationsWinAction actions[2];
  memset(actions, 0, sizeof(actions));
  actions[0].id = S("open");
  actions[0].label = S("Open");
  actions[1].id = S("re:ply");
  actions[1].label = S("Reply");
  actions[1].kind = NV_HYBRID_NOTIFICATION_ACTION_KIND_TEXT_INPUT;
  req.actions = actions;
  req.action_count = 2u;
  NvNotificationsWinData data[2];
  data[0].key = S("order");
  data[0].value = S("42");
  data[1].key = S("note:&=");
  data[1].value = S("");
  req.data = data;
  req.data_count = 2u;

  NvToastBuf args = {0};
  CHECK(nv_toast_args_encode(&req, 1u, 1, &args));
  CHECK(strcmp(args.data,
               "id=id%2Bplus%26%3D%3A%25%2F%C3%A9&a=re%3Aply&i=1&r=1&b=1"
               "&u=myapp%3A%2F%2Forders%2F42%3Fx%3D1%26y%3D2&d=order:42&d=note%3A%26%3D:") == 0);

  NvToastArgs* dec = (NvToastArgs*)malloc(sizeof(NvToastArgs));
  CHECK(dec != NULL);
  if (dec == NULL) return;
  CHECK(nv_toast_args_decode((const uint8_t*)args.data, args.len, dec));
  CHECK(str_eq(dec->id, "id+plus&=:%/\xC3\xA9"));
  CHECK(str_eq(dec->action_id, "re:ply"));
  CHECK(dec->action_index == 1u);
  CHECK(dec->text_input == 1u);
  CHECK(dec->background == 1u);
  CHECK(str_eq(dec->url, "myapp://orders/42?x=1&y=2"));
  CHECK(dec->data_count == 2u);
  CHECK(str_eq(dec->data[0].key, "order") && str_eq(dec->data[0].value, "42"));
  CHECK(str_eq(dec->data[1].key, "note:&=") && str_eq(dec->data[1].value, ""));
  nv_toast_buf_free(&args);

  /* Body activation carries no action fields. */
  CHECK(nv_toast_args_encode(&req, NV_NOTIFICATIONS_WIN_NO_ACTION_INDEX, 1, &args));
  CHECK(nv_toast_args_decode((const uint8_t*)args.data, args.len, dec));
  CHECK(dec->action_index == NV_NOTIFICATIONS_WIN_NO_ACTION_INDEX);
  CHECK(dec->action_id.len == 0u && dec->text_input == 0u && dec->background == 0u);
  nv_toast_buf_free(&args);
  /* Foreground actions carry no `b=1`. */
  actions[0].foreground = 1u;
  CHECK(nv_toast_args_encode(&req, 0u, 0, &args));
  CHECK(strcmp(args.data, "id=id%2Bplus%26%3D%3A%25%2F%C3%A9&a=open&i=0") == 0);
  CHECK(nv_toast_args_decode((const uint8_t*)args.data, args.len, dec) && dec->background == 0u);
  nv_toast_buf_free(&args);
  CHECK(!nv_toast_args_encode(&req, 2u, 1, &args)); /* out-of-range action */
  nv_toast_buf_free(&args);

  /* Hostile / malformed activation strings are rejected. */
  static const char* const kBad[] = {
      "",
      "a=open&i=0",                 /* no id */
      "id=",                        /* empty id */
      "id=x&id=y",                  /* duplicate id */
      "id=a%2",                     /* truncated escape */
      "id=a%G0",                    /* bad hex */
      "id=a b",                     /* raw reserved byte */
      "id=a%20b%0A",                /* control char in id */
      "id=x&a=open",                /* action id without index */
      "id=x&i=0",                   /* index without action id */
      "id=x&a=open&i=4",            /* index beyond NV_MAX_NOTIFICATION_ACTIONS */
      "id=x&a=open&i=999",          /* index overflow */
      "id=x&d=novalue",             /* data entry without colon */
      "id=x&d=:v",                  /* empty data key */
      "id=x&u=",                    /* empty url */
      "id=x&broken",                /* pair without '=' */
      "id=%C3%28",                  /* invalid UTF-8 */
  };
  for (size_t i = 0u; i < sizeof(kBad) / sizeof(kBad[0]); ++i) {
    if (nv_toast_args_decode((const uint8_t*)kBad[i], strlen(kBad[i]), dec)) {
      fprintf(stderr, "accepted malformed args #%lu: %s\n", (unsigned long)i, kBad[i]);
      g_failures += 1;
    }
  }
  /* Unknown keys are ignored; trailing '&' yields an empty pair and is rejected. */
  CHECK(nv_toast_args_decode((const uint8_t*)"id=x&zz=1", 9u, dec) && str_eq(dec->id, "x"));
  CHECK(!nv_toast_args_decode((const uint8_t*)"id=x&", 5u, dec));

  /* Oversized ids are rejected, maximal ones accepted. */
  char big[NV_MAX_NOTIFICATION_ID_BYTES + 8u];
  memcpy(big, "id=", 3u);
  memset(big + 3, 'a', NV_MAX_NOTIFICATION_ID_BYTES);
  CHECK(nv_toast_args_decode((const uint8_t*)big, 3u + NV_MAX_NOTIFICATION_ID_BYTES, dec));
  big[3u + NV_MAX_NOTIFICATION_ID_BYTES] = 'a';
  CHECK(!nv_toast_args_decode((const uint8_t*)big, 4u + NV_MAX_NOTIFICATION_ID_BYTES, dec));

  /* Too many data entries are rejected. */
  NvToastBuf many = {0};
  nv_toast_buf_append(&many, "id=x", 4u);
  for (unsigned i = 0u; i <= NV_MAX_NOTIFICATION_DATA_ENTRIES; ++i) {
    nv_toast_buf_append(&many, "&d=k:v", 6u);
  }
  CHECK(!nv_toast_args_decode((const uint8_t*)many.data, many.len, dec));
  nv_toast_buf_free(&many);
  free(dec);
}

static void test_extract(void) {
  NvNotificationsWinShowRequest req = base_request();
  req.id = S("a&b<c>\"'");
  req.title = S("Fish & Chips <hot>");
  req.subtitle = S("sub");
  NvToastBuf xml = {0};
  CHECK(nv_toast_xml_build(&req, 0, &xml));
  uint8_t launch[256];
  uint8_t title[256];
  size_t launch_len = 0u;
  size_t title_len = 0u;
  CHECK(nv_toast_xml_extract((const uint8_t*)xml.data, xml.len, launch, sizeof(launch),
                             &launch_len, title, sizeof(title), &title_len));
  CHECK(str_eq(SN((const char*)title, title_len), "Fish & Chips <hot>"));
  NvToastArgs* dec = (NvToastArgs*)malloc(sizeof(NvToastArgs));
  CHECK(dec != NULL && nv_toast_args_decode(launch, launch_len, dec));
  if (dec != NULL) CHECK(str_eq(dec->id, "a&b<c>\"'"));
  free(dec);
  nv_toast_buf_free(&xml);

  /* Windows `GetXml` re-serialization: XML declaration, single quotes, extra attributes,
   * numeric references, `>` inside an attribute. */
  static const char kSerialized[] =
      "<?xml version=\"1.0\"?><toast duration='long' launch='id=x%20y&amp;u=a' data='1>2'>"
      "<visual><binding template='ToastGeneric'><text hint-maxLines='1'>Caf&#233; &#x1F600;"
      "</text><text>body</text></binding></visual></toast>";
  CHECK(nv_toast_xml_extract((const uint8_t*)kSerialized, sizeof(kSerialized) - 1u, launch,
                             sizeof(launch), &launch_len, title, sizeof(title), &title_len));
  CHECK(str_eq(SN((const char*)launch, launch_len), "id=x%20y&u=a"));
  CHECK(str_eq(SN((const char*)title, title_len), "Caf\xC3\xA9 \xF0\x9F\x98\x80"));

  /* `<textual>` is not a `<text>` element. */
  static const char kTextual[] =
      "<toast launch='id=x'><visual><binding><textual>no</textual></binding></visual></toast>";
  CHECK(nv_toast_xml_extract((const uint8_t*)kTextual, sizeof(kTextual) - 1u, launch,
                             sizeof(launch), &launch_len, title, sizeof(title), &title_len) &&
        title_len == 0u);

  static const char* const kBad[] = {
      "<toasty launch='id=x'/>",
      "<toast duration='short'><visual/></toast>",
      "<toast launch='id=x",
      "<toast launch=id=x>",
      "<toast launch='&bogus;'/>",
      "<toast launch='&#0;'/>",
      "<toast launch='&#xFFFFFFFFF;'/>",
  };
  for (size_t i = 0u; i < sizeof(kBad) / sizeof(kBad[0]); ++i) {
    if (nv_toast_xml_extract((const uint8_t*)kBad[i], strlen(kBad[i]), launch, sizeof(launch),
                             &launch_len, title, sizeof(title), &title_len)) {
      fprintf(stderr, "accepted malformed toast xml #%lu: %s\n", (unsigned long)i, kBad[i]);
      g_failures += 1;
    }
  }
  /* Launch value larger than the output buffer fails instead of truncating. */
  CHECK(!nv_toast_xml_extract((const uint8_t*)kSerialized, sizeof(kSerialized) - 1u, launch, 4u,
                              &launch_len, title, sizeof(title), &title_len));
}

static void test_tag(void) {
  char a[17];
  char b[17];
  nv_toast_tag_for_id((const uint8_t*)"order-42", 8u, a);
  nv_toast_tag_for_id((const uint8_t*)"order-43", 8u, b);
  CHECK(strlen(a) == 16u && strcmp(a, b) != 0);
  nv_toast_tag_for_id((const uint8_t*)"order-42", 8u, b);
  CHECK(strcmp(a, b) == 0);
  /* XXH64("", seed 0) = 0xEF46DB3751D8E999 (reference vector). */
  nv_toast_tag_for_id((const uint8_t*)"", 0u, a);
  CHECK(strcmp(a, "ef46db3751d8e999") == 0);
}

static int64_t local_ms(int year, int mon, int mday, int hour, int min) {
  struct tm tm;
  memset(&tm, 0, sizeof(tm));
  tm.tm_year = year - 1900;
  tm.tm_mon = mon - 1;
  tm.tm_mday = mday;
  tm.tm_hour = hour;
  tm.tm_min = min;
  tm.tm_isdst = -1;
  return (int64_t)mktime(&tm) * 1000;
}

static void test_trigger(void) {
  NvHybridNotificationTrigger t;
  memset(&t, 0, sizeof(t));
  int64_t out = 0;
  const int64_t now = local_ms(2026, 12, 10, 12, 30); /* Thursday */

  t.kind = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_IMMEDIATE;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_NOW && out == now);

  t.kind = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_DELAY_SECONDS;
  t.value_i64 = 90;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_SCHEDULED &&
        out == now + 90000);
  t.value_i64 = 0;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_INVALID);
  t.value_i64 = INT64_MAX;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_INVALID);
  t.value_i64 = 120;
  t.repeats = 1;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_UNSUPPORTED);
  t.repeats = 0;

  t.kind = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_UNIX_TIMESTAMP_MS;
  t.value_i64 = now + 5000;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_SCHEDULED &&
        out == now + 5000);
  t.value_i64 = now - 5000;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_NOW);
  t.value_i64 = -1;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_INVALID);

  t.kind = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_CALENDAR_DAILY;
  t.hour = 18;
  t.minute = 5;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_SCHEDULED &&
        out == local_ms(2026, 12, 10, 18, 5));
  t.hour = 9;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_SCHEDULED &&
        out == local_ms(2026, 12, 11, 9, 5));
  t.hour = 12;
  t.minute = 30; /* exactly now -> tomorrow */
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_SCHEDULED &&
        out == local_ms(2026, 12, 11, 12, 30));
  t.hour = 24;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_INVALID);
  t.hour = 8;
  t.repeats = 1;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_UNSUPPORTED);
  t.repeats = 0;

  t.kind = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_CALENDAR_WEEKLY;
  t.hour = 8;
  t.minute = 0;
  t.weekday = 1; /* Monday */
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_SCHEDULED &&
        out == local_ms(2026, 12, 14, 8, 0));
  t.weekday = 7; /* Sunday */
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_SCHEDULED &&
        out == local_ms(2026, 12, 13, 8, 0));
  t.weekday = 4; /* Thursday, earlier today -> next week */
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_SCHEDULED &&
        out == local_ms(2026, 12, 17, 8, 0));
  t.hour = 13; /* Thursday, later today */
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_SCHEDULED &&
        out == local_ms(2026, 12, 10, 13, 0));
  t.weekday = 0;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_INVALID);
  t.weekday = 8;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_INVALID);

  /* Across a DST switch (late March in the EU): the wall-clock time is kept, not +24h. */
  const int64_t before_dst = local_ms(2026, 3, 28, 12, 0);
  t.kind = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_CALENDAR_DAILY;
  t.hour = 9;
  t.minute = 0;
  CHECK(nv_toast_trigger_resolve(&t, before_dst, &out) == NV_TOAST_TRIGGER_SCHEDULED &&
        out == local_ms(2026, 3, 29, 9, 0));

  /* FILETIME overflow guards (no signed-overflow UB in the WinRT DateTime conversion). */
  memset(&t, 0, sizeof(t));
  t.kind = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_UNIX_TIMESTAMP_MS;
  t.value_i64 = INT64_MAX;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_INVALID);
  t.value_i64 = NV_TOAST_MAX_FIRE_UNIX_MS;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_SCHEDULED &&
        out == NV_TOAST_MAX_FIRE_UNIX_MS);
  t.kind = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_DELAY_SECONDS;
  t.value_i64 = INT64_MAX / 1000;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_INVALID);
  t.value_i64 = (NV_TOAST_MAX_FIRE_UNIX_MS - now) / 1000;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_SCHEDULED &&
        out <= NV_TOAST_MAX_FIRE_UNIX_MS);
  t.value_i64 = 60;
  CHECK(nv_toast_trigger_resolve(&t, -1, &out) == NV_TOAST_TRIGGER_INVALID);

  t.kind = 9;
  CHECK(nv_toast_trigger_resolve(&t, now, &out) == NV_TOAST_TRIGGER_INVALID);
  CHECK(nv_toast_trigger_resolve(NULL, now, &out) == NV_TOAST_TRIGGER_INVALID);
}

static void test_single_line_and_blank_optionals(void) {
  NvNotificationsWinShowRequest req = base_request();
  req.title = S("Multi\nline\ttitle\r");
  req.subtitle = S(" \t ");
  NvNotificationsWinAction actions[1];
  memset(actions, 0, sizeof(actions));
  actions[0].id = S("reply");
  actions[0].label = S("Re\nply");
  actions[0].kind = NV_HYBRID_NOTIFICATION_ACTION_KIND_TEXT_INPUT;
  actions[0].placeholder = S("   ");
  actions[0].submit_label = S("\t");
  req.actions = actions;
  req.action_count = 1u;
  NvToastBuf xml = {0};
  CHECK(nv_toast_xml_build(&req, 0, &xml));
  CHECK(contains(&xml, "<text>Multilinetitle</text>"));
  CHECK(!contains(&xml, "<text> "));             /* blank subtitle omitted */
  CHECK(!contains(&xml, "placeHolderContent"));  /* blank placeholder omitted */
  CHECK(contains(&xml, "<action content=\"Reply\"")); /* blank submit label -> label */
  CHECK(!contains(&xml, "&#10;") && !contains(&xml, "&#9;"));
  nv_toast_buf_free(&xml);

  req.title = S(" \t\n");
  CHECK(!nv_toast_xml_build(&req, 0, &xml));
  nv_toast_buf_free(&xml);
}


static void test_payload_budget(void) {
  NvNotificationsWinShowRequest req = base_request();
  static char id[NV_MAX_NOTIFICATION_ID_BYTES + 1u];
  memset(id, '%', NV_MAX_NOTIFICATION_ID_BYTES); /* worst case: 3 bytes per id byte */
  id[NV_MAX_NOTIFICATION_ID_BYTES] = '\0';
  req.id = S(id);
  static char body[1501];
  memset(body, 'b', 1500u);
  body[1500] = '\0';
  req.body = S(body);
  static char url[1025];
  memset(url, 'u', 1024u);
  memcpy(url, "app://", 6u);
  url[1024] = '\0';
  req.url = S(url);
  NvNotificationsWinAction actions[NV_MAX_NOTIFICATION_ACTIONS];
  memset(actions, 0, sizeof(actions));
  static const char* const kIds[] = {"a0", "a1", "a2", "a3", "a4", "a5", "a6", "a7"};
  for (size_t i = 0u; i < NV_MAX_NOTIFICATION_ACTIONS; ++i) {
    actions[i].id = S(kIds[i % 8u]);
    actions[i].label = S("Act");
  }
  req.actions = actions;
  req.action_count = NV_MAX_NOTIFICATION_ACTIONS;
  NvToastBuf xml = {0};
  CHECK(nv_toast_xml_build(&req, 0, &xml));
  CHECK(xml.len <= NV_TOAST_MAX_XML_BYTES);
  /* Buttons dropped url/data; the body click still carries the url. */
  CHECK(!contains(&xml, "i=0&amp;u="));
  CHECK(contains(&xml, "&amp;u=app%3A"));
  /* Every button still decodes to id + action id + index. */
  const char* arg = strstr(xml.data, "arguments=\"");
  CHECK(arg != NULL);
  nv_toast_buf_free(&xml);

  /* Larger body: even `<toast launch>` drops url/data, ids still fit. */
  static char big_body[NV_MAX_NOTIFICATION_BODY_BYTES + 1u];
  memset(big_body, 'b', NV_MAX_NOTIFICATION_BODY_BYTES);
  big_body[NV_MAX_NOTIFICATION_BODY_BYTES] = '\0';
  req.body = S(big_body);
  CHECK(nv_toast_xml_build(&req, 0, &xml));
  CHECK(xml.len <= NV_TOAST_MAX_XML_BYTES && !contains(&xml, "u=app") &&
        contains(&xml, "&amp;a=a3&amp;i=3"));
  nv_toast_buf_free(&xml);

  /* Too large even with minimal activation strings: rejected, never silently truncated. */
  static char huge_body[NV_MAX_NOTIFICATION_BODY_BYTES + 1u];
  memset(huge_body, '&', NV_MAX_NOTIFICATION_BODY_BYTES); /* 5x escape growth */
  huge_body[NV_MAX_NOTIFICATION_BODY_BYTES] = '\0';
  req.body = S(huge_body);
  CHECK(!nv_toast_xml_build(&req, 0, &xml));
  nv_toast_buf_free(&xml);
}


static void test_live_progress(void) {
  NvNotificationsWinShowRequest req = base_request();
  NvNotifCLive live;
  memset(&live, 0, sizeof(live));
  live.rev = 1u;
  live.phase = NV_HYBRID_LIVE_PHASE_ACTIVE;
  live.has_progress = 1u;
  live.progress_value = 0.65f;
  live.compact_label.ptr = (const uint8_t*)"65%";
  live.compact_label.len = 3u;
  req.subtitle = S("Downloading...");
  req.live = &live;

  NvToastBuf xml = {0};
  CHECK(nv_toast_xml_build(&req, 0, &xml));
  CHECK(contains(&xml, "<progress title=\"Order shipped\" value=\"0.65\" "
                       "valueStringOverride=\"65%\" status=\"Downloading...\"/>"));
  CHECK(!contains(&xml, "<audio silent=\"true\"/>"));
  nv_toast_buf_free(&xml);

  /* Indeterminate progress + silent in-place update + body fallback for status. */
  req.subtitle = S("");
  req.silent = 1u;
  live.progress_indeterminate = 1u;
  live.compact_label.ptr = NULL;
  live.compact_label.len = 0u;
  CHECK(nv_toast_xml_build(&req, 0, &xml));
  CHECK(contains(&xml, "<progress title=\"Order shipped\" value=\"indeterminate\" "
                       "status=\"Your parcel is on its way\"/>"));
  CHECK(!contains(&xml, "valueStringOverride="));
  CHECK(contains(&xml, "<audio silent=\"true\"/>"));
  nv_toast_buf_free(&xml);

  /* Validation rejects out-of-range determinate progress and invalid phase. */
  live.progress_indeterminate = 0u;
  live.progress_value = 1.5f;
  CHECK(!nv_toast_request_validate(&req));
  live.progress_value = 0.5f;
  CHECK(nv_toast_request_validate(&req));
  live.phase = 9u;
  CHECK(!nv_toast_request_validate(&req));
}

int main(void) {
  test_minimal_payload();
  test_escaping_and_injection();
  test_actions_reply_image_audio_scenario();
  test_args_roundtrip();
  test_extract();
  test_tag();
  test_trigger();
  test_single_line_and_blank_optionals();
  test_payload_budget();
  test_live_progress();
  if (g_failures != 0) {
    fprintf(stderr, "notifications toast_xml tests: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("notifications toast_xml tests: OK\n");
  return 0;
}
