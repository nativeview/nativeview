#import "State.h"

#if TARGET_OS_OSX
#import <nv/text_input/apple/mac_input_field.h>
#else
#import "IosInputField.h"
#endif

#include <nv/host/bound_table.hpp>
#include <nv/text_input/nv_text_input_tables.generated.h>
#include <nv/text_input/hints.hpp>

#include <cstdint>
#include <memory>
#include <unordered_map>
#include <utility>

#if TARGET_OS_OSX
@interface NvAppleTextInputDelegate : NSObject <NSTextFieldDelegate>
#else
@interface NvAppleTextInputDelegate : NSObject <UITextFieldDelegate, UITextViewDelegate>
#endif
- (instancetype)initWithState:(std::weak_ptr<nv::text_input::apple::TextInputPluginState>)state
                       nodeId:(uint32_t)nodeId;
- (void)invalidate;
#if !TARGET_OS_OSX
- (void)handleTextFieldChanged:(UITextField *)field;
#endif
@end

@implementation NvAppleTextInputDelegate {
  std::weak_ptr<nv::text_input::apple::TextInputPluginState> _state;
  uint32_t _nodeId;
}

- (instancetype)initWithState:(std::weak_ptr<nv::text_input::apple::TextInputPluginState>)state
                       nodeId:(uint32_t)nodeId {
  if ((self = [super init])) {
    _state = std::move(state);
    _nodeId = nodeId;
  }
  return self;
}

- (void)invalidate {
  _state.reset();
  _nodeId = 0u;
}

- (void)notifyFocus:(BOOL)focused {
  if (const auto st = _state.lock(); st && _nodeId != 0u) st->handle_focus(_nodeId, focused);
}

#if TARGET_OS_OSX

- (void)controlTextDidBeginEditing:(NSNotification *)obj {
  (void)obj;
  [self notifyFocus:YES];
}

- (void)controlTextDidEndEditing:(NSNotification *)obj {
  (void)obj;
  [self notifyFocus:NO];
}

- (void)controlTextDidChange:(NSNotification *)obj {
  if (![obj.object isKindOfClass:[NSTextField class]] || _nodeId == 0u) return;
  const auto st = _state.lock();
  if (!st) return;
  NSTextField *field = (NSTextField *)obj.object;
  id rawEditor = obj.userInfo[@"NSFieldEditor"] ?: field.currentEditor;
  NSTextView *editor = [rawEditor isKindOfClass:[NSTextView class]] ? (NSTextView *)rawEditor : nil;
  BOOL hasMarked = NO;
  NSString *markedText = nil;
  if (editor != nil) {
    const NSRange r = editor.markedRange;
    hasMarked = editor.hasMarkedText || r.length > 0;
    if (hasMarked && r.location != NSNotFound && r.location + r.length <= editor.string.length) {
      markedText = [editor.string substringWithRange:r];
    }
  }
  __weak NSTextField *weakField = field;
  st->handle_edit(_nodeId, field.stringValue ?: @"", hasMarked, markedText, ^(NSString *nextText) {
    if (weakField != nil) nv::text_input::apple::write_text_input_preserving_selection(weakField, nextText);
  });
}

- (BOOL)control:(NSControl *)control textView:(NSTextView *)textView doCommandBySelector:(SEL)commandSelector {
  if (commandSelector != @selector(insertNewline:) || ![control isKindOfClass:[NSTextField class]] || _nodeId == 0u) {
    return NO;
  }
  NSTextField *field = (NSTextField *)control;
  if (!field.usesSingleLineMode || !field.editable || !field.enabled) return NO;
  const auto st = _state.lock();
  if (!st) return NO;
  const BOOL hasMarked = textView != nil && (textView.hasMarkedText || textView.markedRange.length > 0);
  return st->handle_submit(_nodeId, field.stringValue ?: @"", hasMarked);
}

#else

- (BOOL)_shouldAllowEditForInput:(UIView<UITextInput> *)input
                     currentText:(nullable NSString *)currentText
                           range:(NSRange)range
                     replacement:(NSString *)replacement {
  const auto st = _state.lock();
  if (!st || _nodeId == 0u || st->is_read_only_or_disabled(_nodeId)) return NO;
  return nv::text_input::apple::should_allow_text_input_replacement(
      currentText, range, replacement, st->max_length_of(_nodeId), input.markedTextRange != nil);
}

- (BOOL)textFieldShouldBeginEditing:(UITextField *)textField {
  (void)textField;
  const auto st = _state.lock();
  return st && _nodeId != 0u && !st->is_read_only_or_disabled(_nodeId);
}

- (BOOL)textField:(UITextField *)textField
    shouldChangeCharactersInRange:(NSRange)range
                replacementString:(NSString *)string {
  return [self _shouldAllowEditForInput:textField currentText:textField.text range:range replacement:string];
}

- (void)handleTextFieldChanged:(UITextField *)field {
  const auto st = _state.lock();
  if (!st || _nodeId == 0u) return;
  UITextRange *marked = field.markedTextRange;
  NSString *markedText = marked != nil ? [field textInRange:marked] : nil;
  __weak UITextField *weakField = field;
  st->handle_edit(_nodeId, field.text ?: @"", marked != nil, markedText, ^(NSString *nextText) {
    if (weakField != nil) nv::text_input::apple::write_text_input_preserving_selection(weakField, nextText);
  });
}

- (void)textFieldDidBeginEditing:(UITextField *)textField {
  (void)textField;
  [self notifyFocus:YES];
}

- (void)textFieldDidEndEditing:(UITextField *)textField {
  (void)textField;
  [self notifyFocus:NO];
}

- (BOOL)textFieldShouldReturn:(UITextField *)textField {
  const auto st = _state.lock();
  if (!st || _nodeId == 0u) return NO;
  return st->handle_submit(_nodeId, textField.text ?: @"", textField.markedTextRange != nil);
}

- (BOOL)textView:(UITextView *)textView shouldChangeTextInRange:(NSRange)range replacementText:(NSString *)text {
  return [self _shouldAllowEditForInput:textView currentText:textView.text range:range replacement:text];
}

- (void)textViewDidBeginEditing:(UITextView *)textView {
  (void)textView;
  [self notifyFocus:YES];
}

- (void)textViewDidEndEditing:(UITextView *)textView {
  (void)textView;
  [self notifyFocus:NO];
}

- (void)textViewDidChangeSelection:(UITextView *)textView {
  if (textView.markedTextRange != nil || _nodeId == 0u) return;
  if (const auto st = _state.lock(); st && st->is_composing(_nodeId)) [self textViewDidChange:textView];
}

- (void)textViewDidChange:(UITextView *)textView {
  if ([textView isKindOfClass:[NvIosTextView class]]) {
    [(NvIosTextView *)textView updateNvPlaceholderVisibility];
  }
  const auto st = _state.lock();
  if (!st || _nodeId == 0u) return;
  UITextRange *marked = textView.markedTextRange;
  NSString *markedText = marked != nil ? [textView textInRange:marked] : nil;
  __weak UITextView *weakTv = textView;
  st->handle_edit(_nodeId, textView.text ?: @"", marked != nil, markedText, ^(NSString *nextText) {
    UITextView *strongTv = weakTv;
    if (strongTv == nil) return;
    nv::text_input::apple::write_text_input_preserving_selection(strongTv, nextText);
    if ([strongTv isKindOfClass:[NvIosTextView class]]) {
      [(NvIosTextView *)strongTv updateNvPlaceholderVisibility];
    }
  });
}

#endif

@end

namespace nv::text_input::apple {

namespace {

struct EffectiveInputFlags {
  bool secure = false;
  bool multiline = false;
};

EffectiveInputFlags effective_input_flags(const nv::host::RowRef &row) noexcept {
  if (!row.present()) return {};
  const bool raw_secure = row.boolean(NV_TABLE_TEXT_INPUT_SECURE);
  const uint32_t kind = row.bits(NV_TABLE_TEXT_INPUT_INPUT_KIND);
  const bool sec = nv::text_input::is_secure_input(raw_secure, kind);
  const bool multi = row.boolean(NV_TABLE_TEXT_INPUT_MULTILINE) && !sec;
  return {sec, multi};
}

class TextInputViewComponent final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_TEXT_INPUT_KEY; }
  bool needs_view_data() const noexcept override { return true; }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NV_TABLE_TEXT_INPUT_DESC);
  }

  uint8_t subtag(uint32_t node_index) const noexcept override {
    const EffectiveInputFlags eff = effective_input_flags(table_.at(node_index));
#if TARGET_OS_OSX
    return static_cast<uint8_t>((eff.secure ? 1u : 0u) | (eff.multiline ? 2u : 0u));
#else
    return static_cast<uint8_t>(eff.multiline ? 2u : 0u);
#endif
  }

  uint32_t resource_id(uint32_t node_index) const noexcept override {
    const nv::host::RowRef row = table_.at(node_index);
    if (!row.present()) return 0u;
    return effective_input_flags(row).secure ? 0u : row.bits(NV_TABLE_TEXT_INPUT_SPANS);
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    const EffectiveInputFlags eff = effective_input_flags(table_.at(ctx.node_index));
    NvAppleTextInputDelegate *delegate = [[NvAppleTextInputDelegate alloc] initWithState:state_ nodeId:ctx.node_id];
    delegates_[ctx.node_id] = delegate;
#if TARGET_OS_OSX
    NSTextField *field = make_input_field(eff.secure);
    field.delegate = delegate;
    return field;
#else
    UIView *view = nil;
    if (eff.multiline) {
      NvIosTextView *tv = [[NvIosTextView alloc] initWithFrame:CGRectZero textContainer:nil];
      tv.backgroundColor = UIColor.clearColor;
      tv.delegate = delegate;
      view = tv;
    } else {
      NvIosTextField *field = [[NvIosTextField alloc] initWithFrame:CGRectZero];
      field.delegate = delegate;
      [field addTarget:delegate action:@selector(handleTextFieldChanged:) forControlEvents:UIControlEventEditingChanged];
      view = field;
    }
    view.tag = static_cast<NSInteger>(ctx.node_id);
    view.userInteractionEnabled = YES;
    return view;
#endif
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (ctx.scene == nullptr) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) return;

    const EffectiveInputFlags eff = effective_input_flags(row);
    TextInputProps props{};
    props.value = row.str(NV_TABLE_TEXT_INPUT_VALUE, *ctx.scene);
    props.placeholder = row.str(NV_TABLE_TEXT_INPUT_PLACEHOLDER, *ctx.scene);
    props.secure_text_entry = eff.secure;
    props.multiline = eff.multiline;
    props.read_only = row.boolean(NV_TABLE_TEXT_INPUT_READ_ONLY);
    props.disabled = ctx.view_data != nullptr && ctx.view_data->semantics.disabled;
    props.input_kind = static_cast<uint8_t>(row.bits(NV_TABLE_TEXT_INPUT_INPUT_KIND));
    props.input_mode = static_cast<uint8_t>(row.bits(NV_TABLE_TEXT_INPUT_INPUT_MODE));
    if (const auto af = row.opt_bits(NV_TABLE_TEXT_INPUT_AUTOFILL)) props.autofill = static_cast<uint8_t>(*af);
    props.max_length = row.bits(NV_TABLE_TEXT_INPUT_MAX_LENGTH);

    auto &st = state_->nodes[ctx.node_id];
    st.view = view;
    st.host = ctx.host;
    st.read_only = props.read_only;
    st.disabled = props.disabled;
    st.multiline = props.multiline;
    st.max_length = props.max_length;

    NSString *next_val = nv::apple::nsstring_from_utf8_or_empty(props.value);
#if TARGET_OS_OSX
    NSString *shown = [view isKindOfClass:[NSTextField class]] ? (((NSTextField *)view).stringValue ?: @"") : @"";
#else
    NSString *shown = [view isKindOfClass:[UITextField class]] ? (((UITextField *)view).text ?: @"")
                    : [view isKindOfClass:[UITextView class]]  ? (((UITextView *)view).text ?: @"")
                                                               : @"";
#endif
    const uint32_t value_gen = row.bits(NV_TABLE_TEXT_INPUT_VALUE_GEN);
    const BOOL has_marked = is_text_input_composing_ime(view);
    const bool should_write =
        state_->should_apply_app_text(ctx.host, ctx.node_id, next_val, value_gen, shown, has_marked);
    auto live_it = state_->nodes.find(ctx.node_id);
    if (live_it == state_->nodes.end()) return;
    {
      const auto scope = live_it->second.controlled.host_write();
      apply_text_input_props(view, props, should_write);
      if (should_write) live_it->second.spans_cache.invalidate();
    }

    if (ctx.view_data != nullptr) {
      const nv::apple::NodeStyle &style = ctx.view_data->style;
      const uint32_t spans_res = row.bits(NV_TABLE_TEXT_INPUT_SPANS);
      const auto decoded_spans = decode_apple_spans_resource(ctx.resources, spans_res, props.secure_text_entry);
      if (auto spans_it = state_->nodes.find(ctx.node_id); spans_it != state_->nodes.end()) {
        auto &node_st = spans_it->second;
        const bool base_style_changed =
            !node_st.base_style_synced || node_st.last_style.text_rgba != style.text_rgba ||
            node_st.last_style.font_size != style.font_size || node_st.last_style.font_weight != style.font_weight ||
            node_st.last_style.italic != style.italic || node_st.last_style.font_family != style.font_family;
        node_st.secure = props.secure_text_entry;
        node_st.last_style = style;
        node_st.last_spans = decoded_spans;
        node_st.base_style_synced = true;

        // When styled spans are active, `apply_text_input_spans` owns both base and per-span
        // attributes; unconditionally writing `textColor`/`font` on every frame would wipe
        // `attributedStringValue`/`attributedText` while `spans_cache` still matches (#1).
        const bool apply_plain_style = !decoded_spans.has_value() && !node_st.spans_cache.has_spans && base_style_changed;
#if TARGET_OS_OSX
        if (apply_plain_style && [view isKindOfClass:[NSTextField class]]) {
          NSTextField *field = (NSTextField *)view;
          field.textColor = nv::apple::color_from_rgba(style.text_rgba);
          field.font = nv::apple::platform_font(style.font_size, style.font_weight, style.italic, style.font_family);
        }
#else
        view.tag = static_cast<NSInteger>(ctx.node_id);
        view.userInteractionEnabled = YES;
        auto *color = nv::apple::color_from_rgba(style.text_rgba);
        auto *font = nv::apple::platform_font(style.font_size, style.font_weight, style.italic, style.font_family);
        if (apply_plain_style && [view isKindOfClass:[UITextField class]]) {
          UITextField *field = (UITextField *)view;
          field.textColor = color;
          field.font = font;
        } else if ([view isKindOfClass:[UITextView class]]) {
          UITextView *tv = (UITextView *)view;
          if (apply_plain_style) {
            tv.textColor = color;
            tv.font = font;
          }
          if ([tv isKindOfClass:[NvIosTextView class]]) {
            [(NvIosTextView *)tv setNvPlaceholder:nv::apple::nsstring_or_nil_from_utf8(props.placeholder)
                                               font:font
                                              color:color];
          }
        }
#endif
        const auto scope = node_st.controlled.host_write();
        apply_text_input_spans(view, style, decoded_spans ? &*decoded_spans : nullptr, props.secure_text_entry,
                               node_st.spans_cache);
      }
    }
    apply_text_input_accessibility(view, ctx.view_data != nullptr ? &ctx.view_data->semantics : nullptr, props);
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    if (auto it = delegates_.find(node_id); it != delegates_.end()) {
      NvAppleTextInputDelegate *delegate = it->second;
#if TARGET_OS_OSX
      if ([view isKindOfClass:[NSTextField class]]) ((NSTextField *)view).delegate = nil;
#else
      if ([view isKindOfClass:[UITextField class]]) {
        UITextField *field = (UITextField *)view;
        [field removeTarget:delegate action:@selector(handleTextFieldChanged:) forControlEvents:UIControlEventEditingChanged];
        field.delegate = nil;
      } else if ([view isKindOfClass:[UITextView class]]) {
        ((UITextView *)view).delegate = nil;
      }
#endif
      [delegate invalidate];
      delegates_.erase(it);
    }
    state_->clear_node(node_id);
  }

  bool focus_view(NvPlatformView *_Nonnull view) override { return nv::apple::focus_platform_view(view); }

  bool blur_view(NvPlatformView *_Nonnull view) override {
#if TARGET_OS_OSX
    if (!is_view_focused(view)) return false;
    NSWindow *window = view.window;
    if (window == nil) return false;
    return [window makeFirstResponder:nil];
#else
    return [view resignFirstResponder];
#endif
  }

  bool is_view_focused(NvPlatformView *_Nonnull view) const override {
#if TARGET_OS_OSX
    NSResponder *fr = view.window.firstResponder;
    if ([fr isKindOfClass:[NSText class]] && static_cast<id>(((NSText *)fr).delegate) == static_cast<id>(view)) {
      return true;
    }
    return fr == view;
#else
    if ([view isFirstResponder]) return true;
    for (const auto &[_, st] : state_->nodes) {
      if (st.view == view && st.focused) return true;
    }
    return false;
#endif
  }

  void clear() noexcept override {
    for (auto &[_, delegate] : delegates_) [delegate invalidate];
    delegates_.clear();
    state_->nodes.clear();
  }

 private:
  nv::host::BoundTable table_;
  std::shared_ptr<TextInputPluginState> state_ = std::make_shared<TextInputPluginState>();
  std::unordered_map<uint32_t, NvAppleTextInputDelegate *> delegates_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_text_input_view_component() {
  return std::make_shared<TextInputViewComponent>();
}

}  // namespace nv::text_input::apple
