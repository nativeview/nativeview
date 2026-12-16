#pragma once

#import <nv/text_input/apple/plugin.h>
#import "ConversationContext.h"
#import "Spans.h"

#include <nv/text_input/controlled.hpp>

#include <cstdint>
#include <memory>
#include <optional>
#include <string>
#include <unordered_map>

namespace nv::text_input::apple {

struct AppleTextInputNodeState {
  __weak NvPlatformView *_Nullable view = nil;
  __weak NvAppleComponentHost *_Nullable host = nil;
  nv::text_input::ControlledText controlled;
  bool synced = false;
  bool composing = false;
  bool focused = false;
  bool read_only = false;
  bool disabled = false;
  bool multiline = false;
  bool secure = false;
  bool base_style_synced = false;
  bool listens_selection_change = false;
  /// A synchronous `Change` dispatch is in flight: controlled `selection_gen` updates published
  /// during it wait (as `pending_selection`) until the verdict text is final.
  bool awaiting_verdict = false;
  uint32_t max_length = 0u;
  uint32_t last_selection_gen = 0u;
  std::string last_committed;
  std::string pre_comp;
  std::string comp_text;
  std::optional<std::string> pending_app;
  std::optional<uint32_t> pending_value_gen;
  std::optional<nv::text_input::TextSelection> last_selection;
  std::optional<nv::text_input::TextSelection> pending_selection;
  std::optional<uint32_t> pending_selection_gen;
  nv::apple::NodeStyle last_style{};
  std::optional<nv::text_input::DecodedTextInputSpans> last_spans;
  AppleSpansCacheKey spans_cache;
  AppleConversationContextCache conversation_cache;
};

struct TextInputPluginState : std::enable_shared_from_this<TextInputPluginState> {
  std::unordered_map<uint32_t, AppleTextInputNodeState> nodes;

  bool should_apply_app_text(NvAppleComponentHost *_Nullable host, uint32_t node_id,
                             NSString *_Nonnull value, uint32_t value_gen,
                             NSString *_Nonnull shown, BOOL has_marked,
                             std::optional<nv::text_input::TextSelection> live_selection = std::nullopt);
  void sync_selection(uint32_t node_id, NvPlatformView *_Nullable view, uint32_t sel_start,
                      uint32_t sel_end, uint32_t sel_gen, BOOL has_marked);
  void apply_pending_selection_if_needed(uint32_t node_id, NvPlatformView *_Nullable view, BOOL has_marked);
  /// Re-reads the native caret after a host text write as the echo baseline (`last_selection`),
  /// so a later user move back to the pre-write offset is not swallowed as an echo.
  void record_selection_baseline(uint32_t node_id, NvPlatformView *_Nullable view);
  /// The field editor attached (focus by click, Tab, `makeFirstResponder:`, read-only selection):
  /// emits focus, applies a deferred controlled selection, else reports the live selection.
  void handle_editor_attached(uint32_t node_id, NvPlatformView *_Nullable view);
  void handle_selection_change(uint32_t node_id, std::optional<nv::text_input::TextSelection> selection,
                               BOOL has_marked);
  void handle_edit(uint32_t node_id, NSString *_Nonnull text, BOOL has_marked,
                   NSString *_Nullable marked_text, std::optional<nv::text_input::TextSelection> selection,
                   void (^_Nullable write_back)(NSString *_Nonnull next_text));
  void handle_focus(uint32_t node_id, BOOL focused);
  BOOL handle_submit(uint32_t node_id, NSString *_Nonnull text, BOOL has_marked,
                     std::optional<nv::text_input::TextSelection> selection = std::nullopt);
  void reapply_spans(uint32_t node_id, bool force = false);
  void clear_node(uint32_t node_id);

  bool is_composing(uint32_t node_id) const noexcept;
  bool is_read_only_or_disabled(uint32_t node_id) const noexcept;
  uint32_t max_length_of(uint32_t node_id) const noexcept;
};

/// Applies default TextBox/TextArea accessibility role and placeholder fallback label.
void apply_text_input_accessibility(NvPlatformView *_Nullable view, const nv::apple::NodeSemantics *_Nullable sem,
                                    const TextInputProps &props);

}  // namespace nv::text_input::apple
