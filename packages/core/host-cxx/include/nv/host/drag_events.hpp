// NV host runtime: shared `DragPayload` binary codec, MIME inference, external-drop acceptance,
// and `OwnedEvents` drag-and-drop push helper (byte-identical to Rust `nativeview_abi::event::drag`).
//
// `DragPayload` wire layout (`#[derive(NvCodec)]`, little-endian):
//   mime:      u32 len + UTF-8
//   text:      u8 (0=None | 1=Some + u32 len + UTF-8)
//   uris:      u32 count + count * (u32 len + UTF-8)
//   custom:    u32 count + raw bytes
//   files:     u32 count + count * DragFileEntry
// `DragFileEntry`:
//   handle_id:  u64
//   name:       u32 len + UTF-8
//   path:       u8 (0=None | 1=Some + u32 len + UTF-8)
//   mime:       u32 len + UTF-8
//   size_bytes: u64
#pragma once

#include <algorithm>
#include <bit>
#include <cctype>
#include <cstdint>
#include <filesystem>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

#include "../generated/nv_abi.generated.h"
#include "../generated/nv_tables.generated.h"
#include "owned_events.hpp"
#include "utf8.h"

namespace nv::host {

struct DragFileEntry {
  uint64_t handle_id = 0u;
  std::string name;
  std::optional<std::string> path;
  std::string mime;
  uint64_t size_bytes = 0u;
};

struct DragPayload {
  std::string mime;
  std::optional<std::string> text;
  std::vector<std::string> uris;
  std::vector<uint8_t> custom;
  std::vector<DragFileEntry> files;
};

struct DragEventMeta {
  uint32_t session_id = 0u;
  uint8_t source_kind = NV_DRAG_SOURCE_EXTERNAL_OS;
  uint8_t drop_effect = NV_DROP_EFFECT_NONE;
  uint8_t allowed_effects = NV_DROP_EFFECT_COPY;
  uint8_t outcome_flags = 0u;
  uint32_t source_node = 0u;
  uint32_t item_count = 0u;
};

[[nodiscard]] constexpr bool is_drag_drop_event(const NvEvent& ev, NvDragDropEvent kind) noexcept {
  return ev.table == NV_TABLE_DRAG_DROP && ev.event == static_cast<uint32_t>(kind);
}

[[nodiscard]] constexpr bool drag_event_forbids_payload_bytes(NvDragDropEvent kind) noexcept {
  return kind == NV_DRAG_DROP_EVENT_DRAG_MOVE || kind == NV_DRAG_DROP_EVENT_DRAG_OVER ||
         kind == NV_DRAG_DROP_EVENT_DRAG_LEAVE;
}

[[nodiscard]] constexpr uint8_t effective_drop_effect(uint8_t drop_effect) noexcept {
  return drop_effect == NV_DROP_EFFECT_NONE ? static_cast<uint8_t>(NV_DROP_EFFECT_COPY) : drop_effect;
}

/// Returns true when a node with `accept_mask` accepts an external OS drop.
/// Explicit `accept_mask == 0` (`DragAcceptMask::EMPTY`) always rejects all drops.
[[nodiscard]] constexpr bool drag_accepts_external_drop(uint8_t accept_mask, uint32_t /*drag_events*/,
                                                        bool has_files, bool has_text,
                                                        bool has_uris) noexcept {
  if (accept_mask == 0u) return false;
  if (has_files && (accept_mask & NV_DRAG_ACCEPT_MASK_FILES) != 0u) return true;
  if (has_uris && (accept_mask & NV_DRAG_ACCEPT_MASK_URI_LIST) != 0u) return true;
  if (has_text && (accept_mask & NV_DRAG_ACCEPT_MASK_TEXT) != 0u) return true;
  return false;
}

/// Infers a standard MIME type from a file extension (matches Rust `infer_mime_from_path`).
[[nodiscard]] inline std::string_view infer_mime_from_path(std::string_view path) noexcept {
  const size_t slash = path.find_last_of("/\\");
  const std::string_view base = slash == std::string_view::npos ? path : path.substr(slash + 1u);
  const size_t dot = base.rfind('.');
  if (dot == std::string_view::npos || dot + 1u >= base.size()) return "application/octet-stream";
  const std::string_view raw_ext = base.substr(dot + 1u);
  if (raw_ext.size() > 16u) return "application/octet-stream";
  char ext[16];
  for (size_t i = 0u; i < raw_ext.size(); ++i) {
    ext[i] = static_cast<char>(std::tolower(static_cast<unsigned char>(raw_ext[i])));
  }
  const std::string_view e(ext, raw_ext.size());
  if (e == "txt" || e == "log") return "text/plain";
  if (e == "md" || e == "markdown") return "text/markdown";
  if (e == "csv") return "text/csv";
  if (e == "html" || e == "htm") return "text/html";
  if (e == "css") return "text/css";
  if (e == "js" || e == "mjs") return "text/javascript";
  if (e == "ts" || e == "tsx") return "text/typescript";
  if (e == "json") return "application/json";
  if (e == "xml") return "application/xml";
  if (e == "rs") return "text/x-rust";
  if (e == "png") return "image/png";
  if (e == "jpg" || e == "jpeg") return "image/jpeg";
  if (e == "gif") return "image/gif";
  if (e == "webp") return "image/webp";
  if (e == "svg") return "image/svg+xml";
  if (e == "pdf") return "application/pdf";
  if (e == "zip") return "application/zip";
  if (e == "mp3") return "audio/mpeg";
  if (e == "wav") return "audio/wav";
  if (e == "mp4") return "video/mp4";
  return "application/octet-stream";
}

namespace detail {

inline bool append_u32_le(std::vector<uint8_t>& out, uint32_t v) {
  if (out.size() + 4u > NV_DRAG_MAX_PAYLOAD_BYTES) return false;
  uint8_t b[4];
  nv_store_u32_le(b, v);
  out.insert(out.end(), b, b + 4u);
  return true;
}

inline bool append_u64_le(std::vector<uint8_t>& out, uint64_t v) {
  if (out.size() + 8u > NV_DRAG_MAX_PAYLOAD_BYTES) return false;
  uint8_t b[8];
  nv_store_u64_le(b, v);
  out.insert(out.end(), b, b + 8u);
  return true;
}

inline bool append_utf8_str(std::vector<uint8_t>& out, std::string_view s) {
  if (!s.empty() && nv_utf8_valid(reinterpret_cast<const uint8_t*>(s.data()), s.size()) == 0) return false;
  if (s.size() > NV_DRAG_MAX_PAYLOAD_BYTES || out.size() + 4u + s.size() > NV_DRAG_MAX_PAYLOAD_BYTES) return false;
  if (!append_u32_le(out, static_cast<uint32_t>(s.size()))) return false;
  out.insert(out.end(), reinterpret_cast<const uint8_t*>(s.data()),
             reinterpret_cast<const uint8_t*>(s.data()) + s.size());
  return true;
}

inline bool append_opt_str(std::vector<uint8_t>& out, const std::optional<std::string>& opt) {
  if (out.size() + 1u > NV_DRAG_MAX_PAYLOAD_BYTES) return false;
  if (!opt.has_value()) {
    out.push_back(0u);
    return true;
  }
  out.push_back(1u);
  return append_utf8_str(out, *opt);
}

}  // namespace detail

/// Encodes `payload` into `out` (cleared first), enforcing `NV_DRAG_MAX_FILES` and
/// `NV_DRAG_MAX_PAYLOAD_BYTES` and valid UTF-8. Returns `false` if bounds or UTF-8 fail.
[[nodiscard]] inline bool encode_drag_payload(const DragPayload& payload, std::vector<uint8_t>& out) {
  out.clear();
  if (payload.files.size() > NV_DRAG_MAX_FILES || payload.uris.size() > NV_DRAG_MAX_FILES) return false;
  if (!detail::append_utf8_str(out, payload.mime)) return false;
  if (!detail::append_opt_str(out, payload.text)) return false;
  if (!detail::append_u32_le(out, static_cast<uint32_t>(payload.uris.size()))) return false;
  for (const std::string& uri : payload.uris) {
    if (!detail::append_utf8_str(out, uri)) return false;
  }
  if (payload.custom.size() > NV_DRAG_MAX_PAYLOAD_BYTES ||
      out.size() + 4u + payload.custom.size() > NV_DRAG_MAX_PAYLOAD_BYTES) {
    return false;
  }
  if (!detail::append_u32_le(out, static_cast<uint32_t>(payload.custom.size()))) return false;
  out.insert(out.end(), payload.custom.begin(), payload.custom.end());
  if (!detail::append_u32_le(out, static_cast<uint32_t>(payload.files.size()))) return false;
  for (const DragFileEntry& f : payload.files) {
    if (!detail::append_u64_le(out, f.handle_id)) return false;
    if (!detail::append_utf8_str(out, f.name)) return false;
    if (!detail::append_opt_str(out, f.path)) return false;
    if (!detail::append_utf8_str(out, f.mime)) return false;
    if (!detail::append_u64_le(out, f.size_bytes)) return false;
  }
  return out.size() <= NV_DRAG_MAX_PAYLOAD_BYTES;
}

namespace detail {

inline bool read_u8(std::span<const uint8_t> in, size_t& pos, uint8_t& out) noexcept {
  if (pos >= in.size()) return false;
  out = in[pos++];
  return true;
}

inline bool read_u32_le(std::span<const uint8_t> in, size_t& pos, uint32_t& out) noexcept {
  if (in.size() - pos < 4u) return false;
  out = nv_load_u32_le(in.data() + pos);
  pos += 4u;
  return true;
}

inline bool read_u64_le(std::span<const uint8_t> in, size_t& pos, uint64_t& out) noexcept {
  if (in.size() - pos < 8u) return false;
  out = nv_load_u64_le(in.data() + pos);
  pos += 8u;
  return true;
}

inline bool read_utf8_str(std::span<const uint8_t> in, size_t& pos, std::string& out) {
  uint32_t len = 0u;
  if (!read_u32_le(in, pos, len)) return false;
  if (len > in.size() - pos) return false;
  if (len != 0u && nv_utf8_valid(in.data() + pos, len) == 0) return false;
  out.assign(reinterpret_cast<const char*>(in.data() + pos), len);
  pos += len;
  return true;
}

inline bool read_opt_str(std::span<const uint8_t> in, size_t& pos, std::optional<std::string>& out) {
  uint8_t tag = 0u;
  if (!read_u8(in, pos, tag)) return false;
  if (tag == 0u) {
    out.reset();
    return true;
  }
  if (tag != 1u) return false;
  std::string s;
  if (!read_utf8_str(in, pos, s)) return false;
  out = std::move(s);
  return true;
}

}  // namespace detail

/// Decodes a `DragPayload` encoded by `encode_drag_payload` or Rust `DragPayload::encode_bounded`,
/// enforcing `NV_DRAG_MAX_PAYLOAD_BYTES`, `NV_DRAG_MAX_FILES`, UTF-8 validity, and exact length.
[[nodiscard]] inline std::optional<DragPayload> decode_drag_payload(std::span<const uint8_t> bytes) {
  if (bytes.empty() || bytes.size() > NV_DRAG_MAX_PAYLOAD_BYTES) return std::nullopt;
  size_t pos = 0u;
  DragPayload out;
  if (!detail::read_utf8_str(bytes, pos, out.mime)) return std::nullopt;
  if (!detail::read_opt_str(bytes, pos, out.text)) return std::nullopt;
  uint32_t uri_count = 0u;
  if (!detail::read_u32_le(bytes, pos, uri_count) || uri_count > NV_DRAG_MAX_FILES) return std::nullopt;
  out.uris.reserve(uri_count);
  for (uint32_t i = 0u; i < uri_count; ++i) {
    std::string uri;
    if (!detail::read_utf8_str(bytes, pos, uri)) return std::nullopt;
    out.uris.push_back(std::move(uri));
  }
  uint32_t custom_len = 0u;
  if (!detail::read_u32_le(bytes, pos, custom_len) || custom_len > bytes.size() - pos) return std::nullopt;
  out.custom.assign(bytes.data() + pos, bytes.data() + pos + custom_len);
  pos += custom_len;
  uint32_t file_count = 0u;
  if (!detail::read_u32_le(bytes, pos, file_count) || file_count > NV_DRAG_MAX_FILES) return std::nullopt;
  out.files.reserve(file_count);
  for (uint32_t i = 0u; i < file_count; ++i) {
    DragFileEntry f;
    if (!detail::read_u64_le(bytes, pos, f.handle_id)) return std::nullopt;
    if (!detail::read_utf8_str(bytes, pos, f.name)) return std::nullopt;
    if (!detail::read_opt_str(bytes, pos, f.path)) return std::nullopt;
    if (!detail::read_utf8_str(bytes, pos, f.mime)) return std::nullopt;
    if (!detail::read_u64_le(bytes, pos, f.size_bytes)) return std::nullopt;
    out.files.push_back(std::move(f));
  }
  if (pos != bytes.size()) return std::nullopt;
  return out;
}

/// Builds a `DragPayload` for an external OS file drop (queries `file_size` safely without throwing).
[[nodiscard]] inline DragPayload build_os_file_drop_payload(std::span<const std::string> paths) {
  DragPayload p;
  p.mime = "text/uri-list";
  const size_t n = paths.size() < NV_DRAG_MAX_FILES ? paths.size() : size_t{NV_DRAG_MAX_FILES};
  p.uris.reserve(n);
  p.files.reserve(n);
  for (size_t i = 0u; i < n; ++i) {
    const std::string& raw = paths[i];
    const size_t slash = raw.find_last_of("/\\");
    const std::string name = slash == std::string::npos ? raw : raw.substr(slash + 1u);
    std::error_code ec;
    const uint64_t sz = std::filesystem::file_size(std::filesystem::path(raw), ec);
    p.uris.push_back("file://" + raw);
    DragFileEntry entry;
    entry.handle_id = 0u;
    entry.name = name;
    entry.path = raw;
    entry.mime = std::string(infer_mime_from_path(raw));
    entry.size_bytes = ec ? 0u : sz;
    p.files.push_back(std::move(entry));
  }
  return p;
}

/// Builds a `DragPayload` for an external OS plain-text drop.
[[nodiscard]] inline DragPayload build_os_text_drop_payload(std::string_view text) {
  DragPayload p;
  p.mime = "text/plain";
  if (!text.empty()) p.text = std::string(text);
  return p;
}

/// Builds a stack-allocated 64-byte `NvEvent` header for `NV_TABLE_DRAG_DROP` (0 heap allocs).
[[nodiscard]] inline NvEvent make_drag_event(uint32_t surface, uint32_t node, uint64_t ts, NvDragDropEvent kind,
                                              float x, float y, const DragEventMeta& meta,
                                              uint32_t flags = 0u) noexcept {
  NvEvent ev{};
  ev.timestamp = ts;
  ev.table = NV_TABLE_DRAG_DROP;
  ev.surface = surface;
  ev.node = node;
  ev.event = static_cast<uint32_t>(kind);
  ev.flags = flags & ~kEventInternalFramingMask;
  ev.payload[0] = std::bit_cast<uint32_t>(x);
  ev.payload[1] = std::bit_cast<uint32_t>(y);
  ev.payload[2] = meta.session_id;
  ev.payload[3] = static_cast<uint32_t>(meta.source_kind) |
                  (static_cast<uint32_t>(meta.drop_effect) << 8u) |
                  (static_cast<uint32_t>(meta.allowed_effects) << 16u) |
                  (static_cast<uint32_t>(meta.outcome_flags) << 24u);
  ev.payload[4] = canonical_event_handle(meta.source_node);
  ev.payload[5] = meta.item_count;
  return ev;
}

/// Builds a stack-allocated zero-payload external OS drag event (`DragMove`/`DragOver`/`DragLeave`
/// or payload-free `DragEnter`/`Drop`) with 0 heap allocations.
[[nodiscard]] inline NvEvent make_external_drag_event(uint32_t surface, uint32_t node, uint64_t ts,
                                                       NvDragDropEvent kind, float x, float y, uint32_t session_id,
                                                       uint8_t drop_effect, uint32_t item_count = 0u) noexcept {
  DragEventMeta meta;
  meta.session_id = session_id;
  meta.source_kind = NV_DRAG_SOURCE_EXTERNAL_OS;
  meta.drop_effect = drop_effect;
  meta.allowed_effects = effective_drop_effect(drop_effect);
  meta.outcome_flags = kind == NV_DRAG_DROP_EVENT_DROP ? NV_DRAG_OUTCOME_DROPPED : 0u;
  meta.source_node = 0u;
  meta.item_count = item_count;
  return make_drag_event(surface, node, ts, kind, x, y, meta);
}

/// Appends one `NV_TABLE_DRAG_DROP` event into `out` (rejecting payloads on hot move/over/leave
/// events and payloads exceeding `NV_DRAG_MAX_PAYLOAD_BYTES`).
[[nodiscard]] inline bool push_drag_event(OwnedEvents& out, uint32_t surface, uint32_t node, uint64_t ts,
                                          NvDragDropEvent kind, float x, float y, const DragEventMeta& meta,
                                          uint32_t flags = 0u, std::span<const uint8_t> payload_bytes = {}) {
  if (drag_event_forbids_payload_bytes(kind) && !payload_bytes.empty()) return false;
  if (payload_bytes.size() > NV_DRAG_MAX_PAYLOAD_BYTES) return false;
  const NvEvent ev = make_drag_event(surface, node, ts, kind, x, y, meta, flags);
  return out.push_raw(ev, payload_bytes);
}

/// Shared external OS drag-and-drop event pusher used by macOS, GTK, Qt, and Windows shells.
/// Encodes `DragPayload` ONLY on `DragEnter` and `Drop`; hot `DragMove`/`DragOver`/`DragLeave`
/// events carry 0 arena bytes. Preserves both `files` and `text` on mixed-MIME OS drags.
[[nodiscard]] inline bool push_external_drag_event(OwnedEvents& out, uint32_t surface, uint32_t node, uint64_t ts,
                                                   NvDragDropEvent kind, float x, float y, uint32_t session_id,
                                                   uint8_t drop_effect, std::span<const std::string> file_paths,
                                                   std::string_view text = {}) {
  DragEventMeta meta;
  meta.session_id = session_id;
  meta.source_kind = NV_DRAG_SOURCE_EXTERNAL_OS;
  meta.drop_effect = drop_effect;
  meta.allowed_effects = effective_drop_effect(drop_effect);
  meta.outcome_flags = kind == NV_DRAG_DROP_EVENT_DROP ? NV_DRAG_OUTCOME_DROPPED : 0u;
  meta.source_node = 0u;
  meta.item_count = !file_paths.empty()
                        ? static_cast<uint32_t>(std::min<size_t>(file_paths.size(), size_t{NV_DRAG_MAX_FILES}))
                        : (!text.empty() ? 1u : 0u);
  if (drag_event_forbids_payload_bytes(kind) || (file_paths.empty() && text.empty())) {
    return push_drag_event(out, surface, node, ts, kind, x, y, meta);
  }
  DragPayload payload = !file_paths.empty() ? build_os_file_drop_payload(file_paths)
                                            : build_os_text_drop_payload(text);
  if (!file_paths.empty() && !text.empty()) {
    payload.text = std::string(text);
  }
  std::vector<uint8_t> encoded;
  if (!encode_drag_payload(payload, encoded)) return false;
  return push_drag_event(out, surface, node, ts, kind, x, y, meta, 0u, encoded);
}

/// Dispatches one external OS drag-and-drop event through `session` (`dispatch_ok`), keeping hot
/// `DragMove` / `DragOver` / `DragLeave` and payload-free events stack-allocated (0 heap allocs).
template <class Session>
[[nodiscard]] inline bool dispatch_external_drag_event(
    Session& session, uint32_t surface_id, uint32_t node_id, uint64_t ts, NvDragDropEvent kind,
    float x, float y, uint32_t session_id, uint8_t drop_effect,
    std::span<const std::string> file_paths, std::string_view text = {}) {
  if (drag_event_forbids_payload_bytes(kind) || (file_paths.empty() && text.empty())) {
    const uint32_t count =
        !file_paths.empty()
            ? static_cast<uint32_t>(std::min<size_t>(file_paths.size(), size_t{NV_DRAG_MAX_FILES}))
            : (!text.empty() ? 1u : 0u);
    return session.dispatch_ok(
        make_external_drag_event(surface_id, node_id, ts, kind, x, y, session_id, drop_effect, count));
  }
  OwnedEvents evs;
  if (!push_external_drag_event(evs, surface_id, node_id, ts, kind, x, y, session_id, drop_effect, file_paths, text)) {
    return false;
  }
  return session.dispatch_ok(evs.batch());
}

}  // namespace nv::host
