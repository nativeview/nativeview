// Apple ObjC++ `nv.res.conversation_context` decoding and iOS 18.4+ `UIConversationContext` bridge.
#pragma once

#import <nv/apple/table_plugin.h>
#include <nv/text_input/conversation.hpp>

#include <cstdint>
#include <optional>

namespace nv::text_input::apple {

/// Tracks the last applied `nv.res.conversation_context` on an Apple text input so unchanged
/// frames never re-allocate `UIConversationContext` or spam `inputDelegate`.
struct AppleConversationContextCache {
  bool applied = false;
  bool has_context = false;
  uint64_t content_hash = 0u;

  void reset() noexcept {
    applied = false;
    has_context = false;
    content_hash = 0u;
  }
};

/// Decodes `nv.res.conversation_context` from `resources` (returning `std::nullopt` when absent,
/// invalid, or suppressed on a `secure` / password field).
std::optional<nv::text_input::DecodedConversationContext> decode_apple_conversation_context(
    NvAppleResourceProvider _Nullable resources, uint32_t res_id, bool secure);

/// Applies `decoded` (or clears `conversationContext = nil` when `secure` or `decoded == nullptr`)
/// onto a UIKit `UITextField` / `UITextView` on iOS 18.4+, notifying
/// `inputDelegate conversationContext:didChange:` when the control is first responder.
void apply_text_input_conversation_context(NvPlatformView *_Nullable view,
                                           const nv::text_input::DecodedConversationContext *_Nullable decoded,
                                           bool secure, AppleConversationContextCache &cache);

}  // namespace nv::text_input::apple
