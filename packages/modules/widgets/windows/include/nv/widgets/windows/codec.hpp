// Portable binary codecs (`nv::host::WireWriter` / `WireReader`, bit-for-bit identical to Rust
// `nativeview-codec` in `packages/modules/widgets/src/{producer,router,store,tables}.rs`) and Windows
// `WidgetSize` <-> `WidgetFamily` mapping.
#pragma once

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <vector>

#include <nv/host/wire_codec.hpp>

namespace nv::widgets_windows {

/// Maximum canonical byte length of `WidgetActionPayload` (`packages/modules/widgets/src/tables.rs`).
inline constexpr size_t MAX_ACTION_PAYLOAD_BYTES = 4096u;

/// Maximum WidgetKit Live Activity animation duration in milliseconds (`packages/modules/widgets/src/tables.rs`).
inline constexpr uint16_t MAX_WIDGET_ANIM_DURATION_MS = 2000u;

/// `WidgetStyle::style_flags` bits (`packages/modules/widgets/src/tables.rs`).
inline constexpr uint8_t WIDGET_STYLE_ACCENTABLE = 1u << 0u;
inline constexpr uint8_t WIDGET_STYLE_PRIVACY_SENSITIVE = 1u << 1u;
inline constexpr uint8_t WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE = 1u << 2u;
inline constexpr uint8_t WIDGET_STYLE_MONOSPACED_DIGIT = 1u << 3u;

/// `WidgetAction::action_flags` bits (`packages/modules/widgets/src/tables.rs`).
inline constexpr uint8_t WIDGET_ACTION_TAKES_TOGGLE_BOOL = 1u << 0u;
inline constexpr uint8_t WIDGET_ACTION_OPENS_APP = 1u << 1u;

/// Cross-platform `WidgetFamily` discriminants (`packages/modules/widgets/src/producer.rs`).
enum class WidgetFamily : uint8_t {
  SystemSmall = 0u,
  SystemMedium = 1u,
  SystemLarge = 2u,
  SystemExtraLarge = 3u,
  AccessoryCircular = 4u,
  AccessoryRectangular = 5u,
  AccessoryInline = 6u,
  LiveActivityLockScreen = 7u,
  LiveActivityDynamicIslandCompactLeading = 8u,
  LiveActivityDynamicIslandCompactTrailing = 9u,
  LiveActivityDynamicIslandMinimal = 10u,
  LiveActivityDynamicIslandExpandedLeading = 11u,
  LiveActivityDynamicIslandExpandedTrailing = 12u,
  LiveActivityDynamicIslandExpandedCenter = 13u,
  LiveActivityDynamicIslandExpandedBottom = 14u,
};

/// Windows 11 Widgets Board `Microsoft::Windows::Widgets::WidgetSize` discriminants.
enum class WindowsWidgetSize : uint8_t {
  Small = 0u,
  Medium = 1u,
  Large = 2u,
};

/// Maps Windows `WidgetSize::{Small,Medium,Large}` 1:1 onto `WidgetFamily`.
[[nodiscard]] constexpr WidgetFamily widget_family_from_windows_size(WindowsWidgetSize size) noexcept {
  switch (size) {
    case WindowsWidgetSize::Small: return WidgetFamily::SystemSmall;
    case WindowsWidgetSize::Large: return WidgetFamily::SystemLarge;
    case WindowsWidgetSize::Medium:
    default: return WidgetFamily::SystemMedium;
  }
}

/// Returns `true` iff `family` maps 1:1 onto a native Windows Widgets Board `WidgetSize`.
[[nodiscard]] constexpr bool is_supported_windows_family(WidgetFamily family) noexcept {
  return family == WidgetFamily::SystemSmall || family == WidgetFamily::SystemMedium ||
         family == WidgetFamily::SystemLarge;
}

/// Maps `WidgetFamily` onto `WindowsWidgetSize`, rejecting `SystemExtraLarge`, `Accessory*`, and
/// `LiveActivity*` with `std::nullopt`.
[[nodiscard]] constexpr std::optional<WindowsWidgetSize> windows_size_from_widget_family(
    WidgetFamily family) noexcept {
  switch (family) {
    case WidgetFamily::SystemSmall: return WindowsWidgetSize::Small;
    case WidgetFamily::SystemMedium: return WindowsWidgetSize::Medium;
    case WidgetFamily::SystemLarge: return WindowsWidgetSize::Large;
    default: return std::nullopt;
  }
}

/// Degrades unsupported families (`ExtraLarge` -> `Large`, `Accessory*`/`LiveActivity*` -> `Small`)
/// when a caller explicitly opts into degraded fallback rendering.
[[nodiscard]] constexpr WindowsWidgetSize degraded_windows_size_from_family(WidgetFamily family) noexcept {
  switch (family) {
    case WidgetFamily::SystemSmall:
    case WidgetFamily::AccessoryCircular:
    case WidgetFamily::AccessoryRectangular:
    case WidgetFamily::AccessoryInline:
    case WidgetFamily::LiveActivityLockScreen:
    case WidgetFamily::LiveActivityDynamicIslandCompactLeading:
    case WidgetFamily::LiveActivityDynamicIslandCompactTrailing:
    case WidgetFamily::LiveActivityDynamicIslandMinimal:
    case WidgetFamily::LiveActivityDynamicIslandExpandedLeading:
    case WidgetFamily::LiveActivityDynamicIslandExpandedTrailing:
    case WidgetFamily::LiveActivityDynamicIslandExpandedCenter:
    case WidgetFamily::LiveActivityDynamicIslandExpandedBottom: return WindowsWidgetSize::Small;
    case WidgetFamily::SystemMedium: return WindowsWidgetSize::Medium;
    case WidgetFamily::SystemLarge:
    case WidgetFamily::SystemExtraLarge:
    default: return WindowsWidgetSize::Large;
  }
}

/// Monotonic 16-byte Hybrid Logical Clock `OpId` (`packages/modules/widgets/src/store/mod.rs`).
struct OpId {
  uint64_t hlc_ns = 0u;
  uint32_t logical_seq = 0u;
  uint32_t writer_nonce = 0u;

  friend constexpr bool operator==(const OpId&, const OpId&) noexcept = default;

  void encode_wire(host::WireWriter& w) const {
    w.put_u64(hlc_ns);
    w.put_u32(logical_seq);
    w.put_u32(writer_nonce);
  }

  [[nodiscard]] static OpId decode_wire(host::WireReader& r) noexcept {
    OpId out{};
    out.hlc_ns = r.read_u64();
    out.logical_seq = r.read_u32();
    out.writer_nonce = r.read_u32();
    return out;
  }
};

enum class WidgetReloadPolicyKind : uint8_t {
  AtEnd = 0u,
  AfterEpochS = 1u,
  Never = 2u,
};

struct WidgetReloadPolicy {
  WidgetReloadPolicyKind kind = WidgetReloadPolicyKind::AtEnd;
  int64_t after_epoch_s = 0;

  void encode_wire(host::WireWriter& w) const {
    w.put_u8(static_cast<uint8_t>(kind));
    if (kind == WidgetReloadPolicyKind::AfterEpochS) w.put_i64(after_epoch_s);
  }

  [[nodiscard]] static WidgetReloadPolicy decode_wire(host::WireReader& r) noexcept {
    WidgetReloadPolicy out{};
    const uint8_t tag = r.read_u8();
    if (!r.ok()) return out;
    if (tag == 0u) {
      out.kind = WidgetReloadPolicyKind::AtEnd;
    } else if (tag == 1u) {
      out.kind = WidgetReloadPolicyKind::AfterEpochS;
      out.after_epoch_s = r.read_i64();
    } else if (tag == 2u) {
      out.kind = WidgetReloadPolicyKind::Never;
    } else {
      r.fail(host::WireError::InvalidEnum);
    }
    return out;
  }
};

struct WidgetTimelineEntry {
  int64_t effective_epoch_s = 0;
  float relevance_score = 0.0f;
  std::vector<uint8_t> state_bytes{};

  void encode_wire(host::WireWriter& w) const {
    w.put_i64(effective_epoch_s);
    w.put_f32(relevance_score);
    w.put_bytes(state_bytes);
  }

  [[nodiscard]] static WidgetTimelineEntry decode_wire(host::WireReader& r) {
    WidgetTimelineEntry out{};
    out.effective_epoch_s = r.read_i64();
    out.relevance_score = r.read_f32();
    const auto sp = r.read_bytes();
    if (r.ok()) out.state_bytes.assign(sp.begin(), sp.end());
    return out;
  }
};

struct WidgetTimelineMeta {
  std::vector<WidgetTimelineEntry> entries{};
  WidgetReloadPolicy reload_policy{};

  void encode_wire(host::WireWriter& w) const {
    if (entries.size() > host::kWireDefaultMaxItems) {
      (void)w.patch_u32(w.size() + 1u, 0u);
      return;
    }
    w.put_len(entries.size());
    for (const auto& e : entries) e.encode_wire(w);
    reload_policy.encode_wire(w);
  }

  [[nodiscard]] static std::optional<WidgetTimelineMeta> decode_exact(std::span<const uint8_t> bytes) {
    host::WireReader r(bytes);
    WidgetTimelineMeta out{};
    const uint32_t count = r.read_u32();
    constexpr size_t kMinEntryWireBytes = 16u;
    if (!r.ok() || count > host::kWireDefaultMaxItems || count > r.remaining() / kMinEntryWireBytes) {
      return std::nullopt;
    }
    out.entries.reserve(std::min<uint32_t>(count, 64u));
    for (uint32_t i = 0u; i < count && r.ok(); ++i) {
      out.entries.push_back(WidgetTimelineEntry::decode_wire(r));
    }
    out.reload_policy = WidgetReloadPolicy::decode_wire(r);
    if (!r.require_end()) return std::nullopt;
    return out;
  }
};

/// One selectable v1 entity option (`packages/modules/widgets/src/producer.rs`).
struct WidgetConfigOption {
  std::string id{};
  std::string title{};
  std::optional<std::string> subtitle{};

  void encode_wire(host::WireWriter& w) const {
    w.put_str(id);
    w.put_str(title);
    if (subtitle.has_value()) {
      w.put_bool(true);
      w.put_str(*subtitle);
    } else {
      w.put_bool(false);
    }
  }

  [[nodiscard]] static WidgetConfigOption decode_wire(host::WireReader& r) {
    WidgetConfigOption out{};
    out.id = std::string(r.read_str());
    out.title = std::string(r.read_str());
    if (r.read_bool()) {
      out.subtitle = std::string(r.read_str());
    }
    return out;
  }
};

[[nodiscard]] inline std::optional<std::vector<WidgetConfigOption>> decode_config_options_exact(
    std::span<const uint8_t> bytes) {
  host::WireReader r(bytes);
  const uint32_t count = r.read_u32();
  constexpr size_t kMinOptionWireBytes = 9u;
  if (!r.ok() || count > host::kWireDefaultMaxItems || count > r.remaining() / kMinOptionWireBytes) {
    return std::nullopt;
  }
  std::vector<WidgetConfigOption> out;
  out.reserve(std::min<uint32_t>(count, 64u));
  for (uint32_t i = 0u; i < count && r.ok(); ++i) {
    out.push_back(WidgetConfigOption::decode_wire(r));
  }
  if (!r.require_end()) return std::nullopt;
  return out;
}

[[nodiscard]] inline std::vector<uint8_t> encode_config_options(std::span<const WidgetConfigOption> opts) {
  if (opts.size() > host::kWireDefaultMaxItems) return {};
  host::WireWriter w;
  w.put_len(opts.size());
  for (const auto& opt : opts) opt.encode_wire(w);
  return w.ok() ? w.take_bytes() : std::vector<uint8_t>{};
}

/// Binary-encoded action request (`packages/modules/widgets/src/router.rs`).
struct WidgetActionRequest {
  uint64_t action_id = 0u;
  uint64_t schema_hash = 0u;
  std::vector<uint8_t> payload{};
  std::optional<bool> toggle_value{};
  uint64_t now_ns = 0u;

  void encode_wire(host::WireWriter& w) const {
    w.put_u64(action_id);
    w.put_u64(schema_hash);
    w.put_bytes(payload);
    if (toggle_value.has_value()) {
      w.put_bool(true);
      w.put_bool(*toggle_value);
    } else {
      w.put_bool(false);
    }
    w.put_u64(now_ns);
  }

  [[nodiscard]] static std::optional<WidgetActionRequest> decode_exact(std::span<const uint8_t> bytes) {
    host::WireReader r(bytes);
    WidgetActionRequest out{};
    out.action_id = r.read_u64();
    out.schema_hash = r.read_u64();
    const auto sp = r.read_bytes();
    if (r.ok()) out.payload.assign(sp.begin(), sp.end());
    if (r.read_bool()) out.toggle_value = r.read_bool();
    out.now_ns = r.read_u64();
    if (!r.require_end()) return std::nullopt;
    return out;
  }
};

/// Categorized HTTP transport error (`packages/modules/widgets/src/router.rs`).
enum class HttpCompletionErrorKind : uint8_t {
  None = 0u,
  Network = 1u,
  Timeout = 2u,
  Auth = 3u,
  Cancelled = 4u,
  Other = 5u,
};

/// Binary-encoded OS HTTP completion passed to `nv_widget_complete_http_action`.
struct HttpActionCompletion {
  OpId op_id{};
  std::string reload_kind{};
  uint16_t http_status = 0u;
  HttpCompletionErrorKind err_kind = HttpCompletionErrorKind::None;
  std::vector<uint8_t> body{};

  void encode_wire(host::WireWriter& w) const {
    op_id.encode_wire(w);
    w.put_str(reload_kind);
    w.put_u16(http_status);
    w.put_u8(static_cast<uint8_t>(err_kind));
    w.put_bytes(body);
  }

  [[nodiscard]] static std::optional<HttpActionCompletion> decode_exact(std::span<const uint8_t> bytes) {
    host::WireReader r(bytes);
    HttpActionCompletion out{};
    out.op_id = OpId::decode_wire(r);
    out.reload_kind = std::string(r.read_str());
    out.http_status = r.read_u16();
    const uint8_t raw_err = r.read_u8();
    if (raw_err > static_cast<uint8_t>(HttpCompletionErrorKind::Other)) {
      r.fail(host::WireError::InvalidEnum);
    } else {
      out.err_kind = static_cast<HttpCompletionErrorKind>(raw_err);
    }
    const auto sp = r.read_bytes();
    if (r.ok()) out.body.assign(sp.begin(), sp.end());
    if (!r.require_end()) return std::nullopt;
    return out;
  }
};

enum class WidgetActionResultKind : uint8_t {
  Completed = 0u,
  SchemaMismatch = 1u,
  PerformHttp = 2u,
  OpenApp = 3u,
};

/// Binary-encoded action dispatch outcome (`packages/modules/widgets/src/router.rs`).
struct WidgetActionResult {
  WidgetActionResultKind kind = WidgetActionResultKind::Completed;
  std::optional<std::string> reload_kind{};
  OpId op_id{};
  std::string method{};
  std::string path{};
  std::string content_type{};
  std::vector<uint8_t> body{};
  bool reload_optimistic = false;
  std::string route{};

  void encode_wire(host::WireWriter& w) const {
    w.put_u8(static_cast<uint8_t>(kind));
    switch (kind) {
      case WidgetActionResultKind::Completed:
      case WidgetActionResultKind::SchemaMismatch:
        if (reload_kind.has_value()) {
          w.put_bool(true);
          w.put_str(*reload_kind);
        } else {
          w.put_bool(false);
        }
        break;
      case WidgetActionResultKind::PerformHttp:
        op_id.encode_wire(w);
        w.put_str(reload_kind.value_or(""));
        w.put_str(method);
        w.put_str(path);
        w.put_str(content_type);
        w.put_bytes(body);
        w.put_bool(reload_optimistic);
        break;
      case WidgetActionResultKind::OpenApp:
        w.put_str(route);
        break;
    }
  }

  [[nodiscard]] static std::optional<WidgetActionResult> decode_exact(std::span<const uint8_t> bytes) {
    host::WireReader r(bytes);
    WidgetActionResult out{};
    const uint8_t tag = r.read_u8();
    if (!r.ok()) return std::nullopt;
    switch (tag) {
      case 0u:
      case 1u:
        out.kind = tag == 0u ? WidgetActionResultKind::Completed : WidgetActionResultKind::SchemaMismatch;
        if (r.read_bool()) out.reload_kind = std::string(r.read_str());
        break;
      case 2u: {
        out.kind = WidgetActionResultKind::PerformHttp;
        out.op_id = OpId::decode_wire(r);
        out.reload_kind = std::string(r.read_str());
        out.method = std::string(r.read_str());
        out.path = std::string(r.read_str());
        out.content_type = std::string(r.read_str());
        const auto sp = r.read_bytes();
        if (r.ok()) out.body.assign(sp.begin(), sp.end());
        out.reload_optimistic = r.read_bool();
        break;
      }
      case 3u:
        out.kind = WidgetActionResultKind::OpenApp;
        out.route = std::string(r.read_str());
        break;
      default:
        r.fail(host::WireError::InvalidEnum);
        break;
    }
    if (!r.require_end()) return std::nullopt;
    return out;
  }
};

/// Validates a canonical length-prefixed `WidgetActionPayload` flat resource (`[byte_len: u32,
/// payload_bytes_le_padded_to_4...]`, verifying all trailing padding bytes == `0`).
[[nodiscard]] inline std::optional<std::span<const uint8_t>> decode_canonical_action_payload(
    std::span<const uint8_t> raw_le_bytes) noexcept {
  if (raw_le_bytes.size() < 4u || (raw_le_bytes.size() & 3u) != 0u) return std::nullopt;
  const uint32_t byte_len =
      static_cast<uint32_t>(raw_le_bytes[0]) | (static_cast<uint32_t>(raw_le_bytes[1]) << 8u) |
      (static_cast<uint32_t>(raw_le_bytes[2]) << 16u) | (static_cast<uint32_t>(raw_le_bytes[3]) << 24u);
  if (byte_len > MAX_ACTION_PAYLOAD_BYTES) return std::nullopt;
  const size_t expected_total = 4u + ((static_cast<size_t>(byte_len) + 3u) & ~size_t{3u});
  if (raw_le_bytes.size() != expected_total) return std::nullopt;
  for (size_t i = 4u + static_cast<size_t>(byte_len); i < raw_le_bytes.size(); ++i) {
    if (raw_le_bytes[i] != 0u) return std::nullopt;
  }
  return raw_le_bytes.subspan(4u, static_cast<size_t>(byte_len));
}

}  // namespace nv::widgets_windows
