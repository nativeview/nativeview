// A press outside of a field ends the edit, as in a browser ([INV:press-focus-conformance]): the focused node of the host, which
// `NvWinHostWindow` lets the Win32 focus follow.
#include "nv_host_modules.generated.h"
#include "../helpers.hpp"

#include <nv/host/testing/press_focus_scene.hpp>

namespace {

using namespace nv::win;
using namespace nv::win::test;
using nv::host::testing::PressFocusScene;

struct Form {
  static constexpr bool kFocusesReadOnly = true;
  ScriptedApp app;
  std::unique_ptr<NvWinHost> host = make_host(WinHostConfig{.width = PressFocusScene::kWidth, .height = PressFocusScene::kHeight});
  uint8_t pointer_type = NV_POINTER_TYPE_MOUSE;
  uint64_t now_us = 1'000'000u;

  Form() {
    PressFocusScene::build(app.w);
    nv::host_modules::register_component_plugins(*host);
    NV_CHECK(host->attach_interface(&ScriptedApp::get_interface));
    flush();
  }
  void flush() { ScriptedApp::flush(*host); }
  void focus(uint32_t node) {
    (void)host->set_focused_node(node);
    NV_CHECK(host->focused_node() == node);
  }
  [[nodiscard]] uint32_t focused() const { return host->focused_node(); }
  [[nodiscard]] bool is_editing(uint32_t node) const { return host->focused_node() == node; }
  [[nodiscard]] bool has_overlay() const { return !host->visual_tree().top_layer().empty(); }
  void press(float x, float y, uint8_t button = 0u) {
    now_us += 1'000'000u;
    (void)host->pointer(NV_INTERACTION_EVENT_POINTER_DOWN, x, y, 1u, pointer_type, button, button == 2u ? 2u : 1u, nullptr, now_us);
    (void)host->pointer(NV_INTERACTION_EVENT_POINTER_UP, x, y, 1u, pointer_type, button, 0u, nullptr, now_us + 50'000u);
  }
  void touch(NvInteractionEvent event, uint32_t id, float x, float y, uint64_t ms) {
    const bool is_down = event == NV_INTERACTION_EVENT_POINTER_DOWN || event == NV_INTERACTION_EVENT_POINTER_MOVE;
    (void)host->pointer(event, x, y, id, NV_POINTER_TYPE_TOUCH, 0u, is_down ? 1u : 0u, nullptr, ms * 1'000u);
  }
};

void expect(bool is_true, const std::string& what) {
  if (!is_true) std::cerr << "press focus: " << what << "\n";
  NV_CHECK(is_true);
}

void test_every_press_on_a_form() {
  for (const uint8_t type : {NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH, NV_POINTER_TYPE_PEN}) {
    Form form;
    form.pointer_type = type;
    PressFocusScene::check(form.app, form, expect);
    PressFocusScene::check_touch(form, expect);
    PressFocusScene::check_popover(form.app, form, expect);
    PressFocusScene::check_removal(form.app, form, expect);
  }
}

void test_only_the_primary_button_ends_the_edit() {
  Form form;
  const auto empty = PressFocusScene::box(PressFocusScene::kEmpty);
  form.focus(PressFocusScene::kField);
  form.press(empty.mid_x(), empty.mid_y(), 2u);
  NV_CHECK(form.is_editing(PressFocusScene::kField));
}

/// A window that lost the focus cancels all contacts at once. The next finger is alone again.
void test_a_cancel_of_everything_forgets_the_fingers() {
  Form form;
  const auto empty = PressFocusScene::box(PressFocusScene::kEmpty);
  form.focus(PressFocusScene::kField);
  form.touch(NV_INTERACTION_EVENT_POINTER_DOWN, 40u, empty.mid_x(), empty.mid_y(), 1'000u);
  (void)form.host->pointer(NV_INTERACTION_EVENT_POINTER_CANCEL, 0.0f, 0.0f, NV_POINTER_ID_ALL, NV_POINTER_TYPE_MOUSE);
  NV_CHECK(form.is_editing(PressFocusScene::kField));
  form.touch(NV_INTERACTION_EVENT_POINTER_DOWN, 41u, empty.mid_x(), empty.mid_y(), 2'000u);
  form.touch(NV_INTERACTION_EVENT_POINTER_UP, 41u, empty.mid_x(), empty.mid_y(), 2'050u);
  NV_CHECK(form.focused() == 0u);
}

/// What the window asks before it takes the keys from another one.
void test_the_node_that_a_press_would_focus() {
  Form form;
  const auto at = [&](uint32_t node) {
    const auto box = PressFocusScene::box(node);
    return form.host->focus_target(box.mid_x(), box.mid_y());
  };
  NV_CHECK(at(PressFocusScene::kButtonLabel) == std::optional<uint32_t>{PressFocusScene::kButton});
  NV_CHECK(at(PressFocusScene::kEmpty) == std::optional<uint32_t>{0u});
  NV_CHECK(at(PressFocusScene::kDisabled) == std::optional<uint32_t>{0u});
  NV_CHECK(at(PressFocusScene::kKeeperLabel) == std::nullopt);
}

}  // namespace

void nv_test_win_press_focus() {
  test_every_press_on_a_form();
  test_only_the_primary_button_ends_the_edit();
  test_a_cancel_of_everything_forgets_the_fingers();
  test_the_node_that_a_press_would_focus();
}
