// Zero-JSON C++20 wire decoder and encoder for `nv.res.conversation_context`,
// shared by desktop C++ leaves (GTK4, Qt Widgets/Quick, Windows Win32/D2D, Apple ObjC++).
#pragma once

#include "nv/text_input/nv_text_input_conversation_policy.generated.h"
#include "nv/text_input/nv_text_input_tables.generated.h"

#include <nv/host/xxh64.hpp>

#include <cstddef>
#include <cstdint>
#include <cstring>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace nv::text_input {

inline constexpr size_t kConversationHeaderWords = NV_TEXT_INPUT_CONVERSATION_HEADER_WORDS;
inline constexpr size_t kConversationHashStartWord = NV_TEXT_INPUT_CONVERSATION_HASH_START_WORD;
inline constexpr uint32_t kConversationKnownFlagsMask =
    NV_TEXT_INPUT_CONVERSATION_FLAG_IS_JUNK | NV_TEXT_INPUT_CONVERSATION_FLAG_RESPONSE_HAS_CUSTOM_SIGNATURE;

/// Conversation transport kind (`Message` vs `Mail`).
enum class ConversationKind : uint32_t {
  Message = NV_TEXT_INPUT_CONVERSATION_KIND_MESSAGE,
  Mail = NV_TEXT_INPUT_CONVERSATION_KIND_MAIL,
};

/// One participant `(id, display_name)` from `nv.res.conversation_context`.
struct ConversationParticipant {
  std::string id;
  std::string display_name;

  friend bool operator==(const ConversationParticipant&, const ConversationParticipant&) = default;
};

/// One chronological message/mail entry from `nv.res.conversation_context`.
struct ConversationEntry {
  std::string entry_id;
  std::string sender_id;
  std::string text;
  int64_t sent_at_unix_ms = 0;
  std::optional<std::string> reply_thread_id;
  std::vector<std::string> primary_recipient_ids;

  friend bool operator==(const ConversationEntry&, const ConversationEntry&) = default;
};

/// Decoded, validated `nv.res.conversation_context` flat resource payload.
struct DecodedConversationContext {
  uint64_t content_hash = 0u;
  ConversationKind kind = ConversationKind::Message;
  uint32_t flags = 0u;
  std::string thread_id;
  std::string response_subject;
  std::vector<std::string> self_identifiers;
  std::vector<std::string> primary_recipient_identifiers;
  std::vector<std::string> secondary_recipient_identifiers;
  std::vector<ConversationParticipant> participants;
  std::vector<ConversationEntry> entries;

  [[nodiscard]] constexpr bool is_junk() const noexcept {
    return (flags & NV_TEXT_INPUT_CONVERSATION_FLAG_IS_JUNK) != 0u;
  }

  [[nodiscard]] constexpr bool response_has_custom_signature() const noexcept {
    return (flags & NV_TEXT_INPUT_CONVERSATION_FLAG_RESPONSE_HAS_CUSTOM_SIGNATURE) != 0u;
  }

  friend bool operator==(const DecodedConversationContext&, const DecodedConversationContext&) = default;
};

namespace detail {

[[nodiscard]] inline uint32_t read_u32_le(std::span<const uint8_t> bytes, size_t word_index) noexcept {
  const size_t off = word_index * 4u;
  return static_cast<uint32_t>(bytes[off]) | (static_cast<uint32_t>(bytes[off + 1u]) << 8u) |
         (static_cast<uint32_t>(bytes[off + 2u]) << 16u) | (static_cast<uint32_t>(bytes[off + 3u]) << 24u);
}

[[nodiscard]] inline bool is_valid_utf8(const uint8_t* data, size_t len) noexcept {
  size_t i = 0u;
  while (i < len) {
    const uint8_t c = data[i];
    if (c < 0x80u) {
      i += 1u;
    } else if ((c & 0xE0u) == 0xC0u) {
      if (i + 1u >= len) return false;
      const uint8_t c1 = data[i + 1u];
      if ((c1 & 0xC0u) != 0x80u) return false;
      const uint32_t cp = (static_cast<uint32_t>(c & 0x1Fu) << 6u) | static_cast<uint32_t>(c1 & 0x3Fu);
      if (cp < 0x80u) return false;
      i += 2u;
    } else if ((c & 0xF0u) == 0xE0u) {
      if (i + 2u >= len) return false;
      const uint8_t c1 = data[i + 1u];
      const uint8_t c2 = data[i + 2u];
      if ((c1 & 0xC0u) != 0x80u || (c2 & 0xC0u) != 0x80u) return false;
      const uint32_t cp = (static_cast<uint32_t>(c & 0x0Fu) << 12u) | (static_cast<uint32_t>(c1 & 0x3Fu) << 6u) |
                          static_cast<uint32_t>(c2 & 0x3Fu);
      if (cp < 0x800u || (cp >= 0xD800u && cp <= 0xDFFFu)) return false;
      i += 3u;
    } else if ((c & 0xF8u) == 0xF0u) {
      if (i + 3u >= len) return false;
      const uint8_t c1 = data[i + 1u];
      const uint8_t c2 = data[i + 2u];
      const uint8_t c3 = data[i + 3u];
      if ((c1 & 0xC0u) != 0x80u || (c2 & 0xC0u) != 0x80u || (c3 & 0xC0u) != 0x80u) return false;
      const uint32_t cp = (static_cast<uint32_t>(c & 0x07u) << 18u) | (static_cast<uint32_t>(c1 & 0x3Fu) << 12u) |
                          (static_cast<uint32_t>(c2 & 0x3Fu) << 6u) | static_cast<uint32_t>(c3 & 0x3Fu);
      if (cp < 0x10000u || cp > 0x10FFFFu) return false;
      i += 4u;
    } else {
      return false;
    }
  }
  return true;
}

[[nodiscard]] inline bool read_str_words(std::span<const uint8_t> bytes, size_t total_words, size_t& pos,
                                         size_t max_bytes, std::string& out) {
  if (pos >= total_words) return false;
  const uint32_t byte_len_u32 = read_u32_le(bytes, pos);
  if (byte_len_u32 > max_bytes) return false;
  const size_t byte_len = static_cast<size_t>(byte_len_u32);
  const size_t padded_words = (byte_len + 3u) / 4u;
  if (1u + padded_words > total_words - pos) return false;
  const size_t data_off = (pos + 1u) * 4u;
  const size_t padded_bytes = padded_words * 4u;
  for (size_t pad = byte_len; pad < padded_bytes; ++pad) {
    if (bytes[data_off + pad] != 0u) return false;
  }
  if (!is_valid_utf8(bytes.data() + data_off, byte_len)) return false;
  out.assign(reinterpret_cast<const char*>(bytes.data() + data_off), byte_len);
  pos += 1u + padded_words;
  return true;
}

inline bool append_str_words(std::vector<uint32_t>& words, std::string_view text, size_t max_bytes) {
  if (text.size() > max_bytes) return false;
  words.push_back(static_cast<uint32_t>(text.size()));
  const size_t padded_words = (text.size() + 3u) / 4u;
  const size_t base = words.size();
  words.resize(base + padded_words, 0u);
  if (!text.empty()) {
    std::memcpy(words.data() + base, text.data(), text.size());
  }
  return true;
}

}  // namespace detail

/// Validates and decodes raw little-endian bytes of an `nv.res.conversation_context` flat resource.
[[nodiscard]] inline std::optional<DecodedConversationContext> decode_conversation_context(
    std::span<const uint8_t> bytes) {
  if (bytes.size() < kConversationHeaderWords * 4u || (bytes.size() % 4u) != 0u) return std::nullopt;
  const size_t total_words = bytes.size() / 4u;
  if (total_words > NV_MAX_TEXT_INPUT_CONVERSATION_WORDS) return std::nullopt;

  const uint32_t hash_lo = detail::read_u32_le(bytes, 0u);
  const uint32_t hash_hi = detail::read_u32_le(bytes, 1u);
  const uint64_t stored_hash = static_cast<uint64_t>(hash_lo) | (static_cast<uint64_t>(hash_hi) << 32u);
  const uint32_t kind_raw = detail::read_u32_le(bytes, 2u);
  const uint32_t flags = detail::read_u32_le(bytes, 3u);
  if (kind_raw != NV_TEXT_INPUT_CONVERSATION_KIND_MESSAGE && kind_raw != NV_TEXT_INPUT_CONVERSATION_KIND_MAIL) {
    return std::nullopt;
  }
  if ((flags & ~kConversationKnownFlagsMask) != 0u) return std::nullopt;

  const uint32_t self_count = detail::read_u32_le(bytes, 4u);
  const uint32_t primary_count = detail::read_u32_le(bytes, 5u);
  const uint32_t secondary_count = detail::read_u32_le(bytes, 6u);
  const uint32_t participant_count = detail::read_u32_le(bytes, 7u);
  const uint32_t entry_count = detail::read_u32_le(bytes, 8u);
  if (self_count > NV_MAX_TEXT_INPUT_CONVERSATION_IDS || primary_count > NV_MAX_TEXT_INPUT_CONVERSATION_IDS ||
      secondary_count > NV_MAX_TEXT_INPUT_CONVERSATION_IDS ||
      participant_count > NV_MAX_TEXT_INPUT_CONVERSATION_PARTICIPANTS ||
      entry_count > NV_MAX_TEXT_INPUT_CONVERSATION_ENTRIES) {
    return std::nullopt;
  }

  const size_t hash_byte_off = kConversationHashStartWord * 4u;
  const uint64_t computed_hash =
      host::xxh64(bytes.subspan(hash_byte_off), NV_TABLE_TEXT_INPUT_CONVERSATION_CONTEXT_RESOURCE_KIND);
  if (stored_hash != computed_hash) return std::nullopt;

  DecodedConversationContext out;
  out.content_hash = stored_hash;
  out.kind = static_cast<ConversationKind>(kind_raw);
  out.flags = flags;

  size_t pos = kConversationHeaderWords;
  if (!detail::read_str_words(bytes, total_words, pos, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES, out.thread_id) ||
      !detail::read_str_words(bytes, total_words, pos, NV_MAX_TEXT_INPUT_CONVERSATION_TEXT_BYTES,
                              out.response_subject)) {
    return std::nullopt;
  }

  out.self_identifiers.resize(self_count);
  for (uint32_t i = 0u; i < self_count; ++i) {
    if (!detail::read_str_words(bytes, total_words, pos, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES,
                                out.self_identifiers[i])) {
      return std::nullopt;
    }
  }
  out.primary_recipient_identifiers.resize(primary_count);
  for (uint32_t i = 0u; i < primary_count; ++i) {
    if (!detail::read_str_words(bytes, total_words, pos, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES,
                                out.primary_recipient_identifiers[i])) {
      return std::nullopt;
    }
  }
  out.secondary_recipient_identifiers.resize(secondary_count);
  for (uint32_t i = 0u; i < secondary_count; ++i) {
    if (!detail::read_str_words(bytes, total_words, pos, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES,
                                out.secondary_recipient_identifiers[i])) {
      return std::nullopt;
    }
  }
  out.participants.resize(participant_count);
  for (uint32_t i = 0u; i < participant_count; ++i) {
    if (!detail::read_str_words(bytes, total_words, pos, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES,
                                out.participants[i].id) ||
        !detail::read_str_words(bytes, total_words, pos, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES,
                                out.participants[i].display_name)) {
      return std::nullopt;
    }
  }
  out.entries.resize(entry_count);
  for (uint32_t i = 0u; i < entry_count; ++i) {
    if (3u > total_words - pos) return std::nullopt;
    const uint64_t ts_lo = detail::read_u32_le(bytes, pos);
    const uint64_t ts_hi = detail::read_u32_le(bytes, pos + 1u);
    const uint32_t rc = detail::read_u32_le(bytes, pos + 2u);
    if (rc > NV_MAX_TEXT_INPUT_CONVERSATION_IDS) return std::nullopt;
    pos += 3u;
    auto& e = out.entries[i];
    e.sent_at_unix_ms = static_cast<int64_t>(ts_lo | (ts_hi << 32u));
    std::string reply_raw;
    if (!detail::read_str_words(bytes, total_words, pos, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES, e.entry_id) ||
        !detail::read_str_words(bytes, total_words, pos, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES, e.sender_id) ||
        !detail::read_str_words(bytes, total_words, pos, NV_MAX_TEXT_INPUT_CONVERSATION_TEXT_BYTES, e.text) ||
        !detail::read_str_words(bytes, total_words, pos, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES, reply_raw)) {
      return std::nullopt;
    }
    if (!reply_raw.empty()) e.reply_thread_id = std::move(reply_raw);
    e.primary_recipient_ids.resize(rc);
    for (uint32_t r = 0u; r < rc; ++r) {
      if (!detail::read_str_words(bytes, total_words, pos, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES,
                                  e.primary_recipient_ids[r])) {
        return std::nullopt;
      }
    }
  }
  if (pos != total_words) return std::nullopt;
  return out;
}

/// Encodes a `DecodedConversationContext` into canonical little-endian `nv.res.conversation_context`
/// wire bytes with verified `xxh64_words` header digest. Returns empty vector on limit overflow.
[[nodiscard]] inline std::vector<uint8_t> encode_conversation_context(const DecodedConversationContext& ctx) {
  if (ctx.self_identifiers.size() > NV_MAX_TEXT_INPUT_CONVERSATION_IDS ||
      ctx.primary_recipient_identifiers.size() > NV_MAX_TEXT_INPUT_CONVERSATION_IDS ||
      ctx.secondary_recipient_identifiers.size() > NV_MAX_TEXT_INPUT_CONVERSATION_IDS ||
      ctx.participants.size() > NV_MAX_TEXT_INPUT_CONVERSATION_PARTICIPANTS ||
      ctx.entries.size() > NV_MAX_TEXT_INPUT_CONVERSATION_ENTRIES ||
      (ctx.flags & ~kConversationKnownFlagsMask) != 0u) {
    return {};
  }
  std::vector<uint32_t> words;
  words.reserve(kConversationHeaderWords + 32u);
  words.push_back(0u);
  words.push_back(0u);
  words.push_back(static_cast<uint32_t>(ctx.kind));
  words.push_back(ctx.flags);
  words.push_back(static_cast<uint32_t>(ctx.self_identifiers.size()));
  words.push_back(static_cast<uint32_t>(ctx.primary_recipient_identifiers.size()));
  words.push_back(static_cast<uint32_t>(ctx.secondary_recipient_identifiers.size()));
  words.push_back(static_cast<uint32_t>(ctx.participants.size()));
  words.push_back(static_cast<uint32_t>(ctx.entries.size()));

  if (!detail::append_str_words(words, ctx.thread_id, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES) ||
      !detail::append_str_words(words, ctx.response_subject, NV_MAX_TEXT_INPUT_CONVERSATION_TEXT_BYTES)) {
    return {};
  }
  for (const auto& s : ctx.self_identifiers) {
    if (!detail::append_str_words(words, s, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES)) return {};
  }
  for (const auto& s : ctx.primary_recipient_identifiers) {
    if (!detail::append_str_words(words, s, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES)) return {};
  }
  for (const auto& s : ctx.secondary_recipient_identifiers) {
    if (!detail::append_str_words(words, s, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES)) return {};
  }
  for (const auto& p : ctx.participants) {
    if (!detail::append_str_words(words, p.id, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES) ||
        !detail::append_str_words(words, p.display_name, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES)) {
      return {};
    }
  }
  for (const auto& e : ctx.entries) {
    if (e.primary_recipient_ids.size() > NV_MAX_TEXT_INPUT_CONVERSATION_IDS) return {};
    const uint64_t ts = static_cast<uint64_t>(e.sent_at_unix_ms);
    words.push_back(static_cast<uint32_t>(ts & 0xFFFFFFFFu));
    words.push_back(static_cast<uint32_t>(ts >> 32u));
    words.push_back(static_cast<uint32_t>(e.primary_recipient_ids.size()));
    const std::string_view reply = e.reply_thread_id ? std::string_view(*e.reply_thread_id) : std::string_view{};
    if (!detail::append_str_words(words, e.entry_id, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES) ||
        !detail::append_str_words(words, e.sender_id, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES) ||
        !detail::append_str_words(words, e.text, NV_MAX_TEXT_INPUT_CONVERSATION_TEXT_BYTES) ||
        !detail::append_str_words(words, reply, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES)) {
      return {};
    }
    for (const auto& r : e.primary_recipient_ids) {
      if (!detail::append_str_words(words, r, NV_MAX_TEXT_INPUT_CONVERSATION_ID_BYTES)) return {};
    }
    if (words.size() > NV_MAX_TEXT_INPUT_CONVERSATION_WORDS) return {};
  }
  if (words.size() > NV_MAX_TEXT_INPUT_CONVERSATION_WORDS) return {};

  std::vector<uint8_t> bytes(words.size() * 4u);
  for (size_t i = 0u; i < words.size(); ++i) {
    const uint32_t w = words[i];
    bytes[i * 4u + 0u] = static_cast<uint8_t>(w & 0xFFu);
    bytes[i * 4u + 1u] = static_cast<uint8_t>((w >> 8u) & 0xFFu);
    bytes[i * 4u + 2u] = static_cast<uint8_t>((w >> 16u) & 0xFFu);
    bytes[i * 4u + 3u] = static_cast<uint8_t>((w >> 24u) & 0xFFu);
  }
  const uint64_t digest = host::xxh64(std::span<const uint8_t>(bytes).subspan(kConversationHashStartWord * 4u),
                                      NV_TABLE_TEXT_INPUT_CONVERSATION_CONTEXT_RESOURCE_KIND);
  const uint32_t lo = static_cast<uint32_t>(digest & 0xFFFFFFFFu);
  const uint32_t hi = static_cast<uint32_t>(digest >> 32u);
  bytes[0u] = static_cast<uint8_t>(lo & 0xFFu);
  bytes[1u] = static_cast<uint8_t>((lo >> 8u) & 0xFFu);
  bytes[2u] = static_cast<uint8_t>((lo >> 16u) & 0xFFu);
  bytes[3u] = static_cast<uint8_t>((lo >> 24u) & 0xFFu);
  bytes[4u] = static_cast<uint8_t>(hi & 0xFFu);
  bytes[5u] = static_cast<uint8_t>((hi >> 8u) & 0xFFu);
  bytes[6u] = static_cast<uint8_t>((hi >> 16u) & 0xFFu);
  bytes[7u] = static_cast<uint8_t>((hi >> 24u) & 0xFFu);
  return bytes;
}

}  // namespace nv::text_input
