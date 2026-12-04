// Separate translation unit verifying CORE-FIRST header inclusion order compiles cleanly with
// `-Wall -Wextra -Werror` and exposes exact 12-word `nve.text_input` schema parity.
#include <cassert>

#include <nve/generated/nve_abi.generated.h>
#include <nve/generated/nve_tables.generated.h>
#include <nve/text_input/nve_text_input_tables.generated.h>
#include <nve/text_input/text_input_hints.hpp>

void test_core_first_include_order() {
  static_assert(NVE_TABLE_TEXT_INPUT_WORDS == 12u);
  static_assert(NVE_TABLE_TEXT_INPUT_DENSE == 0);
  static_assert(NVE_TABLE_TEXT_INPUT_EVENTS_WORD == 0x00u);
  static_assert(NVE_TABLE_TEXT_INPUT_REALIZATION_PRIORITY == 40u);
  static_assert(NVE_TABLE_TEXT_INPUT_DESC.words == 12u);
  static_assert(NVE_TEXT_INPUT_EVENT_CHANGE == 0);
  static_assert(NVE_TEXT_INPUT_EVENT_COMPOSITION_END == 4);
  static_assert(NVE_TEXT_INPUT_EVENT_SET_COMPOSITION_END == 16u);
  static_assert(nve::text_input::event_set_bit(NVE_TEXT_INPUT_EVENT_COMPOSITION_END) ==
                NVE_TEXT_INPUT_EVENT_SET_COMPOSITION_END);
  static_assert(nve::text_input::effective_input_mode(NVE_INPUT_MODE_TEXT, NVE_INPUT_KIND_EMAIL) ==
                NVE_INPUT_MODE_EMAIL);
  assert(NVE_TABLE_TEXT_INPUT_DESC.words == 12u);
}
