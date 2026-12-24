#import "Internal.h"

#import <nv/apple/component_view_base.h>

#include <nv/button/policy.hpp>

#include <algorithm>
#include <cmath>

#if TARGET_OS_OSX
@implementation NvMacButton {
  NSProgressIndicator *_spinner;
  NSNumber *_defaultBorderVariant;
}

- (void)nvSetDefaultBorderVariant:(nullable NSNumber *)variant width:(CGFloat)width {
  _defaultBorderVariant = variant;
  if (self.layer == nil) return;
  self.layer.borderWidth = variant != nil ? width : 0.0;
  [self _applyDefaultBorderColor];
}

- (void)_applyDefaultBorderColor {
  if (self.layer == nil) return;
  if (_defaultBorderVariant == nil) {
    self.layer.borderColor = nil;
    return;
  }
  NSAppearanceName match =
      [self.effectiveAppearance bestMatchFromAppearancesWithNames:@[ NSAppearanceNameAqua, NSAppearanceNameDarkAqua ]];
  const bool dark = [match isEqualToString:NSAppearanceNameDarkAqua];
  const nv::button::ButtonPalette palette =
      nv::button::palette_for_variant(static_cast<uint8_t>(_defaultBorderVariant.unsignedIntValue), dark);
  self.layer.borderColor = nv::apple::color_from_rgba(palette.border_rgba).CGColor;
}

- (void)viewDidChangeEffectiveAppearance {
  [super viewDidChangeEffectiveAppearance];
  [self _applyDefaultBorderColor];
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
  if (nvLoading && _spinner == nil) {
    _spinner = [[NSProgressIndicator alloc] initWithFrame:NSMakeRect(0.0, 0.0, 16.0, 16.0)];
    _spinner.style = NSProgressIndicatorStyleSpinning;
    _spinner.controlSize = NSControlSizeSmall;
    _spinner.displayedWhenStopped = YES;
    _spinner.indeterminate = YES;
    [self addSubview:_spinner];
  }
  [self _syncSpinnerAnimation];
}

- (void)setHidden:(BOOL)hidden {
  [super setHidden:hidden];
  [self _syncSpinnerAnimation];
}

- (void)viewDidMoveToWindow {
  [super viewDidMoveToWindow];
  [self _syncSpinnerAnimation];
}

- (void)_syncSpinnerAnimation {
  if (_spinner == nil) return;
  _spinner.hidden = !_nvLoading;
  if (_nvLoading && !self.hidden && self.window != nil) {
    [_spinner startAnimation:nil];
    [self _layoutSpinner];
  } else {
    [_spinner stopAnimation:nil];
  }
}

- (void)layout {
  [super layout];
  [self _layoutSpinner];
  if (self.nvDefaultCornerRadius > 0.0 && self.layer != nil) {
    nv::apple::apply_corner_radius(self.layer, static_cast<float>(self.nvDefaultCornerRadius), self.bounds.size);
  }
}

- (void)_layoutSpinner {
  if (_spinner == nil || _spinner.hidden) return;
  const CGFloat side = std::clamp<CGFloat>(std::min(self.bounds.size.width, self.bounds.size.height) * 0.5, 12.0, 16.0);
  const CGFloat x = std::floor((self.bounds.size.width - side) * 0.5);
  const CGFloat y = std::floor((self.bounds.size.height - side) * 0.5);
  _spinner.frame = NSMakeRect(x, y, side, side);
}

@end
#else
@implementation NvIosButton

- (void)layoutSubviews {
  [super layoutSubviews];
  if (self.nvCustomCornerRadius > 0.0) {
    self.layer.cornerRadius = 0.0;
    UIButtonConfiguration *cfg = self.configuration;
    if (cfg != nil) {
      const CGFloat max_r = std::min(self.bounds.size.width, self.bounds.size.height) * 0.5;
      const CGFloat clamped = max_r > 0.0 ? std::min(self.nvCustomCornerRadius, max_r) : self.nvCustomCornerRadius;
      if (std::abs(cfg.background.cornerRadius - clamped) > 0.25) {
        cfg.background.cornerRadius = clamped;
        self.configuration = cfg;
      }
    }
  }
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
  if (!explicit_value) {
    view.accessibilityValue = loading ? @"busy" : nil;
  }
#else
  if (!hidden && !explicit_role && default_role) {
    view.isAccessibilityElement = YES;
    view.accessibilityTraits |= UIAccessibilityTraitButton;
  }
  if (!hidden) {
    UIAccessibilityTraits traits = view.accessibilityTraits;
    if (disabled) traits |= UIAccessibilityTraitNotEnabled;
    else traits &= ~UIAccessibilityTraitNotEnabled;
    view.accessibilityTraits = traits;
  }
  if (!explicit_label && !fallback_label.empty()) {
    view.accessibilityLabel = nv::apple::nsstring_or_nil_from_utf8(fallback_label);
  }
  if (!explicit_value) {
    view.accessibilityValue = loading ? @"busy" : nil;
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
  button.refusesFirstResponder = (sem != nullptr && !sem->focusable) ? YES : NO;
  button.nvLoading = props.loading ? YES : NO;
  button.keyEquivalent = @"";
  if (@available(macOS 11.0, *)) {
    button.hasDestructiveAction = is_destructive ? YES : NO;
  }

  const bool default_ghost = is_ghost && !has_custom_bg && !has_custom_border;
  const bool default_outline = is_outline && !has_custom_bg && !has_custom_border;
  const bool custom_chrome = has_custom_border || (has_custom_bg && has_custom_radius);
  button.bordered = !(default_ghost || default_outline || custom_chrome);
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

  button.nvDefaultCornerRadius = (default_outline && !has_custom_radius) ? static_cast<CGFloat>(metrics.corner_radius_px) : 0.0;
  button.wantsLayer = YES;
  if (button.layer != nil) {
    button.layer.masksToBounds = ((style != nullptr && style->clips_children) || has_custom_radius) ? YES : NO;
    button.layer.backgroundColor = (!button.bordered && has_custom_bg)
                                       ? nv::apple::color_from_rgba(style->background_rgba).CGColor
                                       : nil;
    if (has_custom_border) {
      [button nvSetDefaultBorderVariant:nil width:0.0];
      button.layer.borderWidth = static_cast<CGFloat>(style->border_width);
      button.layer.borderColor = nv::apple::color_from_rgba(style->border_rgba).CGColor;
    } else if (default_outline && props.tint.has_value()) {
      [button nvSetDefaultBorderVariant:nil width:0.0];
      button.layer.borderWidth = static_cast<CGFloat>(metrics.border_width_px);
      button.layer.borderColor = nv::apple::color_from_rgba(*props.tint).CGColor;
    } else if (default_outline) {
      [button nvSetDefaultBorderVariant:@(props.variant) width:static_cast<CGFloat>(metrics.border_width_px)];
    } else {
      [button nvSetDefaultBorderVariant:nil width:0.0];
    }
    if (has_custom_radius) {
      nv::apple::apply_corner_radius(button.layer, style->border_radius, button.bounds.size);
    } else if (default_outline) {
      nv::apple::apply_corner_radius(button.layer, metrics.corner_radius_px, button.bounds.size);
    } else {
      button.layer.cornerRadius = 0.0;
    }
  }

  const bool has_custom_font = style != nullptr &&
                               (typo_flags.font_size || typo_flags.font_weight ||
                                typo_flags.font_style || typo_flags.font_family);
  NSFont *font = has_custom_font
                     ? nv::apple::platform_font(
                           typo_flags.font_size ? style->font_size : metrics.font_size_px,
                           typo_flags.font_weight ? style->font_weight : 600u,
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

/// The `BUTTON_POLICY` default border of `variant` as a dynamic color that follows the
/// trait collection's light / dark interface style.
UIColor *default_border_color(uint8_t variant) {
  const uint32_t light = nv::button::palette_for_variant(variant, false).border_rgba;
  const uint32_t dark = nv::button::palette_for_variant(variant, true).border_rgba;
  return [UIColor colorWithDynamicProvider:^UIColor *(UITraitCollection *traits) {
    return nv::apple::color_from_rgba(traits.userInterfaceStyle == UIUserInterfaceStyleDark ? dark : light);
  }];
}

}  // namespace

void apply_ios_button(NvIosButton *button,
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
    case NV_BUTTON_VARIANT_GLASS:
#if defined(__IPHONE_26_0)
      if (@available(iOS 26.0, *)) {
        cfg = [UIButtonConfiguration glassButtonConfiguration];
        break;
      }
#endif
      cfg = [UIButtonConfiguration tintedButtonConfiguration];
      break;
    case NV_BUTTON_VARIANT_GHOST:
    default:
      cfg = [UIButtonConfiguration plainButtonConfiguration];
      break;
  }

  cfg.buttonSize = ios_button_size(props.size);
  // UIKit places the activity indicator next to the title. The frame is measured by the label alone,
  // so the indicator takes the title's place; the accessibility label keeps the name.
  cfg.title = props.loading ? nil : nv::apple::nsstring_from_utf8_or_empty(props.label);
  cfg.titleLineBreakMode = NSLineBreakByTruncatingTail;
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
    cfg.background.strokeColor =
        props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : default_border_color(props.variant);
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
    button.nvCustomCornerRadius = static_cast<CGFloat>(style->border_radius);
    cfg.cornerStyle = UIButtonConfigurationCornerStyleFixed;
    const CGFloat max_r = std::min(button.bounds.size.width, button.bounds.size.height) * 0.5;
    cfg.background.cornerRadius = max_r > 0.0 ? std::min<CGFloat>(style->border_radius, max_r) : style->border_radius;
    button.layer.cornerRadius = 0.0;
  } else {
    button.nvCustomCornerRadius = 0.0;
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
  apply_button_accessibility(button, sem, props.label, disabled, props.loading);
}
#endif

}  // namespace nv::button::apple
