#import "Delegate.h"

#include <nv/host/bound_table.hpp>
#include <nv/text_input/nv_text_input_tables.generated.h>
#include <nv/text_input/hints.hpp>

#include <cstdint>
#include <memory>
#include <unordered_map>
#include <utility>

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
    props.selection_start = row.bits(NV_TABLE_TEXT_INPUT_SELECTION_START);
    props.selection_end = row.bits(NV_TABLE_TEXT_INPUT_SELECTION_END);
    props.selection_gen = row.bits(NV_TABLE_TEXT_INPUT_SELECTION_GEN);
    props.placeholder_color_rgba = row.opt_u32(NV_TABLE_TEXT_INPUT_PLACEHOLDER_COLOR);

    auto &st = state_->nodes[ctx.node_id];
    st.view = view;
    st.host = ctx.host;
    st.read_only = props.read_only;
    st.disabled = props.disabled;
    st.multiline = eff.multiline;
    st.blur_on_submit = row.boolean(NV_TABLE_TEXT_INPUT_BLUR_ON_SUBMIT);
    st.max_length = props.max_length;
    st.listens_selection_change =
        (row.events(NV_TABLE_TEXT_INPUT_EVENTS_WORD) & NV_TEXT_INPUT_EVENT_SET_SELECTION_CHANGE) != 0u;
    const bool wants_rect =
        (row.events(NV_TABLE_TEXT_INPUT_EVENTS_WORD) & NV_TEXT_INPUT_EVENT_SET_SELECTION_RECT) != 0u;
    if (!wants_rect && st.listens_selection_rect) st.selection_rect.on_unsubscribed();
    st.listens_selection_rect = wants_rect;
#if !TARGET_OS_OSX
    if ([view isKindOfClass:[NvIosTextField class]]) ((NvIosTextField *)view).nvKeyHost = ctx.host;
    else if ([view isKindOfClass:[NvIosTextView class]]) ((NvIosTextView *)view).nvKeyHost = ctx.host;
#endif

    NSString *next_val = nv::apple::nsstring_from_utf8_or_empty(props.value);
    NSString *shown = read_text_input_value(view);
    const uint32_t value_gen = row.bits(NV_TABLE_TEXT_INPUT_VALUE_GEN);
    const BOOL has_marked = is_text_input_composing_ime(view);
    std::optional<nv::text_input::TextSelection> live_sel;
    if (!has_marked && st.composing) {
      const std::string shown_utf8 = shown.UTF8String ?: "";
      live_sel = read_text_input_selection(view, shown_utf8);
    }
    const bool should_write =
        state_->should_apply_app_text(ctx.host, ctx.node_id, next_val, value_gen, shown, has_marked, live_sel);
    auto live_it = state_->nodes.find(ctx.node_id);
    if (live_it == state_->nodes.end()) return;
    {
      const auto scope = live_it->second.controlled.host_write();
      apply_text_input_props(view, props, should_write);
    }
    if (should_write) live_it->second.record_host_write();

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
        const bool incoming_has_spans = decoded_spans.has_value() && !decoded_spans->spans.empty();
        const uint64_t incoming_spans_hash = incoming_has_spans ? decoded_spans->content_hash : 0u;
        const bool spans_changed = node_st.spans_cache.has_spans != incoming_has_spans ||
                                   node_st.spans_cache.spans_hash != incoming_spans_hash ||
                                   node_st.secure != props.secure_text_entry;
        if (base_style_changed || spans_changed) ++node_st.style_rev;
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
            UIColor *phColor = props.placeholder_color_rgba.has_value()
                                   ? nv::apple::color_from_rgba(*props.placeholder_color_rgba)
                                   : [color colorWithAlphaComponent:0.45];
            [(NvIosTextView *)tv setNvPlaceholder:nv::apple::nsstring_or_nil_from_utf8(props.placeholder)
                                               font:font
                                              color:phColor];
          }
        }
#endif
        const auto scope = node_st.controlled.host_write();
        apply_text_input_spans(view, style, decoded_spans ? &*decoded_spans : nullptr, props.secure_text_entry,
                               node_st.spans_cache);
      }
    }
    state_->sync_selection(ctx.node_id, view, props.selection_start, props.selection_end, props.selection_gen,
                           is_text_input_composing_ime(view));
    const uint32_t conv_res = row.bits(NV_TABLE_TEXT_INPUT_CONVERSATION_CONTEXT);
    const auto decoded_conv = decode_apple_conversation_context(ctx.resources, conv_res, props.secure_text_entry);
    if (auto conv_it = state_->nodes.find(ctx.node_id); conv_it != state_->nodes.end()) {
      apply_text_input_conversation_context(view, decoded_conv ? &*decoded_conv : nullptr, props.secure_text_entry,
                                            conv_it->second.conversation_cache);
    }
    apply_text_input_accessibility(view, ctx.view_data != nullptr ? &ctx.view_data->semantics : nullptr, props);
#if TARGET_OS_OSX
    // The field editor may already be attached (focused before this node's first update).
    if (auto it = delegates_.find(ctx.node_id); it != delegates_.end() && [view isKindOfClass:[NSTextField class]]) {
      [it->second nvInputFieldDidAttachEditor:(NSTextField *)view];
    }
#endif
    if (auto rect_it = state_->nodes.find(ctx.node_id); rect_it != state_->nodes.end()) {
      if (!rect_it->second.listens_selection_rect) rect_it->second.rect_input_cache.valid = false;
      const uint32_t qgen_in = row.bits(NV_TABLE_TEXT_INPUT_RECT_QUERY_GEN);
      rect_it->second.current_rect_query_gen = qgen_in;
      const bool run_query = rect_it->second.selection_rect.has_pending_query(qgen_in);
      const bool run_live = rect_it->second.listens_selection_rect && is_view_focused(view);
      if (run_query || run_live) {
        const uint32_t node_id = ctx.node_id, qstart = row.bits(NV_TABLE_TEXT_INPUT_RECT_QUERY_START);
        const uint32_t qend = row.bits(NV_TABLE_TEXT_INPUT_RECT_QUERY_END), qgen = qgen_in;
        std::weak_ptr<TextInputPluginState> weak_state = state_;
        dispatch_async(dispatch_get_main_queue(), ^{
          if (const auto st_live = weak_state.lock()) {
            if (run_query) st_live->emit_selection_rect(node_id, qstart, qend, qgen);
            if (run_live) st_live->emit_selection_rect(node_id, nv::text_input::kRectQueryLive, nv::text_input::kRectQueryLive, 0u);
          }
        });
      }
    }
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
