// `nv.text_input` selection core: payload codec, `ControlledSelection` echo suppression, controlled
// `selection_gen` apply / IME defer / replay, and the selection-aware `dispatch_controlled_edit`
// (sync edit verdicts that reject or transform an edit while publishing a new selection).
#include <nv/text_input/controlled.hpp>
#include <nv/text_input/offsets.hpp>
#include <nv/text_input/selection.hpp>

#include <array>
#include <cassert>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>

void test_text_input_selection_suite();

namespace {

using namespace nv::text_input;

/// A fake native widget: displayed text + selection; host writes put the caret at the end (as
/// `SetWindowTextW` + `EM_SETSEL(end)` / `QLineEdit::setText` do).
struct Widget {
  ControlledText text;
  ControlledSelection selection;
  std::string shown;
  TextSelection sel;
  int text_writes = 0;
  int sel_writes = 0;
};

struct WidgetIo {
  Widget& w;
  [[nodiscard]] std::string text() const { return w.shown; }
  [[nodiscard]] TextSelection read(std::string_view) const { return w.sel; }
  void write(std::string_view displayed, TextSelection clamped) const {
    assert(clamped == clamp_text_selection(displayed, clamped));
    w.sel = clamped;
    ++w.sel_writes;
  }
};

void write_text(Widget& w, std::string_view value) {
  w.shown = std::string(value);
  const auto end = static_cast<uint32_t>(w.shown.size());
  w.sel = {end, end};
  ++w.text_writes;
}

/// Mirrors a leaf `sync_batch` step: publish `value` (+ `value_gen`), then the selection request.
void sync(Widget& w, std::string_view value, uint32_t value_gen, SelectionRequest req, bool composing = false) {
  bool written = false;
  if (!composing && w.text.app_published_with_gen(value, value_gen, w.shown)) {
    const auto scope = w.text.host_write();
    write_text(w, value);
    written = true;
  }
  sync_controlled_selection(w.selection, req, composing, written, WidgetIo{w});
}

void test_payload_codec_and_clamp() {
  const std::array<uint32_t, 6> zero_filled{};
  assert(!decode_selection_payload(zero_filled).has_value());
  const auto p00 = encode_selection_payload({0u, 0u});
  assert(p00[0] == 0u && p00[1] == 0u && p00[2] == NV_TEXT_INPUT_EVENT_SELECTION_PRESENT);
  const auto d00 = decode_selection_payload(p00);
  assert(d00.has_value() && d00->is_collapsed() && d00->anchor == 0u);
  const auto d_rev = decode_selection_payload(encode_selection_payload({10u, 3u}));
  assert(d_rev.has_value() && d_rev->anchor == 10u && d_rev->focus == 3u && !d_rev->is_collapsed());
  assert(d_rev->min_offset() == 3u && d_rev->max_offset() == 10u);

  const std::string emoji = "a\xF0\x9F\x98\x80z";  // [0,1) 'a', [1,5) U+1F600, [5,6) 'z'
  assert(clamp_text_selection(emoji, {4u, 99u}) == (TextSelection{1u, 6u}));
  assert(clamp_text_selection("", {3u, 3u}) == (TextSelection{0u, 0u}));
}

void test_echo_suppression_and_generations() {
  ControlledSelection cs;
  assert(!cs.should_apply(0u));
  assert(cs.on_host_selection({0u, 0u}));   // first explicit (0, 0) emits once
  assert(!cs.on_host_selection({0u, 0u}));  // duplicate suppressed
  assert(cs.on_host_selection({1u, 5u}));
  assert(cs.on_host_selection({5u, 1u}));   // direction flip emits

  assert(cs.should_apply(1u));
  cs.record_applied({1u, {2u, 99u}}, {2u, 4u});
  assert(cs.last_selection_gen() == 1u && !cs.should_apply(1u));
  assert(!cs.on_host_selection({2u, 4u}));  // echo of the programmatic apply
  assert(cs.on_host_selection({4u, 4u}));   // user moves away
  assert(!cs.applied_since(1u).has_value());
  assert(cs.applied_since(0u) == (SelectionRequest{1u, {2u, 99u}}));  // unclamped request kept

  // Back to host-owned: `0 -> 1` re-triggers, and `applied_since` is empty while host-owned.
  assert(!cs.should_apply(0u) && cs.last_selection_gen() == 0u && !cs.applied_since(7u).has_value());
  assert(cs.should_apply(1u));

  cs.record_emitted({6u, 6u});
  assert(!cs.on_host_selection({6u, 6u}));

  // Wraparound `UINT32_MAX -> 1`.
  assert(cs.should_apply(UINT32_MAX));
  cs.record_applied({UINT32_MAX, {1u, 1u}}, {1u, 1u});
  assert(!cs.should_apply(UINT32_MAX) && cs.should_apply(1u));
}

void test_sync_apply_clamps_and_programmatic_write_rebaselines() {
  Widget w;
  sync(w, "h\xC3\xA9llo", 0u, {});  // "héllo": 'é' = bytes [1, 3)
  assert(w.text_writes == 1 && w.sel == (TextSelection{6u, 6u}));

  // Mid-codepoint request clamps down; the echo is absorbed.
  sync(w, "h\xC3\xA9llo", 0u, {1u, {2u, 2u}});
  assert(w.sel == (TextSelection{1u, 1u}) && w.sel_writes == 1);
  assert(!w.selection.on_host_selection(w.sel));

  // User moves to byte 3 (emitted), then the app writes a new value with `selection_gen` unchanged:
  // the write moved the caret, so moving back to byte 3 must not be swallowed as an echo.
  assert(w.selection.on_host_selection({3u, 3u}));
  sync(w, "replaced", 1u, {1u, {2u, 2u}});
  assert(w.text_writes == 2 && w.sel == (TextSelection{8u, 8u}) && w.sel_writes == 1);
  assert(w.selection.last_selection() == (TextSelection{8u, 8u}));
  assert(!w.selection.on_host_selection({8u, 8u}));  // the write's own caret is the baseline
  assert(w.selection.on_host_selection({3u, 3u}));   // user click back to byte 3 is reported

  // Value + `selection_gen` in one frame: the selection is applied against the new value.
  sync(w, "abc", 2u, {2u, {3u, 1u}});
  assert(w.shown == "abc" && w.sel == (TextSelection{3u, 1u}) && w.selection.last_selection_gen() == 2u);
}

void test_ime_defer_commit_and_cancel() {
  // Cancel: a request published while composing is replayed once the composition ends.
  Widget w;
  sync(w, "hello", 0u, {});
  sync(w, "hello", 0u, {1u, {1u, 4u}}, /*composing=*/true);
  assert(w.sel_writes == 0 && w.selection.pending() == (SelectionRequest{1u, {1u, 4u}}));
  assert(w.selection.last_selection_gen() == 0u);
  // A repeated frame while composing keeps the latest request.
  sync(w, "hello", 0u, {2u, {2u, 2u}}, true);
  assert(w.selection.pending() == (SelectionRequest{2u, {2u, 2u}}));
  replay_pending_selection(w.selection, WidgetIo{w});
  assert(w.sel == (TextSelection{2u, 2u}) && w.sel_writes == 1 && w.selection.last_selection_gen() == 2u);
  assert(!w.selection.pending().has_value());
  replay_pending_selection(w.selection, WidgetIo{w});  // nothing left to replay
  assert(w.sel_writes == 1);

  // Returning to host-owned while composing drops the pending request.
  sync(w, "hello", 0u, {3u, {0u, 0u}}, true);
  sync(w, "hello", 0u, {0u, {}}, true);
  assert(!w.selection.pending().has_value() && w.selection.last_selection_gen() == 0u);

  // A request equal to the applied generation is not deferred again.
  sync(w, "hello", 0u, {4u, {1u, 1u}});
  sync(w, "hello", 0u, {4u, {1u, 1u}}, true);
  assert(!w.selection.pending().has_value());

  // Commit: the committing edit supersedes the request (caret stays at the committed text's end),
  // and later frames carrying the same `selection_gen` never yank the caret back.
  sync(w, "hello", 0u, {5u, {0u, 0u}}, true);
  w.shown = "hello\xE4\xBD\xA0";
  w.sel = {8u, 8u};
  const int writes_before = w.sel_writes;
  const auto res = dispatch_controlled_edit<Widget>(
      w, w.text, w.selection, w.shown, w.sel,
      [&](std::string_view sent, const std::array<uint32_t, 6>& payload) {
        assert(sent == "hello\xE4\xBD\xA0" && decode_selection_payload(payload) == (TextSelection{8u, 8u}));
        sync(w, sent, 0u, {5u, {0u, 0u}});  // the app echoes the edit, same `selection_gen`
        return true;
      },
      [&]() -> ControlledAnswer<Widget> { return {&w, &w.text, &w.selection, w.text.app_value()}; },
      write_text, [](Widget& f) { return WidgetIo{f}; });
  assert(res.dispatched && res.alive && !res.written);
  assert(w.sel == (TextSelection{8u, 8u}) && w.sel_writes == writes_before);
  assert(w.selection.last_selection_gen() == 5u && !w.selection.pending().has_value());
  sync(w, "hello\xE4\xBD\xA0", 0u, {5u, {0u, 0u}});
  assert(w.sel == (TextSelection{8u, 8u}));

  // A composition that commits nothing new (text unchanged): the edit is a no-op, so the deferred
  // request is replayed instead of being dropped.
  sync(w, "hello\xE4\xBD\xA0", 0u, {6u, {1u, 1u}}, true);
  const auto noop = dispatch_controlled_edit<Widget>(
      w, w.text, w.selection, w.shown, w.sel,
      [](std::string_view, const std::array<uint32_t, 6>&) {
        assert(false && "a no-op edit is never dispatched");
        return false;
      },
      []() { return ControlledAnswer<Widget>{}; }, write_text, [](Widget& f) { return WidgetIo{f}; });
  assert(!noop.dispatched && w.sel == (TextSelection{1u, 1u}) && w.selection.last_selection_gen() == 6u);
}

/// Mirrors a leaf recreating its native widget (Windows `EDIT` <-> `RICHEDIT50W`): the user's
/// selection is read off the old widget, the fresh one is synced with frame `req`, then the carried
/// selection is restored unless that sync applied a newer `selection_gen`.
void recreate(Widget& w, std::string_view value, SelectionRequest req) {
  const TextSelection carried = w.sel;
  const uint32_t prev_gen = w.selection.last_selection_gen();
  w.text = ControlledText{};  // the new widget starts empty; the sync writes the app's value into it
  w.shown.clear();
  w.sel = {};
  sync(w, value, 0u, req);
  restore_selection(w.selection, prev_gen, carried, WidgetIo{w});
}

void test_recreation_carries_selection_unless_same_frame_request() {
  Widget w;
  sync(w, "hello", 0u, {});
  assert(w.selection.on_host_selection({1u, 4u}));
  w.sel = {1u, 4u};

  // Host-owned (`selection_gen` 0): the user's selection survives recreation and is the baseline.
  recreate(w, "hello", {});
  assert(w.shown == "hello" && w.sel == (TextSelection{1u, 4u}));
  assert(!w.selection.on_host_selection({1u, 4u}));

  // Controlled, unchanged generation: still carried.
  sync(w, "hello", 0u, {1u, {2u, 2u}});
  w.sel = {0u, 3u};
  assert(w.selection.on_host_selection({0u, 3u}));
  recreate(w, "hello", {1u, {2u, 2u}});
  assert(w.sel == (TextSelection{0u, 3u}) && w.selection.last_selection_gen() == 1u);

  // `selection_gen` bumped in the same frame as the recreation: the app's request wins over the
  // carried selection, and is the echo baseline (no `SelectionChange` for it).
  w.sel = {1u, 5u};
  const int writes = w.sel_writes;
  recreate(w, "hello", {2u, {4u, 2u}});
  assert(w.sel == (TextSelection{4u, 2u}) && w.sel_writes == writes + 1);
  assert(w.selection.last_selection_gen() == 2u && !w.selection.should_apply(2u));
  assert(!w.selection.on_host_selection({4u, 2u}));

  // Same-frame request clamps to the recreated widget's (shorter) value instead of the carry.
  w.sel = {0u, 1u};
  recreate(w, "h\xC3\xA9", {3u, {2u, 9u}});
  assert(w.shown == "h\xC3\xA9" && w.sel == (TextSelection{1u, 3u}));

  // Back to host-owned in the same frame: nothing was applied, so the user's selection is carried.
  w.sel = {0u, 3u};
  recreate(w, "h\xC3\xA9", {});
  assert(w.selection.last_selection_gen() == 0u && w.sel == (TextSelection{0u, 3u}));
}

enum class App { Accept, Upper, Reject, RejectAndSelect, AcceptAndSelect, Remove, Paired };

ControlledEdit user_edit(std::optional<Widget>& slot, std::string typed, App app) {
  slot->shown = typed;
  const auto end = static_cast<uint32_t>(typed.size());
  slot->sel = {end, end};
  return dispatch_controlled_edit<Widget>(
      *slot, slot->text, slot->selection, slot->shown, slot->sel,
      [&](std::string_view sent, const std::array<uint32_t, 6>& payload) {
        assert(sent == typed && decode_selection_payload(payload) == (TextSelection{end, end}));
        Widget& w = *slot;
        const std::string app_value = w.text.app_value();
        const uint32_t vgen = w.text.last_value_gen();
        switch (app) {
          case App::Accept: sync(w, sent, vgen, {w.selection.last_selection_gen(), {}}); break;
          case App::Upper: {
            std::string up;
            for (const char c : sent) up.push_back(c >= 'a' && c <= 'z' ? static_cast<char>(c - 32) : c);
            sync(w, up, vgen, {w.selection.last_selection_gen(), {}});  // written during the dispatch
            break;
          }
          case App::Reject: break;
          // Synchronous sync inside the dispatch: the widget still shows the rejected text, so the
          // request is clamped against it here and must be re-applied after the write-back.
          case App::RejectAndSelect: sync(w, app_value, vgen, {w.selection.last_selection_gen() + 1u, {3u, 3u}}); break;
          case App::AcceptAndSelect: sync(w, sent, vgen, {w.selection.last_selection_gen() + 1u, {0u, 1u}}); break;
          case App::Remove: slot.reset(); break;  // destroys the field mid-dispatch (ASan: zero UAF)
          case App::Paired: break;
        }
        return true;
      },
      [&]() -> ControlledAnswer<Widget> {
        if (!slot || app == App::Paired) return {};
        return {&*slot, &slot->text, &slot->selection, slot->text.app_value()};
      },
      [](Widget& w, std::string_view value) {
        assert(w.text.writing());
        assert(!w.text.user_edited(value));
        write_text(w, value);
      },
      [](Widget& w) { return WidgetIo{w}; });
}

void test_dispatch_controlled_edit_with_selection() {
  std::optional<Widget> f(std::in_place);
  sync(*f, "hello", 0u, {});
  assert(f->text_writes == 1);

  ControlledEdit r = user_edit(f, "hello!", App::Accept);
  assert(r.dispatched && r.changed && r.alive && !r.written && f->shown == "hello!" && f->text_writes == 1);
  assert(!f->selection.on_host_selection({6u, 6u}));  // the `Change` payload is the echo baseline

  // Transform published synchronously: the frame inside the dispatch already writes "AB" (so the
  // verdict has nothing left to write) and re-baselines the caret that write moved.
  r = user_edit(f, "ab", App::Upper);
  assert(r.alive && !r.written && f->shown == "AB" && f->text.app_value() == "AB");
  assert(f->selection.last_selection() == (TextSelection{2u, 2u}));

  // Rejected edit without a selection request: the write-back's caret becomes the baseline.
  sync(*f, "hello", 1u, {});
  assert(f->selection.on_host_selection({1u, 1u}));
  r = user_edit(f, "hell", App::Reject);
  assert(r.written && f->shown == "hello" && f->sel == (TextSelection{5u, 5u}));
  assert(f->selection.last_selection() == (TextSelection{5u, 5u}));
  assert(f->selection.on_host_selection({4u, 4u}));

  // Clearing "hello" is rejected while the app publishes `selection_gen` (3, 3) in the same
  // synchronous frame: the request lands after the write-back, not clamped to the cleared text.
  const int sel_writes = f->sel_writes;
  r = user_edit(f, "", App::RejectAndSelect);
  assert(r.dispatched && r.alive && r.written && f->shown == "hello");
  assert(f->sel == (TextSelection{3u, 3u}));
  assert(f->sel_writes == sel_writes + 2);  // during the dispatch (clamped to ""), then after it
  assert(f->selection.last_selection() == (TextSelection{3u, 3u}));
  assert(!f->selection.on_host_selection({3u, 3u}));  // no echo of the final apply
  const uint32_t gen = f->selection.last_selection_gen();
  assert(gen != 0u && !f->selection.should_apply(gen));
  sync(*f, "hello", 1u, {gen, {3u, 3u}});  // a later frame does not re-apply it
  assert(f->sel_writes == sel_writes + 2);

  // Accepted edit with a selection request: applied once, against the already-final text.
  const int sel_writes2 = f->sel_writes;
  r = user_edit(f, "hello?", App::AcceptAndSelect);
  assert(r.alive && !r.written && f->sel == (TextSelection{0u, 1u}) && f->sel_writes == sel_writes2 + 1);

  // A repeat of the shown text is not dispatched.
  r = dispatch_controlled_edit<Widget>(
      *f, f->text, f->selection, f->shown, f->sel,
      [](std::string_view, const std::array<uint32_t, 6>&) { return true; },
      []() { return ControlledAnswer<Widget>{}; }, write_text, [](Widget& w) { return WidgetIo{w}; });
  assert(!r.dispatched);

  // Async paired client: typing is not undone and the selection is not settled.
  r = user_edit(f, "hello?x", App::Paired);
  assert(r.dispatched && !r.alive && !r.written && f->shown == "hello?x");

  // Field destroyed during the dispatch.
  r = user_edit(f, "hello?xy", App::Remove);
  assert(r.dispatched && !r.alive && !f.has_value());
}

}  // namespace

void test_text_input_selection_suite() {
  test_payload_codec_and_clamp();
  test_echo_suppression_and_generations();
  test_sync_apply_clamps_and_programmatic_write_rebaselines();
  test_ime_defer_commit_and_cancel();
  test_recreation_carries_selection_unless_same_frame_request();
  test_dispatch_controlled_edit_with_selection();
}
