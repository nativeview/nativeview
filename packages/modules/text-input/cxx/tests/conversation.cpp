// Unit tests for C++20 `nv.res.conversation_context` decoding, encoding, and password suppression.
#include <nv/text_input/conversation.hpp>
#include <nv/text_input/state.hpp>

#include <cassert>
#include <cstdint>
#include <vector>

void test_text_input_conversation_suite() {
  using namespace nv::text_input;

  static_assert(kTextInputConversationContextKind == nv::host::Key64::of("nv.res.conversation_context"));

  DecodedConversationContext mail;
  mail.kind = ConversationKind::Mail;
  mail.flags = NV_TEXT_INPUT_CONVERSATION_FLAG_RESPONSE_HAS_CUSTOM_SIGNATURE;
  mail.thread_id = "mail-42";
  mail.response_subject = "Re: Roadmap";
  mail.self_identifiers = {"me@example.com"};
  mail.primary_recipient_identifiers = {"sam@example.com"};
  mail.secondary_recipient_identifiers = {"cc@example.com"};
  mail.participants = {{"me@example.com", "Alex Rivera"}, {"sam@example.com", "Samira 日本語"}};
  mail.entries.push_back(ConversationEntry{
      .entry_id = "e-1",
      .sender_id = "sam@example.com",
      .text = "Sounds great! 🌅",
      .sent_at_unix_ms = 1744000123456LL,
      .reply_thread_id = std::string("sub-1"),
      .primary_recipient_ids = {"me@example.com"},
  });

  const std::vector<uint8_t> wire = encode_conversation_context(mail);
  assert(!wire.empty());
  const auto decoded = decode_conversation_context(wire);
  assert(decoded.has_value());
  assert(decoded->content_hash != 0u);
  assert(decoded->kind == ConversationKind::Mail);
  assert(!decoded->is_junk());
  assert(decoded->response_has_custom_signature());
  assert(decoded->thread_id == "mail-42");
  assert(decoded->response_subject == "Re: Roadmap");
  assert(decoded->self_identifiers == mail.self_identifiers);
  assert(decoded->primary_recipient_identifiers == mail.primary_recipient_identifiers);
  assert(decoded->secondary_recipient_identifiers == mail.secondary_recipient_identifiers);
  assert(decoded->participants == mail.participants);
  assert(decoded->entries == mail.entries);

  // Tampered hash is rejected.
  std::vector<uint8_t> bad_hash = wire;
  bad_hash[0u] ^= 0x01u;
  assert(!decode_conversation_context(bad_hash).has_value());

  // Truncated payload is rejected.
  assert(!decode_conversation_context(std::span<const uint8_t>(wire).subspan(0u, wire.size() - 4u)).has_value());

  // Password suppression in resolve_conversation_context.
  struct DummyLookup {
    static std::span<const uint8_t> get(void* ctx, uint32_t res_id, nv::host::Key64 kind) noexcept {
      if (res_id == 7u && kind == kTextInputConversationContextKind) {
        const auto* v = static_cast<const std::vector<uint8_t>*>(ctx);
        return *v;
      }
      return {};
    }
  };
  nv::host::ResourceLookup lookup{&DummyLookup::get, const_cast<std::vector<uint8_t>*>(&wire)};

  TextInputSnapshot snap{};
  snap.conversation_context_res = 7u;
  assert(resolve_conversation_context(snap, lookup).has_value());

  snap.secure = true;
  assert(!resolve_conversation_context(snap, lookup).has_value());

  snap.secure = false;
  snap.input_kind = NV_INPUT_KIND_PASSWORD;
  assert(!resolve_conversation_context(snap, lookup).has_value());
}
