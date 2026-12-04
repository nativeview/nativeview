#pragma once

#import "NveAppleTextInputPlugin.h"

#include <nve/text_input/controlled_text.hpp>

#include <cstdint>
#include <memory>
#include <optional>
#include <string>
#include <unordered_map>

namespace nve::text_input::apple {

struct AppleTextInputNodeState {
  __weak NvePlatformView *_Nullable view = nil;
  __weak NveAppleComponentHost *_Nullable host = nil;
  nve::text_input::ControlledText controlled;
  bool synced = false;
  bool composing = false;
  bool focused = false;
  bool read_only = false;
  bool disabled = false;
  bool multiline = false;
  uint32_t max_length = 0u;
  std::string last_committed;
  std::string pre_comp;
  std::string comp_text;
  std::optional<std::string> pending_app;
  std::optional<uint32_t> pending_value_gen;
};

struct TextInputPluginState : std::enable_shared_from_this<TextInputPluginState> {
  std::unordered_map<uint32_t, AppleTextInputNodeState> nodes;

  bool should_apply_app_text(NveAppleComponentHost *_Nullable host, uint32_t node_id,
                             NSString *_Nonnull value, uint32_t value_gen,
                             NSString *_Nonnull shown, BOOL has_marked);
  void handle_edit(uint32_t node_id, NSString *_Nonnull text, BOOL has_marked,
                   NSString *_Nullable marked_text, void (^_Nullable write_back)(NSString *_Nonnull next_text));
  void handle_focus(uint32_t node_id, BOOL focused);
  BOOL handle_submit(uint32_t node_id, NSString *_Nonnull text, BOOL has_marked);
  void clear_node(uint32_t node_id);

  bool is_composing(uint32_t node_id) const noexcept;
  bool is_read_only_or_disabled(uint32_t node_id) const noexcept;
  uint32_t max_length_of(uint32_t node_id) const noexcept;
};

/// Applies default TextBox/TextArea accessibility role and placeholder fallback label.
void apply_text_input_accessibility(NvePlatformView *_Nullable view, const nve::apple::NodeSemantics *_Nullable sem,
                                    const TextInputProps &props);

}  // namespace nve::text_input::apple
