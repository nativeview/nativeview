#include <cassert>
#include <cstdint>
#include <cstdio>
#include <limits>
#include <optional>
#include <string>
#include <string_view>

// Include module header FIRST and core headers SECOND to prove independent compilation without
// redefinition errors and exact 14-word `nv.text_input` schema layout.
#include <nv/text_input/controlled.hpp>
#include <nv/text_input/nv_text_input_tables.generated.h>
#include <nv/text_input/hints.hpp>
#include <nv/text_input/spans.hpp>
#include <nv/text_input/state.hpp>
#include <nv/text_input/offsets.hpp>
#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_tables.generated.h>

#include <array>
#include <cstring>

void test_core_first_include_order();
void test_text_input_spans_suite();

namespace {

using namespace nv::text_input;

void test_generated_constants_and_hints() {
  static_assert(NV_TABLE_TEXT_INPUT_WORDS == 17u);
  static_assert(NV_TABLE_TEXT_INPUT_DENSE == 0);
  static_assert(NV_TABLE_TEXT_INPUT_EVENTS_WORD == 0x00u);
  static_assert(NV_TABLE_TEXT_INPUT_REALIZATION_PRIORITY == 40u);
  static_assert(NV_TABLE_TEXT_INPUT_DESC.words == 17u);

  static_assert(NV_TEXT_INPUT_EVENT_CHANGE == 0);
  static_assert(NV_TEXT_INPUT_EVENT_SUBMIT == 1);
  static_assert(NV_TEXT_INPUT_EVENT_COMPOSITION_START == 2);
  static_assert(NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE == 3);
  static_assert(NV_TEXT_INPUT_EVENT_COMPOSITION_END == 4);
  static_assert(NV_TEXT_INPUT_EVENT_SELECTION_CHANGE == 5);

  static_assert(NV_TEXT_INPUT_EVENT_SET_CHANGE == 1u);
  static_assert(NV_TEXT_INPUT_EVENT_SET_SUBMIT == 2u);
  static_assert(NV_TEXT_INPUT_EVENT_SET_COMPOSITION_START == 4u);
  static_assert(NV_TEXT_INPUT_EVENT_SET_COMPOSITION_UPDATE == 8u);
  static_assert(NV_TEXT_INPUT_EVENT_SET_COMPOSITION_END == 16u);
  static_assert(NV_TEXT_INPUT_EVENT_SET_SELECTION_CHANGE == 32u);

  static_assert(event_set_bit(NV_TEXT_INPUT_EVENT_CHANGE) == NV_TEXT_INPUT_EVENT_SET_CHANGE);
  static_assert(event_set_bit(NV_TEXT_INPUT_EVENT_SUBMIT) == NV_TEXT_INPUT_EVENT_SET_SUBMIT);
  static_assert(event_set_bit(NV_TEXT_INPUT_EVENT_COMPOSITION_START) == NV_TEXT_INPUT_EVENT_SET_COMPOSITION_START);
  static_assert(event_set_bit(NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE) == NV_TEXT_INPUT_EVENT_SET_COMPOSITION_UPDATE);
  static_assert(event_set_bit(NV_TEXT_INPUT_EVENT_COMPOSITION_END) == NV_TEXT_INPUT_EVENT_SET_COMPOSITION_END);
  static_assert(event_set_bit(NV_TEXT_INPUT_EVENT_SELECTION_CHANGE) == NV_TEXT_INPUT_EVENT_SET_SELECTION_CHANGE);
  static_assert(event_set_bit(static_cast<NvTextInputEvent>(6)) == 0u);

  static_assert(NV_INPUT_KIND_TEXT == 0u);
  static_assert(NV_INPUT_KIND_PASSWORD == 2u);
  static_assert(NV_INPUT_KIND_HIDDEN == 9u);
  static_assert(NV_INPUT_MODE_TEXT == 0u);
  static_assert(NV_INPUT_MODE_SEARCH == 6u);
  static_assert(NV_AUTOFILL_HINT_OFF == 0u);
  static_assert(NV_AUTOFILL_HINT_ONE_TIME_CODE == 8u);
  static_assert(NV_AUTOFILL_HINT_CC_CSC == 15u);

  static_assert(effective_input_mode(NV_INPUT_MODE_TEXT, NV_INPUT_KIND_EMAIL) == NV_INPUT_MODE_EMAIL);
  static_assert(effective_input_mode(NV_INPUT_MODE_TEXT, NV_INPUT_KIND_NUMBER) == NV_INPUT_MODE_DECIMAL);
  static_assert(effective_input_mode(NV_INPUT_MODE_NUMERIC, NV_INPUT_KIND_EMAIL) == NV_INPUT_MODE_NUMERIC);
  static_assert(is_secure_input(false, NV_INPUT_KIND_PASSWORD));
  static_assert(is_secure_input(true, NV_INPUT_KIND_TEXT));
  static_assert(!is_secure_input(false, NV_INPUT_KIND_TEXT));
}

void test_controlled_text_sync_async_and_reentrancy() {
  // 1. Synchronous accept, transform, and reject.
  ControlledText t;
  assert(t.app_published("1", ""));
  assert(t.user_edited("12") && !t.user_edited("12"));
  assert(!t.app_published("12", "12"));
  assert(!t.app_answered("12") && t.app_value() == "12");

  // Reject "12a" -> app answers with previous value "12" (aliasing `t.app_value()` safely).
  assert(t.user_edited("12a"));
  assert(t.app_answered(t.app_value()));
  assert(t.app_value() == "12");
  assert(!t.user_edited("12"));

  // Transforming app ("ab" -> "AB") republishes during dispatch: written once.
  ControlledText up;
  assert(up.app_published("", ""));
  assert(up.user_edited("ab"));
  assert(up.app_published("AB", "ab"));
  assert(!up.app_answered("AB"));

  // 2. Async paired in-flight queue, including > 32 edits eviction.
  ControlledText paired;
  assert(paired.app_published("", ""));
  assert(paired.user_edited("a") && paired.user_edited("ab"));
  assert(!paired.app_published("a", "ab"));   // stale echo of older in-flight edit
  assert(!paired.app_published("ab", "ab"));  // latest echo
  assert(paired.app_published("X", "ab"));    // genuine app change

  // Overflow 32-entry FIFO: oldest entry ("e0") is evicted while "e1".."e32" remain in flight.
  ControlledText fifo;
  assert(fifo.app_published("", ""));
  for (int i = 0; i <= 32; ++i) {
    assert(fifo.user_edited("e" + std::to_string(i)));
  }
  assert(!fifo.app_published("e1", "e32"));   // still in flight -> absorbed
  assert(!fifo.app_published("e32", "e32"));  // latest echo -> absorbed
  assert(fifo.app_published("reset", "e32"));

  // 3. Nested HostWrite re-entrancy guard.
  assert(!paired.writing());
  {
    const auto outer = paired.host_write();
    assert(paired.writing());
    assert(!paired.user_edited("ignored_outer"));
    {
      const auto inner = paired.host_write();
      assert(paired.writing());
      assert(!paired.user_edited("ignored_inner"));
    }
    assert(paired.writing());
    assert(!paired.user_edited("still_ignored"));
  }
  assert(!paired.writing());
  assert(paired.user_edited("now_accepted"));
  // 4. `A -> B -> A` echo race: unrelated frames carrying unchanged `app_value_` ("A") must NOT
  //    evict `in_flight_` (`["B", "A"]`), otherwise the delayed echo "B" clobbers the user's "A".
  ControlledText aba;
  assert(aba.app_published("A", ""));
  assert(aba.user_edited("B"));
  assert(aba.user_edited("A"));
  assert(!aba.app_published("A", "A"));  // unrelated frame with unchanged app_value_ -> ignored
  assert(!aba.app_published("B", "A"));  // delayed echo of "B" -> still in_flight, absorbed!
  assert(!aba.app_published("A", "A"));  // echo of "A" -> absorbed
  assert(aba.app_published("C", "A"));   // genuine external change -> applied
}

void test_controlled_text_value_gen() {
  ControlledText t;
  assert(t.app_published_with_gen("seed", 0u, ""));
  assert(t.last_value_gen() == 0u);

  // User edits locally while paired (no answer yet).
  assert(t.user_edited("seed_typing"));
  // Same value + same gen -> no forced overwrite.
  assert(!t.app_published_with_gen("seed", 0u, "seed_typing"));
  // Same value + bumped value_gen -> explicit reset forces write back to "seed"!
  assert(t.app_published_with_gen("seed", 1u, "seed_typing"));
  assert(t.last_value_gen() == 1u);
  assert(t.app_value() == "seed");
  assert(!t.user_edited("seed"));

  // Bumped value_gen when widget already displays the target value -> clears in_flight, no redundant write.
  assert(t.user_edited("seed_x"));
  assert(!t.app_published_with_gen("seed_x", 2u, "seed_x"));
  assert(t.last_value_gen() == 2u);

  // Defense-in-depth: lagging echo ("a") with bumped value_gen must NOT clobber newer user edit ("ab").
  ControlledText lag;
  assert(lag.app_published_with_gen("", 10u, ""));
  assert(lag.user_edited("a"));
  assert(lag.user_edited("ab"));
  assert(!lag.app_published_with_gen("a", 11u, "ab"));
  assert(lag.last_value_gen() == 11u);
  assert(!lag.app_published_with_gen("ab", 12u, "ab"));
  assert(lag.last_value_gen() == 12u);

  // Synchronous `app_answered` with optional `value_gen` updates `last_value_gen_` so the next
  // frame carrying that same gen does not trigger a spurious reset.
  assert(lag.user_edited("abc"));
  assert(!lag.app_answered("abc", 13u));
  assert(lag.last_value_gen() == 13u);
  assert(lag.user_edited("abcd"));
  assert(!lag.app_published_with_gen("abc", 13u, "abcd"));

  // `value_gen` u32 wraparound: `UINT32_MAX -> 0u -> 1u`.
  ControlledText wrap;
  assert(wrap.app_published_with_gen("init", UINT32_MAX, ""));
  assert(wrap.last_value_gen() == UINT32_MAX);
  assert(wrap.user_edited("typed"));
  assert(wrap.app_published_with_gen("init", 0u, "typed"));
  assert(wrap.last_value_gen() == 0u);
  assert(wrap.user_edited("typed2"));
  assert(wrap.app_published_with_gen("init", 1u, "typed2"));
  assert(wrap.last_value_gen() == 1u);
}

void test_dispatch_controlled_edit_all_outcomes() {
  struct Field {
    ControlledText text;
    std::string shown;
    std::string app;
    int writes = 0;
  };
  enum class App { Accept, Upper, Reject, Remove, Paired };

  const auto edit = [](std::optional<Field>& slot, std::string typed, App app) {
    slot->shown = typed;
    return dispatch_controlled_edit<Field>(
        slot->text, slot->shown,
        [&](std::string_view sent) {
          assert(sent == typed);
          switch (app) {
            case App::Accept:
              slot->app = std::string(sent);
              break;
            case App::Upper:
              slot->app.clear();
              for (const char c : sent) {
                slot->app.push_back(c >= 'a' && c <= 'z' ? static_cast<char>(c - 32) : c);
              }
              break;
            case App::Reject:
              break;
            case App::Remove:
              slot.reset();  // destroys `Field` + `ControlledText` mid-dispatch (ASan checks zero UAF)
              break;
            case App::Paired:
              break;
          }
          return true;
        },
        [&]() -> ControlledAnswer<Field> {
          if (!slot || app == App::Paired) return {};
          return {&*slot, &slot->text, slot->app};
        },
        [](Field& f, std::string_view value) {
          assert(f.text.writing());
          assert(!f.text.user_edited(value));
          f.shown = std::string(value);
          ++f.writes;
        });
  };

  std::optional<Field> f(std::in_place);
  assert(f->text.app_published("", ""));

  ControlledEdit r = edit(f, "a", App::Accept);
  assert(r.dispatched && r.changed && r.alive && !r.written && f->shown == "a" && f->writes == 0);

  r = edit(f, "ab", App::Upper);
  assert(r.alive && r.written && f->shown == "AB" && f->writes == 1 && f->text.app_value() == "AB");

  r = edit(f, "ABc", App::Reject);
  assert(r.alive && r.written && f->shown == "AB" && f->writes == 2);

  // Repeat of written value is not dispatched.
  r = dispatch_controlled_edit<Field>(
      f->text, f->shown, [](std::string_view) { return true; },
      []() { return ControlledAnswer<Field>{}; }, [](Field&, std::string_view) {});
  assert(!r.dispatched);

  // Async paired: typing is not undone.
  r = edit(f, "ABx", App::Paired);
  assert(r.dispatched && !r.alive && !r.written && f->shown == "ABx");

  // Field destroyed during dispatch: zero UAF under ASan/UBSan.
  r = edit(f, "ABxy", App::Remove);
  assert(r.dispatched && !r.alive && !f.has_value());
}

void test_text_offsets() {
  assert(format_numeric_value(42.5) == "42.5");
  assert(format_numeric_value(std::numeric_limits<double>::quiet_NaN()).empty());
  assert(format_numeric_value(std::numeric_limits<double>::infinity()).empty());
  assert(sanitize_single_line("a\rb\nc\r\nd") == "abcd");
  const std::string emoji_lf = "a\xF0\x9F\x98\x80\nb";
  assert(utf16_offset_for_char_index(emoji_lf, 0u) == 0u);
  assert(utf16_offset_for_char_index(emoji_lf, 1u) == 1u);
  assert(utf16_offset_for_char_index(emoji_lf, 2u) == 3u);
  assert(utf16_offset_for_char_index(emoji_lf, 3u) == 4u);
  assert(crlf_utf16_offset_from_lf(emoji_lf, 4u) == 5u);
  assert(lf_utf16_offset_from_crlf(emoji_lf, 5u) == 4u);
  assert(lf_utf16_offset_from_crlf(emoji_lf, 4u) == 3u);

  // Canonical UTF-8 <-> UTF-16 selection offset helpers ("a🚀你b": 9 UTF-8 bytes, 5 UTF-16 units).
  const std::string apple_mixed = "a\xF0\x9F\x9A\x80\xE4\xBD\xA0" "b";
  assert(utf8_byte_to_utf16_offset(apple_mixed, 0u) == 0u);
  assert(utf8_byte_to_utf16_offset(apple_mixed, 1u) == 1u);
  assert(utf8_byte_to_utf16_offset(apple_mixed, 2u) == 1u);  // mid-emoji clamps down
  assert(utf8_byte_to_utf16_offset(apple_mixed, 4u) == 1u);
  assert(utf8_byte_to_utf16_offset(apple_mixed, 5u) == 3u);
  assert(utf8_byte_to_utf16_offset(apple_mixed, 7u) == 3u);  // mid-CJK clamps down
  assert(utf8_byte_to_utf16_offset(apple_mixed, 8u) == 4u);
  assert(utf8_byte_to_utf16_offset(apple_mixed, 9u) == 5u);
  assert(utf8_byte_to_utf16_offset(apple_mixed, 99u) == 5u);

  assert(utf16_offset_to_utf8_byte(apple_mixed, 0u) == 0u);
  assert(utf16_offset_to_utf8_byte(apple_mixed, 1u) == 1u);
  assert(utf16_offset_to_utf8_byte(apple_mixed, 2u) == 1u);  // mid-surrogate clamps down
  assert(utf16_offset_to_utf8_byte(apple_mixed, 3u) == 5u);
  assert(utf16_offset_to_utf8_byte(apple_mixed, 4u) == 8u);
  assert(utf16_offset_to_utf8_byte(apple_mixed, 5u) == 9u);
  assert(utf16_offset_to_utf8_byte(apple_mixed, 99u) == 9u);

  const auto ordered_u16 = text_selection_to_ordered_utf16(apple_mixed, TextSelection{8u, 2u});
  assert(ordered_u16.first == 1u && ordered_u16.second == 4u);
  const auto roundtrip = utf16_range_to_text_selection(apple_mixed, ordered_u16.first, ordered_u16.second);
  assert(roundtrip == (TextSelection{1u, 8u}));
  const auto payload = encode_selection_payload(TextSelection{8u, 1u});
  assert(payload[0] == 8u && payload[1] == 1u && payload[2] == 1u && payload[3] == 0u && payload[4] == 0u &&
         payload[5] == 0u);

  // UTF-8 byte <-> UTF-16 code-unit & char-index round-trips across ASCII, 2-byte, 3-byte, 4-byte emoji.
  // "aé漢😀\nb":
  //   'a'   byte [0,1)   u16 [0,1)  char 0
  //   'é'   byte [1,3)   u16 [1,2)  char 1
  //   '漢'  byte [3,6)   u16 [2,3)  char 2
  //   '😀'  byte [6,10)  u16 [3,5)  char 3  (surrogate pair)
  //   '\n'  byte [10,11) u16 [5,6)  char 4  (CRLF u16 [5,7))
  //   'b'   byte [11,12) u16 [6,7)  char 5  (CRLF u16 [7,8))
  const std::string mixed = "a\xC3\xA9\xE6\xBC\xA2\xF0\x9F\x98\x80\nb";
  assert(mixed.size() == 12u);
  // Exact boundary round-trips (UTF-8 <-> UTF-16).
  assert(utf8_byte_to_utf16_offset(mixed, 0u) == 0u && utf16_offset_to_utf8_byte(mixed, 0u) == 0u);
  assert(utf8_byte_to_utf16_offset(mixed, 1u) == 1u && utf16_offset_to_utf8_byte(mixed, 1u) == 1u);
  assert(utf8_byte_to_utf16_offset(mixed, 3u) == 2u && utf16_offset_to_utf8_byte(mixed, 2u) == 3u);
  assert(utf8_byte_to_utf16_offset(mixed, 6u) == 3u && utf16_offset_to_utf8_byte(mixed, 3u) == 6u);
  assert(utf8_byte_to_utf16_offset(mixed, 10u) == 5u && utf16_offset_to_utf8_byte(mixed, 5u) == 10u);
  assert(utf8_byte_to_utf16_offset(mixed, 11u) == 6u && utf16_offset_to_utf8_byte(mixed, 6u) == 11u);
  assert(utf8_byte_to_utf16_offset(mixed, 12u) == 7u && utf16_offset_to_utf8_byte(mixed, 7u) == 12u);
  // Mid-codepoint & mid-surrogate & out-of-bounds clamping.
  assert(floor_utf8_char_boundary(mixed, 2u) == 1u);
  assert(floor_utf8_char_boundary(mixed, 5u) == 3u);
  assert(floor_utf8_char_boundary(mixed, 8u) == 6u);
  assert(floor_utf8_char_boundary(mixed, 999u) == 12u);
  assert(utf8_byte_to_utf16_offset(mixed, 8u) == 3u);   // mid-emoji clamps down to emoji start
  assert(utf16_offset_to_utf8_byte(mixed, 4u) == 6u);   // mid-surrogate clamps down to emoji start
  assert(utf8_byte_to_utf16_offset(mixed, 99u) == 7u);  // OOB clamps to end
  assert(utf16_offset_to_utf8_byte(mixed, 99u) == 12u);
  // UTF-8 <-> char index round-trips & clamping.
  assert(utf8_byte_to_char_index(mixed, 0u) == 0u && char_index_to_utf8_byte(mixed, 0u) == 0u);
  assert(utf8_byte_to_char_index(mixed, 3u) == 2u && char_index_to_utf8_byte(mixed, 2u) == 3u);
  assert(utf8_byte_to_char_index(mixed, 8u) == 3u);  // mid-emoji clamps to char 3
  assert(utf8_byte_to_char_index(mixed, 10u) == 4u && char_index_to_utf8_byte(mixed, 4u) == 10u);
  assert(utf8_byte_to_char_index(mixed, 12u) == 6u && char_index_to_utf8_byte(mixed, 6u) == 12u);
  assert(char_index_to_utf8_byte(mixed, 99u) == 12u);
  // Win32 CRLF <-> UTF-8 byte round-trips (plain multiline EDIT vs single-line/RichEdit).
  assert(utf8_byte_to_win32_utf16(mixed, 10u, true) == 5u && win32_utf16_to_utf8_byte(mixed, 5u, true) == 10u);
  assert(utf8_byte_to_win32_utf16(mixed, 11u, true) == 7u && win32_utf16_to_utf8_byte(mixed, 7u, true) == 11u);
  assert(utf8_byte_to_win32_utf16(mixed, 12u, true) == 8u && win32_utf16_to_utf8_byte(mixed, 8u, true) == 12u);
  assert(win32_utf16_to_utf8_byte(mixed, 6u, true) == 10u);  // between \r and \n snaps before \n
  assert(win32_utf16_to_utf8_byte(mixed, 4u, true) == 6u);   // mid-surrogate snaps before emoji
  assert(utf8_byte_to_win32_utf16(mixed, 11u, false) == 6u && win32_utf16_to_utf8_byte(mixed, 6u, false) == 11u);
  // Empty string edge case.
  assert(utf8_byte_to_utf16_offset("", 5u) == 0u && utf16_offset_to_utf8_byte("", 5u) == 0u);
  assert(utf8_byte_to_char_index("", 5u) == 0u && char_index_to_utf8_byte("", 5u) == 0u);
}

void test_controlled_selection_sync_and_echo_suppression() {
  // Payload codec distinguishes explicit (0, 0) from zero-filled legacy payload.
  const std::array<uint32_t, 6> empty_payload{};
  assert(!decode_selection_payload(empty_payload).has_value());
  const auto p00 = make_selection_payload(0u, 0u);
  assert(p00[0] == 0u && p00[1] == 0u && p00[2] == kTextInputEventSelectionPresent);
  const auto d00 = decode_selection_payload(p00);
  assert(d00.has_value() && d00->anchor == 0u && d00->focus == 0u && d00->is_collapsed());
  const auto p_rev = ControlledSelection::make_selection_payload(10u, 3u);
  const auto d_rev = decode_selection_payload(p_rev);
  assert(d_rev.has_value() && d_rev->anchor == 10u && d_rev->focus == 3u && !d_rev->is_collapsed());
  assert(d_rev->min_offset() == 3u && d_rev->max_offset() == 10u);

  // Clamping directional selection onto UTF-8 boundaries.
  const std::string emoji = "a\xF0\x9F\x98\x80z";  // [0,1) 'a', [1,5) '😀', [5,6) 'z'
  const TextSelection clamped = clamp_selection({4u, 99u}, emoji);
  assert(clamped.anchor == 1u && clamped.focus == 6u);

  // `ControlledSelection`: selection_gen == 0 is host-owned; non-zero change triggers once.
  ControlledSelection cs;
  assert(!cs.should_apply(0u));
  assert(cs.on_host_selection(0u, 0u));    // first explicit (0, 0) emits once
  assert(!cs.on_host_selection(0u, 0u));   // duplicate suppressed
  assert(cs.on_host_selection(1u, 5u));
  assert(!cs.on_host_selection(1u, 5u));   // duplicate suppressed
  assert(cs.on_host_selection(5u, 1u));    // direction flip (backward) emits!

  // Controlled apply updates gen + echo baseline, suppressing immediate native echo.
  assert(cs.should_apply(1u));
  cs.record_applied(1u, 2u, 4u);
  assert(cs.last_selection_gen() == 1u);
  assert(!cs.should_apply(1u));            // same gen -> do not re-apply
  assert(!cs.on_host_selection(2u, 4u));   // echo of programmatic apply -> suppressed!
  assert(cs.on_host_selection(4u, 4u));    // user moves caret away -> emitted!

  // Returning to host-owned (`selection_gen == 0`) resets gen so `0 -> 1` re-triggers later.
  assert(!cs.should_apply(0u));
  assert(cs.last_selection_gen() == 0u);
  assert(cs.should_apply(1u));
  cs.record_applied(1u, 0u, 0u);
  assert(!cs.on_host_selection(0u, 0u));

  // `record_emitted` (from atomic `Change` payload) suppresses trailing duplicate `SelectionChange`.
  cs.record_emitted(6u, 6u);
  assert(!cs.on_host_selection(6u, 6u));
  assert(cs.on_host_selection(6u, 3u));

  // Wraparound `UINT32_MAX -> 1u`.
  assert(cs.should_apply(UINT32_MAX));
  cs.record_applied(UINT32_MAX, 1u, 1u);
  assert(!cs.should_apply(UINT32_MAX));
  assert(cs.should_apply(1u));
}

void test_controlled_text_lazy_read_and_needs_publish() {
  ControlledText t;
  size_t reads = 0u;
  std::string shown;
  const auto read_shown = [&]() -> std::string_view {
    ++reads;
    return shown;
  };

  // Initial sync does not invoke `read_shown()`.
  assert(t.needs_publish_sync("init", 0u));
  assert(t.app_published_with_gen_lazy("init", 0u, read_shown));
  assert(reads == 0u);
  shown = "init";

  // Unchanged frame skips `read_shown()`.
  assert(!t.needs_publish_sync("init", 0u));
  assert(!t.app_published_with_gen_lazy("init", 0u, read_shown));
  assert(reads == 0u);

  // In-flight echo skips `read_shown()` too.
  assert(t.user_edited("init!"));
  shown = "init!";
  assert(!t.needs_publish_sync("init", 0u));
  assert(!t.app_published_with_gen_lazy("init", 0u, read_shown));
  assert(reads == 0u);
  assert(!t.app_published_with_gen_lazy("init!", 1u, read_shown));
  assert(reads == 0u);

  // Genuine external change or bumped gen reset consults `read_shown()` once.
  assert(t.user_edited("init!x"));
  shown = "init!x";
  assert(t.needs_publish_sync("init!", 2u));
  assert(t.app_published_with_gen_lazy("init!", 2u, read_shown));
  assert(reads == 1u);
  shown = "init!";

  // External value already matches shown -> `read_shown()` consulted once, returns false (no write).
  assert(t.app_published_with_gen_lazy("other", 3u, read_shown));
  assert(reads == 2u);
  shown = "same";
  assert(!t.app_published_with_gen_lazy("same", 4u, read_shown));
  assert(reads == 3u);
}

void test_text_input_state_decoder_and_subtags() {
  // Build a minimal synthetic `NvSceneView` with 4 node slots (0 unused, 1..3 live rows)
  // and `SceneFact::ValueGeneration` populated per node.
  const std::string slab = "helloplaceholder^[a-z]+$";
  // "hello" = [0, 5), "placeholder" = [5, 16), "^[a-z]+$" = [16, 24)
  std::array<uint32_t, 3u * NV_TABLE_TEXT_INPUT_WORDS> words{};
  const auto init_row = [&](size_t r) {
    std::memcpy(words.data() + r * NV_TABLE_TEXT_INPUT_WORDS, NV_TABLE_TEXT_INPUT_DEFAULTS,
                NV_TABLE_TEXT_INPUT_WORDS * sizeof(uint32_t));
  };
  const auto set_bits = [&](size_t r, nv::host::FieldSpec f, uint32_t v) {
    uint32_t* w = words.data() + r * NV_TABLE_TEXT_INPUT_WORDS + f.word;
    const uint32_t mask = (f.bits == 32u ? 0xFFFFFFFFu : ((uint32_t{1} << f.bits) - 1u)) << f.shift;
    uint32_t enc = v;
    if (f.opt == NV_OPT_PLUS_ONE) {
      enc = v + 1u;
    } else if (f.opt == NV_OPT_BIT0_PRESENT) {
      enc = (v << 1u) | 1u;
    }
    *w = (*w & ~mask) | ((enc << f.shift) & mask);
  };
  const auto set_str = [&](size_t r, nv::host::FieldSpec f, uint32_t off, uint32_t len) {
    uint32_t* w = words.data() + r * NV_TABLE_TEXT_INPUT_WORDS + f.word;
    w[0] = off;
    w[1] = len;
  };

  // Row 0 -> node 1: full feature row (multiline=false, secure=false, search, autofill=username, min/max).
  init_row(0u);
  words[0u * NV_TABLE_TEXT_INPUT_WORDS + NV_TABLE_TEXT_INPUT_EVENTS_WORD] =
      NV_TEXT_INPUT_EVENT_SET_CHANGE | NV_TEXT_INPUT_EVENT_SET_SUBMIT | NV_TEXT_INPUT_EVENT_SET_SELECTION_CHANGE;
  set_str(0u, NV_TABLE_TEXT_INPUT_VALUE, 0u, 5u);
  set_str(0u, NV_TABLE_TEXT_INPUT_PLACEHOLDER, 5u, 11u);
  set_str(0u, NV_TABLE_TEXT_INPUT_PATTERN, 16u, 8u);
  set_bits(0u, NV_TABLE_TEXT_INPUT_READ_ONLY, 1u);
  set_bits(0u, NV_TABLE_TEXT_INPUT_REQUIRED, 1u);
  set_bits(0u, NV_TABLE_TEXT_INPUT_INPUT_KIND, NV_INPUT_KIND_SEARCH);
  set_bits(0u, NV_TABLE_TEXT_INPUT_INPUT_MODE, NV_INPUT_MODE_TEXT);
  set_bits(0u, NV_TABLE_TEXT_INPUT_AUTOFILL, NV_AUTOFILL_HINT_USERNAME);
  set_bits(0u, NV_TABLE_TEXT_INPUT_MIN_LENGTH, 2u);
  set_bits(0u, NV_TABLE_TEXT_INPUT_MAX_LENGTH, 32u);
  set_bits(0u, NV_TABLE_TEXT_INPUT_VALUE_GEN, 7u);
  set_bits(0u, NV_TABLE_TEXT_INPUT_SELECTION_START, 1u);
  set_bits(0u, NV_TABLE_TEXT_INPUT_SELECTION_END, 4u);
  set_bits(0u, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 3u);

  // Row 1 -> node 2: multiline + secure=false -> effective_multiline=true.
  init_row(1u);
  set_bits(1u, NV_TABLE_TEXT_INPUT_MULTILINE, 1u);
  set_bits(1u, NV_TABLE_TEXT_INPUT_VALUE_GEN, 11u);

  // Row 2 -> node 3: multiline + InputKind::Password -> secure suppresses multiline!
  init_row(2u);
  set_bits(2u, NV_TABLE_TEXT_INPUT_MULTILINE, 1u);
  set_bits(2u, NV_TABLE_TEXT_INPUT_INPUT_KIND, NV_INPUT_KIND_PASSWORD);
  set_bits(2u, NV_TABLE_TEXT_INPUT_VALUE_GEN, 42u);

  const uint32_t row_index_dir[1] = {0u};
  std::array<uint32_t, NV_ROW_INDEX_PAGE_LEN> row_index_pages{};
  row_index_pages[1u] = 1u;  // node 1 -> row 0
  row_index_pages[2u] = 2u;  // node 2 -> row 1
  row_index_pages[3u] = 3u;  // node 3 -> row 2
  const uint32_t owners[3] = {1u, 2u, 3u};

  NvTableView tv{};
  tv.key_lo = static_cast<uint32_t>(NV_TABLE_TEXT_INPUT_KEY & 0xFFFFFFFFu);
  tv.key_hi = static_cast<uint32_t>(NV_TABLE_TEXT_INPUT_KEY >> 32u);
  tv.slot = 0u;
  tv.words = NV_TABLE_TEXT_INPUT_WORDS;
  tv.row_count = 3u;
  tv.rows = words.data();
  tv.owners = owners;
  tv.row_index_dir = row_index_dir;
  tv.row_index_dir_len = 1u;
  tv.row_index_pages = row_index_pages.data();
  tv.row_index_page_count = 1u;

  NvNodeRow rows[5]{};
  NvLayoutRect rects[5]{};
  for (uint32_t i = 1u; i <= 4u; ++i) {
    rows[i].flags = NV_NODE_ROW_FLAG_LIVE;
    rows[i].primary_slot = (i <= 3u) ? 0u : NV_PRIMARY_SLOT_NONE;
  }
  NvSceneView sv{};
  sv.schema_hash = NV_RUNTIME_SCHEMA_HASH;
  sv.node_capacity = 5u;
  sv.rows = rows;
  sv.rects = rects;
  sv.text_slab = reinterpret_cast<const uint8_t*>(slab.data());
  sv.text_slab_len = static_cast<uint32_t>(slab.size());
  sv.tables = &tv;
  sv.table_count = 1u;
  nv::host::SceneFactsTable facts{};
  facts.top_layer_states.assign(sv.node_capacity, 0u);
  facts.bind(sv);

  const auto reader = nv::host::SceneReader::open(&sv);
  assert(reader.has_value());
  const auto tbl = reader->find_table(nv::host::Key64{NV_TABLE_TEXT_INPUT_KEY});
  assert(tbl.has_value());

  TextInputSnapshot s1;
  assert(read_text_input_snapshot(*reader, *tbl, 1u, s1));
  assert(s1.value == "hello" && s1.placeholder == "placeholder" && s1.pattern == "^[a-z]+$");
  assert(s1.read_only && s1.required && !s1.multiline && !s1.secure);
  assert(s1.is_search() && !s1.effective_secure() && !s1.effective_multiline());
  assert(s1.effective_mode() == NV_INPUT_MODE_SEARCH);
  assert(s1.autofill.has_value() && *s1.autofill == NV_AUTOFILL_HINT_USERNAME);
  assert(s1.min_length == 2u && s1.max_length == 32u && s1.value_gen == 7u);
  assert(s1.selection_start == 1u && s1.selection_end == 4u && s1.selection_gen == 3u);
  assert(s1.wants(NV_TEXT_INPUT_EVENT_CHANGE) && s1.wants(NV_TEXT_INPUT_EVENT_SUBMIT) &&
         s1.wants(NV_TEXT_INPUT_EVENT_SELECTION_CHANGE));
  assert(!s1.wants(NV_TEXT_INPUT_EVENT_COMPOSITION_START));

  TextInputSnapshot s2;
  assert(read_text_input_snapshot(*reader, *tbl, 2u, s2));
  assert(s2.effective_multiline() && !s2.effective_secure() && s2.value_gen == 11u);
  assert(!s2.autofill.has_value());

  TextInputSnapshot s3;
  assert(read_text_input_snapshot(*reader, *tbl, 3u, s3));
  assert(s3.multiline && s3.effective_secure() && !s3.effective_multiline() && s3.value_gen == 42u);

  // Absent node returns false.
  TextInputSnapshot absent;
  assert(!read_text_input_snapshot(*reader, *tbl, 4u, absent));

  // `text_input_subtag`: bit 0 = effective_multiline, bit 1 = effective_secure (when `include_secure=true`).
  assert(text_input_subtag(*reader, 1u, false) == 0u && text_input_subtag(*reader, 1u, true) == 0u);
  assert(text_input_subtag(*reader, 2u, false) == 1u && text_input_subtag(*reader, 2u, true) == 1u);
  assert(text_input_subtag(*reader, 3u, false) == 0u && text_input_subtag(*reader, 3u, true) == 2u);
  assert(text_input_subtag(*reader, 4u, true) == 0u);
}

void test_spans_wire_decoder() {
  const TextInputSpan item[1] = {
      TextInputSpan{
          .start_byte = 0u,
          .end_byte = 5u,
          .color_rgba = 0xFF00AA22u,
          .background_rgba = 0x80112233u,
          .font_weight = 700u,
          .flags = static_cast<uint16_t>(NV_TEXT_INPUT_SPAN_FLAG_ITALIC | NV_TEXT_INPUT_SPAN_FLAG_UNDERLINE),
      },
  };
  const std::vector<uint8_t> raw = encode_text_input_spans(item);
  const auto decoded = decode_text_input_spans(raw);
  assert(decoded.has_value());
  assert(decoded->content_hash != 0u);
  assert(decoded->spans.size() == 1u);
  assert(decoded->spans[0].start_byte == 0u && decoded->spans[0].end_byte == 5u);
  assert(decoded->spans[0].font_weight == 700u);
  assert(decoded->spans[0].italic() && decoded->spans[0].underline());
  assert(!decoded->spans[0].strikethrough() && !decoded->spans[0].monospace());

  // Tampered content hash is rejected.
  std::vector<uint8_t> tampered = raw;
  tampered[4u] ^= 0x01u;
  assert(!decode_text_input_spans(tampered).has_value());

  // Truncated buffer is rejected.
  assert(!decode_text_input_spans(std::span<const uint8_t>(raw).subspan(0u, raw.size() - 4u)).has_value());
}

}  // namespace

int main() {
  test_generated_constants_and_hints();
  test_core_first_include_order();
  test_controlled_text_sync_async_and_reentrancy();
  test_controlled_text_value_gen();
  test_dispatch_controlled_edit_all_outcomes();
  test_text_offsets();
  test_controlled_selection_sync_and_echo_suppression();
  test_controlled_text_lazy_read_and_needs_publish();
  test_text_input_state_decoder_and_subtags();
  test_spans_wire_decoder();
  test_text_input_spans_suite();
  std::puts("nv_text_input_cxx_test: ok");
  return 0;
}
