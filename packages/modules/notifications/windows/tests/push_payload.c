/* Portable unit tests for `windows/push_payload.c` (WNS raw push payload decoding). */
#include "../push_payload.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int g_failures = 0;

static void check_impl(int ok, const char* file, int line, const char* expr) {
  if (!ok) {
    fprintf(stderr, "%s:%d: CHECK failed: %s\n", file, line, expr);
    g_failures += 1;
  }
}

#define CHECK(cond) check_impl((cond) != 0, __FILE__, __LINE__, #cond)

/* Heap-allocated so ASan bounds-checks every slice against the real struct. */
static NvWinPushPayload* g_p;

static int decode_n(const char* s, size_t n) {
  return nv_win_push_payload_decode((const uint8_t*)s, n, 7u, g_p);
}

static int decode(const char* s) { return decode_n(s, strlen(s)); }

static int str_eq(NvNotifCStr s, const char* lit) {
  const size_t n = strlen(lit);
  if (n == 0u) return s.len == 0u;
  return s.len == n && s.ptr != NULL && memcmp(s.ptr, lit, n) == 0;
}

static int absent(NvNotifCStr s) { return s.len == 0u; }

/* Every slice of a decoded message lies inside the payload struct. */
static int inside(NvNotifCStr s) {
  if (s.len == 0u) return 1;
  const uint8_t* lo = (const uint8_t*)g_p;
  return s.ptr >= lo && s.ptr + s.len <= lo + sizeof(*g_p);
}

static int all_inside(void) {
  const NvNotifCPushMessage* m = &g_p->msg;
  int ok = inside(m->id) && inside(m->title) && inside(m->body) && inside(m->url);
  for (size_t i = 0u; i < m->data_count; ++i) {
    ok = ok && inside(m->data[i].key) && inside(m->data[i].value);
  }
  return ok;
}

static void test_json_fields(void) {
  CHECK(decode("{\"id\":\"msg-1\",\"title\":\"Build\",\"body\":\"Done\\nall green\","
               "\"url\":\"myapp://builds/42\",\"data\":{\"build\":\"42\",\"ok\":true,"
               "\"n\":-1.5e3,\"skip\":null,\"nested\":{\"a\":1},\"arr\":[1,2]}}"));
  const NvNotifCPushMessage* m = &g_p->msg;
  CHECK(str_eq(m->id, "msg-1"));
  CHECK(str_eq(m->title, "Build"));
  CHECK(str_eq(m->body, "Done\nall green"));
  CHECK(str_eq(m->url, "myapp://builds/42"));
  CHECK(m->silent == 0u);
  CHECK(m->received_unix_ms == 0);
  CHECK(m->data_count == 3u && m->data == g_p->data);
  CHECK(str_eq(m->data[0].key, "build") && str_eq(m->data[0].value, "42"));
  CHECK(str_eq(m->data[1].key, "ok") && str_eq(m->data[1].value, "true"));
  CHECK(str_eq(m->data[2].key, "n") && str_eq(m->data[2].value, "-1.5e3"));
  CHECK(all_inside());

  /* Only a title or only a body is still a visible message; neither makes it silent. */
  CHECK(decode("{\"body\":\"hi\"}") && g_p->msg.silent == 0u && absent(g_p->msg.title));
  CHECK(decode("{\"title\":\"hi\"}") && g_p->msg.silent == 0u && absent(g_p->msg.body));
  CHECK(decode("{\"data\":{\"k\":\"v\"}}") && g_p->msg.silent == 1u);
  CHECK(decode("  {}  ") && g_p->msg.silent == 1u && absent(g_p->msg.body) &&
        g_p->msg.data_count == 0u && g_p->msg.data == NULL);

  /* Escapes: `\uXXXX`, surrogate pairs, and an escaped key name. */
  CHECK(decode("{\"titl\\u0065\":\"caf\\u00e9 \\ud83d\\ude00\",\"body\":\"a\\/b\\\\c\\\"d\"}"));
  CHECK(str_eq(g_p->msg.title, "caf\xC3\xA9 \xF0\x9F\x98\x80"));
  CHECK(str_eq(g_p->msg.body, "a/b\\c\"d"));

  /* Wrong value types are ignored field by field; numeric ids are accepted. */
  CHECK(decode("{\"id\":42,\"title\":7,\"body\":[\"x\"],\"url\":true}"));
  CHECK(str_eq(g_p->msg.id, "42") && absent(g_p->msg.title) && absent(g_p->msg.body) &&
        absent(g_p->msg.url) && g_p->msg.silent == 1u);

  /* First occurrence of a fixed field wins. */
  CHECK(decode("{\"title\":\"first\",\"title\":\"second\",\"id\":\"a\",\"id\":\"b\"}"));
  CHECK(str_eq(g_p->msg.title, "first") && str_eq(g_p->msg.id, "a"));
}

static void test_ids(void) {
  CHECK(decode("{\"body\":\"x\"}") && str_eq(g_p->msg.id, "wns-7"));
  CHECK(decode("{\"id\":\"has space\"}") && str_eq(g_p->msg.id, "wns-7"));
  CHECK(decode("{\"id\":\"\"}") && str_eq(g_p->msg.id, "wns-7"));
  CHECK(nv_win_push_payload_decode((const uint8_t*)"x", 1u, 0u, g_p) &&
        str_eq(g_p->msg.id, "wns-0"));
  CHECK(nv_win_push_payload_decode((const uint8_t*)"x", 1u, UINT64_MAX, g_p) &&
        str_eq(g_p->msg.id, "wns-18446744073709551615"));
  char long_id[NV_MAX_NOTIFICATION_ID_BYTES + 32];
  memset(long_id, 0, sizeof(long_id));
  memcpy(long_id, "{\"id\":\"", 7u);
  memset(long_id + 7, 'i', NV_MAX_NOTIFICATION_ID_BYTES + 1u);
  memcpy(long_id + 8 + NV_MAX_NOTIFICATION_ID_BYTES, "\"}", 2u);
  CHECK(decode(long_id) && str_eq(g_p->msg.id, "wns-7"));
}

static void test_data_rules(void) {
  /* Without a `data` object, top-level scalars (except fixed fields and `nv_*`) are the data. */
  CHECK(decode("{\"title\":\"t\",\"order\":\"9\",\"nv_internal\":\"x\",\"obj\":{},\"n\":3}"));
  CHECK(g_p->msg.data_count == 2u);
  CHECK(str_eq(g_p->msg.data[0].key, "order") && str_eq(g_p->msg.data[0].value, "9"));
  CHECK(str_eq(g_p->msg.data[1].key, "n") && str_eq(g_p->msg.data[1].value, "3"));

  /* A `data` object replaces top-level scalars seen before and after it. */
  CHECK(decode("{\"a\":\"1\",\"data\":{\"b\":\"2\"},\"c\":\"3\"}"));
  CHECK(g_p->msg.data_count == 1u && str_eq(g_p->msg.data[0].key, "b"));
  /* A non-object `data` is a plain top-level scalar. */
  CHECK(decode("{\"data\":\"7\"}") && g_p->msg.data_count == 1u &&
        str_eq(g_p->msg.data[0].key, "data") && str_eq(g_p->msg.data[0].value, "7"));

  /* Values lose C0 / DEL / C1 controls and Bidi overrides (escaped or raw) but keep LF / tab. */
  CHECK(decode("{\"data\":{\"a\":\"x\\u0007y\\u007fz\\u0085!\","
               "\"b\":\"l1\\nl2\\tt\\r\",\"c\":\"\xE2\x80\xAE" "evil\\u2066\"}}"));
  CHECK(g_p->msg.data_count == 3u);
  CHECK(str_eq(g_p->msg.data[0].value, "xyz!"));
  CHECK(str_eq(g_p->msg.data[1].value, "l1\nl2\tt"));
  CHECK(str_eq(g_p->msg.data[2].value, "evil") && all_inside());
  /* A value that is only controls becomes empty, which is still a valid entry. */
  CHECK(decode("{\"data\":{\"k\":\"\\u0001\"}}") && g_p->msg.data_count == 1u &&
        g_p->msg.data[0].value.len == 0u);
  /* Top-level scalars are sanitized the same way. */
  CHECK(decode("{\"k\":\"a\\u001bb\"}") && g_p->msg.data_count == 1u &&
        str_eq(g_p->msg.data[0].value, "ab"));

  /* Duplicate keys: first wins. Invalid keys and oversized / NUL values are skipped. */
  CHECK(decode("{\"data\":{\"k\":\"1\",\"k\":\"2\",\"bad key\":\"x\",\"z\":\"\\u0000\"}}"));
  CHECK(g_p->msg.data_count == 1u && str_eq(g_p->msg.data[0].value, "1"));

  static char big[NV_WIN_PUSH_MAX_PAYLOAD_BYTES];
  int n = snprintf(big, sizeof(big), "{\"data\":{\"v\":\"");
  memset(big + n, 'v', NV_MAX_NOTIFICATION_DATA_VALUE_BYTES + 1u);
  n += (int)NV_MAX_NOTIFICATION_DATA_VALUE_BYTES + 1;
  n += snprintf(big + n, sizeof(big) - (size_t)n, "\",\"ok\":\"y\"}}");
  CHECK(decode_n(big, (size_t)n) && g_p->msg.data_count == 1u &&
        str_eq(g_p->msg.data[0].key, "ok"));

  /* At most `NV_MAX_NOTIFICATION_DATA_ENTRIES` entries, in payload order. */
  n = snprintf(big, sizeof(big), "{\"data\":{");
  for (int i = 0; i < (int)NV_MAX_NOTIFICATION_DATA_ENTRIES + 5; ++i) {
    n += snprintf(big + n, sizeof(big) - (size_t)n, "%s\"k%d\":%d", i == 0 ? "" : ",", i, i);
  }
  n += snprintf(big + n, sizeof(big) - (size_t)n, "}}");
  CHECK(decode_n(big, (size_t)n) && g_p->msg.data_count == NV_MAX_NOTIFICATION_DATA_ENTRIES);
  CHECK(str_eq(g_p->msg.data[0].key, "k0") &&
        str_eq(g_p->msg.data[NV_MAX_NOTIFICATION_DATA_ENTRIES - 1].key, "k15"));
  CHECK(all_inside());
}

static void test_url_policy(void) {
  static const char* const kRejected[] = {
      "{\"url\":\"javascript:alert(1)\"}", "{\"url\":\"JavaScript:alert(1)\"}",
      "{\"url\":\"vbscript:x\"}",          "{\"url\":\"data:text/html,<b>\"}",
      "{\"url\":\" https://a.example\"}",  "{\"url\":\"https://a.example/\\u202e\"}",
      "{\"url\":\"https://a\\tb\"}",       "{\"url\":\"\"}",
  };
  for (size_t i = 0u; i < sizeof(kRejected) / sizeof(kRejected[0]); ++i) {
    CHECK(decode(kRejected[i]) && absent(g_p->msg.url));
  }
  CHECK(decode("{\"url\":\"/inbox/42\"}") && str_eq(g_p->msg.url, "/inbox/42"));
  /* An escaped scheme cannot sneak past the policy. */
  CHECK(decode("{\"url\":\"\\u006aavascript:alert(1)\"}") && absent(g_p->msg.url));
}

static void test_sanitization(void) {
  /* Titles drop every control char; bodies keep LF/tab but drop CR, C1, and Bidi overrides. */
  CHECK(decode("{\"title\":\"a\\nb\\u0007c\",\"body\":\"x\\r\\ny\\tz\\u0085\\u202e!\"}"));
  CHECK(str_eq(g_p->msg.title, "abc"));
  CHECK(str_eq(g_p->msg.body, "x\ny\tz!"));
  /* Nothing visible left: the field is absent and the message becomes silent. */
  CHECK(decode("{\"title\":\"\\u202e \",\"body\":\"\\u200b\"}"));
  CHECK(absent(g_p->msg.title) && absent(g_p->msg.body) && g_p->msg.silent == 1u);
  /* An escaped NUL makes the field invalid (never truncated at the NUL). */
  CHECK(decode("{\"body\":\"a\\u0000b\"}") && absent(g_p->msg.body));
  /* Plain-text payloads are sanitized the same way. */
  CHECK(decode("hi\x1b[31m\xE2\x80\xAE there") && str_eq(g_p->msg.body, "hi[31m there") &&
        g_p->msg.silent == 1u);
}

static void test_bounds(void) {
  static char big[NV_WIN_PUSH_MAX_PAYLOAD_BYTES + 2];
  /* A title over the cap is cut on a UTF-8 boundary (2-byte chars straddle the cap). */
  int n = snprintf(big, sizeof(big), "{\"title\":\"a");
  for (int i = 0; i < (int)NV_MAX_NOTIFICATION_TITLE_BYTES; ++i) {
    memcpy(big + n, "\xC3\xA9", 2u);
    n += 2;
  }
  n += snprintf(big + n, sizeof(big) - (size_t)n, "\"}");
  CHECK(decode_n(big, (size_t)n));
  CHECK(g_p->msg.title.len == NV_MAX_NOTIFICATION_TITLE_BYTES - 1u);
  CHECK(nv_notif_validate_text(g_p->msg.title.ptr, g_p->msg.title.len,
                               NV_MAX_NOTIFICATION_TITLE_BYTES, 1));

  /* Plain text over the body cap is cut to it. */
  memset(big, 'b', NV_MAX_NOTIFICATION_BODY_BYTES + 100u);
  CHECK(decode_n(big, NV_MAX_NOTIFICATION_BODY_BYTES + 100u));
  CHECK(g_p->msg.body.len == NV_MAX_NOTIFICATION_BODY_BYTES && g_p->msg.silent == 1u);

  /* Exactly the WNS cap decodes; one byte more is dropped. */
  memset(big, 'c', sizeof(big));
  CHECK(decode_n(big, NV_WIN_PUSH_MAX_PAYLOAD_BYTES));
  CHECK(!decode_n(big, NV_WIN_PUSH_MAX_PAYLOAD_BYTES + 1u));

  /* A full-size JSON payload of escapes stays inside the arena. */
  n = snprintf(big, sizeof(big), "{\"body\":\"");
  while ((size_t)n + 8u < NV_WIN_PUSH_MAX_PAYLOAD_BYTES) {
    memcpy(big + n, "\\u00e9", 6u);
    n += 6;
  }
  n += snprintf(big + n, sizeof(big) - (size_t)n, "\"}");
  CHECK(decode_n(big, (size_t)n) && g_p->msg.body.len > 0u &&
        g_p->msg.body.len <= NV_MAX_NOTIFICATION_BODY_BYTES && all_inside());
}

static void test_fallback_and_rejects(void) {
  /* Malformed JSON and non-object JSON are delivered verbatim as silent text. */
  static const char* const kText[] = {
      "{\"title\":\"x\",}", "{\"title\":\"x\"} trailing", "{\"a\":01}", "{\"a\":1.}",
      "{\"a\":tru}",        "{'a':1}",                    "[1,2]",      "{\"a\":\"\\x\"}",
      "{\"a\":\"\\ud800\"}", "{\"a\":\"\\udc00\"}",        "{\"a\":\"\\ud800\\u0041\"}",
      "{\"a\":\"tab\there\"}", "{\"a\" 1}",              "{",
      /* An unpaired surrogate anywhere, even beside valid fields or in an ignored member. */
      "{\"title\":\"ok\",\"bad\":\"\\ud800\"}", "{\"nested\":{\"x\":\"\\ud800\"},\"title\":\"ok\"}",
      "{\"title\":\"ok\",\"arr\":[\"\\udfff\"]}", "{\"title\":\"\\ud83d\\u0041ok\"}",
      "{\"title\":\"\\ud83d\"}",          "{\"data\":{\"k\":\"\\ude00\"},\"body\":\"b\"}",
      "{\"\\ud800\":\"key\"}",
  };
  for (size_t i = 0u; i < sizeof(kText) / sizeof(kText[0]); ++i) {
    CHECK(decode(kText[i]));
    /* Delivered verbatim (nothing here needs sanitizing) as a silent body. */
    CHECK(g_p->msg.silent == 1u && absent(g_p->msg.title) && absent(g_p->msg.url) &&
          g_p->msg.data_count == 0u && str_eq(g_p->msg.id, "wns-7") &&
          str_eq(g_p->msg.body, kText[i]));
  }

  /* Nesting beyond the depth cap is not JSON (bounded recursion). */
  static char deep[256];
  int n = snprintf(deep, sizeof(deep), "{\"a\":");
  for (int i = 0; i < NV_WIN_PUSH_MAX_JSON_DEPTH + 2; ++i) deep[n++] = '[';
  for (int i = 0; i < NV_WIN_PUSH_MAX_JSON_DEPTH + 2; ++i) deep[n++] = ']';
  deep[n++] = '}';
  CHECK(decode_n(deep, (size_t)n) && g_p->msg.silent == 1u && g_p->msg.body.len == (size_t)n);
  n = snprintf(deep, sizeof(deep), "{\"a\":[[[]]],\"title\":\"ok\"}");
  CHECK(decode_n(deep, (size_t)n) && str_eq(g_p->msg.title, "ok"));

  /* Empty content is a silent message without a body. */
  CHECK(nv_win_push_payload_decode(NULL, 0u, 1u, g_p) && absent(g_p->msg.body) &&
        g_p->msg.silent == 1u && str_eq(g_p->msg.id, "wns-1"));
  /* Invalid UTF-8 and embedded NULs are rejected outright. */
  CHECK(!decode_n("a\0b", 3u));
  CHECK(!decode("\xC0\x80"));
  CHECK(!decode("\xED\xA0\x80"));
  CHECK(!nv_win_push_payload_decode(NULL, 1u, 1u, g_p));
  CHECK(!nv_win_push_payload_decode((const uint8_t*)"x", 1u, 1u, NULL));
}

/* Every decoded field satisfies the policy `PushMessageRecord` ingress re-validates. */
static int invariants_hold(void) {
  const NvNotifCPushMessage* m = &g_p->msg;
  int ok = all_inside() && nv_notif_validate_id(m->id.ptr, m->id.len) &&
           m->data_count <= NV_MAX_NOTIFICATION_DATA_ENTRIES &&
           ((absent(m->title) && absent(m->body)) ? m->silent == 1u : m->silent <= 1u);
  ok = ok && (absent(m->title) || nv_notif_validate_text(m->title.ptr, m->title.len,
                                                         NV_MAX_NOTIFICATION_TITLE_BYTES, 1));
  ok = ok && (absent(m->body) || nv_notif_validate_text(m->body.ptr, m->body.len,
                                                        NV_MAX_NOTIFICATION_BODY_BYTES, 1));
  ok = ok && (absent(m->url) || nv_notif_validate_url(m->url.ptr, m->url.len));
  for (size_t i = 0u; i < m->data_count; ++i) {
    ok = ok && nv_notif_validate_data_entry(m->data[i].key.ptr, m->data[i].key.len,
                                            m->data[i].value.ptr, m->data[i].value.len);
  }
  return ok;
}

/* Deterministic random JSON-ish inputs (xorshift64): decoding never reads or writes out of
 * bounds (ASan) and never yields a field outside its policy. */
static void test_random_inputs(void) {
  static const char* const kTokens[] = {
      "{",     "}",       "[",      "]",       "\"",       ":",        ",",       "\\",
      "\\u", "d83d",    "de00",   "0041",    "0000",     "202e",     "title",   "body",
      "url",   "id",      "data",   "nv_x",    "true",     "null",     "-1.5e3",  "0",
      " ",     "\n",      "\xC3\xA9", "\xE2\x80\xAE", "https://a", "javascript:", "k", "\x7f",
  };
  static char buf[NV_WIN_PUSH_MAX_PAYLOAD_BYTES];
  uint64_t state = 0x9E3779B97F4A7C15ull;
  int decoded = 0;
  for (int iter = 0; iter < 20000; ++iter) {
    size_t n = 0u;
    state ^= state << 13;
    state ^= state >> 7;
    state ^= state << 17;
    const size_t tokens = (size_t)(state % 64u);
    for (size_t t = 0u; t < tokens; ++t) {
      state ^= state << 13;
      state ^= state >> 7;
      state ^= state << 17;
      const char* tok = kTokens[state % (sizeof(kTokens) / sizeof(kTokens[0]))];
      const size_t len = strlen(tok);
      if (n + len > sizeof(buf)) break;
      memcpy(buf + n, tok, len);
      n += len;
    }
    if (decode_n(buf, n)) {
      decoded += 1;
      CHECK(invariants_hold());
    }
  }
  CHECK(decoded > 0);
  /* Well-formed shapes built from the same tokens decode as JSON. */
  CHECK(decode("{\"data\":{\"a\":\"1\"},\"data\":{\"b\":\"2\"}}") &&
        g_p->msg.data_count == 1u && str_eq(g_p->msg.data[0].key, "a") && invariants_hold());
}

int main(void) {
  g_p = (NvWinPushPayload*)malloc(sizeof(NvWinPushPayload));
  if (g_p == NULL) return 1;
  test_json_fields();
  test_ids();
  test_data_rules();
  test_url_policy();
  test_sanitization();
  test_bounds();
  test_fallback_and_rejects();
  test_random_inputs();
  free(g_p);
  if (g_failures != 0) {
    fprintf(stderr, "notifications WNS payload tests: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("notifications WNS payload tests: OK\n");
  return 0;
}
