// AppKit raw pointer forwarding regression suite (Rank 5 P5c review findings #2, #6, #11, #17, #20):
// - `_forwardMouseEvent:` with `NSEventTypeMouseMoved` and `NSEventTypeMouseExited` never throws
//   `NSInternalInconsistencyException` from `-[NSEvent pressure]`.
// - Spurious `NSEventTypeMouseExited` inside `overlay.bounds` is ignored; real exit outside
//   `overlay.bounds` emits `POINTER_LEAVE`.
// - Raw release over a non-pressable hover node never leaves `_rawPointerHandledRelease` sticky
//   across run-loop ticks, so subsequent accessibility / programmatic clicks still fire.
// - Raw primary click on a pressable button emits `Press` once and tracks W3C `buttons` across chords.
#include <nv/macos_shell/testing/harness.hpp>

#import <nv/apple/top_layer.h>

#include <algorithm>
#include <array>
#include <vector>

@interface NvAppleComponentHost (RawPointerTesting)
- (BOOL)_forwardMouseEvent:(NSEvent *)event;
- (BOOL)_consumeRawPointerRelease;
- (uint32_t)_dispatchPointerRawKind:(NvInteractionEvent)kind
                              point:(CGPoint)point
                          pointerId:(uint32_t)pointerId
                        pointerType:(uint8_t)pointerType
                             button:(uint8_t)button
                            buttons:(uint16_t)buttons
                           pressure:(float)pressure
                        timestampUs:(uint64_t)timestampUs;
@end

namespace {

constexpr uint32_t kHoverBox = 2u;
constexpr uint32_t kButton = 3u;

struct RecordedEvent {
  uint32_t kind;
  uint32_t node;
  uint16_t buttons;
};

struct RawPointerTestApp {
  static inline std::vector<RecordedEvent> g_events;
  std::vector<uint8_t> frame_;
  bool built_ = false;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch_events, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }

  static NvAppHandle create(uint32_t) { return new RawPointerTestApp(); }
  static void destroy(NvAppHandle h) { delete static_cast<RawPointerTestApp *>(h); }

  static NvBufferSlice render(NvAppHandle h, uint64_t) {
    auto *app = static_cast<RawPointerTestApp *>(h);
    if (app->built_) return NvBufferSlice{nullptr, 0u};
    app->built_ = true;
    auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
    auto defaults_lay = []() {
      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> a{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), a.begin());
      return a;
    };
    auto defaults_inter = []() {
      std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> a{};
      std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), a.begin());
      return a;
    };
    Nv02FrameBuilder b(1u);
    b.declare_core_tables().create_nodes({1u, kHoverBox, kButton});
    auto root_lay = defaults_lay();
    b.patch(slot(NV_TABLE_LAYOUT_KEY), 1u,
            set_field(root_lay, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN), root_lay);

    const uint32_t hover_listeners =
        (1u << NV_INTERACTION_EVENT_POINTER_DOWN) | (1u << NV_INTERACTION_EVENT_POINTER_MOVE) |
        (1u << NV_INTERACTION_EVENT_POINTER_UP) | (1u << NV_INTERACTION_EVENT_POINTER_ENTER) |
        (1u << NV_INTERACTION_EVENT_POINTER_LEAVE);
    const uint32_t btn_listeners = hover_listeners | (1u << NV_INTERACTION_EVENT_PRESS);

    for (const uint32_t id : {kHoverBox, kButton}) {
      auto lay = defaults_lay();
      b.patch(slot(NV_TABLE_LAYOUT_KEY), id,
              set_field(lay, NV_TABLE_LAYOUT_WIDTH, 0x42C80000u) |   // 100.0
                  set_field(lay, NV_TABLE_LAYOUT_HEIGHT, 0x42480000u),  // 50.0
              lay);
      auto inter = defaults_inter();
      inter[NV_TABLE_INTERACTION_EVENTS_WORD] = id == kButton ? btn_listeners : hover_listeners;
      b.patch(slot(NV_TABLE_INTERACTION_KEY), id, 1u << NV_TABLE_INTERACTION_EVENTS_WORD, inter);
    }
    b.set_children(1u, {kHoverBox, kButton});
    app->frame_ = b.finish();
    return NvBufferSlice{app->frame_.data(), app->frame_.size()};
  }

  static uint32_t dispatch_events(NvAppHandle, NvEventBatch batch) {
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (ev.table == NV_TABLE_INTERACTION_KEY) {
        g_events.push_back(RecordedEvent{
            ev.event,
            ev.node & 0x00FFFFFFu,
            static_cast<uint16_t>(ev.payload[3] & 0xFFFFu),
        });
      }
    }
    return 0u;
  }
};

NSEvent *make_mouse_event(NSEventType type, NSPoint window_pt, NSWindow *window, NSTimeInterval ts) {
  return [NSEvent mouseEventWithType:type
                            location:window_pt
                       modifierFlags:0
                           timestamp:ts
                        windowNumber:window.windowNumber
                             context:nil
                         eventNumber:1
                          clickCount:1
                            pressure:(type == NSEventTypeMouseMoved ? 0.0f : 1.0f)];
}

NSEvent *make_exit_event(NSPoint window_pt, NSWindow *window, NSTimeInterval ts) {
  return [NSEvent enterExitEventWithType:NSEventTypeMouseExited
                                location:window_pt
                           modifierFlags:0
                               timestamp:ts
                            windowNumber:window.windowNumber
                                 context:nil
                             eventNumber:2
                          trackingNumber:1
                                userData:nullptr];
}

size_t count_events(uint32_t kind, uint32_t node) {
  return static_cast<size_t>(std::count_if(RawPointerTestApp::g_events.begin(), RawPointerTestApp::g_events.end(),
                                           [&](const RecordedEvent &e) { return e.kind == kind && e.node == node; }));
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    RCTNvMacComponentView *view = macos_test::make_view();
    NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 400, 300)
                                                   styleMask:NSWindowStyleMaskTitled
                                                     backing:NSBackingStoreBuffered
                                                       defer:NO];
    window.contentView = view;
    [view layoutSubtreeIfNeeded];
    NvAppleComponentHost *host = view.nvHost;
    CHECK([host attachInterface:&RawPointerTestApp::get_interface surfaceId:1u]);
    [host updateSurfaceWidth:400.0f height:300.0f scaleFactor:1.0f];

    NSView *overlay = [host overlayContainerView];
    CHECK(overlay != nil);
    auto win_pt = [&](CGFloat x, CGFloat y) -> NSPoint {
      return [overlay convertPoint:NSMakePoint(x, y) toView:nil];
    };

    // 1. NSEventTypeMouseMoved must NOT throw from `-[NSEvent pressure]` and must deliver hover move.
    RawPointerTestApp::g_events.clear();
    @try {
      (void)[host _forwardMouseEvent:make_mouse_event(NSEventTypeMouseMoved, win_pt(25, 25), window, 1.0)];
    } @catch (NSException *ex) {
      std::fprintf(stderr, "Unexpected exception on NSEventTypeMouseMoved: %s\n", ex.reason.UTF8String);
      ++g_failures;
    }
    CHECK(count_events(NV_INTERACTION_EVENT_POINTER_ENTER, kHoverBox) == 1u);
    CHECK(count_events(NV_INTERACTION_EVENT_POINTER_MOVE, kHoverBox) == 1u);

    // 2. Spurious NSEventTypeMouseExited while still inside overlay.bounds must NOT throw or emit POINTER_LEAVE.
    RawPointerTestApp::g_events.clear();
    @try {
      (void)[host _forwardMouseEvent:make_exit_event(win_pt(30, 25), window, 1.1)];
    } @catch (NSException *ex) {
      std::fprintf(stderr, "Unexpected exception on NSEventTypeMouseExited (inside): %s\n", ex.reason.UTF8String);
      ++g_failures;
    }
    CHECK(count_events(NV_INTERACTION_EVENT_POINTER_LEAVE, kHoverBox) == 0u);

    // 3. Real NSEventTypeMouseExited outside overlay.bounds emits POINTER_LEAVE without throwing.
    @try {
      (void)[host _forwardMouseEvent:make_exit_event(win_pt(-10, -10), window, 1.2)];
    } @catch (NSException *ex) {
      std::fprintf(stderr, "Unexpected exception on NSEventTypeMouseExited (outside): %s\n", ex.reason.UTF8String);
      ++g_failures;
    }
    CHECK(count_events(NV_INTERACTION_EVENT_POINTER_LEAVE, kHoverBox) == 1u);

    // 4. Raw release on non-pressable kHoverBox must NOT keep `_consumeRawPointerRelease` sticky after one run-loop tick.
    RawPointerTestApp::g_events.clear();
    (void)[host _forwardMouseEvent:make_mouse_event(NSEventTypeLeftMouseDown, win_pt(25, 25), window, 2.0)];
    const BOOL hover_swallowed = [host _forwardMouseEvent:make_mouse_event(NSEventTypeLeftMouseUp, win_pt(25, 25), window, 2.05)];
    CHECK(!hover_swallowed);
    CHECK(count_events(NV_INTERACTION_EVENT_POINTER_UP, kHoverBox) == 1u);
    // Spin main queue one tick so the scoped release suppression expires (no sticky flag for VoiceOver / programmatic click).
    // Asking takes the flag back too, so the tick is measured by a block queued behind it.
    __block BOOL ticked = NO;
    dispatch_async(dispatch_get_main_queue(), ^{ ticked = YES; });
    CHECK(macos_test::run_loop_until(^bool { return ticked; }));
    CHECK(![host _consumeRawPointerRelease]);

    // 5. Raw primary click on pressable kButton emits exactly one Press and prevents duplicate recognizer press.
    RawPointerTestApp::g_events.clear();
    (void)[host _forwardMouseEvent:make_mouse_event(NSEventTypeLeftMouseDown, win_pt(25, 75), window, 3.0)];
    const BOOL btn_swallowed = [host _forwardMouseEvent:make_mouse_event(NSEventTypeLeftMouseUp, win_pt(25, 75), window, 3.05)];
    CHECK(count_events(NV_INTERACTION_EVENT_PRESS, kButton) == 1u);
    CHECK(btn_swallowed || [host _consumeRawPointerRelease]);
    CHECK(![host _consumeRawPointerRelease]);

    // 6. Event-tracked buttons mask across chorded Left+Right down/up (no live [NSEvent pressedMouseButtons]).
    RawPointerTestApp::g_events.clear();
    (void)[host _forwardMouseEvent:make_mouse_event(NSEventTypeLeftMouseDown, win_pt(25, 25), window, 4.0)];
    (void)[host _forwardMouseEvent:make_mouse_event(NSEventTypeRightMouseDown, win_pt(25, 25), window, 4.01)];
    (void)[host _forwardMouseEvent:make_mouse_event(NSEventTypeLeftMouseUp, win_pt(25, 25), window, 4.02)];
    (void)[host _forwardMouseEvent:make_mouse_event(NSEventTypeRightMouseUp, win_pt(25, 25), window, 4.03)];
    std::vector<uint16_t> masks;
    for (const RecordedEvent &e : RawPointerTestApp::g_events) {
      if (e.kind == NV_INTERACTION_EVENT_POINTER_DOWN || e.kind == NV_INTERACTION_EVENT_POINTER_UP) {
        masks.push_back(e.buttons);
      }
    }
    const std::vector<uint16_t> expected_masks{1u, 3u, 2u, 0u};
    CHECK(masks == expected_masks);

    // 7. A touch cancelled while views reconcile ends before the next one, which stays primary and presses.
    RawPointerTestApp::g_events.clear();
    auto touch = [&](NvInteractionEvent kind, uint32_t id, uint16_t buttons, uint64_t ts) {
      (void)[host _dispatchPointerRawKind:kind point:CGPointMake(25, 75) pointerId:id pointerType:NV_POINTER_TYPE_TOUCH
                                   button:0u buttons:buttons pressure:0.0f timestampUs:ts];
    };
    touch(NV_INTERACTION_EVENT_POINTER_DOWN, 41u, 1u, 5000000u);
    [host setValue:@YES forKey:@"reconciling"];
    touch(NV_INTERACTION_EVENT_POINTER_CANCEL, 41u, 0u, 5010000u);
    [host setValue:@NO forKey:@"reconciling"];
    touch(NV_INTERACTION_EVENT_POINTER_DOWN, 42u, 1u, 5020000u);
    touch(NV_INTERACTION_EVENT_POINTER_UP, 42u, 0u, 5060000u);
    CHECK(count_events(NV_INTERACTION_EVENT_PRESS, kButton) == 1u);

    std::printf("macos_raw_pointer_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
