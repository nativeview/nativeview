// macOS top layer on the shared `TopLayerPolicy`: portal out of a clipped ancestor, scrim painted
// with the item's `backdrop_color`, inert (never disabled) content, focus moved into the modal and
// trapped there by Tab, handed back to its opener on close, Escape forwarded (consumed iff an
// overlay owns the close request) and never a host `close`, pointer-DOWN light dismiss vs modal
// barrier vs MANUAL toast pass-through, and keep-alive across close / reopen.
#include <nve/generated/nve_scene_facts.generated.hpp>
#include <nve/text_input/nve_text_input_tables.generated.h>

#include "macos_test_support.hpp"

#import "NveAppleTextInputPlugin.h"
#import "NveAppleTopLayer.h"

namespace {

constexpr uint32_t kCard = 2u, kOverlay = 4u, kBgField = 7u, kModalField = 8u;
constexpr uint8_t kTextInputSlot = 28u;
/// rgba(0, 0, 255, 128) packed `r | g<<8 | b<<16 | a<<24`.
constexpr uint32_t kScrimRgba = 0x80FF0000u;
/// Modality comes from `NVE_OVERLAY_LAYER_MODAL`; these are the dialog's options.
constexpr uint32_t kModal = NVE_OVERLAY_FLAGS_OPEN | NVE_OVERLAY_FLAGS_BACKDROP_SCRIM | NVE_OVERLAY_FLAGS_LIGHT_DISMISS;

uint8_t slot(uint64_t key) { return Nve2FrameBuilder::core_slot(Key64{key}); }

template <size_t N>
std::array<uint32_t, N> defaults(const uint32_t (&d)[N]) {
  std::array<uint32_t, N> a{};
  std::copy(std::begin(d), std::end(d), a.begin());
  return a;
}

/// Root 1 > clipped card 2 (100x50) > {6 "Inside card", overlay 4 (200x120 at 40,60) > {5, field 8},
/// field 7}; text 3 beside the card.
NSData *overlay_scene(uint64_t rev, uint32_t flags, uint8_t layer) {
  Nve2FrameBuilder b(rev);
  if (rev == 1u) {
    b.declare_core_tables()
        .declare({Key64{NVE_TABLE_TEXT_INPUT_KEY}, Key64{NVE_TABLE_TEXT_INPUT_SCHEMA_HASH}, kTextInputSlot,
                  NVE_TABLE_TEXT_INPUT_DENSE == 0, static_cast<uint16_t>(NVE_TABLE_TEXT_INPUT_FLAGS),
                  NVE_TABLE_TEXT_INPUT_DEFAULTS, NVE_TABLE_TEXT_INPUT_WORD_EFFECTS,
                  NVE_TABLE_TEXT_INPUT_STR_WORDS, NVE_TABLE_TEXT_INPUT_RESOURCE_WORDS, "nve.text_input",
                  static_cast<uint8_t>(NVE_TABLE_TEXT_INPUT_REALIZATION_PRIORITY)})
        .create_nodes({1u, kCard, 3u, kOverlay, 5u, 6u, kBgField, kModalField});
    auto lay = defaults(NVE_TABLE_LAYOUT_DEFAULTS);
    b.patch(slot(NVE_TABLE_LAYOUT_KEY), kCard,
            set_field(lay, NVE_TABLE_LAYOUT_WIDTH, 0x42C80000u) | set_field(lay, NVE_TABLE_LAYOUT_HEIGHT, 0x42480000u), lay);
    lay = defaults(NVE_TABLE_LAYOUT_DEFAULTS);
    b.patch(slot(NVE_TABLE_LAYOUT_KEY), kOverlay,
            set_field(lay, NVE_TABLE_LAYOUT_WIDTH, 0x43480000u) | set_field(lay, NVE_TABLE_LAYOUT_HEIGHT, 0x42F00000u) |
                set_field(lay, NVE_TABLE_LAYOUT_INSET_LEFT, 0x42200000u) |
                set_field(lay, NVE_TABLE_LAYOUT_INSET_TOP, 0x42700000u),
            lay);
    auto vis = defaults(NVE_TABLE_VISUAL_DEFAULTS);
    b.patch(slot(NVE_TABLE_VISUAL_KEY), kCard,
            set_field(vis, NVE_TABLE_VISUAL_OVERFLOW_X, NVE_OVERFLOW_HIDDEN) |
                set_field(vis, NVE_TABLE_VISUAL_OVERFLOW_Y, NVE_OVERFLOW_HIDDEN),
            vis);
    for (const uint32_t field : {kBgField, kModalField}) {
      const auto input = defaults(NVE_TABLE_TEXT_INPUT_DEFAULTS);
      b.patch(kTextInputSlot, field, 0u, input);
      b.set_string(kTextInputSlot, field, NVE_TABLE_TEXT_INPUT_VALUE.word, "draft");
      auto inter = defaults(NVE_TABLE_INTERACTION_DEFAULTS);
      b.patch(slot(NVE_TABLE_INTERACTION_KEY), field,
              set_field(inter, NVE_TABLE_INTERACTION_FOCUSABLE, 1u) |
                  set_field(inter, NVE_TABLE_INTERACTION_CAPTURES_TEXT_KEYS, 1u),
              inter);
    }
    b.set_string(slot(NVE_TABLE_TEXT_KEY), 3u, NVE_TABLE_TEXT_TEXT.word, "Background");
    b.set_string(slot(NVE_TABLE_TEXT_KEY), 5u, NVE_TABLE_TEXT_TEXT.word, "Portal content");
    b.set_string(slot(NVE_TABLE_TEXT_KEY), 6u, NVE_TABLE_TEXT_TEXT.word, "Inside card");
    b.set_children(1u, {kCard, 3u});
    b.set_children(kCard, {6u, kOverlay, kBgField});
    b.set_children(kOverlay, {5u, kModalField});
  }
  auto ov = defaults(NVE_TABLE_OVERLAY_DEFAULTS);
  b.patch(slot(NVE_TABLE_OVERLAY_KEY), kOverlay,
          set_field(ov, NVE_TABLE_OVERLAY_OPTIONS, flags) |
              set_field(ov, NVE_TABLE_OVERLAY_LAYER, static_cast<uint32_t>(layer)) |
              set_field(ov, NVE_TABLE_OVERLAY_BACKDROP_COLOR, kScrimRgba),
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

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    RCTNveMacComponentView *view = make_view();
    [view registerTablePlugin:nve::text_input::apple::make_text_input_view_component()];
    NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 400, 300)
                                                   styleMask:NSWindowStyleMaskTitled
                                                     backing:NSBackingStoreBuffered
                                                       defer:NO];
    window.contentView = view;
    NveAppleComponentHost *host = view.nveHost;

    // Closed: the background is interactive; the user focuses a background field.
    CHECK([host submitNve2Frame:overlay_scene(1u, 0u, NVE_OVERLAY_LAYER_MODAL)]);
    NSView *contentCont = [host contentContainerView];
    NveAppleOverlayContainerView *overlayCont = (NveAppleOverlayContainerView *)[host overlayContainerView];
    NSTextField *bgField = (NSTextField *)[view nativeViewForNodeId:kBgField];
    CHECK(contentCont != nil && overlayCont != nil && [bgField isKindOfClass:[NSTextField class]]);
    CHECK(!host.hasOpenModalOverlay && host.closeRequestTargetNodeId == 0u && overlayCont.subviews.count == 0u);
    CHECK([window makeFirstResponder:bgField] && focused(window) == bgField);

    // Modal + scrim + light dismiss: hoisted out of the clipped card, the scrim painted with the
    // item's color, the content inert but enabled, focus moved into the modal.
    CHECK([host submitNve2Frame:overlay_scene(2u, kModal, NVE_OVERLAY_LAYER_MODAL)]);
    NSView *card = [view nativeViewForNodeId:kCard];
    NSView *dialog = [view nativeViewForNodeId:kOverlay];
    NSTextField *modalField = (NSTextField *)[view nativeViewForNodeId:kModalField];
    CHECK(dialog != nil && dialog.superview == overlayCont && ![card.subviews containsObject:dialog]);
    CHECK(near(dialog.frame.origin.x, 40.0) && near(dialog.frame.origin.y, 60.0));
    CHECK(near(dialog.frame.size.width, 200.0) && near(dialog.frame.size.height, 120.0));
    CHECK(host.hasOpenModalOverlay && overlayCont.subviews.count == 2u && overlayCont.subviews[1] == dialog);
    NSView *scrim = overlayCont.subviews[0];
    CHECK([scrim isKindOfClass:[NveAppleOverlayScrimView class]]);
    NSColor *scrimColor = [NSColor colorWithCGColor:scrim.layer.backgroundColor];
    CHECK(scrimColor != nil && near(scrimColor.blueComponent * 255.0, 255.0) && near(scrimColor.redComponent, 0.0) &&
          near(scrimColor.alphaComponent * 255.0, 128.0));
    CHECK([contentCont hitTest:NSMakePoint(10, 10)] == nil && [contentCont accessibilityChildren].count == 0u);
    CHECK(bgField.isEnabled);  // inert, never disabled
    CHECK(focused(window) == modalField && [overlayCont nveIsInActiveLayer:modalField]);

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
    NSString *const esc = @(nve::host::CLOSE_KEY_ESCAPE.data());
    NSString *const back = @(nve::host::CLOSE_KEY_GO_BACK.data());
    CHECK(![host forwardCloseKey:esc down:YES repeat:NO] && ![host forwardCloseKey:esc down:NO repeat:NO]);
    CHECK([host submitNve2Frame:overlay_scene(3u, kModal | NVE_OVERLAY_FLAGS_CLOSE_ON_ESCAPE, NVE_OVERLAY_LAYER_MODAL)]);
    CHECK(host.closeRequestTargetNodeId == kOverlay);
    CHECK(![host forwardCloseKey:esc down:NO repeat:NO]);  // a lone UP: its DOWN went elsewhere
    CHECK([host forwardCloseKey:esc down:YES repeat:NO] && [host forwardCloseKey:esc down:YES repeat:YES]);
    CHECK([host forwardCloseKey:esc down:NO repeat:NO] && ![host forwardCloseKey:esc down:NO repeat:NO]);
    CHECK([host forwardCloseKeyPress:back]);
    CHECK(![host forwardCloseKey:@"Enter" down:YES repeat:NO]);

    // An alert modal (no light dismiss) still swallows outside presses.
    CHECK([host submitNve2Frame:overlay_scene(4u, kModal & ~NVE_OVERLAY_FLAGS_LIGHT_DISMISS, NVE_OVERLAY_LAYER_MODAL)]);
    CHECK([host pressTopLayerAtPoint:CGPointMake(5, 5) hitView:nil]);

    // The overlay turns into a MANUAL toast: no scrim, nothing inert, presses pass through. It is
    // still open, so focus stays in it.
    CHECK([host submitNve2Frame:overlay_scene(5u, NVE_OVERLAY_FLAGS_OPEN | NVE_OVERLAY_FLAGS_MANUAL,
                                              NVE_OVERLAY_LAYER_POPOVER)]);
    CHECK(!host.hasOpenModalOverlay && overlayCont.subviews.count == 1u && overlayCont.nveActiveSubviewStart == 0u);
    CHECK(focused(window) == modalField);
    CHECK([overlayCont hitTest:NSMakePoint(2, 2)] == nil && [contentCont hitTest:NSMakePoint(10, 10)] != nil);
    CHECK(![host pressTopLayerAtPoint:CGPointMake(2, 2) hitView:nil] && host.closeRequestTargetNodeId == 0u);

    // Closed with focus inside: focus returns to its opener. Only a HOISTED root leaves its DOM
    // parent (`f66c51918`): the closed dialog leaves the top layer and stays nested in the content,
    // hidden through its `NONE` box kind (`layer.opacity` 0), not destroyed; reopening reuses the
    // very same views.
    CHECK([host submitNve2Frame:overlay_scene(6u, 0u, NVE_OVERLAY_LAYER_MODAL)]);
    CHECK(focused(window) == bgField);
    CHECK(overlayCont.subviews.count == 0u && dialog.superview != nil && ![dialog isDescendantOf:overlayCont]);
    CHECK([modalField isDescendantOf:view] && dialog.layer.opacity == 0.0f);
    CHECK([view nativeViewForNodeId:kOverlay] == dialog && [view nativeViewForNodeId:kModalField] == modalField);
    CHECK([host submitNve2Frame:overlay_scene(7u, kModal, NVE_OVERLAY_LAYER_MODAL)]);
    CHECK([view nativeViewForNodeId:kOverlay] == dialog && dialog.superview == overlayCont && dialog.layer.opacity > 0.0f);
    CHECK([modalField isDescendantOf:overlayCont] && !modalField.isHiddenOrHasHiddenAncestor);
    CHECK([view nativeViewForNodeId:kModalField] == modalField && [modalField.stringValue isEqualToString:@"draft"]);

    [view.nveHost clearNativeNodeViews];
    CHECK(overlayCont.subviews.count == 0u && !host.hasOpenModalOverlay);
    std::printf("macos_top_layer_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
