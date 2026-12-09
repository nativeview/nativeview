#import <nv/apple/component_host.h>

#include <nv/host/ascii.hpp>
#include <nv/host/urls.hpp>

#include <optional>
#include <string>
#include <string_view>
#include <utility>

namespace nv::apple {

namespace {

using host::ascii_starts_with_ci;
using host::ascii_trim_ws;

/// Pairing deep-link scheme; matched case-insensitively and re-emitted lowercase.
constexpr std::string_view kPairScheme = "nv://";

/// `uri` with every `transport=` query parameter removed, then `transport=<append_transport>`
/// appended when non-empty.
std::string strip_transport_query(std::string_view uri, std::string_view append_transport) {
  const size_t qpos = uri.find('?');
  std::string out(uri.substr(0u, qpos));
  std::string kept = qpos == std::string_view::npos
                         ? std::string()
                         : host::url_detail::strip_transport_query(uri.substr(qpos + 1u));
  if (!append_transport.empty()) {
    if (!kept.empty()) kept.push_back('&');
    kept.append("transport=").append(append_transport);
  }
  if (!kept.empty()) out.append("?").append(kept);
  return out;
}

}  // namespace

std::optional<PairUrlConfig> parse_pair_url(std::string_view url) {
  const std::string_view trimmed = ascii_trim_ws(url);
  if (trimmed.empty()) return std::nullopt;
  NSURL *nsUrl = [NSURL URLWithString:nsstring_from_utf8_or_empty(trimmed)];
  if (nsUrl == nil) return std::nullopt;
  NSURLComponents *comps = [NSURLComponents componentsWithURL:nsUrl resolvingAgainstBaseURL:NO];
  if (comps == nil || ![comps.scheme.lowercaseString isEqualToString:@"nv"] ||
      ![comps.host.lowercaseString isEqualToString:@"pair"]) {
    return std::nullopt;
  }
  PairUrlConfig cfg{};
  std::string explicit_endpoint;
  bool has_host = false;
  for (NSURLQueryItem *item in comps.queryItems) {
    if (item.value.length == 0u) continue;
    NSString *key = item.name.lowercaseString;
    const char *val = item.value.UTF8String ?: "";
    if ([key isEqualToString:@"endpoint"] || [key isEqualToString:@"connect"] || [key isEqualToString:@"url"]) {
      explicit_endpoint = val;
    } else if ([key isEqualToString:@"token"]) {
      cfg.token = val;
    } else if ([key isEqualToString:@"transport"]) {
      cfg.transport = val;
    } else if ([key isEqualToString:@"host"]) {
      has_host = true;
    }
  }
  if (!explicit_endpoint.empty()) {
    cfg.endpoint = std::move(explicit_endpoint);
    return cfg;
  }
  if (!has_host) return std::nullopt;
  // Preserve canonical `nv://pair?host=...&quic=...&wss=...&token=...&cert_hash=...` intact
  // (lowercasing the `nv://` scheme for `nativeview-wire`'s `parse_wire_uri`).
  cfg.endpoint = std::string(kPairScheme) + std::string(trimmed.substr(kPairScheme.size()));
  return cfg;
}

PairUrlConfig resolve_launch_pair_config(bool allow_saved_fallback) {
  PairUrlConfig cfg{};
  auto assign_if = [](std::string &dst, NSString *val) {
    if (val.length > 0 && val.UTF8String != nullptr) dst = val.UTF8String;
  };
  NSDictionary<NSString *, NSString *> *env = NSProcessInfo.processInfo.environment;
  assign_if(cfg.endpoint, env[@"NV_PAIR_CONNECT"]);
  assign_if(cfg.token, env[@"NV_PAIR_TOKEN"]);
  assign_if(cfg.transport, env[@"NV_PAIR_TRANSPORT"]);
  NSArray<NSString *> *args = NSProcessInfo.processInfo.arguments;
  for (NSUInteger i = 1; i < args.count; ++i) {
    NSString *flag = args[i];
    if ([flag isEqualToString:@"--pair-connect"] && i + 1 < args.count) {
      assign_if(cfg.endpoint, args[++i]);
    } else if ([flag isEqualToString:@"--pair-token"] && i + 1 < args.count) {
      assign_if(cfg.token, args[++i]);
    } else if ([flag isEqualToString:@"--pair-transport"] && i + 1 < args.count) {
      assign_if(cfg.transport, args[++i]);
    } else if ([flag hasPrefix:@"--pair-transport="]) {
      assign_if(cfg.transport, [flag substringFromIndex:17]);
    }
  }
  if (cfg.endpoint.empty()) {
    NSUserDefaults *defaults = NSUserDefaults.standardUserDefaults;
    id plistVal = NSBundle.mainBundle.infoDictionary[@"NvPairURI"];
    NSString *bundled = [plistVal isKindOfClass:[NSString class]] ? (NSString *)plistVal : nil;
    NSString *saved = allow_saved_fallback ? [defaults stringForKey:@"NvLastPairURI"] : nil;
    NSString *lastBundled = [defaults stringForKey:@"NvLastBundledPairURI"];
    if (bundled.length > 0 && ![bundled isEqualToString:lastBundled]) {
      [defaults setObject:bundled forKey:@"NvLastBundledPairURI"];
      assign_if(cfg.endpoint, bundled);
    } else if (saved.length > 0) {
      assign_if(cfg.endpoint, saved);
    } else if (bundled.length > 0) {
      assign_if(cfg.endpoint, bundled);
    }
  }
  if (ascii_starts_with_ci(cfg.endpoint, kPairScheme)) {
    if (const auto parsed = parse_pair_url(cfg.endpoint)) {
      cfg.endpoint = parsed->endpoint;
      if (cfg.token.empty()) cfg.token = parsed->token;
      if (cfg.transport.empty()) cfg.transport = parsed->transport;
    }
  }
  return cfg;
}

void remember_pair_uri(std::string_view uri) {
  const std::string_view trimmed = ascii_trim_ws(uri);
  if (trimmed.empty()) return;
  [NSUserDefaults.standardUserDefaults setObject:nsstring_from_utf8_or_empty(trimmed)
                                          forKey:@"NvLastPairURI"];
}

std::optional<std::string_view> canonical_pair_transport(std::string_view raw) noexcept {
  const std::string_view s = ascii_trim_ws(raw);
  if (s.empty() || host::ascii_iequals(s, "auto") || host::ascii_iequals(s, "happy-eyeballs")) return "auto";
  if (host::ascii_iequals(s, "quic") || host::ascii_iequals(s, "udp")) return "quic";
  if (host::ascii_iequals(s, "wt") || host::ascii_iequals(s, "webtransport") || host::ascii_iequals(s, "h3")) {
    return "webtransport";
  }
  if (host::ascii_iequals(s, "wss") || host::ascii_iequals(s, "tls")) return "wss";
  if (host::ascii_iequals(s, "ws") || host::ascii_iequals(s, "tcp") || host::ascii_iequals(s, "websocket")) {
    return "ws";
  }
  return std::nullopt;
}

std::optional<std::string> apply_pair_transport(std::string_view uri, std::string_view transport) {
  const std::string_view trimmed_uri = ascii_trim_ws(uri);
  const std::string_view trimmed_transport = ascii_trim_ws(transport);
  if (trimmed_transport.empty()) return std::string(trimmed_uri);
  const std::optional<std::string_view> canon = canonical_pair_transport(trimmed_transport);
  if (!canon) return std::nullopt;
  if (trimmed_uri.empty()) return std::string();

  if (ascii_starts_with_ci(trimmed_uri, kPairScheme)) {
    const std::string normalized = std::string(kPairScheme) + std::string(trimmed_uri.substr(kPairScheme.size()));
    return strip_transport_query(normalized, *canon == "auto" ? std::string_view{} : *canon);
  }

  std::string_view rest = trimmed_uri;
  std::string_view orig_scheme;
  const size_t scheme_sep = rest.find("://");
  const size_t slash_or_q = rest.find_first_of("/?");
  if (scheme_sep != std::string_view::npos && (slash_or_q == std::string_view::npos || scheme_sep < slash_or_q)) {
    const std::string_view raw_scheme = rest.substr(0u, scheme_sep);
    bool recognized = false;
    for (std::string_view ok : {"quic", "udp", "wt", "https", "wss", "ws", "tcp"}) {
      if (host::ascii_iequals(raw_scheme, ok)) {
        recognized = true;
        break;
      }
    }
    if (!recognized) return std::nullopt;
    orig_scheme = rest.substr(0u, scheme_sep + 3u);
    rest.remove_prefix(scheme_sep + 3u);
  }

  const std::string cleaned_rest = strip_transport_query(rest, {});
  if (*canon == "auto") {
    std::string lower_scheme = host::ascii_to_lower(orig_scheme);
    // Normalize wire-unsupported aliases (`udp://` -> `quic://`, `tcp://` -> `ws://`) to match `parse_wire_uri`.
    if (lower_scheme == "udp://") {
      lower_scheme = "quic://";
    } else if (lower_scheme == "tcp://") {
      lower_scheme = "ws://";
    }
    std::string out;
    out.reserve(lower_scheme.size() + cleaned_rest.size());
    out.append(lower_scheme);
    out.append(cleaned_rest);
    return out;
  }
  const std::string_view scheme = (*canon == "quic")           ? "quic://"
                                  : (*canon == "webtransport") ? "wt://"
                                  : (*canon == "wss")          ? "wss://"
                                                               : "ws://";
  std::string out;
  out.reserve(scheme.size() + cleaned_rest.size());
  out.append(scheme);
  out.append(cleaned_rest);
  return out;
}

}  // namespace nv::apple
