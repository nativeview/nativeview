#pragma once

#import <Foundation/Foundation.h>
#import <QuartzCore/QuartzCore.h>
#import <TargetConditionals.h>
#import <nv/apple/text_fast_path.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
typedef NSView NvPlatformView;
typedef NSFont NvPlatformFont;
#else
#import <UIKit/UIKit.h>
typedef UIView NvPlatformView;
typedef UIFont NvPlatformFont;

/// Scroll view hosting managed child subviews in an inner `nvContentView` (separating scrolling
/// content from `UIScrollView` scroll indicators and box chrome).
@protocol NvScrollContentHost <NSObject>
@property (nonatomic, strong, readonly) UIView *_Nonnull nvContentView;
@end
#endif

/// The rect a `NvContentBoxView` lays its content out in: the CSS content box the reconciler last
/// handed it (`has_box`), offset into `bounds`, else `bounds` (not placed yet).
static inline CGRect nv_content_rect(CGRect bounds, CGRect content_box, bool has_box) {
  return has_box ? CGRectOffset(content_box, CGRectGetMinX(bounds), CGRectGetMinY(bounds)) : bounds;
}

#import <nv/apple/value_bridge.h>

#include <optional>
#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/generated/nv_tables.generated.h>
#include <nv/host/platform/apple_objc.hpp>
#include <nv/host/core_resources.hpp>
#include <nv/host/filter_stages.hpp>
#include <nv/generated/nv_mask_image.generated.hpp>
#include <nv/host/runtime_session.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/host/transform.hpp>

#include <cstdint>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace nv::apple {

/// Native view class realized for a core runtime node, derived from its attached core tables
/// (`nv.scroll` > leaf `nv.text` > container).
enum class NodeKind : uint8_t {
  Container = 0,
  Text,
  Scroll,
};

/// Canonical cross-platform accessibility roles (`nv.accessibility.role` or inferred).
enum class A11yRole : uint8_t {
  None = 0,
  Group,
  Button,
  Text,
  Header,
  TextBox,
  ScrollArea,
  Image,
  List,
  ListItem,
  Tree,
  TreeItem,
  CheckBox,
  Switch,
  Radio,
  Link,
  Slider,
  ProgressBar,
};

/// Accessibility and interaction semantics of one node (from `nv.accessibility`, `nv.interaction`).
struct NodeSemantics {
  A11yRole role{A11yRole::Group};
  bool explicit_role{false};
  std::string label;
  bool has_explicit_label{false};
  /// Logical text of a text node (never its painted `text-overflow` cut): a text view's value.
  std::string text;
  std::string hint;
  std::string key_shortcuts;
  std::string value;
  bool has_explicit_value{false};
  std::optional<float> value_now;
  std::optional<float> value_min;
  std::optional<float> value_max;
  bool disabled{false};
  bool focusable{false};
  bool keep_focus_on_press{false};
  bool has_children{false};
  bool has_blocking_list_descendant{false};
  bool hidden{false};
  bool modal{false};
  bool required{false};
  std::optional<uint8_t> current;
  std::optional<uint8_t> selected;
  std::optional<uint8_t> checked;
  std::optional<uint8_t> expanded;
  std::optional<uint8_t> live;
  uint32_t pos_in_set{0u};
  uint32_t set_size{0u};
  uint32_t list_item_count{0u};
  bool operator==(const NodeSemantics &) const = default;
};

/// Paint style of one node resolved from `nv.visual` + inherited `nv.typography`.
struct NodeStyle {
  uint32_t background_rgba{0u};
  uint32_t background_fill_res{0u};
  std::optional<nv::host::WideColor> background_wide_color;
  std::optional<nv::host::BackgroundFill> background_gradient;  // Linear / Radial fills
  uint32_t border_rgba{0u};
  float border_width{0.0f};
  uint8_t border_style{NV_BORDER_STYLE_SOLID};
  float border_radius{0.0f};
  uint8_t corner_curve{NV_CORNER_CURVE_CIRCULAR};
  bool is_rtl{false};
  uint32_t box_borders_res{0u};
  nv::host::ResolvedBoxBorders resolved_borders{};
  uint32_t clip_path_res{0u};
  std::span<const uint8_t> clip_path_bytes;  // `Visual::clip_path` (`nv.res.box_shape`), borrowed from active scene
  NSData *_Nullable clip_path_owner{nil};    // only set on legacy `NvAppleResourceProvider` fallback
  uint32_t box_shadows_res{0u};
  std::vector<nv::host::BoxShadow> box_shadows;
  uint32_t border_shape_res{0u};
  std::span<const uint8_t> border_shape_bytes;  // borrowed from active scene
  NSData *_Nullable border_shape_owner{nil};    // only set on legacy `NvAppleResourceProvider` fallback
  uint32_t scene_epoch{0u};
  bool clip_path_dirty{true};
  bool border_shape_dirty{true};
  uint32_t filter_res{0u};
  uint32_t backdrop_filter_res{0u};
  nv::host::FilterStages filter;           // `Visual::filter` lowered stages
  nv::host::FilterStages backdrop_filter;  // `Visual::backdrop_filter` lowered stages
  uint8_t mix_blend_mode{NV_BLEND_MODE_NORMAL};
  uint32_t mask_image_res{0u};
  std::span<const uint8_t> mask_image_bytes;  // `Visual::mask_image` (`nv.res.mask_image`), borrowed
  NSData *_Nullable mask_image_owner{nil};    // legacy `NvAppleResourceProvider` fallback
  bool mask_image_dirty{true};
  uint32_t outline_rgba{0u};
  float outline_width{0.0f};
  float outline_offset{0.0f};
  uint8_t outline_style{NV_BORDER_STYLE_SOLID};
  float opacity{1.0f};
  int32_t z_index{0};
  bool clips_children{false};
  bool visible{true};
  bool display_none{false};
  bool pointer_events_none{false};
  nv::host::HitOutset hit_outset{};
  uint32_t text_rgba{0xFF000000u};
  std::string font_family;
  float font_size{16.0f};
  uint16_t font_weight{400u};
  bool italic{false};
  float letter_spacing{0.0f};
  uint8_t line_height_unit{NV_LINE_HEIGHT_AUTO};
  float line_height{0.0f};
  uint32_t text_align{0u};
  uint32_t max_lines{0u};
  uint8_t text_decoration{0u};
  uint8_t text_decoration_style{NV_TEXT_DECORATION_STYLE_SOLID};
  uint8_t white_space{NV_WHITE_SPACE_NORMAL};
  uint8_t word_break{NV_WORD_BREAK_NORMAL};
  uint8_t overflow_wrap{NV_OVERFLOW_WRAP_NORMAL};
  uint8_t user_select{NV_USER_SELECT_AUTO};
  uint32_t font_family_res{0u};
  uint32_t font_variations_res{0u};
  uint32_t font_features_res{0u};
  std::vector<nv::host::FontSetting> font_variations;
  std::vector<nv::host::FontSetting> font_features;
};

/// Unified typography specification shared by `native_text_measure` and AppKit/UIKit label painting.
struct TextSpec {
  std::string_view font_family;
  float font_size{16.0f};
  uint16_t font_weight{400u};
  bool italic{false};
  float letter_spacing{0.0f};
  uint8_t line_height_unit{NV_LINE_HEIGHT_AUTO};
  float line_height{0.0f};
  uint32_t max_lines{0u};
  uint32_t text_align{NV_TEXT_ALIGN_START};
  uint8_t text_decoration{0u};
  uint8_t text_decoration_style{NV_TEXT_DECORATION_STYLE_SOLID};
  uint8_t white_space{NV_WHITE_SPACE_NORMAL};
  uint8_t word_break{NV_WORD_BREAK_NORMAL};
  uint8_t overflow_wrap{NV_OVERFLOW_WRAP_NORMAL};
  uint32_t text_rgba{0xFF000000u};
  std::span<const nv::host::FontSetting> font_variations;
  std::span<const nv::host::FontSetting> font_features;
};

/// One fully resolved runtime node, as handed to the platform view factory / updater.
struct NodeView {
  uint32_t node_id{0u};  // raw `NodeId` (index:24 | generation:8)
  NodeKind kind{NodeKind::Container};
  CGRect frame{};        // absolute surface coordinates
  NodeStyle style{};
  NodeSemantics semantics{};
  std::string text;      // leaf text content
  NSAttributedString * _Nullable attributed_text{nil};  // multi-run / styled paragraph text when present
  bool interactive{false};
  uint32_t drag_events{0u};
  uint8_t drag_accept{0u};
  uint8_t drop_effect{0u};
  uint8_t scroll_axes{NV_SCROLL_AXES_VERTICAL};
  uint8_t scrollbars{NV_SCROLLBARS_AUTO};
  uint8_t overscroll_behavior_x{NV_OVERSCROLL_BEHAVIOR_AUTO};
  uint8_t overscroll_behavior_y{NV_OVERSCROLL_BEHAVIOR_AUTO};
  uint32_t scroll_requested_seq{0u};
  float scroll_fading_edge_length{0.0f};
  bool scroll_bounce{false};
  bool scroll_paging{false};
  uint8_t scroll_snap_axis{NV_SCROLL_SNAP_AXIS_NONE};
  uint8_t scroll_snap_strictness{NV_SCROLL_SNAP_STRICTNESS_PROXIMITY};
  uint8_t scroll_keyboard_dismiss_mode{NV_KEYBOARD_DISMISS_MODE_NONE};
  uint32_t scroll_events{0u};
};

using host::apple::color_from_rgba;

/// Physical pixels per point of `view` (its window / screen, else the main screen, else 2).
CGFloat backing_scale(NvPlatformView *_Nullable view);

/// Resolves a CSS `font-family` list (`nv/host/font_family.hpp`) at `size` / CSS `weight` / italic.
NvPlatformFont *_Nonnull platform_font(
    float size,
    uint16_t weight,
    bool italic,
    std::string_view font_family = {});

/// Converts `NodeStyle` into the shared `TextSpec`.
TextSpec text_spec_from_style(const NodeStyle &style) noexcept;

/// Resolved `NSLineBreakMode` for `spec` (matching `nv::host::text_wrap` / `min_content_wrap`).
NSLineBreakMode line_break_mode_for(const TextSpec &spec, bool for_min_content = false) noexcept;

/// Shared `NSAttributedString` attributes honoring `font_family`, `letter_spacing`, `line_height`,
/// `text_decoration` (underline + strikethrough), alignment, and wrap mode.
NSDictionary<NSAttributedStringKey, id> *_Nonnull text_attributes(
    const TextSpec &spec,
    bool include_color,
    bool for_min_content = false);

/// Shared attributed string for painting single-style labels identically to `native_paragraph_measure`.
NSAttributedString *_Nonnull attributed_text(std::string_view text, const TextSpec &spec);

/// Builds a painted `NSAttributedString` for `para` with per-run font/family, color, background,
/// decoration, kerning, line height, and alignment (`HIDDEN` runs render transparent).
NSAttributedString * _Nullable attributed_string_for_paragraph(const NvTextParagraphView &para);

/// Zero-inset TextKit size of `text` laid out within `limit` points per line (`max_lines > 0` caps
/// the lines); unrounded. The used size of the `NvAppleTextLayout` labels draw and hit-test with,
/// so a label drawn in its measured box never wraps or clips.
CGSize attributed_text_size(NSAttributedString *_Nonnull text, CGFloat limit, uint32_t max_lines);

/// `NvRuntimeMeasureParagraphFn` for runtime layout: builds an attributed string from
/// `NvTextParagraphView`'s runs with per-run fonts (`font_family`, size, CSS weight, italic via
/// `platform_font`), kerning, line heights, `max_lines`, and CSS wrap rules
/// (`nv::host::text_wrap` / `min_content_wrap`), sized by `attributed_text_size` (no insets).
void native_paragraph_measure(void *_Nullable ctx, const NvTextParagraphView *_Nonnull para,
                              float max_width, float *_Nonnull out_width, float *_Nonnull out_height);

/// `NvRuntimeHitTestParagraphFn` for runtime hit-testing: resolves `(x, y)` (paragraph-local)
/// to the owning inline run's `NodeId` on the drawn `NvAppleTextLayout` at `box_width` (visual
/// glyph boxes, so BiDi lines hit the glyph under the point; CSS baselines), skipping `HIDDEN` runs
/// and returning `0` on whitespace, between lines, or outside the glyphs' content area.
uint32_t native_paragraph_hit_test(void *_Nullable ctx, const NvTextParagraphView *_Nonnull para,
                                   float box_width, float x, float y);

/// `NvRuntimeLayoutParagraphPlaceholdersFn` for runtime layout: lays out `para` with the exact
/// `NvAppleTextLayout` used for painting and writes each `U+FFFC` placeholder's CoreText box.
void native_paragraph_layout_placeholders(
    void *_Nullable ctx, const NvTextParagraphView *_Nonnull para, float max_width,
    NvPlaceholderLayout *_Nullable out_places, uint32_t out_cap,
    uint32_t *_Nullable out_count, float *_Nullable out_width, float *_Nullable out_height);

/// Parsed components of an `nv://pair?...` deep link (preserving canonical TLS `cert_hash` and
/// `quic`/`wss` query parameters intact in `endpoint`).
struct PairUrlConfig {
  std::string endpoint;
  std::string token;
  std::string transport;
};

/// Parses an `nv://pair?...` deep link. Preserves canonical `format_wire_uri()` URLs intact so
/// `quic`, `wss`, `path`, and `cert_hash` reach `nativeview-wire`'s `parse_wire_uri`.
std::optional<PairUrlConfig> parse_pair_url(std::string_view url);

/// Resolves launch pairing config from process env (`NV_PAIR_CONNECT`/`TOKEN`/`TRANSPORT`),
/// argv (`--pair-connect`/`--pair-token`/`--pair-transport`), bundled `Info.plist` (`NvPairURI`),
/// and (when `allow_saved_fallback` is true) `NSUserDefaults` (`NvLastPairURI`).
PairUrlConfig resolve_launch_pair_config(bool allow_saved_fallback);

/// Persists the most recent pairing URI in `NSUserDefaults` (`NvLastPairURI`).
void remember_pair_uri(std::string_view uri);

/// Canonicalizes `--pair-transport` values (`auto`, `quic`/`udp`, `wt`/`webtransport`/`h3`,
/// `wss`/`tls`, `ws`/`tcp`/`websocket`) matching `nativeview-wire-core`'s `NvWireTransportKind::parse`.
std::optional<std::string_view> canonical_pair_transport(std::string_view raw) noexcept;

/// Applies an optional `--pair-transport` override onto `uri` (`nv://pair?...` query param or
/// scheme rewrite for `host:port` / `ws(s)://` / `quic://` / `wt://`). Returns `std::nullopt`
/// when `transport` is invalid or `uri` carries an unrecognized `scheme://`.
std::optional<std::string> apply_pair_transport(std::string_view uri, std::string_view transport);

/// `CALayer` background, border, corner radius (`apply_corner_radius` over `box`), opacity,
/// z-order, clipping, and layout-neutral `nv.outline` layer from `style`. Views drawing into their own
/// layer pass `paints_content` to keep background layers below that content.
void apply_common_layer_style(CALayer *_Nullable layer, const NodeStyle &style, CGSize box, bool paints_content = false);
/// Applies `style.filter` / `style.backdrop_filter` to `layer` (`scene/Filters.mm`).
void apply_layer_filters(CALayer *_Nullable layer, const NodeStyle &style, CGSize box);
/// Re-hides UIKit originals suppressed under a live CI overlay after paint/outline mutations.
void rehide_uikit_ci_originals(CALayer *_Nullable layer);
/// Restores UIKit originals before a style/paint mutation so the next CI snapshot sees live content.
void restore_uikit_ci_originals(CALayer *_Nullable layer);
/// Re-snapshots and re-suppresses UIKit CI content when originals became visible again.
void refresh_uikit_ci_overlay(CALayer *_Nullable layer, CGSize box);
/// Renders `stages` onto `source` via Core Image (shared by AppKit/UIKit for drop-shadow `spread`,
/// morphology, and directional blur). Caller owns the returned `CGImageRef` (`CGImageRelease`).
CGImageRef _Nullable render_filter_stages_ci(CGImageRef _Nullable source,
                                             const nv::host::FilterStages &stages,
                                             CGFloat scale,
                                             bool flip_y = true,
                                             bool already_padded = false);
/// Applies `Visual::mix_blend_mode` (`NV_BLEND_MODE_*`) onto `layer.compositingFilter` (`scene/Filters.mm`).
void apply_layer_blend_mode(CALayer *_Nullable layer, uint8_t blend_mode);

/// `view`'s untransformed layout frame in its superview. `UIView.frame` is the transformed
/// bounding box once a layer transform is set, so UIKit reads `center` + `bounds`;
/// `NSView.frame` never reflects the layer transform.
CGRect untransformed_frame(NvPlatformView *_Nullable view);

/// Places `view` at its untransformed layout `frame` without disturbing (or being distorted by)
/// its layer transform. Returns `true` when the frame changed.
bool set_view_frame(NvPlatformView *_Nullable view, CGRect frame);

/// Paints `transform` (`nv.transform`, the reference `Transform2D::to_matrix_2d` matrix over the
/// view's untransformed box) as `view.layer.transform`, around the layer's anchor point and in
/// its parent's orientation; identity clears it. Call after `set_view_frame`.
void set_view_transform(NvPlatformView *_Nullable view, const nv::host::Transform2D &transform);
/// Re-composes a `preserve-3d` view's `sublayerTransform` against its newly attached superlayer
/// (O(1) no-op for non-`preserve-3d` views). Call after `addSubview:`.
void sync_sublayer_transform_on_attach(NvPlatformView *_Nullable view);
/// Returns `true` when `view`'s layer has `doubleSided == NO` (`backface-visibility: hidden`) and
/// its accumulated 3D layer transform faces away from the viewer, so hit-testing skips it.
[[nodiscard]] bool view_is_backface_culled(NvPlatformView *_Nullable view) noexcept;
#if TARGET_OS_OSX
/// Inverse-maps `point_in_superview` through `view.layer.transform` and its superview's
/// `sublayerTransform` into `superview`'s untransformed coordinate space (`out_in_superview`),
/// matching Core Animation painted geometry. Returns `false` when singular or backface-culled.
[[nodiscard]] bool untransform_point_for_subview(
    NSView *_Nullable view, NSPoint point_in_superview, NSPoint *_Nonnull out_in_superview) noexcept;
#endif

/// Mirrors `layer`'s geometry (bounds size, anchor, position, transform, sublayerTransform,
/// doubleSided), opacity, hidden state and zPosition onto a `sibling` layer in the same superlayer.
void mirror_layer_geometry(CALayer *_Nullable sibling, CALayer *_Nullable layer);

/// Synchronizes an attached outward `nv.outline` sibling layer with `layer`'s current superlayer,
/// frame, opacity, hidden state, and zPosition (O(1) no-op when `layer` has no outline).
void sync_outline_layer_host(CALayer *_Nullable layer);

/// Removes any attached `nv.outline` layer (sublayer or superlayer sibling) before unmounting `layer`.
void remove_outline_layer(CALayer *_Nullable layer);

/// `layer.cornerRadius` for a CSS `border-radius` on a `box`-sized layer, scaled down to half the
/// shorter side as CSS does (Backgrounds 3 §5.5): Core Animation draws no background or border at
/// all for a larger radius, so a pill (`radius.full` = 999) would vanish. Re-applied on resize.
void apply_corner_radius(CALayer *_Nullable layer, float border_radius, CGSize box);

/// Creates a circular or G2 continuous rounded-rectangle `CGPathRef` (caller owns and releases).
CGPathRef _Nonnull create_rrect_path(CGRect r, CGFloat radius, uint8_t curve);

/// Creates a `CGPathRef` for validated `nv.res.box_shape` bytes anchored at `rect` with signed
/// concentric `inset_px` via `nv::host::resolve_box_shape` (caller owns and releases).
CGPathRef _Nullable create_box_shape_path(std::span<const uint8_t> bytes, CGRect rect, float inset_px);

/// Repositions a rectangular gradient or re-resolves shaped paint after a geometry-only change.
void sync_box_paint(CALayer *_Nullable layer, CGSize box);

/// Drops cached style and owned paint and outline layers when a view leaves the scene.
void remove_layer_style(CALayer *_Nullable layer);

/// Configures `outline` `CAShapeLayer` for a `border_shape` node (`inset = -(offset + width)`).
/// Returns `false` when the resolved outline path is empty.
bool configure_box_shape_outline_layer(CAShapeLayer *_Nonnull outline, const NodeStyle &style, CGSize box);

/// Applies or clears `clip-path` masking on `layer`, composing cleanly with any active fading-edge mask.
void apply_clip_path_mask(CALayer *_Nullable layer, std::span<const uint8_t> clip, CGSize box);
/// Applies or clears `Visual::mask_image` (`nv.res.mask_image`) on `layer`, composing with other masks.
void apply_mask_image_mask(CALayer *_Nullable layer, std::span<const uint8_t> bytes, CGSize box);

/// Applies or clears `border_shape` overflow clipping mask and hit-test bytes on `layer`, composing
/// cleanly with any active `clip-path` and scroll fading-edge masks. Children clip to the padding
/// shape (`border_width` inset); an inset that collapses the shape clips them to nothing.
void apply_box_shape_mask(CALayer *_Nullable layer, std::span<const uint8_t> bytes, bool clips_children,
                          float border_width, CGSize box);

/// Re-computes an attached `clip-path` / `border_shape` `CAShapeLayer` mask after a geometry-only resize.
void sync_clip_path_mask(CALayer *_Nullable layer, CGSize box);

/// Keeps `clip-path`, `border_shape`, and `mask-image` masks pinned to the scroll viewport on
/// `UIScrollView.layer` when scroll `offset` or `box` changes (zero-alloc no-op when unmasked).
void sync_scroll_layer_masks(CALayer *_Nullable layer, CGSize box, CGPoint offset);

/// Applies or removes a viewport-pinned `CAGradientLayer` fading-edge mask on a scroll layer,
/// composing cleanly with any active `clip-path` mask on the same layer.
void apply_scroll_fading_edge_mask(CALayer *_Nullable layer, uint8_t axes, float length,
                                   CGSize viewport, CGPoint offset, CGSize content,
                                   bool is_rtl = false);

/// Returns `true` when `localPoint` passes any active `clip-path` mask attached to `layer`.
bool clip_path_contains_point(CALayer *_Nullable layer, CGPoint localPoint, CGSize box) noexcept;

/// Returns `true` when `localPoint` passes any active `border_shape` attached to `layer`.
bool box_shape_contains_point(CALayer *_Nullable layer, CGPoint localPoint, CGSize box) noexcept;

/// Native AppKit (`NSAccessibility`) / UIKit (`UIAccessibility`) semantics for a mounted view.
void apply_node_accessibility(NvPlatformView *_Nullable view, NodeKind kind, const NodeSemantics &sem);
/// Pure UIKit `ListItem` element-vs-container decision shared by `apply_node_accessibility` on
/// UIKit and cross-platform unit tests.
bool uikit_list_item_is_element(const NodeSemantics &sem, bool has_blocking_descendant) noexcept;
/// Formats UIKit `accessibilityValue` for a `ListItem` or a `TreeItem` (`"X of Y"`, appended to any existing value).
std::string format_uikit_item_value(const NodeSemantics &sem, std::string_view combined_value);
/// Applies resolved RTL/LTR layout direction to a native Apple view (`userInterfaceLayoutDirection` / `semanticContentAttribute`).
void apply_layout_direction(NvPlatformView *_Nullable view, bool is_rtl);
/// Clears cached accessibility semantics for `view` (call on unmount/recycle).
void clear_node_accessibility_cache(NvPlatformView *_Nullable view);
/// Resets applied accessibility properties back to pristine defaults if any were written, then clears the cache.
void reset_node_accessibility_for_recycle(NvPlatformView *_Nullable view);
/// Validates that `view` is safe to recycle and resets all mutable view, layer, transform, text, and AX state.
bool prepare_view_for_recycle(NodeKind kind, NvPlatformView *_Nullable view);
/// Updates live-region announcement tracking for `view`, posting a VoiceOver announcement when a
/// visible, non-hidden live region's text or politeness changes (and resetting when hidden/cleared).
void update_live_region_announcement(NvPlatformView *_Nullable view, const NodeSemantics &sem);
/// Clears tracked live-region state for `view` (call on unmount so remounted regions re-announce).
void reset_live_announcement_tracking(NvPlatformView *_Nullable view);
/// Associates `logicalParent` as `view`'s logical scene parent while `view` is promoted into an ancestor stacking host.
void set_logical_parent_view(NvPlatformView *_Nullable view, NvPlatformView *_Nullable logicalParent);
/// Returns the logical scene parent view associated with a promoted `view`, or `nil` when un-promoted.
NvPlatformView *_Nullable logical_parent_view(NvPlatformView *_Nullable view);
/// Optional test observer invoked with `(message_utf8, assertive)` whenever a live announcement fires.
void set_live_announcement_observer(void (*_Nullable observer)(const char *_Nonnull message, bool assertive));

/// Strokes one styled CSS text decoration rule (`SOLID`/`DOUBLE`/`DOTTED`/`DASHED`/`WAVY`) at `y`.
void draw_styled_text_rule(CGContextRef _Nonnull ctx, CGFloat x0, CGFloat x1, CGFloat y, uint8_t style, CGFloat thickness);

#if TARGET_OS_OSX
/// `NV_EVENT_FLAG_MOD_*` bits of AppKit modifier flags `m` (Command is `META`).
[[nodiscard]] inline uint32_t modifier_flags(NSEventModifierFlags m) noexcept {
  return ((m & NSEventModifierFlagCommand) != 0u ? NV_EVENT_FLAG_MOD_META : 0u) |
         ((m & NSEventModifierFlagControl) != 0u ? NV_EVENT_FLAG_MOD_CTRL : 0u) |
         ((m & NSEventModifierFlagShift) != 0u ? NV_EVENT_FLAG_MOD_SHIFT : 0u) |
         ((m & NSEventModifierFlagOption) != 0u ? NV_EVENT_FLAG_MOD_ALT : 0u);
}
#endif

}  // namespace nv::apple
