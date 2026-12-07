// Real AppKit `performKeyEquivalent:` coverage: Cmd/Ctrl global shortcuts outside text fields
// (consumed -> YES with exact W3C key/code/modifiers, unconsumed -> NO delegating to AppKit menu)
// plus preservation of NSText field-editor editing shortcuts (Cmd+C/V/X/A/Z) when a text field is
// first responder.
#include <nv/text_input/nv_text_input_tables.generated.h>

#include <nv/macos_shell/testing/harness.hpp>

#import <nv/text_input/apple/plugin.h>

#include <string>
#include <vector>

namespace {

constexpr uint32_t kBox = 2u;
constexpr uint32_t kField = 3u;
constexpr uint8_t kTextInputSlot = 28u;

struct RecordedKey {
  uint32_t node = 0u;
  uint32_t flags = 0u;
  std::string key;
  std::string code;
  bool consumed = false;
};

struct ShortcutAppState {
  std::vector<uint8_t> frame;
  bool rendered = false;
  std::vector<RecordedKey> keys;
};

ShortcutAppState *g_app = nullptr;

std::vector<uint8_t> build_shortcut_scene() {
  auto core_slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
  Nv02FrameBuilder b(1u);
  b.declare_core_tables()
      .declare({Key64{NV_TABLE_TEXT_INPUT_KEY}, Key64{NV_TABLE_TEXT_INPUT_SCHEMA_HASH}, kTextInputSlot,
                NV_TABLE_TEXT_INPUT_DENSE == 0, static_cast<uint16_t>(NV_TABLE_TEXT_INPUT_FLAGS),
                NV_TABLE_TEXT_INPUT_DEFAULTS, NV_TABLE_TEXT_INPUT_WORD_EFFECTS,
                NV_TABLE_TEXT_INPUT_STR_WORDS, NV_TABLE_TEXT_INPUT_RESOURCE_WORDS, "nv.text_input",
                static_cast<uint8_t>(NV_TABLE_TEXT_INPUT_REALIZATION_PRIORITY)})
      .create_nodes({1u, kBox, kField});

  std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
  std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
  b.patch(core_slot(NV_TABLE_LAYOUT_KEY), kBox,
          set_field(lay, NV_TABLE_LAYOUT_WIDTH, 0x42C80000u) | set_field(lay, NV_TABLE_LAYOUT_HEIGHT, 0x42200000u),
          lay);
  b.patch(core_slot(NV_TABLE_LAYOUT_KEY), kField,
          set_field(lay, NV_TABLE_LAYOUT_WIDTH, 0x43480000u) | set_field(lay, NV_TABLE_LAYOUT_HEIGHT, 0x41E00000u),
          lay);

  std::array<uint32_t, NV_TABLE_TEXT_INPUT_WORDS> input{};
  std::copy(std::begin(NV_TABLE_TEXT_INPUT_DEFAULTS), std::end(NV_TABLE_TEXT_INPUT_DEFAULTS), input.begin());
  b.patch(kTextInputSlot, kField, 0u, input);
  b.set_string(kTextInputSlot, kField, NV_TABLE_TEXT_INPUT_VALUE.word, "hello");

  std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
  std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
  b.patch(core_slot(NV_TABLE_INTERACTION_KEY), kBox, set_field(inter, NV_TABLE_INTERACTION_FOCUSABLE, 1u), inter);
  b.patch(core_slot(NV_TABLE_INTERACTION_KEY), kField,
          set_field(inter, NV_TABLE_INTERACTION_FOCUSABLE, 1u) |
              set_field(inter, NV_TABLE_INTERACTION_CAPTURES_TEXT_KEYS, 1u),
          inter);

  b.set_children(1u, {kBox, kField});
  return b.finish();
}

NvAppHandle shortcut_create(uint32_t /*surface_id*/) {
  auto *st = new ShortcutAppState();
  st->frame = build_shortcut_scene();
  g_app = st;
  return st;
}

void shortcut_destroy(NvAppHandle h) {
  auto *st = static_cast<ShortcutAppState *>(h);
  if (g_app == st) g_app = nullptr;
  delete st;
}

NvBufferSlice shortcut_render(NvAppHandle h, uint64_t /*frame_id*/) {
  auto *st = static_cast<ShortcutAppState *>(h);
  if (st->rendered) return NvBufferSlice{nullptr, 0u};
  st->rendered = true;
  return NvBufferSlice{st->frame.data(), st->frame.size()};
}

uint32_t shortcut_dispatch(NvAppHandle h, NvEventBatch batch) {
  auto *st = static_cast<ShortcutAppState *>(h);
  bool any_consumed = false;
  for (const NvEvent &ev : nv::host::batch_events(batch)) {
    if (!nv::host::is_interaction_event(ev, NV_INTERACTION_EVENT_KEY_DOWN)) continue;
    const auto key = nv::host::event_key(ev, batch);
    const auto code = nv::host::event_code(ev, batch);
    const bool meta = (ev.flags & NV_EVENT_FLAG_MOD_META) != 0u;
    const bool shift = (ev.flags & NV_EVENT_FLAG_MOD_SHIFT) != 0u;
    const bool ctrl = (ev.flags & NV_EVENT_FLAG_MOD_CTRL) != 0u;
    const bool consume =
        (meta && !shift && !ctrl && (key == "k" || key == "1")) ||
        (meta && shift && !ctrl && (key == "P" || key == "p")) ||
        (ctrl && !meta && !shift && key == "k");
    st->keys.push_back(RecordedKey{ev.node, ev.flags, std::string(key), std::string(code), consume});
    if (consume) any_consumed = true;
  }
  return any_consumed ? 1u : 0u;
}

const void *shortcut_get_interface(uint32_t id) {
  static const NvSurfaceApi kSurface{
      shortcut_create,
      shortcut_destroy,
      shortcut_render,
      shortcut_dispatch,
      nullptr,
      nullptr,
  };
  return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
}

NSEvent *make_key_equiv(NSWindow *window,
                        NSString *chars,
                        NSString *ignoringMods,
                        unsigned short keyCode,
                        NSEventModifierFlags flags,
                        NSTimeInterval timestamp = 1.0) {
  return [NSEvent keyEventWithType:NSEventTypeKeyDown
                          location:NSZeroPoint
                     modifierFlags:flags
                         timestamp:timestamp
                      windowNumber:window.windowNumber
                           context:nil
                        characters:chars
       charactersIgnoringModifiers:ignoringMods
                         isARepeat:NO
                           keyCode:keyCode];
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
    CHECK([view attachNvInterface:shortcut_get_interface surfaceId:1u]);
    [view renderNvFrame];
    CHECK(g_app != nullptr);

    NSView *box = [view nativeViewForNodeId:kBox];
    NSTextField *field = (NSTextField *)[view nativeViewForNodeId:kField];
    CHECK(box != nil && [field isKindOfClass:[NSTextField class]]);

    // 1. Outside text fields (no text field focused: window itself is first responder).
    CHECK([window makeFirstResponder:window]);
    g_app->keys.clear();

    constexpr uint32_t kModMask = NV_EVENT_FLAG_MOD_META | NV_EVENT_FLAG_MOD_CTRL |
                                  NV_EVENT_FLAG_MOD_SHIFT | NV_EVENT_FLAG_MOD_ALT |
                                  NV_EVENT_FLAG_MOD_REPEAT;
    // Cmd+K consumed -> performKeyEquivalent returns YES and dispatches keyDown with MOD_META.
    NSEvent *cmdK = make_key_equiv(window, @"k", @"k", 40u, NSEventModifierFlagCommand);
    CHECK([window performKeyEquivalent:cmdK]);
    CHECK(g_app->keys.size() == 1u);
    CHECK(g_app->keys.back().key == "k");
    CHECK(g_app->keys.back().code == "KeyK");
    CHECK((g_app->keys.back().flags & kModMask) == NV_EVENT_FLAG_MOD_META);
    CHECK(g_app->keys.back().consumed);

    // Cmd+Shift+P on a non-text container first responder -> consumed with MOD_META | MOD_SHIFT.
    CHECK([window makeFirstResponder:box]);
    NSEvent *cmdShiftP = make_key_equiv(window, @"P", @"P", 35u, NSEventModifierFlagCommand | NSEventModifierFlagShift);
    CHECK([window performKeyEquivalent:cmdShiftP]);
    CHECK(g_app->keys.size() == 2u);
    CHECK(g_app->keys.back().key == "P");
    CHECK(g_app->keys.back().code == "KeyP");
    CHECK((g_app->keys.back().flags & kModMask) == (NV_EVENT_FLAG_MOD_META | NV_EVENT_FLAG_MOD_SHIFT));

    // Cmd+1 -> consumed with Digit1 + MOD_META.
    NSEvent *cmd1 = make_key_equiv(window, @"1", @"1", 18u, NSEventModifierFlagCommand);
    CHECK([window performKeyEquivalent:cmd1]);
    CHECK(g_app->keys.size() == 3u);
    CHECK(g_app->keys.back().key == "1");
    CHECK(g_app->keys.back().code == "Digit1");
    CHECK((g_app->keys.back().flags & kModMask) == NV_EVENT_FLAG_MOD_META);

    // Ctrl+K (macOS delivers ASCII 0x0B control char in event.characters, "k" in charactersIgnoringModifiers).
    NSEvent *ctrlK = make_key_equiv(window, @"\x0b", @"k", 40u, NSEventModifierFlagControl);
    CHECK([window performKeyEquivalent:ctrlK]);
    CHECK(g_app->keys.size() == 4u);
    CHECK(g_app->keys.back().key == "k");
    CHECK(g_app->keys.back().code == "KeyK");
    CHECK((g_app->keys.back().flags & kModMask) == NV_EVENT_FLAG_MOD_CTRL);

    // Unconsumed AppKit menu shortcuts (Cmd+Q, Cmd+W) MUST return NO so AppKit handles them.
    NSEvent *cmdQ = make_key_equiv(window, @"q", @"q", 12u, NSEventModifierFlagCommand, 2.0);
    NSEvent *cmdW = make_key_equiv(window, @"w", @"w", 13u, NSEventModifierFlagCommand, 3.0);
    CHECK(![window performKeyEquivalent:cmdQ]);
    CHECK(![window performKeyEquivalent:cmdW]);
    CHECK(g_app->keys.size() == 6u);
    CHECK(!g_app->keys[4].consumed && !g_app->keys[5].consumed);

    // 1b. Real `[window sendEvent:]` and full AppKit two-phase (`performKeyEquivalent:` ->
    //     `[window sendEvent:]`) paths MUST NEVER double-dispatch unconsumed or consumed chords!
    auto dispatch_appkit_two_phase = [&](NSEvent *ev) {
      if (![window performKeyEquivalent:ev]) {
        [window sendEvent:ev];
      }
    };
    CHECK([window makeFirstResponder:box]);
    const size_t beforeSendUnconsumedCtrl = g_app->keys.size();
    NSEvent *ctrlJ = make_key_equiv(window, @"\x0a", @"j", 38u, NSEventModifierFlagControl, 4.0);
    [window sendEvent:ctrlJ];
    CHECK(g_app->keys.size() == beforeSendUnconsumedCtrl + 1u);
    CHECK(g_app->keys.back().key == "j" && !g_app->keys.back().consumed);

    // Two-phase unconsumed Ctrl+J (performKeyEquivalent returns NO -> falls through to sendEvent/keyDown).
    const size_t beforeTwoPhaseCtrl = g_app->keys.size();
    dispatch_appkit_two_phase(make_key_equiv(window, @"\x0a", @"j", 38u, NSEventModifierFlagControl, 4.5));
    CHECK(g_app->keys.size() == beforeTwoPhaseCtrl + 1u);
    CHECK(g_app->keys.back().key == "j" && !g_app->keys.back().consumed);

    const size_t beforeSendUnconsumedCmd = g_app->keys.size();
    NSEvent *cmdJ = make_key_equiv(window, @"j", @"j", 38u, NSEventModifierFlagCommand, 5.0);
    dispatch_appkit_two_phase(cmdJ);
    CHECK(g_app->keys.size() == beforeSendUnconsumedCmd + 1u);
    CHECK(g_app->keys.back().key == "j" && !g_app->keys.back().consumed);

    // Real `[window sendEvent:]` with consumed Cmd+K and Ctrl+K dispatches exactly once each.
    const size_t beforeSendConsumed = g_app->keys.size();
    [window sendEvent:make_key_equiv(window, @"k", @"k", 40u, NSEventModifierFlagCommand, 6.0)];
    [window sendEvent:make_key_equiv(window, @"\x0b", @"k", 40u, NSEventModifierFlagControl, 7.0)];
    CHECK(g_app->keys.size() == beforeSendConsumed + 2u);
    CHECK(g_app->keys[beforeSendConsumed].consumed);
    CHECK(g_app->keys[beforeSendConsumed + 1u].consumed);

    // Cmd+Escape / Ctrl+Escape MUST NOT be intercepted by `performKeyEquivalent:` (no spurious
    // close-request handling there; reaches `keyDown:` once via `sendEvent:`).
    NSEvent *cmdEsc = make_key_equiv(window, @"\x1b", @"\x1b", 53u, NSEventModifierFlagCommand, 8.0);
    NSEvent *ctrlEsc = make_key_equiv(window, @"\x1b", @"\x1b", 53u, NSEventModifierFlagControl, 9.0);
    const size_t beforeEsc = g_app->keys.size();
    CHECK(![window performKeyEquivalent:cmdEsc]);
    CHECK(![window performKeyEquivalent:ctrlEsc]);
    CHECK(g_app->keys.size() == beforeEsc);
    [window sendEvent:cmdEsc];
    CHECK(g_app->keys.size() == beforeEsc + 1u);
    CHECK(g_app->keys.back().key == "Escape");

    // 2. Inside focused text field (NSText field editor is first responder):
    //    standard editing, Emacs Ctrl-*, and Cmd+navigation/deletion chords are NEVER hijacked.
    CHECK([window makeFirstResponder:field]);
    CHECK([window.firstResponder isKindOfClass:[NSText class]]);
    const size_t beforeEdit = g_app->keys.size();
    struct EditKey {
      NSString *ch;
      NSString *raw;
      unsigned short code;
      NSEventModifierFlags mods;
    };
    const EditKey editKeys[] = {
        {@"c", @"c", 8u, NSEventModifierFlagCommand},
        {@"v", @"v", 9u, NSEventModifierFlagCommand},
        {@"x", @"x", 7u, NSEventModifierFlagCommand},
        {@"a", @"a", 0u, NSEventModifierFlagCommand},
        {@"z", @"z", 6u, NSEventModifierFlagCommand},
        {@"Z", @"Z", 6u, NSEventModifierFlagCommand | NSEventModifierFlagShift},
        {@"\x0b", @"k", 40u, NSEventModifierFlagControl},
        {@"\x01", @"a", 0u, NSEventModifierFlagControl},
        {@"\x05", @"e", 14u, NSEventModifierFlagControl},
        {@"\x08", @"\x08", 51u, NSEventModifierFlagCommand},
        {@"\x7f", @"\x7f", 117u, NSEventModifierFlagCommand},
        {@"\uF702", @"\uF702", 123u, NSEventModifierFlagCommand},
        {@"\uF703", @"\uF703", 124u, NSEventModifierFlagCommand},
        {@"\uF702", @"\uF702", 123u, NSEventModifierFlagCommand | NSEventModifierFlagShift},
    };
    NSTimeInterval ts = 10.0;
    for (const auto &ek : editKeys) {
      NSEvent *ev = make_key_equiv(window, ek.ch, ek.raw, ek.code, ek.mods, ts);
      ts += 1.0;
      (void)[window performKeyEquivalent:ev];
    }
    CHECK(g_app->keys.size() == beforeEdit);

    // Non-editing app shortcut (Cmd+K) still works from inside a text field via AppKit two-phase
    // routing, while Cmd+Q returns NO without double-dispatching.
    dispatch_appkit_two_phase(make_key_equiv(window, @"k", @"k", 40u, NSEventModifierFlagCommand, 40.0));
    CHECK(g_app->keys.size() == beforeEdit + 1u);
    CHECK(g_app->keys.back().key == "k" && g_app->keys.back().consumed);
    CHECK(![window performKeyEquivalent:make_key_equiv(window, @"q", @"q", 12u, NSEventModifierFlagCommand, 41.0)]);

    [view teardownNvSession];
  }
  return g_failures == 0 ? 0 : 1;
}
