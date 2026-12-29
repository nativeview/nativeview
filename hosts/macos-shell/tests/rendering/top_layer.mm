// macOS top layer on the shared `TopLayerPolicy`: portal out of a clipped ancestor, scrim painted
// with the item's `backdrop_color`, inert (never disabled) content, focus moved into the modal and
// trapped there by Tab, handed back to its opener on close, Escape forwarded (consumed iff an
// overlay owns the close request) and never a host `close`, pointer-DOWN light dismiss vs modal
// barrier vs MANUAL toast pass-through, and keep-alive across close / reopen.
#include <nv/generated/nv_scene_facts.generated.hpp>
#include <nv/text_input/nv_text_input_tables.generated.h>

#include <nv/macos_shell/testing/harness.hpp>

#import <nv/text_input/apple/plugin.h>
#import <nv/apple/top_layer.h>

namespace {

constexpr uint32_t kCard = 2u, kOverlay = 4u, kBgField = 7u, kModalField = 8u;
constexpr uint8_t kTextInputSlot = 28u;
/// rgba(0, 0, 255, 128) packed `r | g<<8 | b<<16 | a<<24`.
constexpr uint32_t kScrimRgba = 0x80FF0000u;
/// Modality comes from `NV_OVERLAY_LAYER_MODAL`; these are the dialog's options.
constexpr uint32_t kModal = NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_BACKDROP_SCRIM | NV_OVERLAY_FLAGS_LIGHT_DISMISS;

uint8_t slot(uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); }

template <size_t N>
std::array<uint32_t, N> defaults(const uint32_t (&d)[N]) {
  std::array<uint32_t, N> a{};
  std::copy(std::begin(d), std::end(d), a.begin());
  return a;
}

/// Root 1 > clipped card 2 (100x50) > {6 "Inside card", overlay 4 (200x120 at 40,60) > {5, field 8},
/// field 7}; text 3 beside the card.
NSData *overlay_scene(uint64_t rev, uint32_t flags, uint8_t layer) {
  Nv02FrameBuilder b(rev);
  if (rev == 1u) {
    b.declare_core_tables()
        .declare({Key64{NV_TABLE_TEXT_INPUT_KEY}, Key64{NV_TABLE_TEXT_INPUT_SCHEMA_HASH}, kTextInputSlot,
                  NV_TABLE_TEXT_INPUT_DENSE == 0, static_cast<uint16_t>(NV_TABLE_TEXT_INPUT_FLAGS),
                  NV_TABLE_TEXT_INPUT_DEFAULTS, NV_TABLE_TEXT_INPUT_WORD_EFFECTS,
                  NV_TABLE_TEXT_INPUT_STR_WORDS, NV_TABLE_TEXT_INPUT_RESOURCE_WORDS, "nv.text_input",
                  static_cast<uint8_t>(NV_TABLE_TEXT_INPUT_REALIZATION_PRIORITY)})
        .create_nodes({1u, kCard, 3u, kOverlay, 5u, 6u, kBgField, kModalField});
    auto lay = defaults(NV_TABLE_LAYOUT_DEFAULTS);
    b.patch(slot(NV_TABLE_LAYOUT_KEY), kCard,
            set_field(lay, NV_TABLE_LAYOUT_WIDTH, 0x42C80000u) | set_field(lay, NV_TABLE_LAYOUT_HEIGHT, 0x42480000u), lay);
    lay = defaults(NV_TABLE_LAYOUT_DEFAULTS);
    b.patch(slot(NV_TABLE_LAYOUT_KEY), kOverlay,
            set_field(lay, NV_TABLE_LAYOUT_WIDTH, 0x43480000u) | set_field(lay, NV_TABLE_LAYOUT_HEIGHT, 0x42F00000u) |
                set_field(lay, NV_TABLE_LAYOUT_INSET_LEFT, 0x42200000u) |
                set_field(lay, NV_TABLE_LAYOUT_INSET_TOP, 0x42700000u),
            lay);
    auto vis = defaults(NV_TABLE_VISUAL_DEFAULTS);
    b.patch(slot(NV_TABLE_VISUAL_KEY), kCard,
            set_field(vis, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_HIDDEN) |
                set_field(vis, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_HIDDEN),
            vis);
    for (const uint32_t field : {kBgField, kModalField}) {
      const auto input = defaults(NV_TABLE_TEXT_INPUT_DEFAULTS);
      b.patch(kTextInputSlot, field, 0u, input);
      b.set_string(kTextInputSlot, field, NV_TABLE_TEXT_INPUT_VALUE.word, "draft");
      auto inter = defaults(NV_TABLE_INTERACTION_DEFAULTS);
      b.patch(slot(NV_TABLE_INTERACTION_KEY), field,
              set_field(inter, NV_TABLE_INTERACTION_FOCUSABLE, 1u) |
                  set_field(inter, NV_TABLE_INTERACTION_CAPTURES_TEXT_KEYS, 1u),
              inter);
    }
    b.set_string(slot(NV_TABLE_TEXT_KEY), 3u, NV_TABLE_TEXT_TEXT.word, "Background");
    b.set_string(slot(NV_TABLE_TEXT_KEY), 5u, NV_TABLE_TEXT_TEXT.word, "Portal content");
    b.set_string(slot(NV_TABLE_TEXT_KEY), 6u, NV_TABLE_TEXT_TEXT.word, "Inside card");
    b.set_children(1u, {kCard, 3u});
    b.set_children(kCard, {6u, kOverlay, kBgField});
    b.set_children(kOverlay, {5u, kModalField});
  }
  auto ov = defaults(NV_TABLE_OVERLAY_DEFAULTS);
  b.patch(slot(NV_TABLE_OVERLAY_KEY), kOverlay,
          set_field(ov, NV_TABLE_OVERLAY_OPTIONS, flags) |
              set_field(ov, NV_TABLE_OVERLAY_LAYER, static_cast<uint32_t>(layer)) |
              set_field(ov, NV_TABLE_OVERLAY_BACKDROP_COLOR, kScrimRgba),
          ov);
  const std::vector<uint8_t> frame = b.finish();
  return [NSData dataWithBytes:frame.data() length:frame.size()];
}

/// The view focus is on (a text field edits through the window's field editor).
NSView *focused(NSWindow *window) {
  NSResponder *fr = window.firstResponder;
  if ([fr isKindOfClass:[NSText class]] && [((NSText *)fr).delegate isKindOfClass:[NSView class]]) {
    return (NSView *)((NSText *)fr).delegate;
  }
  return [fr isKindOfClass:[NSView class]] ? (NSView *)fr : nil;
}

void send_tab(NSWindow *window, bool back) {
  NSEvent *tab = [NSEvent keyEventWithType:NSEventTypeKeyDown
                                  location:NSZeroPoint
                             modifierFlags:back ? NSEventModifierFlagShift : 0
                                 timestamp:0
                              windowNumber:window.windowNumber
                                   context:nil
                                characters:@"\t"
               charactersIgnoringModifiers:@"\t"
                                 isARepeat:NO
                                   keyCode:48];
  [NSApp sendEvent:tab];
}

/// AppKit `NSTextField` field-editor (`window.firstResponder` is `NSText` whose delegate is the
/// field) focus transfer and recovery across nested modals and removed openers (unique to AppKit's
/// shared field-editor model; generic focusable boxes are covered by `host-conformance`).
void test_field_editor_modal_focus() {
  constexpr uint32_t kBgField = 2u, kOuter = 3u, kOuterField = 4u, kInner = 5u, kInnerField = 6u;
  RCTNvMacComponentView *view = make_view();
  [view registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 400, 300)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  window.contentView = view;
  NvAppleComponentHost *host = view.nvHost;

  uint64_t rev = 0u;
  auto submit = [&](bool outer_open, bool inner_open, bool remove_opener) -> BOOL {
    Nv02FrameBuilder b(++rev);
    if (rev == 1u) {
      b.declare_core_tables()
          .declare({Key64{NV_TABLE_TEXT_INPUT_KEY}, Key64{NV_TABLE_TEXT_INPUT_SCHEMA_HASH}, kTextInputSlot,
                    NV_TABLE_TEXT_INPUT_DENSE == 0, static_cast<uint16_t>(NV_TABLE_TEXT_INPUT_FLAGS),
                    NV_TABLE_TEXT_INPUT_DEFAULTS, NV_TABLE_TEXT_INPUT_WORD_EFFECTS,
                    NV_TABLE_TEXT_INPUT_STR_WORDS, NV_TABLE_TEXT_INPUT_RESOURCE_WORDS, "nv.text_input",
                    static_cast<uint8_t>(NV_TABLE_TEXT_INPUT_REALIZATION_PRIORITY)})
          .create_nodes({1u, kBgField, kOuter, kOuterField, kInner, kInnerField});
      for (const uint32_t ov_id : {kOuter, kInner}) {
        auto lay = defaults(NV_TABLE_LAYOUT_DEFAULTS);
        b.patch(slot(NV_TABLE_LAYOUT_KEY), ov_id,
                set_field(lay, NV_TABLE_LAYOUT_WIDTH, 0x43480000u) | set_field(lay, NV_TABLE_LAYOUT_HEIGHT, 0x42F00000u),
                lay);
      }
      for (const uint32_t f : {kBgField, kOuterField, kInnerField}) {
        const auto input = defaults(NV_TABLE_TEXT_INPUT_DEFAULTS);
        b.patch(kTextInputSlot, f, 0u, input);
        b.set_string(kTextInputSlot, f, NV_TABLE_TEXT_INPUT_VALUE.word, "v");
        auto inter = defaults(NV_TABLE_INTERACTION_DEFAULTS);
        b.patch(slot(NV_TABLE_INTERACTION_KEY), f,
                set_field(inter, NV_TABLE_INTERACTION_FOCUSABLE, 1u) |
                    set_field(inter, NV_TABLE_INTERACTION_CAPTURES_TEXT_KEYS, 1u),
                inter);
      }
      b.set_children(1u, {kBgField, kOuter});
      b.set_children(kOuter, {kOuterField, kInner});
      b.set_children(kInner, {kInnerField});
    }
    if (remove_opener) {
      b.set_children(1u, {kOuter});
      b.remove_nodes({kBgField});
    }
    for (const auto [id, open] : std::array<std::pair<uint32_t, bool>, 2>{{{kOuter, outer_open}, {kInner, inner_open}}}) {
      auto ov = defaults(NV_TABLE_OVERLAY_DEFAULTS);
      b.patch(slot(NV_TABLE_OVERLAY_KEY), id,
              set_field(ov, NV_TABLE_OVERLAY_OPTIONS, open ? kModal : 0u) |
                  set_field(ov, NV_TABLE_OVERLAY_LAYER, static_cast<uint32_t>(NV_OVERLAY_LAYER_MODAL)),
              ov);
    }
    const std::vector<uint8_t> frame = b.finish();
    return [host submitNv02Frame:[NSData dataWithBytes:frame.data() length:frame.size()]];
  };
  auto is_editing = [&](NSTextField *field) {
    return [window.firstResponder isKindOfClass:[NSText class]] && focused(window) == field;
  };

  CHECK(submit(false, false, false));
  NSTextField *bgField = (NSTextField *)[view nativeViewForNodeId:kBgField];
  NSTextField *outerField = (NSTextField *)[view nativeViewForNodeId:kOuterField];
  NSTextField *innerField = (NSTextField *)[view nativeViewForNodeId:kInnerField];
  CHECK(bgField != nil && outerField != nil && innerField != nil);
  CHECK([window makeFirstResponder:bgField] && is_editing(bgField));

  // Nested modal field-editor transfer and LIFO restoration back through outerField -> bgField.
  CHECK(submit(true, false, false) && is_editing(outerField));
  CHECK(submit(true, true, false) && is_editing(innerField));
  CHECK(submit(true, false, false) && is_editing(outerField));
  CHECK(submit(false, false, false) && is_editing(bgField));

  // Reopen outer modal, remove bgField opener while closing -> blurs cleanly with no stale delegate.
  CHECK(submit(true, false, false) && is_editing(outerField));
  CHECK(submit(false, false, true) && focused(window) == nil);

  [view.nvHost clearNativeNodeViews];
}

/// The native focus follows the focus of the engine: a field with `autofocus` gets it when it comes into the page, also when
/// the page was drawn before it had a window, a field that asks with `focus_request` gets it, and the next one gets it when
/// the focused field goes away.
void test_focus_moves_of_the_engine() {
  constexpr uint32_t kFirst = 2u, kSecond = 3u, kThird = 4u;
  RCTNvMacComponentView *view = make_view();
  [view registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
  NvAppleComponentHost *host = view.nvHost;
  uint64_t rev = 0u;
  const auto field = [](Nv02FrameBuilder &b, uint32_t id, bool autofocus, uint32_t request) {
    auto inter = defaults(NV_TABLE_INTERACTION_DEFAULTS);
    b.patch(slot(NV_TABLE_INTERACTION_KEY), id,
            set_field(inter, NV_TABLE_INTERACTION_FOCUSABLE, 1u) |
                set_field(inter, NV_TABLE_INTERACTION_CAPTURES_TEXT_KEYS, 1u) |
                set_field(inter, NV_TABLE_INTERACTION_AUTOFOCUS, autofocus ? 1u : 0u) |
                set_field(inter, NV_TABLE_INTERACTION_FOCUS_REQUEST, request),
            inter);
  };
  const auto submit = [&](Nv02FrameBuilder &b) -> BOOL {
    const std::vector<uint8_t> frame = b.finish();
    return [host submitNv02Frame:[NSData dataWithBytes:frame.data() length:frame.size()]];
  };
  {
    Nv02FrameBuilder b(++rev);
    b.declare_core_tables()
        .declare({Key64{NV_TABLE_TEXT_INPUT_KEY}, Key64{NV_TABLE_TEXT_INPUT_SCHEMA_HASH}, kTextInputSlot,
                  NV_TABLE_TEXT_INPUT_DENSE == 0, static_cast<uint16_t>(NV_TABLE_TEXT_INPUT_FLAGS),
                  NV_TABLE_TEXT_INPUT_DEFAULTS, NV_TABLE_TEXT_INPUT_WORD_EFFECTS,
                  NV_TABLE_TEXT_INPUT_STR_WORDS, NV_TABLE_TEXT_INPUT_RESOURCE_WORDS, "nv.text_input",
                  static_cast<uint8_t>(NV_TABLE_TEXT_INPUT_REALIZATION_PRIORITY)})
        .create_nodes({1u, kFirst, kSecond, kThird});
    for (const uint32_t id : {kFirst, kSecond, kThird}) {
      b.patch(kTextInputSlot, id, 0u, defaults(NV_TABLE_TEXT_INPUT_DEFAULTS));
      b.set_string(kTextInputSlot, id, NV_TABLE_TEXT_INPUT_VALUE.word, "v");
      field(b, id, id == kSecond, 0u);
    }
    b.set_children(1u, {kFirst, kSecond, kThird});
    CHECK(submit(b));
  }
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 400, 300)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  window.contentView = view;
  const auto is_editing = [&](uint32_t id) {
    return [window.firstResponder isKindOfClass:[NSText class]] && focused(window) == [view nativeViewForNodeId:id];
  };
  CHECK(is_editing(kSecond));

  // A click moves the focus on: the next frame does not bring it back.
  CHECK([window makeFirstResponder:[view nativeViewForNodeId:kFirst]] && is_editing(kFirst));
  {
    Nv02FrameBuilder b(++rev);
    b.set_string(kTextInputSlot, kThird, NV_TABLE_TEXT_INPUT_VALUE.word, "w");
    CHECK(submit(b) && is_editing(kFirst));
  }
  {
    Nv02FrameBuilder b(++rev);
    field(b, kThird, false, 1u);
    CHECK(submit(b) && is_editing(kThird));
  }
  {
    Nv02FrameBuilder b(++rev);
    b.set_children(1u, {kFirst, kSecond});
    b.remove_nodes({kThird});
    CHECK(submit(b) && (is_editing(kFirst) || is_editing(kSecond)));
  }
  [view.nvHost clearNativeNodeViews];
}

void test_retained_overlay_paint() {
  nv::apple::TopLayerHost host;
  NSView *root = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
  root.wantsLayer = YES;
  host.ensure(root);
  NSTextField *label = [NSTextField labelWithString:@"Overlay"];
  label.frame = NSMakeRect(0, 0, 200, 80);
  label.wantsLayer = YES;
  nv::apple::NodeStyle style;
  auto &fill = style.background_gradient.emplace();
  fill.kind = nv::host::BackgroundFill::Kind::Linear;
  fill.angle_deg = 180;
  fill.stops = {{0, nv::host::rgba(255, 0, 0)}, {1, nv::host::rgba(0, 0, 255)}};
  nv::apple::apply_common_layer_style(label.layer, style, label.bounds.size, true);
  CALayer *paint = label.layer.sublayers.firstObject;
  CHECK(paint != nil);
  NvOverlayItem item{};
  item.node_id = 2u;
  item.width = 200.0f;
  item.height = 80.0f;
  std::array<NvOverlayItem, 1> items{item};
  const std::array<NSView *, 1> views{label};
  auto show = [&] {
    host.set(nv::host::TopLayerPolicy(items, {}), views);
    CHECK(label.superview == host.overlay && paint.superlayer == host.overlay.layer);
  };
  show();
  items.front().x = 30;
  items.front().width = 110;
  show();
  CHECK(near(paint.frame.origin.x, 30) && near(paint.bounds.size.width, 110));
  host.set({}, {});
  CHECK(label.superview == nil && paint.superlayer == label.layer);
  show();
  host.clear();
  CHECK(label.superview == nil && paint.superlayer == label.layer);
  nv::apple::remove_layer_style(label.layer);
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    RCTNvMacComponentView *view = make_view();
    [view registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
    NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 400, 300)
                                                   styleMask:NSWindowStyleMaskTitled
                                                     backing:NSBackingStoreBuffered
                                                       defer:NO];
    window.contentView = view;
    NvAppleComponentHost *host = view.nvHost;

    // Closed: the background is interactive; the user focuses a background field.
    CHECK([host submitNv02Frame:overlay_scene(1u, 0u, NV_OVERLAY_LAYER_MODAL)]);
    NSView *contentCont = [host contentContainerView];
    NvAppleOverlayContainerView *overlayCont = (NvAppleOverlayContainerView *)[host overlayContainerView];
    NSTextField *bgField = (NSTextField *)[view nativeViewForNodeId:kBgField];
    CHECK(contentCont != nil && overlayCont != nil && [bgField isKindOfClass:[NSTextField class]]);
    CHECK(!host.hasOpenModalOverlay && host.closeRequestTargetNodeId == 0u && overlayCont.subviews.count == 0u);
    CHECK([window makeFirstResponder:bgField] && focused(window) == bgField);

    // Modal + scrim + light dismiss: hoisted out of the clipped card, the scrim painted with the
    // item's color, the content inert but enabled, focus moved into the modal.
    CHECK([host submitNv02Frame:overlay_scene(2u, kModal, NV_OVERLAY_LAYER_MODAL)]);
    NSView *card = [view nativeViewForNodeId:kCard];
    NSView *dialog = [view nativeViewForNodeId:kOverlay];
    NSTextField *modalField = (NSTextField *)[view nativeViewForNodeId:kModalField];
    CHECK(dialog != nil && dialog.superview == overlayCont && ![card.subviews containsObject:dialog]);
    CHECK(near(dialog.frame.origin.x, 40.0) && near(dialog.frame.origin.y, 60.0));
    CHECK(near(dialog.frame.size.width, 200.0) && near(dialog.frame.size.height, 120.0));
    CHECK(host.hasOpenModalOverlay && overlayCont.subviews.count == 2u && overlayCont.subviews[1] == dialog);
    NSView *scrim = overlayCont.subviews[0];
    CHECK([scrim isKindOfClass:[NvAppleOverlayScrimView class]]);
    NSColor *scrimColor = [NSColor colorWithCGColor:scrim.layer.backgroundColor];
    CHECK(scrimColor != nil && near(scrimColor.blueComponent * 255.0, 255.0) && near(scrimColor.redComponent, 0.0) &&
          near(scrimColor.alphaComponent * 255.0, 128.0));
    CHECK([contentCont hitTest:NSMakePoint(10, 10)] == nil && [contentCont accessibilityChildren].count == 0u);
    CHECK(bgField.isEnabled);  // inert, never disabled
    CHECK(focused(window) == modalField && [overlayCont nvIsInActiveLayer:modalField]);

    // Tab and Shift-Tab stay in the modal (its only key view).
    send_tab(window, false);
    CHECK(focused(window) == modalField);
    send_tab(window, true);
    CHECK(focused(window) == modalField);

    // Pointer DOWN: outside the light-dismiss modal is swallowed (and closes it); inside is not.
    CHECK([host pressTopLayerAtPoint:CGPointMake(5, 5) hitView:nil]);
    CHECK(![host pressTopLayerAtPoint:CGPointMake(100, 100) hitView:modalField]);

    // Escape: a non-escapable modal owns nothing (not consumed); an escapable one consumes the
    // press, its UP included. Either way only plain keys reach the runtime: the host never sends
    // `close`.
    NSString *const esc = @(nv::host::CLOSE_KEY_ESCAPE.data());
    NSString *const back = @(nv::host::CLOSE_KEY_GO_BACK.data());
    const auto key = [&](NSString *k, bool down, uint32_t flags = 0u) {
      return [host forwardKey:k code:nil keyCode:0u flags:flags down:down ? YES : NO];
    };
    CHECK(!key(esc, true) && !key(esc, false));
    CHECK([host submitNv02Frame:overlay_scene(3u, kModal | NV_OVERLAY_FLAGS_CLOSE_ON_ESCAPE, NV_OVERLAY_LAYER_MODAL)]);
    CHECK(host.closeRequestTargetNodeId == kOverlay);
    CHECK(!key(esc, false));  // a lone UP: its DOWN went elsewhere
    CHECK(key(esc, true) && key(esc, true, NV_EVENT_FLAG_MOD_REPEAT));
    CHECK(key(esc, false) && !key(esc, false));
    CHECK([host forwardCloseKeyPress:back]);
    CHECK(!key(@"Enter", true) && !key(@"Enter", false));  // forwarded, never consumed

    // An alert modal (no light dismiss) still swallows outside presses.
    CHECK([host submitNv02Frame:overlay_scene(4u, kModal & ~NV_OVERLAY_FLAGS_LIGHT_DISMISS, NV_OVERLAY_LAYER_MODAL)]);
    CHECK([host pressTopLayerAtPoint:CGPointMake(5, 5) hitView:nil]);

    // The overlay turns into a MANUAL toast: no scrim, nothing inert, presses pass through. It is
    // still open, so focus stays in it.
    CHECK([host submitNv02Frame:overlay_scene(5u, NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_MANUAL,
                                              NV_OVERLAY_LAYER_POPOVER)]);
    CHECK(!host.hasOpenModalOverlay && overlayCont.subviews.count == 1u && overlayCont.nvActiveSubviewStart == 0u);
    CHECK(focused(window) == modalField);
    CHECK([overlayCont hitTest:NSMakePoint(2, 2)] == nil && [contentCont hitTest:NSMakePoint(10, 10)] != nil);
    CHECK(![host pressTopLayerAtPoint:CGPointMake(2, 2) hitView:nil] && host.closeRequestTargetNodeId == 0u);

    // Closed with focus inside: focus returns to its opener. Only a HOISTED root leaves its DOM
    // parent (`f66c51918`): the closed dialog leaves the top layer and stays nested in the content,
    // hidden through its `NONE` box kind (`layer.opacity` 0), not destroyed; reopening reuses the
    // very same views.
    CHECK([host submitNv02Frame:overlay_scene(6u, 0u, NV_OVERLAY_LAYER_MODAL)]);
    CHECK(focused(window) == bgField);
    CHECK(overlayCont.subviews.count == 0u && dialog.superview != nil && ![dialog isDescendantOf:overlayCont]);
    CHECK([modalField isDescendantOf:view] && dialog.layer.opacity == 0.0f);
    CHECK([view nativeViewForNodeId:kOverlay] == dialog && [view nativeViewForNodeId:kModalField] == modalField);
    CHECK([host submitNv02Frame:overlay_scene(7u, kModal, NV_OVERLAY_LAYER_MODAL)]);
    CHECK([view nativeViewForNodeId:kOverlay] == dialog && dialog.superview == overlayCont && dialog.layer.opacity > 0.0f);
    CHECK([modalField isDescendantOf:overlayCont] && !modalField.isHiddenOrHasHiddenAncestor);
    CHECK([view nativeViewForNodeId:kModalField] == modalField && [modalField.stringValue isEqualToString:@"draft"]);

    [view.nvHost clearNativeNodeViews];
    CHECK(overlayCont.subviews.count == 0u && !host.hasOpenModalOverlay);
    test_retained_overlay_paint();
    test_field_editor_modal_focus();
    test_focus_moves_of_the_engine();
    std::printf("macos_top_layer_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
