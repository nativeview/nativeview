// Separate translation unit verifying CORE-FIRST header inclusion order compiles cleanly with
// `-Wall -Wextra -Werror` and matches the generated `nv.button` / `nv.pressable` schemas & policy.
#include <cassert>

#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_tables.generated.h>
#include <nv/button/nv_button_policy.generated.h>
#include <nv/button/nv_button_tables.generated.h>
#include <nv/button/nv_button_values.generated.h>
#include <nv/button/state.hpp>

void test_core_first_include_order() {
  static_assert(NV_TABLE_BUTTON_WORDS == 8u);
  static_assert(NV_TABLE_BUTTON_DENSE == 0);
  static_assert(NV_TABLE_BUTTON_REALIZATION_PRIORITY == 90u);
  static_assert(NV_TABLE_BUTTON_DESC.words == 8u);

  static_assert(NV_TABLE_PRESSABLE_WORDS == 2u);
  static_assert(NV_TABLE_PRESSABLE_DENSE == 0);
  static_assert(NV_TABLE_PRESSABLE_REALIZATION_PRIORITY == 92u);
  static_assert(NV_TABLE_PRESSABLE_DESC.words == 2u);

  static_assert(NV_BUTTON_VARIANT_PRIMARY == 0u);
  static_assert(NV_BUTTON_VARIANT_SECONDARY == 1u);
  static_assert(NV_BUTTON_VARIANT_GHOST == 2u);
  static_assert(NV_BUTTON_VARIANT_DESTRUCTIVE == 3u);
  static_assert(NV_BUTTON_VARIANT_OUTLINE == 4u);
  static_assert(NV_BUTTON_VARIANT_GLASS == 5u);

  static_assert(NV_BUTTON_SIZE_SM == 0u);
  static_assert(NV_BUTTON_SIZE_MD == 1u);
  static_assert(NV_BUTTON_SIZE_LG == 2u);

  static_assert(NV_BUTTON_ROLE_BUTTON == 0u);
  static_assert(NV_BUTTON_ROLE_SUBMIT == 1u);
  static_assert(NV_BUTTON_ROLE_RESET == 2u);

  static_assert(NV_BUTTON_HEIGHT_PX_COUNT == 3u);
  static_assert(NV_BUTTON_VARIANT_FILL_RGBA_COUNT == 6u);
  static_assert(nv::button::policy_radius_px() == static_cast<float>(NV_BUTTON_RADIUS_PX));
  static_assert(nv::button::policy_border_px() == static_cast<float>(NV_BUTTON_BORDER_PX));
  assert(nv::button::policy_height_px(NV_BUTTON_SIZE_MD) == static_cast<float>(NV_BUTTON_HEIGHT_PX[1]));
  assert(NV_TABLE_BUTTON_DESC.words == 8u);
  assert(NV_TABLE_PRESSABLE_DESC.words == 2u);
}
