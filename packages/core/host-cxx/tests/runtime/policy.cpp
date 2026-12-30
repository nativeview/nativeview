// Host policy tests (pure headers shared by every native shell): the link-scheme allowlist and
// local-file rule (`urls.hpp`), and the launch command line + app-state lifecycle
// (`launch_options.hpp`).
#include <clocale>
#include <cstdlib>
#include <string>
#include <vector>

#include "../check.h"
#include "nv/host/core_resources.hpp"
#include "nv/host/launch_options.hpp"
#include "nv/host/urls.hpp"

namespace {

using namespace nv::host;

void set_env(const char* name, const char* value) {
#if defined(_WIN32)
  _putenv_s(name, value != nullptr ? value : "");
#else
  if (value != nullptr) {
    setenv(name, value, 1);
  } else {
    unsetenv(name);
  }
#endif
}

void test_local_file_path() {
  const auto path = [](const char* url) { return std::string(local_file_path(url).value_or("<none>")); };
  CHECK(path("/tmp/a.png") == "/tmp/a.png");
  CHECK(path("C:\\img\\a.png") == "C:\\img\\a.png");
  CHECK(path("C:/img/a.png") == "C:/img/a.png");
  CHECK(path("file:///tmp/a%20b.png") == "/tmp/a%20b.png");  // still percent-encoded
  CHECK(path("file:///C:/img/a.png") == "C:/img/a.png");
  CHECK(path("file:///a:b/img.png") == "/a:b/img.png");  // POSIX path with `:` is not a Windows drive
  CHECK(path("file:///1:/img.png") == "/1:/img.png");    // non-alpha drive is POSIX
  CHECK(path("file:///C:") == "<none>");                 // bare drive letter without slash is drive-relative
  CHECK(path("FILE://localhost/tmp/a.png") == "/tmp/a.png");
  CHECK(path("file:/tmp/a.png") == "/tmp/a.png");
  // Remote hosts and UNC paths would authenticate to the network (and block the UI thread).
  for (const char* bad : {"file://server/share/a.png", "file:////server/share/a.png", "\\\\server\\share\\a.png",
                          "//server/share/a.png", "file:///\\\\server\\share", "file://evil.example.com/x.png",
                          "https://example.com/a.png", "relative/a.png", "file://localhost", "C:relative.png",
                          "data:image/png;base64,AAAA", ""}) {
    CHECK(path(bad) == "<none>");
  }
  // Percent-encoded UNC / NT / device prefixes and control characters decode to non-local paths.
  for (const char* bad : {"file:///%5c%5cserver/share/a.png", "file:///%5C%5Cserver/share", "file:///%2f%2fserver/a",
                          "file:///%2F%2Fserver/a", "file:///%5c%3f%3f%5cUNC%5cserver%5cx", "file:/%5c%5c.%5cpipe%5cx",
                          "file://localhost/%5cserver", "file:///%5C\\server", "file:///tmp/a%00.png",
                          "file:///tmp/%0a.png", "file:///tmp/%7f.png", "file:///tmp/%zz.png", "file:///tmp/a%2",
                          "\\??\\C:\\a.png", "\\\\?\\C:\\a.png", "\\\\.\\pipe\\x", "/\\server\\share"}) {
    CHECK(path(bad) == "<none>");
  }
  CHECK(path("file:///tmp/%41%2f.png") == "/tmp/%41%2f.png");  // encoded but local
  CHECK(path("file:///C:/a%5cb.png") == "C:/a%5cb.png");
  CHECK(local_decoded_path("/tmp/a.png") && local_decoded_path("C:\\img\\a.png"));
  for (const char* bad : {"\\\\server\\share", "//server/share", "\\??\\C:\\x", "\\\\?\\C:\\x", "/\\x", "C:x",
                          "relative", "/tmp/\x01.png", ""}) {
    CHECK(!local_decoded_path(bad));
  }
}

/// Scheme and host decisions never follow the C locale (Turkish `I` lower-cases to dotless `ı`).
void test_policies_are_locale_independent() {
  for (const char* name : {"tr_TR.ISO8859-9", "tr_TR.ISO-8859-9", "tr_TR.UTF-8", "tr_TR"}) {
    if (std::setlocale(LC_ALL, name) != nullptr) break;
  }
  CHECK(local_file_path("FILE://LOCALHOST/tmp/a.png").value_or("") == "/tmp/a.png");
  // Bytes >= 0x80 are never letters, whatever the locale says.
  CHECK(!local_file_path("\xC9:\\x.png") && !local_file_path("file://LOCALHOS\xDD/x.png"));
  std::setlocale(LC_ALL, "C");
}

LaunchParse parse(std::vector<const char*> args, LaunchOptions& o, std::string* error = nullptr,
                  const LaunchExtraFlag& extra = {}) {
  args.insert(args.begin(), "shell");
  return parse_launch_args(static_cast<int>(args.size()), args.data(), o, error, extra);
}

void test_launch_args() {
  LaunchOptions o;
  std::string error;
  CHECK(parse({"--dylib", "app.so", "--state", "s.nvstate", "--schema", "3", "--width", "800", "--height", "600",
               "--reset-state"},
              o, &error) == LaunchParse::Run);
  CHECK(o.dylib_path == "app.so" && o.state_path == "s.nvstate" && o.schema_version == 3u && o.width == 800 &&
        o.height == 600 && o.has_width && o.has_height && !o.has_presence && o.reset_state && !o.no_state);
  // `--pair-connect` alias, `--presence=<mode>`, `--pair-transport=<mode>`, repeatable `--prop`, and `-psn_*`.
  {
    LaunchOptions m;
    CHECK(parse({"-psn_0_12345", "--pair-connect", "nv://pair?host=127.0.0.1&quic=8091&wss=8092",
                 "--pair-transport=wss", "--presence=adaptive", "--width", "1024", "--height", "768"},
                m, &error) == LaunchParse::Run);
    CHECK(m.pair_uri == "nv://pair?host=127.0.0.1&quic=8091&wss=8092&transport=wss");
    CHECK(m.pair_transport == "wss" && m.presence == 3u && m.has_presence && m.has_width && m.has_height &&
          m.width == 1024 && m.height == 768);
  }
  {
    LaunchOptions pr;
    CHECK(parse({"--dylib", "app.dylib", "--prop", "theme=dark", "--prop", "empty=", "--prop", "eq=a=b",
                 "-psn_0_99999"},
                pr, &error) == LaunchParse::Run);
    CHECK(pr.props.size() == 3u && pr.props[0].first == "theme" && pr.props[0].second == "dark" &&
          pr.props[1].first == "empty" && pr.props[1].second.empty() && pr.props[2].first == "eq" &&
          pr.props[2].second == "a=b" && pr.theme == "dark");
  }
  // `--demo`, `--theme`, `--chrome` flags (both space and `=` forms) populate typed fields and `o.props`.
  {
    LaunchOptions dtc;
    CHECK(parse({"--dylib", "app.dylib", "--demo", "forms", "--theme", "LIGHT", "--chrome", "Minimal"},
                dtc, &error) == LaunchParse::Run);
    CHECK(dtc.demo == "forms" && dtc.theme == "light" && dtc.chrome == "minimal");
    CHECK(dtc.props.size() == 3u && dtc.props[0].first == "demo" && dtc.props[0].second == "forms" &&
          dtc.props[1].first == "theme" && dtc.props[1].second == "light" &&
          dtc.props[2].first == "chrome" && dtc.props[2].second == "minimal");
    // `=` forms and last-wins upsert override.
    LaunchOptions dtc_eq;
    CHECK(parse({"--demo=overview", "--demo=canvas", "--theme=Dark", "--chrome=FULL", "--prop=extra=1"},
                dtc_eq, &error) == LaunchParse::Run);
    CHECK(dtc_eq.demo == "canvas" && dtc_eq.theme == "dark" && dtc_eq.chrome == "full");
    CHECK(dtc_eq.props.size() == 4u && dtc_eq.props[0].first == "demo" && dtc_eq.props[0].second == "canvas" &&
          dtc_eq.props[1].first == "theme" && dtc_eq.props[1].second == "dark" &&
          dtc_eq.props[2].first == "chrome" && dtc_eq.props[2].second == "full" &&
          dtc_eq.props[3].first == "extra" && dtc_eq.props[3].second == "1");
    // `--prop` uses last-wins upsert so `--theme dark --prop theme=light` and repeated `--prop` stay consistent.
    LaunchOptions dup_prop;
    CHECK(parse({"--theme", "dark", "--prop", "theme=light", "--prop", "k=1", "--prop", "k=2"},
                dup_prop, &error) == LaunchParse::Run);
    CHECK(dup_prop.theme == "light");
    CHECK(dup_prop.props.size() == 2u && dup_prop.props[0].first == "theme" && dup_prop.props[0].second == "light" &&
          dup_prop.props[1].first == "k" && dup_prop.props[1].second == "2");
    LaunchOptions prop_then_flag;
    CHECK(parse({"--prop", "theme=light", "--theme", "dark"}, prop_then_flag, &error) == LaunchParse::Run);
    CHECK(prop_then_flag.theme == "dark");
    CHECK(prop_then_flag.props.size() == 1u && prop_then_flag.props[0].first == "theme" &&
          prop_then_flag.props[0].second == "dark");
    set_env("NV_COLOR_SCHEME", nullptr);
    apply_launch_theme_env(dtc);
    const char* env_theme = std::getenv("NV_COLOR_SCHEME");
    CHECK(env_theme != nullptr && std::string_view(env_theme) == "light");
    set_env("NV_COLOR_SCHEME", nullptr);
  }
  for (const std::vector<const char*>& bad_opt : std::vector<std::vector<const char*>>{
           {"--prop"}, {"--prop", "noequals"}, {"--prop", "=missingkey"}, {"--prop="}, {"--prop==v"},
           {"--demo"}, {"--demo", ""}, {"--demo="}, {"--demo", "   "},
           {"--theme"}, {"--theme", ""}, {"--theme="}, {"--theme", "sepia"}, {"--theme=auto"},
           {"--chrome"}, {"--chrome", ""}, {"--chrome="}, {"--chrome", "compact"}, {"--chrome=none"},
           {"--presence=bogus"}, {"--pair-transport=bogus"}, {"--dylib", "a", "--pair-connect", "nv://x"}}) {
    LaunchOptions e;
    error.clear();
    CHECK(parse(bad_opt, e, &error) == LaunchParse::Error && !error.empty());
  }
  LaunchOptions p;
  CHECK(parse({"--pair", "nv://h:1", "--pair-token", "t", "--no-state"}, p) == LaunchParse::Run);
  CHECK(p.pair_uri == "nv://h:1" && p.pair_token == "t" && p.no_state && p.pair_transport.empty());
  LaunchOptions pt;
  CHECK(parse({"--pair", "NV://pair?host=127.0.0.1&quic=8091&wss=8092&transport=ws", "--pair-transport", "wt"},
              pt) == LaunchParse::Run);
  CHECK(pt.pair_transport == "webtransport");
  CHECK(pt.pair_uri == "nv://pair?host=127.0.0.1&quic=8091&wss=8092&transport=webtransport");
  LaunchOptions pt_auto;
  CHECK(parse({"--pair", "nv://pair?host=127.0.0.1&quic=8091&transport=wss", "--pair-transport", "auto"},
              pt_auto) == LaunchParse::Run);
  CHECK(pt_auto.pair_transport == "auto");
  CHECK(pt_auto.pair_uri == "nv://pair?host=127.0.0.1&quic=8091");
  LaunchOptions pt_scheme;
  CHECK(parse({"--pair", "wss://127.0.0.1:8092/nativeview-wire?token=t", "--pair-transport", "quic"}, pt_scheme) ==
        LaunchParse::Run);
  CHECK(pt_scheme.pair_uri == "quic://127.0.0.1:8092/nativeview-wire?token=t");
  LaunchOptions h;
  CHECK(parse({"--width", "10", "-h", "--bogus"}, h) == LaunchParse::Help);
  // Trimmed ASCII case-insensitive `--presence` helper and CLI flags.
  CHECK(parse_presence("standard") == 1u);
  CHECK(parse_presence("  ACCESSORY\t") == 2u);
  CHECK(parse_presence("\nAdaptive ") == 3u);
  CHECK(parse_presence("") == 0u);
  CHECK(parse_presence("background") == 0u);
  {
    LaunchOptions pr;
    CHECK(parse({"--presence", "  Adaptive "}, pr) == LaunchParse::Run);
    CHECK(pr.has_presence && pr.presence == 3u);
    LaunchOptions pr_eq;
    CHECK(parse({"--presence=ACCESSORY"}, pr_eq) == LaunchParse::Run);
    CHECK(pr_eq.has_presence && pr_eq.presence == 2u);
  }
  // Errors: unknown flag, missing / empty / invalid / out-of-range values, exclusive sources, bad pair transport.
  for (const std::vector<const char*>& bad : std::vector<std::vector<const char*>>{
           {"--bogus"}, {"--dylib"}, {"--dylib", ""}, {"--pair", ""}, {"--pair-connect", ""},
           {"--pair-transport="}, {"--pair-transport", ""}, {"--presence="}, {"--presence", "bogus"},
           {"--width", "0"}, {"--width", "12px"}, {"--height", "-3"}, {"--schema", "x"},
           {"--dylib", "a", "--pair", "nv://x"}, {"--pair-transport"}, {"--pair-transport", "gopher"},
           {"--pair", "ftp://127.0.0.1:21", "--pair-transport", "quic"}}) {
    LaunchOptions e;
    error.clear();
    CHECK(parse(bad, e, &error) == LaunchParse::Error && !error.empty());
  }
  // Built-in `--screenshot`, `--scale`, `--ws`, and `--no-ws` flags.
  {
    LaunchOptions sc;
    CHECK(parse({"--screenshot", "out.png", "--scale", "2.0", "--ws", "ws://127.0.0.1:8081/ws"},
                sc, &error) == LaunchParse::Run);
    CHECK(sc.screenshot_path == "out.png" && sc.scale == 2.0f &&
          sc.ws_url == "ws://127.0.0.1:8081/ws" && !sc.no_ws);
    uint32_t px_w = 0u, px_h = 0u;
    CHECK(resolve_screenshot_px(sc.width, sc.height, sc.scale, px_w, px_h));
    CHECK(px_w == 1280u && px_h == 840u);
  }
  {
    LaunchOptions eq;
    CHECK(!eq.disable_fast_launch);
    CHECK(parse({"--screenshot=shot.png", "--scale=0.25", "--ws=ws://[::1]:9000", "--no-ws", "--no-fast-launch"},
                eq, &error) == LaunchParse::Run);
    CHECK(eq.screenshot_path == "shot.png" && eq.scale == 0.25f &&
          eq.ws_url == "ws://[::1]:9000" && eq.no_ws && eq.disable_fast_launch);
  }
  {
    LaunchOptions hi;
    CHECK(parse({"--scale", "8.0"}, hi, &error) == LaunchParse::Run && hi.scale == 8.0f);
    uint32_t px_w = 0u, px_h = 0u;
    CHECK(!resolve_screenshot_px(3000, 1000, 8.0f, px_w, px_h));  // 24000 > 16384
    CHECK(resolve_screenshot_px(1, 1, 0.25f, px_w, px_h) && px_w == 1u && px_h == 1u);
  }
  for (const std::vector<const char*>& bad_sc : std::vector<std::vector<const char*>>{
           {"--screenshot"}, {"--screenshot", ""}, {"--screenshot="},
           {"--scale"}, {"--scale", ""}, {"--scale="}, {"--scale", "0"}, {"--scale", "-1"},
           {"--scale", "0.24"}, {"--scale", "8.01"}, {"--scale", "nan"}, {"--scale", "inf"},
           {"--scale", "2px"}, {"--scale", "."},
           {"--ws"}, {"--ws", ""}, {"--ws="}, {"--ws", "http://127.0.0.1:8081"},
           {"--ws", "ws://"}, {"--ws", "ws://:8081"}, {"--ws", "ws://127.0.0.1\n:8081"}}) {
    LaunchOptions e;
    error.clear();
    CHECK(parse(bad_sc, e, &error) == LaunchParse::Error && !error.empty());
  }
  // Host-specific flags.
  LaunchOptions x;
  std::string custom_out;
  const LaunchExtraFlag extra = [&custom_out](std::string_view flag, const char* value) {
    if (flag != "--custom-out" || value == nullptr) return 0;
    custom_out = value;
    return 2;
  };
  CHECK(parse({"--custom-out", "out.bin", "--width", "5"}, x, nullptr, extra) == LaunchParse::Run);
  CHECK(custom_out == "out.bin" && x.width == 5);
  CHECK(parse({"--custom-out"}, x, nullptr, extra) == LaunchParse::Error);
  // Positional deep-link URLs are accepted once; invalid tokens, 1-char drive prefixes, and duplicates fail.
  {
    LaunchOptions dl;
    CHECK(parse({"nv://open/42"}, dl, &error) == LaunchParse::Run);
    CHECK(dl.launch_url == "nv://open/42");
  }
  {
    LaunchOptions dl;
    CHECK(parse({"--width", "800", "--schema", "2", "nv://open/42?a=1"}, dl, &error) == LaunchParse::Run);
    CHECK(dl.width == 800 && dl.schema_version == 2u && dl.launch_url == "nv://open/42?a=1");
  }
  for (const std::vector<const char*>& bad_dl : std::vector<std::vector<const char*>>{
           {"not-a-url"},
           {"C:\\Windows\\System32\\cmd.exe"},
           {"nv://bad\nurl"},
           {"nv://open/1", "nv://open/2"},
       }) {
    LaunchOptions e;
    error.clear();
    CHECK(parse(bad_dl, e, &error) == LaunchParse::Error && !error.empty());
  }
#if defined(_WIN32)
  // `wmain`: UTF-16 paths survive any code page; lone surrogates are rejected.
  LaunchOptions wo;
  const wchar_t* wargs[] = {L"shell", L"--dylib", L"C:\\Apps\\\u00e9t\u00e9\\\u65e5\u672c.dll"};
  CHECK(parse_launch_args(3, wargs, wo, &error) == LaunchParse::Run);
  CHECK(wo.dylib_path == "C:\\Apps\\\xC3\xA9t\xC3\xA9\\\xE6\x97\xA5\xE6\x9C\xAC.dll");
  const wchar_t bad_arg[] = {L'-', L'-', static_cast<wchar_t>(0xD800), 0};
  const wchar_t* bad[] = {L"shell", bad_arg};
  LaunchOptions wb;
  CHECK(parse_launch_args(2, bad, wb, &error) == LaunchParse::Error);
#endif
}

void test_launch_state() {
  set_env("NV_STATE_DISABLE", nullptr);
  set_env("NV_STATE_PATH", nullptr);
  set_env("NV_RESET_STATE", nullptr);
  // Default: a per-app cache path; restore after the requested app loaded.
  LaunchOptions o;
  resolve_launch_state(o, "builtin-app");
  CHECK(!o.no_state && o.state_path.find("builtin-app") != std::string::npos);
  CHECK(state_action_after_load(o, true) == StateAction::Restore);
  // A failed --dylib that fell back to the built-in app: nothing restored, cleared, or saved.
  LaunchOptions f;
  f.dylib_path = "/nope/app.so";
  f.reset_state = true;
  resolve_launch_state(f, "builtin-app");
  CHECK(!f.no_state && f.state_path.find("app") != std::string::npos);
  CHECK(state_action_after_load(f, false) == StateAction::None && f.no_state);
  // --reset-state clears only once the requested app runs.
  LaunchOptions r;
  r.reset_state = true;
  resolve_launch_state(r, "builtin-app");
  CHECK(state_action_after_load(r, true) == StateAction::Clear);
  // Env with --state: NV_STATE_DISABLE wins; NV_RESET_STATE resets; NV_STATE_PATH yields to --state.
  set_env("NV_STATE_DISABLE", "1");
  LaunchOptions d;
  d.state_path = "explicit.nvstate";
  resolve_launch_state(d, "builtin-app");
  CHECK(d.no_state && state_action_after_load(d, true) == StateAction::None);
  set_env("NV_STATE_DISABLE", nullptr);
  set_env("NV_RESET_STATE", "1");
  set_env("NV_STATE_PATH", "env.nvstate");
  LaunchOptions e;
  e.state_path = "explicit.nvstate";
  resolve_launch_state(e, "builtin-app");
  CHECK(e.state_path == "explicit.nvstate" && e.reset_state && state_action_after_load(e, true) == StateAction::Clear);
  LaunchOptions v;
  resolve_launch_state(v, "builtin-app");
  CHECK(v.state_path == "env.nvstate");
  // Paired apps keep their state on the server.
  LaunchOptions p;
  p.pair_uri = "nv://h:1";
  p.state_path = "explicit.nvstate";
  resolve_launch_state(p, "builtin-app");
  CHECK(p.no_state && state_action_after_load(p, true) == StateAction::None);
  set_env("NV_RESET_STATE", nullptr);
  set_env("NV_STATE_PATH", nullptr);
}

void test_pair_transport_and_aria_relations() {
  CHECK(canonical_pair_transport("auto").value_or("") == "auto");
  CHECK(canonical_pair_transport("HAPPY-EYEBALLS").value_or("") == "auto");
  CHECK(canonical_pair_transport("udp").value_or("") == "quic");
  CHECK(canonical_pair_transport("h3").value_or("") == "webtransport");
  CHECK(canonical_pair_transport("TLS").value_or("") == "wss");
  CHECK(canonical_pair_transport("tcp").value_or("") == "ws");
  CHECK(!canonical_pair_transport("sctp").has_value());
  CHECK(!canonical_pair_transport("quic\n").has_value());

  CHECK(apply_pair_transport("127.0.0.1:8091", "wss").value_or("") == "wss://127.0.0.1:8091");
  CHECK(apply_pair_transport("[::1]:8091", "wt").value_or("") == "wt://[::1]:8091");
  CHECK(apply_pair_transport("quic://127.0.0.1:8091/nativeview-wire", "auto").value_or("") == "127.0.0.1:8091/nativeview-wire");
  CHECK(apply_pair_transport("NV://pair?host=h&quic=1", "").value_or("") == "nv://pair?host=h&quic=1");
  CHECK(apply_pair_transport("QUIC://127.0.0.1:8091", "").value_or("") == "quic://127.0.0.1:8091");
  CHECK(apply_pair_transport("WSS://127.0.0.1:8091/wire#top", "").value_or("") == "wss://127.0.0.1:8091/wire#top");
  CHECK(apply_pair_transport("WT://127.0.0.1:8091", "").value_or("") == "wt://127.0.0.1:8091");
  CHECK(apply_pair_transport("HTTPS://127.0.0.1:8091/wt", "").value_or("") == "https://127.0.0.1:8091/wt");
  CHECK(apply_pair_transport("WS://127.0.0.1:8091", "").value_or("") == "ws://127.0.0.1:8091");
  // Query value containing `://` must not be misparsed as a URI scheme; `#fragment` stays after query.
  CHECK(apply_pair_transport("127.0.0.1:8091?next=https://foo#sec", "wss").value_or("") ==
        "wss://127.0.0.1:8091?next=https://foo#sec");
  CHECK(apply_pair_transport("nv://pair?host=h&transport=ws#top", "quic").value_or("") ==
        "nv://pair?host=h&transport=quic#top");
  CHECK(apply_pair_transport("nv://pair?host=h&transport=ws#top", "auto").value_or("") ==
        "nv://pair?host=h#top");
  CHECK(!apply_pair_transport("http://127.0.0.1:80", "ws").has_value());
  CHECK(!apply_pair_transport("http://127.0.0.1:80", "").has_value());
  CHECK(!apply_pair_transport("#onlyfrag", "ws").has_value());
  CHECK(!apply_pair_transport("nv://pair?host=h\x07", "quic").has_value());
  CHECK(!apply_pair_transport("", "quic").has_value());

  // `AriaRelations` resource kind matches generated `nv.res.aria_relations` hash.
  CHECK(kAriaRelationsKind.value == 0xDD7E5F9FA1B2B481ULL);
  const AriaRelations src{"panel-1", "lbl-a lbl-b", "desc-1", "opt-2", "opt-1 opt-2"};
  const std::vector<uint8_t> encoded = encode_aria_relations(src);
  CHECK((encoded.size() & 3u) == 0u);
  const std::optional<AriaRelations> decoded = decode_aria_relations(encoded);
  CHECK(decoded.has_value() && *decoded == src && !decoded->empty());

  const std::optional<AriaRelations> empty = decode_aria_relations(encode_aria_relations(AriaRelations{}));
  CHECK(empty.has_value() && empty->empty());

  // Reject unaligned bytes, non-zero padding, truncated payload, trailing bytes, and bad UTF-8.
  CHECK(!decode_aria_relations(std::span<const uint8_t>(encoded.data(), encoded.size() - 1u)).has_value());
  std::vector<uint8_t> bad_pad = encode_aria_relations(AriaRelations{"a", "", "", ""});
  CHECK(bad_pad.size() == 24u);
  bad_pad.back() = 1u;
  CHECK(!decode_aria_relations(bad_pad).has_value());
  std::vector<uint8_t> trailing = encoded;
  trailing.insert(trailing.end(), 4u, 0u);
  CHECK(!decode_aria_relations(trailing).has_value());
  std::vector<uint8_t> bad_utf8 = encode_aria_relations(AriaRelations{"\xFF", "", "", ""});
  CHECK(!decode_aria_relations(bad_utf8).has_value());
}

}  // namespace

int main() {
  test_local_file_path();
  test_policies_are_locale_independent();
  test_launch_args();
  test_launch_state();
  test_pair_transport_and_aria_relations();
  if (g_failures != 0) {
    fprintf(stderr, "nv_host_policy_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nv_host_policy_test: ok\n");
  return 0;
}
