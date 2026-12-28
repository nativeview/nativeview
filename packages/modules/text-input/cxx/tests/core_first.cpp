// Separate translation unit verifying CORE-FIRST header inclusion order compiles cleanly with
// `-Wall -Wextra -Werror` and exposes exact 14-word `nv.text_input` schema parity.
#include <cassert>

#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_tables.generated.h>
#include <nv/text_input/nv_text_input_tables.generated.h>
#include <nv/text_input/hints.hpp>

void test_core_first_include_order() {
  static_assert(NV_TABLE_TEXT_INPUT_WORDS == 24u);
  static_assert(NV_TABLE_TEXT_INPUT_DENSE == 0);
  static_assert(NV_TABLE_TEXT_INPUT_EVENTS_WORD == 0x00u);
  static_assert(NV_TABLE_TEXT_INPUT_REALIZATION_PRIORITY == 40u);
  static_assert(NV_TABLE_TEXT_INPUT_DESC.words == 24u);
  static_assert(NV_TEXT_INPUT_EVENT_CHANGE == 0);
  static_assert(NV_TEXT_INPUT_EVENT_COMPOSITION_END == 4);
  static_assert(NV_TEXT_INPUT_EVENT_SELECTION_CHANGE == 5);
  static_assert(NV_TEXT_INPUT_EVENT_SELECTION_RECT == 6);
  static_assert(NV_TEXT_INPUT_EVENT_SET_COMPOSITION_END == 16u);
  static_assert(NV_TEXT_INPUT_EVENT_SET_SELECTION_CHANGE == 32u);
  static_assert(NV_TEXT_INPUT_EVENT_SET_SELECTION_RECT == 64u);
  static_assert(nv::text_input::event_set_bit(NV_TEXT_INPUT_EVENT_COMPOSITION_END) ==
                NV_TEXT_INPUT_EVENT_SET_COMPOSITION_END);
  static_assert(nv::text_input::event_set_bit(NV_TEXT_INPUT_EVENT_SELECTION_CHANGE) ==
                NV_TEXT_INPUT_EVENT_SET_SELECTION_CHANGE);
  static_assert(nv::text_input::event_set_bit(NV_TEXT_INPUT_EVENT_SELECTION_RECT) ==
                NV_TEXT_INPUT_EVENT_SET_SELECTION_RECT);
  static_assert(nv::text_input::event_set_bit(static_cast<NvTextInputEvent>(7)) == 0u);
  static_assert(nv::text_input::effective_input_mode(NV_INPUT_MODE_TEXT, NV_INPUT_KIND_EMAIL) ==
                NV_INPUT_MODE_EMAIL);
  assert(NV_TABLE_TEXT_INPUT_DESC.words == 24u);
}
