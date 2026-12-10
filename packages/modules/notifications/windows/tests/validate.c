/* Portable unit tests for `windows/validate.c` (show-request and toast-registration validation)
 * and the hero-image local file URI policy (`windows/toast_xml.c`). */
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



static int contains(const NvToastBuf* buf, const char* needle) {
  return buf->data != NULL && strstr(buf->data, needle) != NULL;
}

static NvNotificationsWinShowRequest base_request(void) {
  NvNotificationsWinShowRequest req;
  memset(&req, 0, sizeof(req));
  req.id = S("order-42");
  req.title = S("Order shipped");
  req.urgency = NV_HYBRID_NOTIFICATION_URGENCY_NORMAL;
  return req;
}

static void test_request_validation(void) {
  NvNotificationsWinShowRequest req = base_request();
  CHECK(nv_toast_request_validate(&req));
  CHECK(!nv_toast_request_validate(NULL));

  req.urgency = 3u;
  CHECK(!nv_toast_request_validate(&req));
  req = base_request();

  NvNotificationsWinAction action;
  memset(&action, 0, sizeof(action));
  action.id = S("open");
  action.label = S("Open");
  req.actions = &action;
  req.action_count = 1u;
  CHECK(nv_toast_request_validate(&req));
  action.placeholder = S("Type");  /* button with input fields (validate.rs parity) */
  CHECK(!nv_toast_request_validate(&req));
  action.placeholder = S("");
  action.submit_label = S("Send");
  CHECK(!nv_toast_request_validate(&req));
  action.kind = NV_HYBRID_NOTIFICATION_ACTION_KIND_TEXT_INPUT;
  CHECK(nv_toast_request_validate(&req));
  action.kind = 2u;
  CHECK(!nv_toast_request_validate(&req));
  req = base_request();

  NvNotificationsWinAttachment att;
  memset(&att, 0, sizeof(att));
  att.uri = S("file:///C:/a.png");
  att.kind = NV_HYBRID_NOTIFICATION_ATTACHMENT_KIND_VIDEO;
  req.attachments = &att;
  req.attachment_count = 1u;
  CHECK(nv_toast_request_validate(&req));
  att.kind = NV_HYBRID_NOTIFICATION_ATTACHMENT_KIND_VIDEO + 1u;
  CHECK(!nv_toast_request_validate(&req));
  att.kind = NV_HYBRID_NOTIFICATION_ATTACHMENT_KIND_IMAGE;
  att.uri = S("javascript:alert(1)");
  CHECK(!nv_toast_request_validate(&req));
  req = base_request();

  req.url = S("javascript:alert(1)");
  CHECK(!nv_toast_request_validate(&req));
  req.url = S("app://inbox");
  CHECK(nv_toast_request_validate(&req));
  req.trigger.kind = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_CALENDAR_WEEKLY;
  req.trigger.weekday = 9u;
  CHECK(!nv_toast_request_validate(&req));
}

static void test_local_file_uri(void) {
  static const char* const kOk[] = {
      "file:///C:/Users/me/a.png",
      "file:///d:/x/y%20z.jpg",
      "file:///C:/a..b/c.png",
  };
  static const char* const kBad[] = {
      "file://attacker.example/share/a.png", /* UNC host -> SMB / NTLM leak */
      "file:////attacker/share/a.png",
      "file:///\\\\attacker\\share\\a.png",
      "file:///C:/x/../../Windows/a.png",
      "file:///C:/x/..",
      "file:///C:/x/%2e%2e/a.png",
      "file:///C:/x%2Fy.png",
      "file:///C:\\x.png",
      "file:///C:",
      "file:///1:/a.png",
      "https://example.com/a.png",
      "file:///C:/a\x01.png",
  };
  for (size_t i = 0u; i < sizeof(kOk) / sizeof(kOk[0]); ++i) {
    check_impl(nv_toast_is_local_file_uri(S(kOk[i])), __FILE__, __LINE__, kOk[i]);
  }
  for (size_t i = 0u; i < sizeof(kBad) / sizeof(kBad[0]); ++i) {
    check_impl(!nv_toast_is_local_file_uri(S(kBad[i])), __FILE__, __LINE__, kBad[i]);
  }
  /* A UNC attachment never reaches the XML. */
  NvNotificationsWinShowRequest req = base_request();
  NvNotificationsWinAttachment att;
  memset(&att, 0, sizeof(att));
  att.uri = S("file://attacker.example/share/a.png");
  att.kind = NV_HYBRID_NOTIFICATION_ATTACHMENT_KIND_IMAGE;
  req.attachments = &att;
  req.attachment_count = 1u;
  NvToastBuf xml = {0};
  CHECK(nv_toast_xml_build(&req, 0, &xml));
  CHECK(!contains(&xml, "<image"));
  nv_toast_buf_free(&xml);
}

static void test_config_validation(void) {
  NvNotificationsWinToastConfig c;
  memset(&c, 0, sizeof(c));
  c.aumid = S("Acme.Mail");
  c.display_name = S("Acme Mail");
  c.activator_clsid = S("{5B0D3C8E-3F0A-4D7B-9E21-6C4A1B7F2D90}");
  CHECK(nv_toast_config_validate(&c, 0) == NV_MOD_OK);
  c.icon_path = S("C:\\Program Files\\Acme\\mail.png");
  CHECK(nv_toast_config_validate(&c, 0) == NV_MOD_OK);
  c.icon_path = S("D:/icons/mail.ico");
  CHECK(nv_toast_config_validate(&c, 0) == NV_MOD_OK);

  static const char* const kBadClsid[] = {
      "Acme.Activator",                          /* ProgID -> HKCU hijack via CLSIDFromString */
      "5B0D3C8E-3F0A-4D7B-9E21-6C4A1B7F2D90",    /* no braces */
      "{5B0D3C8E-3F0A-4D7B-9E21-6C4A1B7F2D9G}",  /* non-hex */
      "{5B0D3C8E3F0A-4D7B-9E21-6C4A1B7F2D90A}",  /* misplaced dash */
      "{5B0D3C8E-3F0A-4D7B-9E21-6C4A1B7F2D9}",
  };
  for (size_t i = 0u; i < sizeof(kBadClsid) / sizeof(kBadClsid[0]); ++i) {
    NvNotificationsWinToastConfig bad = c;
    bad.activator_clsid = S(kBadClsid[i]);
    check_impl(nv_toast_config_validate(&bad, 0) == NV_MOD_INVALID_ARG, __FILE__, __LINE__,
               kBadClsid[i]);
    check_impl(nv_toast_config_validate(&bad, 1) == NV_MOD_INVALID_ARG, __FILE__, __LINE__,
               kBadClsid[i]);
  }
  static const char* const kBadIcons[] = {
      "\\\\attacker\\share\\a.png", "//attacker/share/a.png", "javascript:alert(1)",
      "data:image/png;base64,AAAA", "relative\\a.png",       "C:\\x\\..\\..\\a.png",
      "C:\\a\x7f.png",              "C:\\a\xC2\x85.png",      "C:\\a\xE2\x80\xAE.png",
      "C:a.png",
  };
  for (size_t i = 0u; i < sizeof(kBadIcons) / sizeof(kBadIcons[0]); ++i) {
    NvNotificationsWinToastConfig bad = c;
    bad.icon_path = S(kBadIcons[i]);
    check_impl(nv_toast_config_validate(&bad, 0) == NV_MOD_INVALID_ARG, __FILE__, __LINE__,
               kBadIcons[i]);
  }
  static const char* const kBadNames[] = {"", "  ", "Acme\x01Mail", "Acme\xC2\x9BMail",
                                          "Acme\xE2\x80\xAEMail"};
  for (size_t i = 0u; i < sizeof(kBadNames) / sizeof(kBadNames[0]); ++i) {
    NvNotificationsWinToastConfig bad = c;
    bad.display_name = S(kBadNames[i]);
    check_impl(nv_toast_config_validate(&bad, 0) == NV_MOD_INVALID_ARG, __FILE__, __LINE__,
               "display name");
  }
  NvNotificationsWinToastConfig bad = c;
  bad.aumid = S("has space");
  CHECK(nv_toast_config_validate(&bad, 0) == NV_MOD_INVALID_ARG);
  bad.aumid = S("a\\b");
  CHECK(nv_toast_config_validate(&bad, 0) == NV_MOD_INVALID_ARG);
  bad = c;
  bad.activator_clsid = S("");
  CHECK(nv_toast_config_validate(&bad, 0) == NV_MOD_INVALID_ARG); /* unpackaged needs one */
  /* Packaged: AUMID / display name come from the package; an empty CLSID is allowed. */
  NvNotificationsWinToastConfig packaged;
  memset(&packaged, 0, sizeof(packaged));
  CHECK(nv_toast_config_validate(&packaged, 1) == NV_MOD_OK);
  CHECK(nv_toast_config_validate(NULL, 1) == NV_MOD_INVALID_ARG);
}

int main(void) {
  test_request_validation();
  test_config_validation();
  test_local_file_uri();
  if (g_failures != 0) {
    fprintf(stderr, "notifications validate tests: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("notifications validate tests: OK\n");
  return 0;
}
