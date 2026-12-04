#include <cassert>
#include <cstdint>
#include <cstdio>
#include <limits>
#include <optional>
#include <string>
#include <string_view>

// Include module header FIRST and core headers SECOND to prove transitional coexistence compiles
// cleanly without redefinition errors while matching the exact 12-word core `nve.text_input` layout.
#include <nve/text_input/controlled_text.hpp>
#include <nve/text_input/nve_text_input_tables.generated.h>
#include <nve/text_input/text_input_hints.hpp>
#include <nve/text_input/text_offsets.hpp>
#include <nve/generated/nve_abi.generated.h>
#include <nve/generated/nve_tables.generated.h>

void test_core_first_include_order();

namespace {

using namespace nve::text_input;

void test_generated_constants_and_hints() {
  static_assert(NVE_TABLE_TEXT_INPUT_WORDS == 12u);
  static_assert(NVE_TABLE_TEXT_INPUT_DENSE == 0);
  static_assert(NVE_TABLE_TEXT_INPUT_EVENTS_WORD == 0x00u);
  static_assert(NVE_TABLE_TEXT_INPUT_REALIZATION_PRIORITY == 40u);
  static_assert(NVE_TABLE_TEXT_INPUT_DESC.words == 12u);

  static_assert(NVE_TEXT_INPUT_EVENT_CHANGE == 0);
  static_assert(NVE_TEXT_INPUT_EVENT_SUBMIT == 1);
  static_assert(NVE_TEXT_INPUT_EVENT_COMPOSITION_START == 2);
  static_assert(NVE_TEXT_INPUT_EVENT_COMPOSITION_UPDATE == 3);
  static_assert(NVE_TEXT_INPUT_EVENT_COMPOSITION_END == 4);

  static_assert(NVE_TEXT_INPUT_EVENT_SET_CHANGE == 1u);
  static_assert(NVE_TEXT_INPUT_EVENT_SET_SUBMIT == 2u);
  static_assert(NVE_TEXT_INPUT_EVENT_SET_COMPOSITION_START == 4u);
  static_assert(NVE_TEXT_INPUT_EVENT_SET_COMPOSITION_UPDATE == 8u);
  static_assert(NVE_TEXT_INPUT_EVENT_SET_COMPOSITION_END == 16u);

  static_assert(event_set_bit(NVE_TEXT_INPUT_EVENT_CHANGE) == NVE_TEXT_INPUT_EVENT_SET_CHANGE);
  static_assert(event_set_bit(NVE_TEXT_INPUT_EVENT_SUBMIT) == NVE_TEXT_INPUT_EVENT_SET_SUBMIT);
  static_assert(event_set_bit(NVE_TEXT_INPUT_EVENT_COMPOSITION_START) == NVE_TEXT_INPUT_EVENT_SET_COMPOSITION_START);
  static_assert(event_set_bit(NVE_TEXT_INPUT_EVENT_COMPOSITION_UPDATE) == NVE_TEXT_INPUT_EVENT_SET_COMPOSITION_UPDATE);
  static_assert(event_set_bit(NVE_TEXT_INPUT_EVENT_COMPOSITION_END) == NVE_TEXT_INPUT_EVENT_SET_COMPOSITION_END);
  static_assert(event_set_bit(static_cast<NveTextInputEvent>(5)) == 0u);

  static_assert(NVE_INPUT_KIND_TEXT == 0u);
  static_assert(NVE_INPUT_KIND_PASSWORD == 2u);
  static_assert(NVE_INPUT_KIND_HIDDEN == 9u);
  static_assert(NVE_INPUT_MODE_TEXT == 0u);
  static_assert(NVE_INPUT_MODE_SEARCH == 6u);
  static_assert(NVE_AUTOFILL_HINT_OFF == 0u);
  static_assert(NVE_AUTOFILL_HINT_ONE_TIME_CODE == 8u);
  static_assert(NVE_AUTOFILL_HINT_CC_CSC == 15u);

  static_assert(effective_input_mode(NVE_INPUT_MODE_TEXT, NVE_INPUT_KIND_EMAIL) == NVE_INPUT_MODE_EMAIL);
  static_assert(effective_input_mode(NVE_INPUT_MODE_TEXT, NVE_INPUT_KIND_NUMBER) == NVE_INPUT_MODE_DECIMAL);
  static_assert(effective_input_mode(NVE_INPUT_MODE_NUMERIC, NVE_INPUT_KIND_EMAIL) == NVE_INPUT_MODE_NUMERIC);
  static_assert(is_secure_input(false, NVE_INPUT_KIND_PASSWORD));
  static_assert(is_secure_input(true, NVE_INPUT_KIND_TEXT));
  static_assert(!is_secure_input(false, NVE_INPUT_KIND_TEXT));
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
}

}  // namespace

int main() {
  test_generated_constants_and_hints();
  test_core_first_include_order();
  test_controlled_text_sync_async_and_reentrancy();
  test_controlled_text_value_gen();
  test_dispatch_controlled_edit_all_outcomes();
  test_text_offsets();
  std::puts("nve_text_input_cxx_test: ok");
  return 0;
}
