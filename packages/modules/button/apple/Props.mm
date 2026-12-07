#import "Internal.h"

#import <nv/apple/component_view_base.h>

#include <nv/button/policy.hpp>

#include <algorithm>
#include <cmath>

#if TARGET_OS_OSX
@implementation NvMacButton {
  NSProgressIndicator *_spinner;
}

- (nullable NSProgressIndicator *)nvSpinner {
  return _spinner;
}

- (BOOL)acceptsFirstMouse:(NSEvent *)event {
  (void)event;
  return YES;
}

- (BOOL)becomeFirstResponder {
  return nv::apple::notify_responder_focus([super becomeFirstResponder], self.nvFocusHost, self.nvNodeId, YES);
}

- (BOOL)resignFirstResponder {
  return nv::apple::notify_responder_focus([super resignFirstResponder], self.nvFocusHost, self.nvNodeId, NO);
}

- (void)setNvLoading:(BOOL)nvLoading {
  if (_nvLoading == nvLoading) return;
  _nvLoading = nvLoading;
  if (nvLoading) {
    if (_spinner == nil) {
      _spinner = [[NSProgressIndicator alloc] initWithFrame:NSMakeRect(0.0, 0.0, 16.0, 16.0)];
      _spinner.style = NSProgressIndicatorStyleSpinning;
      _spinner.controlSize = NSControlSizeSmall;
      _spinner.displayedWhenStopped = NO;
      _spinner.indeterminate = YES;
      [self addSubview:_spinner];
    }
    _spinner.hidden = NO;
    [_spinner startAnimation:nil];
    [self _layoutSpinner];
  } else if (_spinner != nil) {
    [_spinner stopAnimation:nil];
    _spinner.hidden = YES;
  }
}

- (void)layout {
  [super layout];
  [self _layoutSpinner];
}

- (void)_layoutSpinner {
  if (_spinner == nil || _spinner.hidden) return;
  const CGFloat side = std::clamp<CGFloat>(std::min(self.bounds.size.width, self.bounds.size.height) * 0.5, 12.0, 16.0);
  const CGFloat x = std::floor((self.bounds.size.width - side) * 0.5);
  const CGFloat y = std::floor((self.bounds.size.height - side) * 0.5);
  _spinner.frame = NSMakeRect(x, y, side, side);
}

@end
#endif

namespace nv::button::apple {

TypographyExplicitFlags read_typography_explicit(const nv::apple::TablePluginContext &ctx) noexcept {
  TypographyExplicitFlags flags{};
  if (ctx.tables == nullptr) return flags;
  const nv::host::RowRef typo = ctx.tables->typography.at(ctx.node_index);
  if (!typo.present()) return flags;
  flags.color = typo.is_explicit(NV_TABLE_TYPOGRAPHY_COLOR);
  flags.font_size = typo.is_explicit(NV_TABLE_TYPOGRAPHY_FONT_SIZE);
  flags.font_weight = typo.is_explicit(NV_TABLE_TYPOGRAPHY_FONT_WEIGHT);
  flags.font_style = typo.is_explicit(NV_TABLE_TYPOGRAPHY_FONT_STYLE);
  flags.font_family = typo.is_explicit(NV_TABLE_TYPOGRAPHY_FONT_FAMILY);
  return flags;
}

void apply_button_accessibility(NvPlatformView *view,
                                const nv::apple::NodeSemantics *sem,
                                std::string_view fallback_label,
                                bool disabled,
                                bool loading) {
  if (view == nil) return;
  const bool hidden = sem != nullptr && sem->hidden;
  const bool explicit_role = sem != nullptr && sem->explicit_role;
  const bool explicit_label = sem != nullptr && sem->has_explicit_label;
  const bool explicit_value = sem != nullptr && sem->has_explicit_value;
  const bool default_role = sem == nullptr || sem->role == nv::apple::A11yRole::Group ||
                            sem->role == nv::apple::A11yRole::Button;
#if TARGET_OS_OSX
  if (!hidden && !explicit_role && default_role) {
    view.accessibilityElement = YES;
    view.accessibilityRole = NSAccessibilityButtonRole;
  }
  if (!explicit_label && !fallback_label.empty()) {
    view.accessibilityLabel = nv::apple::nsstring_or_nil_from_utf8(fallback_label);
  }
  view.accessibilityEnabled = !disabled;
  if (!explicit_value && loading) {
    view.accessibilityValue = @"busy";
  }
#else
  if (!hidden && !explicit_role && default_role) {
    view.isAccessibilityElement = YES;
    UIAccessibilityTraits traits = view.accessibilityTraits | UIAccessibilityTraitButton;
    if (disabled) traits |= UIAccessibilityTraitNotEnabled;
    else traits &= ~UIAccessibilityTraitNotEnabled;
    view.accessibilityTraits = traits;
  }
  if (!explicit_label && !fallback_label.empty()) {
    view.accessibilityLabel = nv::apple::nsstring_or_nil_from_utf8(fallback_label);
  }
  if (!explicit_value && loading) {
    view.accessibilityValue = @"busy";
  }
#endif
}

#if TARGET_OS_OSX
namespace {

NSControlSize mac_control_size(uint8_t size) noexcept {
  switch (size) {
    case NV_BUTTON_SIZE_SM: return NSControlSizeSmall;
    case NV_BUTTON_SIZE_LG: return NSControlSizeLarge;
    case NV_BUTTON_SIZE_MD:
    default: return NSControlSizeRegular;
  }
}

}  // namespace

void apply_mac_button(NvMacButton *button,
                      const ButtonProps &props,
                      const nv::apple::NodeStyle *style,
                      const TypographyExplicitFlags &typo_flags,
                      const nv::apple::NodeSemantics *sem) {
  const nv::button::ButtonMetrics metrics = nv::button::metrics_for_size(props.size);
  const bool disabled = props.effectively_disabled();
  const bool has_custom_bg = style != nullptr && ((style->background_rgba >> 24u) & 0xFFu) > 0u;
  const bool has_custom_border = style != nullptr && style->border_width > 0.0f &&
                                 ((style->border_rgba >> 24u) & 0xFFu) > 0u;
  const bool has_custom_radius = style != nullptr && style->border_radius > 0.0f;
  const bool is_ghost = props.variant == NV_BUTTON_VARIANT_GHOST;
  const bool is_outline = props.variant == NV_BUTTON_VARIANT_OUTLINE;
  const bool is_destructive = props.variant == NV_BUTTON_VARIANT_DESTRUCTIVE;
  const bool is_primary = props.variant == NV_BUTTON_VARIANT_PRIMARY;

  button.buttonType = NSButtonTypeMomentaryPushIn;
  button.controlSize = mac_control_size(props.size);
  button.enabled = !disabled;
  button.nvLoading = props.loading ? YES : NO;
  button.keyEquivalent = (props.role == NV_BUTTON_ROLE_SUBMIT) ? @"\r" : @"";
  if (@available(macOS 11.0, *)) {
    button.hasDestructiveAction = is_destructive ? YES : NO;
  }

  if (is_ghost && !has_custom_bg && !has_custom_border) {
    button.bordered = NO;
  } else {
    button.bordered = !(has_custom_bg && (has_custom_radius || has_custom_border));
    if (button.bordered) {
#if defined(__MAC_14_0) && __MAC_OS_X_VERSION_MAX_ALLOWED >= __MAC_14_0
      if (@available(macOS 14.0, *)) {
        button.bezelStyle = NSBezelStylePush;
      } else {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        button.bezelStyle = NSBezelStyleRounded;
#pragma clang diagnostic pop
      }
#else
      button.bezelStyle = NSBezelStyleRounded;
#endif
    }
  }

  NSColor *bezel_color = nil;
  if (has_custom_bg) {
    bezel_color = nv::apple::color_from_rgba(style->background_rgba);
  } else if (props.tint.has_value() && (is_primary || is_destructive || props.variant == NV_BUTTON_VARIANT_SECONDARY)) {
    bezel_color = nv::apple::color_from_rgba(*props.tint);
  } else if (is_destructive) {
    bezel_color = NSColor.systemRedColor;
  } else if (is_primary) {
    bezel_color = NSColor.controlAccentColor;
  }
  button.bezelColor = bezel_color;

  button.wantsLayer = YES;
  if (button.layer != nil) {
    if (button.bordered && !has_custom_radius && !has_custom_border) {
      button.layer.backgroundColor = nil;
      button.layer.masksToBounds = NO;
    } else if (has_custom_bg || has_custom_radius || has_custom_border) {
      if (has_custom_bg) button.layer.backgroundColor = nv::apple::color_from_rgba(style->background_rgba).CGColor;
      if (has_custom_radius) button.layer.masksToBounds = YES;
    }
  }

  const bool has_custom_font = style != nullptr &&
                               (typo_flags.font_size || typo_flags.font_weight ||
                                typo_flags.font_style || typo_flags.font_family);
  NSFont *font = has_custom_font
                     ? nv::apple::platform_font(
                           typo_flags.font_size ? style->font_size : metrics.font_size_px,
                           typo_flags.font_weight ? style->font_weight : 500u,
                           typo_flags.font_style ? style->italic : false,
                           typo_flags.font_family ? std::string_view(style->font_family) : std::string_view{})
                     : [NSFont systemFontOfSize:[NSFont systemFontSizeForControlSize:button.controlSize]];
  button.font = font;

  NSColor *explicit_fg = nil;
  if (style != nullptr && typo_flags.color) {
    explicit_fg = nv::apple::color_from_rgba(style->text_rgba);
  } else if (props.tint.has_value() && (is_ghost || is_outline)) {
    explicit_fg = nv::apple::color_from_rgba(*props.tint);
  }
  button.contentTintColor = explicit_fg;

  NSString *title = props.loading ? @"" : nv::apple::nsstring_from_utf8_or_empty(props.label);
  if (explicit_fg != nil && title.length > 0u) {
    NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init];
    ps.alignment = NSTextAlignmentCenter;
    ps.lineBreakMode = NSLineBreakByTruncatingTail;
    button.attributedTitle = [[NSAttributedString alloc] initWithString:title
                                                             attributes:@{
                                                               NSFontAttributeName : font,
                                                               NSForegroundColorAttributeName : explicit_fg,
                                                               NSParagraphStyleAttributeName : ps,
                                                             }];
  } else {
    button.title = title;
  }

  apply_button_accessibility(button, sem, props.label, disabled, props.loading);
}
#else
namespace {

UIButtonConfigurationSize ios_button_size(uint8_t size) noexcept {
  switch (size) {
    case NV_BUTTON_SIZE_SM: return UIButtonConfigurationSizeSmall;
    case NV_BUTTON_SIZE_LG: return UIButtonConfigurationSizeLarge;
    case NV_BUTTON_SIZE_MD:
    default: return UIButtonConfigurationSizeMedium;
  }
}

}  // namespace

void apply_ios_button(UIButton *button,
                      const ButtonProps &props,
                      const nv::apple::NodeStyle *style,
                      const TypographyExplicitFlags &typo_flags,
                      const nv::apple::NodeSemantics *sem) {
  const nv::button::ButtonMetrics metrics = nv::button::metrics_for_size(props.size);
  const nv::button::ButtonPalette palette = nv::button::palette_for_variant(props.variant);
  const bool disabled = props.effectively_disabled();
  const bool has_custom_bg = style != nullptr && ((style->background_rgba >> 24u) & 0xFFu) > 0u;
  const bool has_custom_border = style != nullptr && style->border_width > 0.0f &&
                                 ((style->border_rgba >> 24u) & 0xFFu) > 0u;
  const bool has_custom_radius = style != nullptr && style->border_radius > 0.0f;
  const bool is_destructive = props.variant == NV_BUTTON_VARIANT_DESTRUCTIVE;
  const bool is_ghost = props.variant == NV_BUTTON_VARIANT_GHOST;
  const bool is_outline = props.variant == NV_BUTTON_VARIANT_OUTLINE;

  UIButtonConfiguration *cfg = nil;
  switch (props.variant) {
    case NV_BUTTON_VARIANT_PRIMARY:
    case NV_BUTTON_VARIANT_DESTRUCTIVE:
      cfg = [UIButtonConfiguration filledButtonConfiguration];
      break;
    case NV_BUTTON_VARIANT_SECONDARY:
      cfg = [UIButtonConfiguration tintedButtonConfiguration];
      break;
    case NV_BUTTON_VARIANT_OUTLINE:
      cfg = [UIButtonConfiguration borderedButtonConfiguration];
      break;
    case NV_BUTTON_VARIANT_GHOST:
    default:
      cfg = [UIButtonConfiguration plainButtonConfiguration];
      break;
  }

  cfg.buttonSize = ios_button_size(props.size);
  cfg.title = nv::apple::nsstring_from_utf8_or_empty(props.label);
  cfg.showsActivityIndicator = props.loading ? YES : NO;

  if (is_destructive) {
    button.role = UIButtonRoleDestructive;
    cfg.baseBackgroundColor = props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : UIColor.systemRedColor;
    cfg.baseForegroundColor = UIColor.whiteColor;
  } else {
    button.role = (props.role == NV_BUTTON_ROLE_SUBMIT) ? UIButtonRolePrimary : UIButtonRoleNormal;
    if (props.tint.has_value()) {
      UIColor *tint_color = nv::apple::color_from_rgba(*props.tint);
      if (is_ghost || is_outline) cfg.baseForegroundColor = tint_color;
      else cfg.baseBackgroundColor = tint_color;
    }
  }

  if (is_outline) {
    cfg.background.backgroundColor = UIColor.clearColor;
    cfg.background.strokeWidth = static_cast<CGFloat>(metrics.border_width_px);
    cfg.background.strokeColor = nv::apple::color_from_rgba(props.tint.value_or(palette.border_rgba));
  }

  if (has_custom_bg) {
    cfg.background.backgroundColor = nv::apple::color_from_rgba(style->background_rgba);
    button.layer.backgroundColor = nil;
  }
  if (has_custom_border) {
    cfg.background.strokeWidth = static_cast<CGFloat>(style->border_width);
    cfg.background.strokeColor = nv::apple::color_from_rgba(style->border_rgba);
    button.layer.borderWidth = 0.0;
    button.layer.borderColor = nil;
  }
  if (has_custom_radius) {
    cfg.cornerStyle = UIButtonConfigurationCornerStyleFixed;
    const CGFloat max_r = std::min(button.bounds.size.width, button.bounds.size.height) * 0.5;
    cfg.background.cornerRadius = max_r > 0.0 ? std::min<CGFloat>(style->border_radius, max_r) : style->border_radius;
    button.layer.cornerRadius = 0.0;
  } else {
    cfg.cornerStyle = UIButtonConfigurationCornerStyleDynamic;
  }

  const bool has_custom_font = style != nullptr &&
                               (typo_flags.font_size || typo_flags.font_weight ||
                                typo_flags.font_style || typo_flags.font_family);
  const bool has_custom_color = style != nullptr && typo_flags.color;
  if (has_custom_color) {
    cfg.baseForegroundColor = nv::apple::color_from_rgba(style->text_rgba);
  }
  if (has_custom_font || has_custom_color) {
    UIFont *font = has_custom_font
                       ? nv::apple::platform_font(
                             typo_flags.font_size ? style->font_size : metrics.font_size_px,
                             typo_flags.font_weight ? style->font_weight : 600u,
                             typo_flags.font_style ? style->italic : false,
                             typo_flags.font_family ? std::string_view(style->font_family) : std::string_view{})
                       : nil;
    UIColor *fg = has_custom_color ? nv::apple::color_from_rgba(style->text_rgba) : nil;
    cfg.titleTextAttributesTransformer = ^NSDictionary<NSAttributedStringKey, id> *(
        NSDictionary<NSAttributedStringKey, id> *incoming) {
      NSMutableDictionary<NSAttributedStringKey, id> *out = [incoming mutableCopy];
      if (font != nil) out[NSFontAttributeName] = font;
      if (fg != nil) out[NSForegroundColorAttributeName] = fg;
      return out;
    };
  }

  button.configuration = cfg;
  button.enabled = !disabled;
  button.userInteractionEnabled = YES;
  if (style != nullptr) {
    button.alpha = style->visible ? static_cast<CGFloat>(style->opacity) : 0.0;
  }
  apply_button_accessibility(button, sem, props.label, disabled, props.loading);
}
#endif

}  // namespace nv::button::apple
