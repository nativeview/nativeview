#import "ConversationContext.h"

#include <nv/text_input/nv_text_input_tables.generated.h>

#include <span>

namespace nv::text_input::apple {

std::optional<nv::text_input::DecodedConversationContext> decode_apple_conversation_context(
    NvAppleResourceProvider resources, uint32_t res_id, bool secure) {
  if (secure || res_id == 0u || resources == nil) return std::nullopt;
  NSData *data = resources(res_id, NV_TABLE_TEXT_INPUT_CONVERSATION_CONTEXT_RESOURCE_KIND);
  if (data == nil || data.length == 0u || data.bytes == nullptr) return std::nullopt;
  const std::span<const uint8_t> bytes{static_cast<const uint8_t *>(data.bytes), static_cast<size_t>(data.length)};
  return nv::text_input::decode_conversation_context(bytes);
}

#if !TARGET_OS_OSX && !TARGET_OS_TV && !TARGET_OS_WATCH && !TARGET_OS_VISION && !TARGET_OS_MACCATALYST && \
    defined(__IPHONE_18_4)
namespace {

API_AVAILABLE(ios(18.4))
UIConversationContext *_Nonnull build_uikit_conversation_context(
    const nv::text_input::DecodedConversationContext &decoded) {
  UIConversationContext *context = nil;
  if (decoded.kind == nv::text_input::ConversationKind::Mail) {
    UIMailConversationContext *mail = [[UIMailConversationContext alloc] init];
    mail.responseSubject = nv::apple::nsstring_from_utf8_or_empty(decoded.response_subject);
    mail.responseHasCustomSignature = decoded.response_has_custom_signature() ? YES : NO;
    NSMutableSet<NSString *> *secondary =
        [NSMutableSet setWithCapacity:decoded.secondary_recipient_identifiers.size()];
    for (const auto &rid : decoded.secondary_recipient_identifiers) {
      [secondary addObject:nv::apple::nsstring_from_utf8_or_empty(rid)];
    }
    mail.responseSecondaryRecipientIdentifiers = secondary;
    context = mail;
  } else {
    UIMessageConversationContext *msg = [[UIMessageConversationContext alloc] init];
    msg.isJunk = decoded.is_junk() ? YES : NO;
    context = msg;
  }

  context.threadIdentifier = nv::apple::nsstring_from_utf8_or_empty(decoded.thread_id);

  NSMutableSet<NSString *> *selfIds = [NSMutableSet setWithCapacity:decoded.self_identifiers.size()];
  for (const auto &sid : decoded.self_identifiers) {
    [selfIds addObject:nv::apple::nsstring_from_utf8_or_empty(sid)];
  }
  context.selfIdentifiers = selfIds;

  NSMutableSet<NSString *> *primaryIds =
      [NSMutableSet setWithCapacity:decoded.primary_recipient_identifiers.size()];
  for (const auto &pid : decoded.primary_recipient_identifiers) {
    [primaryIds addObject:nv::apple::nsstring_from_utf8_or_empty(pid)];
  }
  context.responsePrimaryRecipientIdentifiers = primaryIds;

  NSPersonNameComponentsFormatter *formatter = [[NSPersonNameComponentsFormatter alloc] init];
  NSMutableDictionary<NSString *, NSPersonNameComponents *> *participants =
      [NSMutableDictionary dictionaryWithCapacity:decoded.participants.size()];
  for (const auto &p : decoded.participants) {
    NSString *key = nv::apple::nsstring_from_utf8_or_empty(p.id);
    NSString *display = nv::apple::nsstring_from_utf8_or_empty(p.display_name);
    NSPersonNameComponents *comps = [formatter personNameComponentsFromString:display];
    if (comps == nil) {
      comps = [[NSPersonNameComponents alloc] init];
      comps.givenName = display;
    }
    participants[key] = comps;
  }
  context.participantNameByIdentifier = participants;

  NSMutableArray<UIConversationEntry *> *entries = [NSMutableArray arrayWithCapacity:decoded.entries.size()];
  for (const auto &e : decoded.entries) {
    UIConversationEntry *entry = [[UIConversationEntry alloc] init];
    entry.entryIdentifier = nv::apple::nsstring_from_utf8_or_empty(e.entry_id);
    entry.senderIdentifier = nv::apple::nsstring_from_utf8_or_empty(e.sender_id);
    entry.text = nv::apple::nsstring_from_utf8_or_empty(e.text);
    entry.sentDate = (e.sent_at_unix_ms > 0)
                         ? [NSDate dateWithTimeIntervalSince1970:static_cast<NSTimeInterval>(e.sent_at_unix_ms) / 1000.0]
                         : [NSDate date];
    entry.replyThreadIdentifier =
        e.reply_thread_id.has_value() ? nv::apple::nsstring_from_utf8_or_empty(*e.reply_thread_id) : nil;
    NSMutableSet<NSString *> *recips = [NSMutableSet setWithCapacity:e.primary_recipient_ids.size()];
    for (const auto &rid : e.primary_recipient_ids) {
      [recips addObject:nv::apple::nsstring_from_utf8_or_empty(rid)];
    }
    entry.primaryRecipientIdentifiers = recips;
    [entries addObject:entry];
  }
  context.entries = entries;
  return context;
}

}  // namespace
#endif

void apply_text_input_conversation_context(NvPlatformView *_Nullable view,
                                           const nv::text_input::DecodedConversationContext *_Nullable decoded,
                                           bool secure, AppleConversationContextCache &cache) {
  const bool next_has = (!secure && decoded != nullptr);
  const uint64_t next_hash = next_has ? decoded->content_hash : 0u;
  if (cache.applied && cache.has_context == next_has && cache.content_hash == next_hash) {
    return;
  }
  cache.applied = true;
  cache.has_context = next_has;
  cache.content_hash = next_hash;

#if !TARGET_OS_OSX && !TARGET_OS_TV && !TARGET_OS_WATCH && !TARGET_OS_VISION && !TARGET_OS_MACCATALYST && \
    defined(__IPHONE_18_4)
  if (view == nil) return;
  if (@available(iOS 18.4, *)) {
    UIConversationContext *ui_ctx = next_has ? build_uikit_conversation_context(*decoded) : nil;
    if ([view isKindOfClass:[UITextField class]]) {
      UITextField *field = (UITextField *)view;
      field.conversationContext = ui_ctx;
      if (field.isFirstResponder) {
        [field.inputDelegate conversationContext:ui_ctx didChange:field];
      }
    } else if ([view isKindOfClass:[UITextView class]]) {
      UITextView *tv = (UITextView *)view;
      tv.conversationContext = ui_ctx;
      if (tv.isFirstResponder) {
        [tv.inputDelegate conversationContext:ui_ctx didChange:tv];
      }
    }
  }
#else
  (void)view;
#endif
}

}  // namespace nv::text_input::apple
