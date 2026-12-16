#import "Internal.h"

#import <nv/apple/component_view_base.h>
#import <nv/apple/node_press.h>

#include <nv/button/nv_button_policy.generated.h>
#include <nv/button/nv_button_tables.generated.h>
#include <nv/host/bound_table.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <cstdint>
#include <limits>
#include <memory>
#include <unordered_map>

@interface NvAppleButtonTarget : NSObject
@property (nonatomic, weak, nullable) NvAppleComponentHost *host;
@property (nonatomic, assign) uint32_t nodeId;
@property (nonatomic, assign) BOOL pressEnabled;

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId;
- (void)invalidate;
#if TARGET_OS_OSX
- (void)handleButtonAction:(id)sender;
- (void)handleContainerClick:(NvAppleNodePressRecognizer *)recognizer;
#else
- (void)handleButtonAction:(UIButton *)sender;
- (void)handleContainerTap:(NvAppleNodePressRecognizer *)recognizer;
#endif
@end

@implementation NvAppleButtonTarget

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId {
  if ((self = [super init])) {
    _host = host;
    _nodeId = nodeId;
    _pressEnabled = YES;
  }
  return self;
}

- (void)invalidate {
  _host = nil;
  _nodeId = 0u;
  _pressEnabled = NO;
}

#if TARGET_OS_OSX
- (void)handleButtonAction:(id)sender {
  if ([self.host consumeRawPointerRelease]) return;
  NSView *view = [sender isKindOfClass:[NSView class]] ? (NSView *)sender : nil;
  const CGPoint mid = view != nil ? CGPointMake(NSMidX(view.bounds), NSMidY(view.bounds)) : CGPointZero;
  nv::apple::dispatch_control_press(self.host, self.nodeId, self.pressEnabled, mid);
}

- (void)handleContainerClick:(NvAppleNodePressRecognizer *)recognizer {
  nv::apple::dispatch_recognizer_press(self.host, self.nodeId, self.pressEnabled, false, recognizer);
}
#else
- (void)handleButtonAction:(UIButton *)sender {
  if ([self.host consumeRawPointerRelease]) return;
  const CGPoint mid = sender != nil ? CGPointMake(CGRectGetMidX(sender.bounds), CGRectGetMidY(sender.bounds)) : CGPointZero;
  nv::apple::dispatch_control_press(self.host, self.nodeId, self.pressEnabled, mid);
}

- (void)handleContainerTap:(NvAppleNodePressRecognizer *)recognizer {
  nv::apple::dispatch_recognizer_press(self.host, self.nodeId, self.pressEnabled, false, recognizer);
}
#endif

@end

namespace nv::button::apple {

namespace {

class ButtonViewComponent final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_BUTTON_KEY; }
  bool needs_view_data() const noexcept override { return true; }
  bool invalidates_on_children() const noexcept override { return true; }
  bool has_leaf_measurer() const noexcept override { return true; }
  bool measure_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) const noexcept override {
    return measure_leaf_impl(input, out_w, out_h);
  }
  static bool measure_leaf_impl(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
    if (nv::host::leaf_has_visual_children(input)) return false;
    uint32_t sz = nv::host::leaf_row_bits(input, NV_TABLE_BUTTON_SIZE, 1u);
    if (sz >= NV_BUTTON_HEIGHT_PX_COUNT) sz = 1u;
    const float min_h = static_cast<float>(NV_BUTTON_HEIGHT_PX[sz]);
    const float pad_x = static_cast<float>(NV_BUTTON_HPAD_PX[sz]);
    const float pad_y = static_cast<float>(NV_BUTTON_VPAD_PX[sz]);
    const bool explicit_font_size =
        (input.flags & NV_LEAF_MEASURE_FONT_SIZE_EXPLICIT) != 0u &&
        std::isfinite(input.font_size) && input.font_size > 0.0f;
    float font_size =
        explicit_font_size ? input.font_size : static_cast<float>(NV_BUTTON_FONT_SIZE_PX[sz]);
#if !TARGET_OS_OSX
    // UIKit chooses the title font when a configuration has no font override.
    // Measure it at the system text size rather than the styled button token.
    if (!explicit_font_size) {
      UIFontTextStyle text_style =
          sz == NV_BUTTON_SIZE_SM ? UIFontTextStyleSubheadline : UIFontTextStyleBody;
      font_size = static_cast<float>([UIFont preferredFontForTextStyle:text_style].pointSize);
    }
#endif
    const uint16_t font_weight = (input.flags & NV_LEAF_MEASURE_FONT_WEIGHT_EXPLICIT) != 0u && input.font_weight > 0u
                                     ? input.font_weight
                                     : 600u;
    const float exp_px = nv::host::leaf_clamp_non_neg(input.padding_x);
    const float exp_py = nv::host::leaf_clamp_non_neg(input.padding_y);
    const float exp_bw = nv::host::leaf_clamp_non_neg(input.border_width);
    const float extra_px = std::max(0.0f, pad_x * 2.0f - exp_px);
    const float extra_py = std::max(0.0f, pad_y * 2.0f - exp_py);
    const float min_cw = std::max(0.0f, min_h - exp_px - exp_bw * 2.0f);
    const float min_ch = std::max(0.0f, min_h - exp_py - exp_bw * 2.0f);
    float max_text_w = std::numeric_limits<float>::infinity();
    if (nv::host::leaf_has_known(input.known_width)) {
      max_text_w = std::max(0.0f, nv::host::leaf_clamp_non_neg(input.known_width) - extra_px);
    } else if (input.avail_width_kind == NV_AVAIL_SPACE_DEFINITE) {
      max_text_w = std::max(0.0f, nv::host::leaf_clamp_non_neg(input.avail_width) - extra_px);
    } else if (input.avail_width_kind == NV_AVAIL_SPACE_MIN_CONTENT) {
      max_text_w = 0.0f;
    }
    const std::string_view label = nv::host::leaf_row_str(input, NV_TABLE_BUTTON_LABEL);
    float text_w = 0.0f;
    float text_h = font_size * 1.2f;
    if (!label.empty()) nv::host::leaf_measure_text(input, label, font_size, font_weight, max_text_w, text_w, text_h);
    if (nv::host::leaf_row_bits(input, NV_TABLE_BUTTON_LOADING) != 0u) {
      float lw = 0.0f, lh = 0.0f;
      nv::host::leaf_measure_text(input, "...", font_size, font_weight, max_text_w, lw, lh);
      text_w = std::max(text_w, lw);
      text_h = std::max(text_h, lh);
    }
    out_w = nv::host::leaf_has_known(input.known_width) ? nv::host::leaf_clamp_non_neg(input.known_width)
                                                        : std::max(text_w + extra_px, min_cw);
    out_h = nv::host::leaf_has_known(input.known_height) ? nv::host::leaf_clamp_non_neg(input.known_height)
                                                         : std::max(text_h + extra_py, min_ch);
    return true;
  }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    scene_ = &scene;
    table_.bind(scene, NV_TABLE_BUTTON_DESC);
  }

  uint8_t subtag(uint32_t node_index) const noexcept override {
    return (scene_ != nullptr && nv::host::has_visual_children(*scene_, node_index)) ? 1u : 0u;
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    const bool composite = ctx.scene != nullptr && nv::host::has_visual_children(*ctx.scene, ctx.node_index);
    NvAppleButtonTarget *target = [[NvAppleButtonTarget alloc] initWithHost:ctx.host nodeId:ctx.node_id];
    targets_[ctx.node_id] = target;

    if (composite) {
      NvAppleContainerView *container = [[NvAppleContainerView alloc] initWithFrame:CGRectZero];
      container.nvNodeId = ctx.node_id;
      container.nvFocusHost = ctx.host;
#if TARGET_OS_OSX
      container.wantsLayer = YES;
#else
      container.tag = static_cast<NSInteger>(ctx.node_id);
      container.userInteractionEnabled = YES;
#endif
      return container;
    }

#if TARGET_OS_OSX
    NvMacButton *button = [[NvMacButton alloc] initWithFrame:NSZeroRect];
    button.nvNodeId = ctx.node_id;
    button.nvFocusHost = ctx.host;
    button.target = target;
    button.action = @selector(handleButtonAction:);
    button.wantsLayer = YES;
    return button;
#else
    NvIosButton *button = [NvIosButton buttonWithType:UIButtonTypeSystem];
    button.frame = CGRectZero;
    button.tag = static_cast<NSInteger>(ctx.node_id);
    button.userInteractionEnabled = YES;
    [button addTarget:target action:@selector(handleButtonAction:) forControlEvents:UIControlEventPrimaryActionTriggered];
    return button;
#endif
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (ctx.scene == nullptr) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) return;

    ButtonProps props{};
    props.label = row.str(NV_TABLE_BUTTON_LABEL, *ctx.scene);
    props.variant = static_cast<uint8_t>(row.bits(NV_TABLE_BUTTON_VARIANT));
    props.size = static_cast<uint8_t>(row.bits(NV_TABLE_BUTTON_SIZE));
    props.role = static_cast<uint8_t>(row.bits(NV_TABLE_BUTTON_ROLE));
    const bool core_disabled = ctx.view_data != nullptr && ctx.view_data->semantics.disabled;
    props.disabled = row.boolean(NV_TABLE_BUTTON_DISABLED) || core_disabled;
    props.loading = row.boolean(NV_TABLE_BUTTON_LOADING);
    if (const auto c = row.opt_color(NV_TABLE_BUTTON_TINT)) props.tint = c->packed;

    NvAppleButtonTarget *target = nil;
    if (const auto it = targets_.find(ctx.node_id); it != targets_.end()) {
      target = it->second;
      target.host = ctx.host;
      target.nodeId = ctx.node_id;
      target.pressEnabled = !props.effectively_disabled();
    }

    const nv::apple::NodeStyle *style = ctx.view_data != nullptr ? &ctx.view_data->style : nullptr;
    const nv::apple::NodeSemantics *sem = ctx.view_data != nullptr ? &ctx.view_data->semantics : nullptr;

    if ([view isKindOfClass:[NvAppleContainerView class]]) {
      NvAppleContainerView *container = (NvAppleContainerView *)view;
      container.nvNodeId = ctx.node_id;
      container.nvFocusHost = ctx.host;
      container.nvFocusable = (sem == nullptr || sem->focusable) && !props.effectively_disabled();
#if !TARGET_OS_OSX
      container.tag = static_cast<NSInteger>(ctx.node_id);
      container.userInteractionEnabled = YES;
#endif
      if (target != nil) {
        target.pressEnabled = !props.effectively_disabled();
#if TARGET_OS_OSX
        nv::apple::sync_node_press_recognizer(container, target, @selector(handleContainerClick:), !props.effectively_disabled());
#else
        nv::apple::sync_node_press_recognizer(container, target, @selector(handleContainerTap:), !props.effectively_disabled());
#endif
      }
      apply_button_accessibility(container, sem, props.label, props.effectively_disabled(), props.loading);
      return;
    }

    const TypographyExplicitFlags typo_flags = read_typography_explicit(ctx);
#if TARGET_OS_OSX
    if ([view isKindOfClass:[NvMacButton class]]) {
      NvMacButton *button = (NvMacButton *)view;
      button.nvNodeId = ctx.node_id;
      button.nvFocusHost = ctx.host;
      apply_mac_button(button, props, style, typo_flags, sem);
    }
#else
    if ([view isKindOfClass:[NvIosButton class]]) {
      NvIosButton *button = (NvIosButton *)view;
      button.tag = static_cast<NSInteger>(ctx.node_id);
      apply_ios_button(button, props, style, typo_flags, sem);
    }
#endif
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    if (const auto it = targets_.find(node_id); it != targets_.end()) {
      NvAppleButtonTarget *target = it->second;
#if TARGET_OS_OSX
      if ([view isKindOfClass:[NvMacButton class]]) {
        NvMacButton *btn = (NvMacButton *)view;
        btn.target = nil;
        btn.action = nullptr;
        btn.nvFocusHost = nil;
        btn.nvLoading = NO;
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
        nv::apple::remove_node_press_recognizers(view);
      }
#else
      if ([view isKindOfClass:[UIButton class]]) {
        [(UIButton *)view removeTarget:target
                                action:@selector(handleButtonAction:)
                      forControlEvents:UIControlEventPrimaryActionTriggered];
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
        nv::apple::remove_node_press_recognizers(view);
      }
#endif
      [target invalidate];
      targets_.erase(it);
    }
  }

  bool focus_view(NvPlatformView *_Nonnull view) override { return nv::apple::focus_platform_view(view); }
  bool blur_view(NvPlatformView *_Nonnull view) override { return nv::apple::blur_platform_view(view); }
  bool is_view_focused(NvPlatformView *_Nonnull view) const override { return nv::apple::is_platform_view_focused(view); }

  void clear() noexcept override {
    for (auto &[_, target] : targets_) [target invalidate];
    targets_.clear();
    scene_ = nullptr;
  }

 private:
  const nv::host::SceneReader *scene_ = nullptr;
  nv::host::BoundTable table_;
  std::unordered_map<uint32_t, NvAppleButtonTarget *> targets_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_button_view_component() {
  return std::make_shared<ButtonViewComponent>();
}

bool measure_button_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
  return ButtonViewComponent::measure_leaf_impl(input, out_w, out_h);
}

}  // namespace nv::button::apple
