#pragma once

#import <nv/button/apple/plugin.h>

#import <nv/apple/component_host.h>

#include <string_view>

#if TARGET_OS_OSX
/// Native `NSButton` subclass preserving first-click activation, runtime focus forwarding, and a
/// centered `NSProgressIndicator` while `nvLoading` is active.
@interface NvMacButton : NSButton
@property (nonatomic, assign) uint32_t nvNodeId;
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvFocusHost;
@property (nonatomic, assign) BOOL nvLoading;
@property (nonatomic, assign) CGFloat nvDefaultCornerRadius;
@property (nonatomic, strong, readonly, nullable) NSProgressIndicator *nvSpinner;
/// Shows the `BUTTON_POLICY` default outline border, re-resolved against the light or dark
/// palette whenever the effective appearance changes. Pass `nil` to drop the default border.
- (void)nvSetDefaultBorderVariant:(nullable NSNumber *)variant width:(CGFloat)width;
@end
#else
/// Native `UIButton` subclass re-clamping custom `UIButtonConfiguration` corner radii on layout.
@interface NvIosButton : UIButton
@property (nonatomic, assign) CGFloat nvCustomCornerRadius;
@end
#endif

namespace nv::button::apple {

struct TypographyExplicitFlags {
  bool color = false;
  bool font_size = false;
  bool font_weight = false;
  bool font_style = false;
  bool font_family = false;
};

TypographyExplicitFlags read_typography_explicit(const nv::apple::TablePluginContext &ctx) noexcept;

void apply_button_accessibility(NvPlatformView *_Nullable view,
                                const nv::apple::NodeSemantics *_Nullable sem,
                                std::string_view fallback_label,
                                bool disabled,
                                bool loading);

#if TARGET_OS_OSX
void apply_mac_button(NvMacButton *_Nonnull button,
                      const ButtonProps &props,
                      const nv::apple::NodeStyle *_Nullable style,
                      const TypographyExplicitFlags &typo_flags,
                      const nv::apple::NodeSemantics *_Nullable sem);
#else
void apply_ios_button(NvIosButton *_Nonnull button,
                      const ButtonProps &props,
                      const nv::apple::NodeStyle *_Nullable style,
                      const TypographyExplicitFlags &typo_flags,
                      const nv::apple::NodeSemantics *_Nullable sem);
#endif

}  // namespace nv::button::apple
