// Unit tests for shared C++20 WebView URL/message validation, session table, and eval tracker.
#include <nv/webview/helpers.hpp>
#include <nv/webview/validation.hpp>

#include <cassert>
#include <cmath>
#include <memory>
#include <string>
#include <vector>

namespace {

using namespace nv::webview_cxx;

struct DummySession {
  uint32_t session_id = 0u;
  NvSurfaceToken owner{0u, 0u};
  std::string tag;
};

void test_url_validation() {
  assert(validate_url("https://example.com") == "https://example.com");
  assert(validate_url("  HTTPS://Example.ORG/path?a=1#h") == "HTTPS://Example.ORG/path?a=1#h");
  assert(validate_url("http://localhost:8080/test") == "http://localhost:8080/test");
  assert(validate_url("about:blank") == "about:blank");
  assert(validate_url("  ABOUT:BLANK") == "ABOUT:BLANK");

  const std::string max_ok = "https://a.co/" + std::string(kMaxUrlBytes - 13u, 'x');
  assert(max_ok.size() == kMaxUrlBytes);
  assert(validate_url(max_ok).has_value());

  const std::string too_long = "https://a.co/" + std::string(kMaxUrlBytes - 12u, 'x');
  assert(too_long.size() == kMaxUrlBytes + 1u);
  assert(!validate_url(too_long).has_value());

  const char* const rejected[] = {
      "",
      "   ",
      "https://",
      "https:///no-host",
      "https://?query-only",
      "https://#frag-only",
      "https://bad host/path",
      "http://",
      "http://bad host",
      "javascript:alert(1)",
      "JAVASCRIPT:void(0)",
      "data:text/html,<h1>x</h1>",
      "file:///etc/passwd",
      "vbscript:msgbox(1)",
      "//evil.example/a",
      "about:blank/extra",
      "\thttps://example.com",
      "\nhttps://example.com",
      "https://example.com\r\n",
      "https://example.com/\x01",
      "https://example.com/\x7f",
  };
  for (const char* bad : rejected) {
    assert(!is_safe_url(bad));
  }
  const std::string with_nul("https://example.com/a\0b", 23u);
  assert(!is_safe_url(with_nul));
}

void test_message_validation_and_json_quote() {
  const std::string exact(kMaxMessageBytes, 'm');
  assert(is_valid_message_body(exact));
  assert(clamp_message_body(exact).size() == kMaxMessageBytes);

  // Place a 4-byte emoji straddling the cap boundary to verify UTF-8 boundary preservation.
  std::string over(kMaxMessageBytes - 2u, 'a');
  over += "\xF0\x9F\x9A\x80";  // rocket (4 bytes)
  assert(!is_valid_message_body(over));
  const std::string_view clamped = clamp_message_body(over);
  assert(clamped.size() == kMaxMessageBytes - 2u);

  const std::string quoted = json_quote_utf8("hi \"world\"\n\\ok\x01");
  assert(quoted == "\"hi \\\"world\\\"\\n\\\\ok\\u0001\"");
  assert(build_post_message_js("ok") ==
         "window.dispatchEvent(new MessageEvent('message',{data:\"ok\"}));");
}

void test_config_and_progress_helpers() {
  nv::hybrid::WebViewConfig empty_cfg{};
  empty_cfg.initialUrl = "";
  assert(validate_config_or_throw(empty_cfg) == "about:blank");

  nv::hybrid::WebViewConfig bad_cfg{};
  bad_cfg.initialUrl = "javascript:alert(1)";
  bool threw = false;
  try {
    (void)validate_config_or_throw(bad_cfg);
  } catch (const nv::host::DirectError& e) {
    threw = (e.code() == NV_MOD_INVALID_ARG);
  }
  assert(threw);

  nv::hybrid::WebViewConfig bad_ua{};
  bad_ua.initialUrl = "https://example.com";
  bad_ua.userAgent = "Bad\nUA";
  threw = false;
  try {
    (void)validate_config_or_throw(bad_ua);
  } catch (const nv::host::DirectError& e) {
    threw = (e.code() == NV_MOD_INVALID_ARG);
  }
  assert(threw);

  const auto route = Proxy::parse("http://user:secret@127.0.0.1:8137/challenge/origin");
  assert(route && route->partition == "origin" && route->user == "user" &&
         route->password == "secret" && route->endpoint() == "http://127.0.0.1:8137");
  for (auto value : {"http://u:p@10.0.0.1:80/challenge/origin", "http://u:p@127.0.0.1:0/challenge/origin",
                     "http://u:p@127.0.0.1:65536/challenge/origin", "http://u@127.0.0.1:80/challenge/origin",
                     "http://u:p@127.0.0.1:80/challenge/..", "http://u:p@127.0.0.1:80/challenge/a/b",
                     "http://u:p@127.0.0.1:80/challenge/origin?q=1",
                     "http://u:p@127.0.0.1:80/challenge/origin#frag"}) {
    assert(!Proxy::parse(value));
  }

  for (auto ok_host : {"example.com", "sub.example.org.", "xn--bcher-kva.xn--p1ai", "a.b-c.dev"}) {
    assert(is_guest_allowed_hostname(ok_host));
  }
  for (auto bad_host : {"", ".", "..", "localhost", "LOCALHOST.", "foo.localhost", "a.b.LocalHost.",
                        "127.0.0.1", "127.1", "0177.0.0.1", "0x7f.0x1", "127.0x1", "2130706433",
                        "0x7f000001", "169.254.169.254", "::1", "[::1]", "[::ffff:127.0.0.1]",
                        "a:b", "a..b", ".example.com", "bad host.com", "intranet"}) {
    assert(!is_guest_allowed_hostname(bad_host));
  }

  for (std::string_view ok_res :
       {"about:blank", "ABOUT:BLANK", "data:text/html,<p>ok</p>", "https://example.com/a",
        "https://user@example.org.:8443/p?q=1", "wss://sub.example.dev/ws"}) {
    assert(nv_webview_is_allowed_guest_resource_url(ok_res.data(), ok_res.size()));
  }
  for (std::string_view bad_res :
       {"", "https://127.0.0.1/", "https://localhost.:8080/", "ws://localhost.:8080/",
        "https://0x7f000001/", "https://[::1]:443/", "https://sub.localhost./a",
        "file:///etc/passwd", "javascript:alert(1)", "data:text/javascript,alert(1)"}) {
    assert(!nv_webview_is_allowed_guest_resource_url(bad_res.data(), bad_res.size()));
  }

  // data_partition validation parity with Rust policy.rs.
  assert(kMaxDataPartitionBytes == 128u);
  assert(is_valid_data_partition("origin-a_1.0"));
  assert(is_valid_data_partition(std::string(kMaxDataPartitionBytes, 'z')));
  assert(!is_valid_data_partition(std::string(kMaxDataPartitionBytes + 1u, 'z')));
  for (const char* bad_part : {"", ".", "..", "a..b", "a/b", "a\\b", "has space", "bad:id"}) {
    assert(!is_valid_data_partition(bad_part));
    nv::hybrid::WebViewConfig bad_part_cfg{};
    bad_part_cfg.initialUrl = "https://example.com";
    bad_part_cfg.dataPartition = bad_part;
    threw = false;
    try {
      (void)validate_config_or_throw(bad_part_cfg);
    } catch (const nv::host::DirectError& e) {
      threw = (e.code() == NV_MOD_INVALID_ARG);
    }
    assert(threw);
  }

  nv::hybrid::WebViewConfig isolated_cfg{};
  isolated_cfg.initialUrl = "https://example.com";
  isolated_cfg.dataPartition = "tenant_a.v1";
  isolated_cfg.ephemeral = true;
  assert(validate_config_or_throw(isolated_cfg) == "https://example.com");

  // format_partition_key: case-distinct, <= 64 bytes, never ends in '.', safe for reserved names.
  const std::string key_upper = format_partition_key("Tenant-A");
  const std::string key_lower = format_partition_key("tenant-a");
  assert(key_upper != key_lower);
  assert(key_upper.starts_with("nv_part_tenant-a_"));
  assert(key_lower.starts_with("nv_part_tenant-a_"));
  assert(key_upper.size() <= 64u);
  const std::string key_dot = format_partition_key("foo.");
  assert(!key_dot.empty() && key_dot.back() != '.');
  assert(key_dot != format_partition_key("foo"));
  const std::string key_reserved = format_partition_key("CON");
  assert(key_reserved.starts_with("nv_part_con_"));
  const std::string key_max = format_partition_key(std::string(kMaxDataPartitionBytes, 'A'));
  assert(key_max.size() == 64u);

  assert(progress_fraction_to_bps(-0.5) == 0u);
  assert(progress_fraction_to_bps(std::nan("")) == 0u);
  assert(progress_fraction_to_bps(0.5) == 5000u);
  assert(progress_fraction_to_bps(1.5) == 10000u);
  assert(!make_unsupported_capabilities().supported);
  assert(make_supported_capabilities().supported);
}

void test_session_table_scoping_and_teardown() {
  SessionTable<DummySession> table;
  const NvSurfaceToken s1{10u, 1u};
  const NvSurfaceToken s1_gen2{10u, 2u};
  const NvSurfaceToken s2{20u, 1u};
  const NvSurfaceToken wild{0u, 0u};

  const uint32_t id1 = table.insert(s1, std::make_shared<DummySession>(DummySession{0u, {}, "a"}));
  const uint32_t id2 = table.insert(s1, std::make_shared<DummySession>(DummySession{0u, {}, "b"}));
  const uint32_t id3 = table.insert(s2, std::make_shared<DummySession>(DummySession{0u, {}, "c"}));
  assert(id1 != 0u && id2 != id1 && id3 != id2);
  assert(table.count() == 3u);

  // Surface isolation: s2 and stale gen cannot access s1 sessions.
  assert(table.find_for_surface(s1, id1) != nullptr);
  assert(table.find_for_surface(s2, id1) == nullptr);
  assert(table.find_for_surface(s1_gen2, id1) == nullptr);
  assert(table.find_for_surface(wild, id1) != nullptr);

  // Teardown reaps only s1 sessions, leaving s2 intact.
  const auto reaped = table.take_by_surface(s1);
  assert(reaped.size() == 2u);
  assert(table.count() == 1u);
  assert(table.find_for_surface(s2, id3) != nullptr);

  assert(table.take_for_surface(s1, id3) == nullptr);
  assert(table.take_for_surface(s2, id3) != nullptr);
  assert(table.count() == 0u);
}

void test_eval_cancel_tracker() {
  EvalCancelTracker tracker;

  // Pre-cancel tombstone suppresses subsequent registration and settles cb with NV_MOD_CANCELLED.
  tracker.cancel(50u);
  int32_t pre_cancel_st = 0;
  assert(!tracker.register_eval(50u, 1u, [&](int32_t st, std::string) { pre_cancel_st = st; }));
  assert(pre_cancel_st == NV_MOD_CANCELLED);

  // Normal completion fires once.
  int32_t got_st = -999;
  std::string got_val;
  assert(tracker.register_eval(51u, 1u, [&](int32_t st, std::string v) {
    got_st = st;
    got_val = std::move(v);
  }));
  assert(tracker.complete(51u, NV_MOD_OK, "42"));
  assert(!tracker.complete(51u, NV_MOD_OK, "dup"));
  assert(got_st == NV_MOD_OK && got_val == "42");

  // Session cancel completes pending evals for that session with NV_MOD_CANCELLED.
  int32_t s1_st = 0;
  int32_t s2_st = 0;
  assert(tracker.register_eval(52u, 1u, [&](int32_t st, std::string) { s1_st = st; }));
  assert(tracker.register_eval(53u, 2u, [&](int32_t st, std::string) { s2_st = st; }));
  tracker.cancel_for_session(1u);
  assert(s1_st == NV_MOD_CANCELLED && s2_st == 0);

  tracker.close_all();
  assert(s2_st == NV_MOD_CANCELLED);
  int32_t post_close_st = 0;
  assert(!tracker.register_eval(54u, 2u, [&](int32_t st, std::string) { post_close_st = st; }));
  assert(post_close_st == NV_MOD_CANCELLED);
}

}  // namespace

int main() {
  test_url_validation();
  test_message_validation_and_json_quote();
  test_config_and_progress_helpers();
  test_session_table_scoping_and_teardown();
  test_eval_cancel_tracker();
  return 0;
}
