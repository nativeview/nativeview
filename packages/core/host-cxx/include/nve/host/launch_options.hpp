// NVE host runtime: the command line and app-state policy shared by every native shell.
//
//   --dylib <app>  --pair <uri>  --pair-token <token>  --state <file>  --no-state  --reset-state
//   --schema <ver>  --width W  --height H     (+ host-specific flags through `extra`)
//   env: NVE_STATE_DISABLE=1 (wins even over --state), NVE_STATE_PATH=<file> (without --state),
//        NVE_RESET_STATE=1 (same as --reset-state)
//
// State lifecycle: `resolve_launch_state` after parsing picks the file; once the app source is
// attached, `state_action_after_load` says whether to restore or clear it. A failed `--dylib` /
// `--pair` that fell back to a built-in app disables persistence: the fallback must neither
// restore, clear, nor overwrite the failed app's state. Paired apps keep their state on the server.
#pragma once

#include <charconv>
#include <cstdint>
#include <functional>
#include <string>
#include <optional>
#include <string_view>
#include <utility>
#include <vector>

#include "app_state.hpp"
#include "urls.hpp"
#include "utf16.hpp"

namespace nve::host {

struct LaunchOptions {
  std::string dylib_path;
  std::string pair_uri;
  std::string pair_token;
  std::string pair_transport;
  std::string state_path;
  std::string launch_url;
  std::vector<std::pair<std::string, std::string>> props;
  uint32_t schema_version = 1u;
  uint8_t presence = 1u;  // 1=Standard, 2=Accessory, 3=Adaptive
  bool no_state = false;
  bool reset_state = false;
  bool has_presence = false;
  bool has_width = false;
  bool has_height = false;
  int width = 640;
  int height = 420;
};

inline constexpr std::string_view kLaunchUsage =
    "[--dylib <app cdylib> [--prop <key=value>]...] [--pair|--pair-connect <nve://|quic://|wt://|ws(s)://...>]"
    " [--pair-token <token>] [--pair-transport <auto|quic|wt|wss|ws>]"
    " [--presence <standard|accessory|adaptive>]"
    " [--state <file>] [--no-state] [--reset-state] [--schema <ver>] [--width W] [--height H]"
    " [<deep-link-url>]";
inline constexpr std::string_view kLaunchEnvUsage = "Env: NVE_STATE_DISABLE=1, NVE_STATE_PATH=<file>, NVE_RESET_STATE=1";

enum class LaunchParse : uint8_t { Run, Help, Error };

/// Host-specific flag: `value` is the following argument (or `nullptr`); returns how many
/// arguments it consumed (0: unknown flag, 1: the flag, 2: flag + value).
using LaunchExtraFlag = std::function<int(std::string_view flag, const char* value)>;

namespace launch_detail {
template <class T>
[[nodiscard]] bool parse_number(const char* s, T min, T& out) noexcept {
  if (s == nullptr) return false;
  const std::string_view v(s);
  T parsed{};
  const auto [end, ec] = std::from_chars(v.data(), v.data() + v.size(), parsed);
  if (ec != std::errc() || end != v.data() + v.size() || parsed < min) return false;
  out = parsed;
  return true;
}

[[nodiscard]] inline std::string_view trim_ascii_ws(std::string_view raw) noexcept {
  while (!raw.empty() &&
         (raw.front() == ' ' || raw.front() == '\t' || raw.front() == '\r' || raw.front() == '\n')) {
    raw.remove_prefix(1u);
  }
  while (!raw.empty() &&
         (raw.back() == ' ' || raw.back() == '\t' || raw.back() == '\r' || raw.back() == '\n')) {
    raw.remove_suffix(1u);
  }
  return raw;
}

/// Validates a positional launch deep-link URI (RFC 3986 multi-char scheme `>= 2`, non-empty
/// target, no ASCII control characters, not starting with `-`). Rejects 1-char Windows drive
/// paths like `C:\foo` and plain unknown tokens.
[[nodiscard]] inline std::optional<std::string_view> parse_positional_deep_link_url(
    std::string_view raw) noexcept {
  raw = trim_ascii_ws(raw);
  if (raw.empty() || raw.front() == '-' || ascii_has_control(raw)) return std::nullopt;
  const size_t colon = raw.find(':');
  if (colon == std::string_view::npos || colon < 2u || colon + 1u >= raw.size()) {
    return std::nullopt;
  }
  if (!ascii_alpha(raw[0])) return std::nullopt;
  for (size_t i = 1u; i < colon; ++i) {
    const char c = raw[i];
    if (!ascii_alnum(c) && c != '+' && c != '-' && c != '.') return std::nullopt;
  }
  return raw;
}
}  // namespace launch_detail

/// Parses a presence name (`standard`=1, `accessory`=2, `adaptive`=3), trimming ASCII whitespace
/// and matching ASCII case-insensitively. Returns `0` for invalid values.
[[nodiscard]] inline uint8_t parse_presence(std::string_view raw) noexcept {
  raw = launch_detail::trim_ascii_ws(raw);
  if (ascii_iequals(raw, "standard")) return 1u;
  if (ascii_iequals(raw, "accessory")) return 2u;
  if (ascii_iequals(raw, "adaptive")) return 3u;
  return 0u;
}

/// Parses `argv[1..argc)`; `error` gets the reason for `Error`.
[[nodiscard]] inline LaunchParse parse_launch_args(int argc, const char* const argv[], LaunchOptions& o,
                                                   std::string* error, const LaunchExtraFlag& extra = {}) {
  const auto fail = [error](std::string message) {
    if (error != nullptr) *error = std::move(message);
    return LaunchParse::Error;
  };
  for (int i = 1; i < argc; ++i) {
    const std::string_view flag(argv[i] != nullptr ? argv[i] : "");
    const char* value = i + 1 < argc ? argv[i + 1] : nullptr;
    const auto text = [&](std::string& out) {
      if (value == nullptr) return false;
      out = value;
      ++i;
      return true;
    };
    const auto non_empty_text = [&](std::string& out) {
      if (value == nullptr || value[0] == '\0') return false;
      out = value;
      ++i;
      return true;
    };
    const auto number = [&](auto min, auto& out) {
      if (!launch_detail::parse_number(value, min, out)) return false;
      ++i;
      return true;
    };
    const auto parse_transport = [&](std::string_view raw) {
      const auto canonical = raw.empty() ? std::nullopt : canonical_pair_transport(raw);
      if (!canonical) return false;
      o.pair_transport.assign(*canonical);
      return true;
    };
    const auto set_presence = [&](std::string_view raw) {
      o.presence = parse_presence(raw);
      return o.has_presence = (o.presence != 0u);
    };
    bool ok = true;
    if (flag == "--help" || flag == "-h") return LaunchParse::Help;
    if (flag.rfind("-psn_", 0u) == 0u) continue;
    if (flag == "--no-state") o.no_state = true;
    else if (flag == "--reset-state") o.reset_state = true;
    else if (flag == "--dylib") ok = non_empty_text(o.dylib_path);
    else if (flag == "--pair" || flag == "--pair-connect") ok = non_empty_text(o.pair_uri);
    else if (flag == "--pair-token") ok = text(o.pair_token);
    else if (flag == "--pair-transport") { std::string raw; ok = non_empty_text(raw) && parse_transport(raw); }
    else if (flag.rfind("--pair-transport=", 0u) == 0u) ok = parse_transport(flag.substr(17u));
    else if (flag == "--presence") { std::string raw; ok = non_empty_text(raw) && set_presence(raw); }
    else if (flag.rfind("--presence=", 0u) == 0u) ok = set_presence(flag.substr(11u));
    else if (flag == "--prop") {
      std::string kv;
      const size_t eq = (ok = text(kv)) ? kv.find('=') : std::string::npos;
      ok = eq != std::string::npos && eq > 0u;
      if (ok) o.props.emplace_back(kv.substr(0u, eq), kv.substr(eq + 1u));
    } else if (flag == "--state") ok = text(o.state_path);
    else if (flag == "--schema") ok = number(uint32_t{0}, o.schema_version);
    else if (flag == "--width") ok = (o.has_width = number(1, o.width));
    else if (flag == "--height") ok = (o.has_height = number(1, o.height));
    else if (const int used = extra ? extra(flag, value) : 0; used > 0) i += used - 1;
    else if (o.launch_url.empty()) {
      if (const auto url = launch_detail::parse_positional_deep_link_url(flag)) o.launch_url.assign(*url);
      else return fail("unknown argument '" + std::string(flag) + "'");
    } else {
      return fail("unknown argument '" + std::string(flag) + "'");
    }
    if (!ok) return fail("'" + std::string(flag) + "' needs a valid value");
  }
  if (!o.dylib_path.empty() && !o.pair_uri.empty()) return fail("--dylib and --pair are exclusive");
  if (!o.pair_uri.empty() && !o.pair_transport.empty()) {
    const std::optional<std::string> resolved = apply_pair_transport(o.pair_uri, o.pair_transport);
    if (!resolved) return fail("invalid --pair URI for --pair-transport");
    o.pair_uri = *resolved;
  }
  return LaunchParse::Run;
}

#if defined(_WIN32)
/// `wmain` entry: the UTF-16 command line, converted to UTF-8 (paths stay exact for any code
/// page); an argument that is not valid UTF-16 is an `Error`. `extra` values are borrowed for
/// the call only.
[[nodiscard]] inline LaunchParse parse_launch_args(int argc, const wchar_t* const argv[], LaunchOptions& o,
                                                   std::string* error, const LaunchExtraFlag& extra = {}) {
  static_assert(sizeof(wchar_t) == sizeof(char16_t), "Windows wchar_t is UTF-16");
  std::vector<std::string> utf8;
  utf8.reserve(argc > 0 ? static_cast<size_t>(argc) : 0u);
  for (int i = 0; i < argc; ++i) {
    const std::wstring_view w(argv[i] != nullptr ? argv[i] : L"");
    std::optional<std::string> s = utf16_to_utf8(std::u16string_view(reinterpret_cast<const char16_t*>(w.data()), w.size()));
    if (!s) {
      if (error != nullptr) *error = "argument " + std::to_string(i) + " is not valid UTF-16";
      return LaunchParse::Error;
    }
    utf8.push_back(std::move(*s));
  }
  std::vector<const char*> args;
  args.reserve(utf8.size());
  for (const std::string& s : utf8) args.push_back(s.c_str());
  return parse_launch_args(argc, args.data(), o, error, extra);
}
#endif

/// Picks the state file after parsing (`builtin_identity` names the built-in app's file).
inline void resolve_launch_state(LaunchOptions& o, std::string_view builtin_identity) {
  o.reset_state = o.reset_state || app_state::reset_requested();
  if (o.no_state || !o.pair_uri.empty() || app_state::env_truthy("NVE_STATE_DISABLE")) {
    o.no_state = true;
    return;
  }
  if (o.state_path.empty()) o.state_path = app_state::resolve_path(o.dylib_path.empty() ? builtin_identity : o.dylib_path);
  o.no_state = o.state_path.empty();
}

enum class StateAction : uint8_t { None, Restore, Clear };

/// What to do with the state file once an app is attached. `requested_app_loaded`: the requested
/// source (`--dylib` / `--pair` / the built-in app) runs; `false` (a fallback) disables persistence.
[[nodiscard]] inline StateAction state_action_after_load(LaunchOptions& o, bool requested_app_loaded) {
  if (!requested_app_loaded) o.no_state = true;
  if (o.no_state) return StateAction::None;
  return o.reset_state ? StateAction::Clear : StateAction::Restore;
}

}  // namespace nve::host
