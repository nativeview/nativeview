// NV host runtime: binary v2 `NV_HOT_PATCH` wire codec matching Rust `nativeview_engine::HotPatchMsg`
// (`packages/core/engine/src/hotreload.rs`).
//
// Wire framing (all integers little-endian):
//   [16B magic "NV_HOT_PATCH\0\0\0\0"] [u8 version = 2] [u8 variant 1..=5] [payload...]
//
// Variants:
//   1 TemplatePatch { generation: u64, template_key: u64, node_path: Vec<u16>,
//                     target_test_id: Option<String>, row_patch_words: Vec<u32>,
//                     text_updates: Vec<(u32, String)>, text_replacements: Vec<(String, String)> }
//   2 DylibReload   { generation: u64, dylib_path: String, build_ms: u64 }
//   3 DevStatus     { message: String, latency_ms: u64 }
//   4 ReloadAck     { generation: u64, ok: bool, applied: bool, applied_ms: u64, detail: String }
//   5 ClientHello   { client_kind: String, bundle_hash: String, reloaded_generation: u64 }
#pragma once

#include <array>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <variant>
#include <vector>

#include "bin_codec.hpp"

namespace nv::host {

inline constexpr std::array<uint8_t, 16> kHotPatchWireMagic = {
    'N', 'V', '_', 'H', 'O', 'T', '_', 'P', 'A', 'T', 'C', 'H', 0u, 0u, 0u, 0u};
inline constexpr uint8_t kHotPatchVersion = 2u;
inline constexpr uint32_t kHotPatchMaxItems = 65536u;
inline constexpr uint32_t kHotPatchMaxBytes = 16u * 1024u * 1024u;

enum class HotPatchKind : uint8_t {
  TemplatePatch = 1u,
  DylibReload = 2u,
  DevStatus = 3u,
  ReloadAck = 4u,
  ClientHello = 5u,
};

enum class HotPatchDecodeError : uint8_t {
  None = 0u,
  Truncated,
  InvalidMagic,
  UnsupportedVersion,
  UnknownVariant,
  InvalidBool,
  InvalidUtf8,
  LimitExceeded,
  TrailingBytes,
};

struct TemplatePatchMsg {
  uint64_t generation = 0u;
  uint64_t template_key = 0u;
  std::vector<uint16_t> node_path = {};
  std::optional<std::string> target_test_id = std::nullopt;
  std::vector<uint32_t> row_patch_words = {};
  std::vector<std::pair<uint32_t, std::string>> text_updates = {};
  std::vector<std::pair<std::string, std::string>> text_replacements = {};
};

struct DylibReloadMsg {
  uint64_t generation = 0u;
  std::string dylib_path = {};
  uint64_t build_ms = 0u;
};

struct DevStatusMsg {
  std::string message = {};
  uint64_t latency_ms = 0u;
};

struct ReloadAckMsg {
  uint64_t generation = 0u;
  bool ok = false;
  bool applied = false;
  uint64_t applied_ms = 0u;
  std::string detail = {};
};

struct ClientHelloMsg {
  std::string client_kind = {};
  std::string bundle_hash = {};
  uint64_t reloaded_generation = 0u;
};

using HotPatchMsg =
    std::variant<TemplatePatchMsg, DylibReloadMsg, DevStatusMsg, ReloadAckMsg, ClientHelloMsg>;

namespace hot_patch_detail {

inline void write_header(BinWriter& w, HotPatchKind kind) {
  w.raw(kHotPatchWireMagic);
  w.u8(kHotPatchVersion);
  w.u8(static_cast<uint8_t>(kind));
}

[[nodiscard]] inline std::string sanitize_utf8_capped(std::string_view raw, size_t max_bytes) {
  const size_t n = raw.size() < max_bytes ? raw.size() : max_bytes;
  if (n == 0u) return {};
  if (nv_utf8_valid(reinterpret_cast<const uint8_t*>(raw.data()), n) != 0) {
    return std::string(raw.data(), n);
  }
  std::string out;
  out.reserve(n);
  for (size_t i = 0u; i < n; ++i) {
    const unsigned char ch = static_cast<unsigned char>(raw[i]);
    out.push_back(ch < 0x80u ? static_cast<char>(ch) : '?');
  }
  return out;
}

inline void write_len_str(BinWriter& w, std::string_view s) {
  w.u32(static_cast<uint32_t>(s.size()));
  w.raw(std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(s.data()), s.size()));
}

[[nodiscard]] inline bool read_bool_strict(BinReader& r, bool& out, HotPatchDecodeError& err) noexcept {
  const uint8_t b = r.u8();
  if (!r.ok()) {
    err = HotPatchDecodeError::Truncated;
    return false;
  }
  if (b > 1u) {
    err = HotPatchDecodeError::InvalidBool;
    return false;
  }
  out = (b == 1u);
  return true;
}

[[nodiscard]] inline bool read_str_capped(BinReader& r, std::string& out, HotPatchDecodeError& err) {
  const uint32_t len = r.u32();
  if (!r.ok()) {
    err = HotPatchDecodeError::Truncated;
    return false;
  }
  if (len > kHotPatchMaxBytes) {
    err = HotPatchDecodeError::LimitExceeded;
    return false;
  }
  const std::string_view sv = r.utf8(len);
  if (!r.ok()) {
    err = r.error() == BinError::InvalidUtf8 ? HotPatchDecodeError::InvalidUtf8
                                             : HotPatchDecodeError::Truncated;
    return false;
  }
  out.assign(sv.data(), sv.size());
  return true;
}

[[nodiscard]] inline bool read_vec_len(BinReader& r, uint32_t min_elem_bytes, uint32_t& out_len,
                                       HotPatchDecodeError& err) noexcept {
  const uint32_t len = r.u32();
  if (!r.ok()) {
    err = HotPatchDecodeError::Truncated;
    return false;
  }
  if (len > kHotPatchMaxItems) {
    err = HotPatchDecodeError::LimitExceeded;
    return false;
  }
  if (static_cast<uint64_t>(len) * static_cast<uint64_t>(min_elem_bytes) > r.remaining()) {
    err = HotPatchDecodeError::Truncated;
    return false;
  }
  out_len = len;
  return true;
}

}  // namespace hot_patch_detail

/// Encodes `HotPatchMsg::ClientHello` (variant 5) into binary v2 framing.
[[nodiscard]] inline std::vector<uint8_t> encode_client_hello(std::string_view client_kind,
                                                              std::string_view bundle_hash = {},
                                                              uint64_t reloaded_generation = 0u) {
  const std::string kind_s = hot_patch_detail::sanitize_utf8_capped(client_kind, kHotPatchMaxBytes);
  const std::string hash_s = hot_patch_detail::sanitize_utf8_capped(bundle_hash, kHotPatchMaxBytes);
  BinWriter w(32u + kind_s.size() + hash_s.size());
  hot_patch_detail::write_header(w, HotPatchKind::ClientHello);
  hot_patch_detail::write_len_str(w, kind_s);
  hot_patch_detail::write_len_str(w, hash_s);
  w.u64(reloaded_generation);
  return std::move(w).take();
}

/// Encodes `HotPatchMsg::ReloadAck` (variant 4) into binary v2 framing.
[[nodiscard]] inline std::vector<uint8_t> encode_reload_ack(uint64_t generation, bool ok, bool applied,
                                                            uint64_t applied_ms,
                                                            std::string_view detail = {}) {
  const std::string detail_s = hot_patch_detail::sanitize_utf8_capped(detail, kHotPatchMaxBytes);
  BinWriter w(40u + detail_s.size());
  hot_patch_detail::write_header(w, HotPatchKind::ReloadAck);
  w.u64(generation);
  w.u8(ok ? 1u : 0u);
  w.u8(applied ? 1u : 0u);
  w.u64(applied_ms);
  hot_patch_detail::write_len_str(w, detail_s);
  return std::move(w).take();
}

/// Encodes `HotPatchMsg::DylibReload` (variant 2) into binary v2 framing.
[[nodiscard]] inline std::vector<uint8_t> encode_dylib_reload(uint64_t generation,
                                                              std::string_view dylib_path,
                                                              uint64_t build_ms) {
  const std::string path_s = hot_patch_detail::sanitize_utf8_capped(dylib_path, kHotPatchMaxBytes);
  BinWriter w(40u + path_s.size());
  hot_patch_detail::write_header(w, HotPatchKind::DylibReload);
  w.u64(generation);
  hot_patch_detail::write_len_str(w, path_s);
  w.u64(build_ms);
  return std::move(w).take();
}

/// Encodes `HotPatchMsg::DevStatus` (variant 3) into binary v2 framing.
[[nodiscard]] inline std::vector<uint8_t> encode_dev_status(std::string_view message,
                                                            uint64_t latency_ms) {
  const std::string msg_s = hot_patch_detail::sanitize_utf8_capped(message, kHotPatchMaxBytes);
  BinWriter w(32u + msg_s.size());
  hot_patch_detail::write_header(w, HotPatchKind::DevStatus);
  hot_patch_detail::write_len_str(w, msg_s);
  w.u64(latency_ms);
  return std::move(w).take();
}

/// Encodes `HotPatchMsg::TemplatePatch` (variant 1) into binary v2 framing.
[[nodiscard]] inline std::optional<std::vector<uint8_t>> encode_template_patch(
    const TemplatePatchMsg& msg) {
  if (msg.node_path.size() > kHotPatchMaxItems || msg.row_patch_words.size() > kHotPatchMaxItems ||
      msg.text_updates.size() > kHotPatchMaxItems ||
      msg.text_replacements.size() > kHotPatchMaxItems) {
    return std::nullopt;
  }
  const auto valid_str = [](std::string_view s) noexcept {
    return s.size() <= kHotPatchMaxBytes &&
           (s.empty() || nv_utf8_valid(reinterpret_cast<const uint8_t*>(s.data()), s.size()) != 0);
  };
  if (msg.target_test_id.has_value() && !valid_str(*msg.target_test_id)) return std::nullopt;
  for (const auto& [_, txt] : msg.text_updates) {
    if (!valid_str(txt)) return std::nullopt;
  }
  for (const auto& [old_t, new_t] : msg.text_replacements) {
    if (!valid_str(old_t) || !valid_str(new_t)) return std::nullopt;
  }

  BinWriter w(96u);
  hot_patch_detail::write_header(w, HotPatchKind::TemplatePatch);
  w.u64(msg.generation);
  w.u64(msg.template_key);
  w.u32(static_cast<uint32_t>(msg.node_path.size()));
  for (const uint16_t step : msg.node_path) w.u16(step);
  if (msg.target_test_id.has_value()) {
    w.u8(1u);
    hot_patch_detail::write_len_str(w, *msg.target_test_id);
  } else {
    w.u8(0u);
  }
  w.u32(static_cast<uint32_t>(msg.row_patch_words.size()));
  for (const uint32_t word : msg.row_patch_words) w.u32(word);
  w.u32(static_cast<uint32_t>(msg.text_updates.size()));
  for (const auto& [idx, txt] : msg.text_updates) {
    w.u32(idx);
    hot_patch_detail::write_len_str(w, txt);
  }
  w.u32(static_cast<uint32_t>(msg.text_replacements.size()));
  for (const auto& [old_t, new_t] : msg.text_replacements) {
    hot_patch_detail::write_len_str(w, old_t);
    hot_patch_detail::write_len_str(w, new_t);
  }
  return std::move(w).take();
}

/// Strictly decodes and validates one binary v2 `NV_HOT_PATCH` frame.
[[nodiscard]] inline bool decode_hot_patch(std::span<const uint8_t> raw, HotPatchMsg& out,
                                           HotPatchDecodeError* out_err = nullptr) {
  HotPatchDecodeError err = HotPatchDecodeError::None;
  const auto fail = [&](HotPatchDecodeError e) noexcept {
    if (out_err != nullptr) *out_err = e;
    return false;
  };
  BinReader r(raw);
  const std::span<const uint8_t> magic = r.bytes(kHotPatchWireMagic.size());
  if (!r.ok()) return fail(HotPatchDecodeError::Truncated);
  if (std::memcmp(magic.data(), kHotPatchWireMagic.data(), kHotPatchWireMagic.size()) != 0) {
    return fail(HotPatchDecodeError::InvalidMagic);
  }
  const uint8_t version = r.u8();
  if (!r.ok()) return fail(HotPatchDecodeError::Truncated);
  if (version != kHotPatchVersion) return fail(HotPatchDecodeError::UnsupportedVersion);

  const uint8_t variant = r.u8();
  if (!r.ok()) return fail(HotPatchDecodeError::Truncated);

  switch (variant) {
    case static_cast<uint8_t>(HotPatchKind::TemplatePatch): {
      TemplatePatchMsg m;
      m.generation = r.u64();
      m.template_key = r.u64();
      if (!r.ok()) return fail(HotPatchDecodeError::Truncated);

      uint32_t path_len = 0u;
      if (!hot_patch_detail::read_vec_len(r, 2u, path_len, err)) return fail(err);
      m.node_path.reserve(path_len);
      for (uint32_t i = 0u; i < path_len; ++i) {
        const uint16_t step = r.u16();
        if (!r.ok()) return fail(HotPatchDecodeError::Truncated);
        m.node_path.push_back(step);
      }

      bool has_test_id = false;
      if (!hot_patch_detail::read_bool_strict(r, has_test_id, err)) return fail(err);
      if (has_test_id) {
        std::string tid;
        if (!hot_patch_detail::read_str_capped(r, tid, err)) return fail(err);
        m.target_test_id = std::move(tid);
      }

      uint32_t words_len = 0u;
      if (!hot_patch_detail::read_vec_len(r, 4u, words_len, err)) return fail(err);
      m.row_patch_words.reserve(words_len);
      for (uint32_t i = 0u; i < words_len; ++i) {
        const uint32_t word = r.u32();
        if (!r.ok()) return fail(HotPatchDecodeError::Truncated);
        m.row_patch_words.push_back(word);
      }

      uint32_t updates_len = 0u;
      if (!hot_patch_detail::read_vec_len(r, 8u, updates_len, err)) return fail(err);
      m.text_updates.reserve(updates_len);
      for (uint32_t i = 0u; i < updates_len; ++i) {
        const uint32_t idx = r.u32();
        if (!r.ok()) return fail(HotPatchDecodeError::Truncated);
        std::string text;
        if (!hot_patch_detail::read_str_capped(r, text, err)) return fail(err);
        m.text_updates.emplace_back(idx, std::move(text));
      }

      uint32_t repl_len = 0u;
      if (!hot_patch_detail::read_vec_len(r, 8u, repl_len, err)) return fail(err);
      m.text_replacements.reserve(repl_len);
      for (uint32_t i = 0u; i < repl_len; ++i) {
        std::string old_t;
        std::string new_t;
        if (!hot_patch_detail::read_str_capped(r, old_t, err)) return fail(err);
        if (!hot_patch_detail::read_str_capped(r, new_t, err)) return fail(err);
        m.text_replacements.emplace_back(std::move(old_t), std::move(new_t));
      }

      if (!r.at_end()) return fail(HotPatchDecodeError::TrailingBytes);
      out = std::move(m);
      break;
    }
    case static_cast<uint8_t>(HotPatchKind::DylibReload): {
      DylibReloadMsg m;
      m.generation = r.u64();
      if (!r.ok()) return fail(HotPatchDecodeError::Truncated);
      if (!hot_patch_detail::read_str_capped(r, m.dylib_path, err)) return fail(err);
      m.build_ms = r.u64();
      if (!r.ok()) return fail(HotPatchDecodeError::Truncated);
      if (!r.at_end()) return fail(HotPatchDecodeError::TrailingBytes);
      out = std::move(m);
      break;
    }
    case static_cast<uint8_t>(HotPatchKind::DevStatus): {
      DevStatusMsg m;
      if (!hot_patch_detail::read_str_capped(r, m.message, err)) return fail(err);
      m.latency_ms = r.u64();
      if (!r.ok()) return fail(HotPatchDecodeError::Truncated);
      if (!r.at_end()) return fail(HotPatchDecodeError::TrailingBytes);
      out = std::move(m);
      break;
    }
    case static_cast<uint8_t>(HotPatchKind::ReloadAck): {
      ReloadAckMsg m;
      m.generation = r.u64();
      if (!r.ok()) return fail(HotPatchDecodeError::Truncated);
      if (!hot_patch_detail::read_bool_strict(r, m.ok, err)) return fail(err);
      if (!hot_patch_detail::read_bool_strict(r, m.applied, err)) return fail(err);
      m.applied_ms = r.u64();
      if (!r.ok()) return fail(HotPatchDecodeError::Truncated);
      if (!hot_patch_detail::read_str_capped(r, m.detail, err)) return fail(err);
      if (!r.at_end()) return fail(HotPatchDecodeError::TrailingBytes);
      out = std::move(m);
      break;
    }
    case static_cast<uint8_t>(HotPatchKind::ClientHello): {
      ClientHelloMsg m;
      if (!hot_patch_detail::read_str_capped(r, m.client_kind, err)) return fail(err);
      if (!hot_patch_detail::read_str_capped(r, m.bundle_hash, err)) return fail(err);
      m.reloaded_generation = r.u64();
      if (!r.ok()) return fail(HotPatchDecodeError::Truncated);
      if (!r.at_end()) return fail(HotPatchDecodeError::TrailingBytes);
      out = std::move(m);
      break;
    }
    default:
      return fail(HotPatchDecodeError::UnknownVariant);
  }
  if (out_err != nullptr) *out_err = HotPatchDecodeError::None;
  return true;
}

}  // namespace nv::host
