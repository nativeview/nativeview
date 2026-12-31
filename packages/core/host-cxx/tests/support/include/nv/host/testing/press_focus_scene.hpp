// The form on which every native host checks that a press moves the focus ([INV:press-focus-conformance]), with its own
// views and its own pointer events. The rule itself has generated cases (`press_focus_vectors.generated.hpp`).
//
//   ScriptedApp app;
//   PressFocusScene::build(app.w);
//   host.attach_interface(&ScriptedApp::get_interface);
//   PressFocusScene::check(app, driver, [](bool is_true, const std::string& what) { ... });
//
// `check_touch`, `check_popover` and `check_removal` follow on the same scene, in this order: the last one takes it apart.
#pragma once

#include <array>
#include <cstdint>
#include <string>
#include <vector>

#include <nv/generated/nv_press_policy.generated.h>
#include <nv/generated/nv_tables.generated.h>
#include <nv/host/nv02_writer.hpp>
#include <nv/host/testing/scripted_app.hpp>
#include <nv/text_input/nv_text_input_tables.generated.h>

namespace nv::host::testing {

struct PressFocusScene {
  static constexpr float kWidth = 320.0f, kHeight = 480.0f;
  static constexpr uint32_t kRoot = 1u, kField = 2u, kOther = 3u, kButton = 4u, kButtonLabel = 5u, kKeeper = 6u,
                            kKeeperLabel = 7u, kDisabled = 8u, kReadOnly = 9u, kEmpty = 10u, kPopover = 11u;

  struct Box {
    float x, y, width, height;
    [[nodiscard]] constexpr float mid_x() const noexcept { return x + width * 0.5f; }
    [[nodiscard]] constexpr float mid_y() const noexcept { return y + height * 0.5f; }
  };

  /// Where a node is on the surface. A label is at the start of the row it is in.
  [[nodiscard]] static constexpr Box box(uint32_t node) noexcept {
    constexpr float kRow = 44.0f;
    const auto row = [](uint32_t at) { return Box{10.0f, 10.0f + kRow * static_cast<float>(at), 280.0f, 32.0f}; };
    const auto label = [&](uint32_t at) { return Box{row(at).x + 4.0f, row(at).y + 6.0f, 60.0f, 20.0f}; };
    switch (node) {
      case kField: return row(0u);
      case kOther: return row(1u);
      case kButton: return row(2u);
      case kButtonLabel: return label(2u);
      case kKeeper: return row(3u);
      case kKeeperLabel: return label(3u);
      case kDisabled: return row(4u);
      case kReadOnly: return row(5u);
      case kEmpty: return row(6u);
      case kPopover: return Box{20.0f, 380.0f, 120.0f, 60.0f};
      default: return Box{0.0f, 0.0f, kWidth, kHeight};
    }
  }

  static void build(Nv02Writer& w) {
    for (uint32_t node = kRoot; node <= kPopover; ++node) w.create(node);
    w.set_children(kRoot, std::vector<uint32_t>{kField, kOther, kButton, kKeeper, kDisabled, kReadOnly, kEmpty, kPopover});
    w.set_children(kButton, std::vector<uint32_t>{kButtonLabel});
    w.set_children(kKeeper, std::vector<uint32_t>{kKeeperLabel});
    place(w, kRoot, box(kRoot));
    for (uint32_t node = kField; node <= kPopover; ++node) {
      Box at = box(node);
      if (node == kButtonLabel || node == kKeeperLabel) {
        const Box around = box(node - 1u);
        at.x -= around.x;
        at.y -= around.y;
      }
      place(w, node, at);
    }
    for (const uint32_t field : {kField, kOther, kDisabled, kReadOnly}) {
      (void)w.set_str(field, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "draft");
      (void)w.set_bool(field, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
      (void)w.set_bool(field, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CAPTURES_TEXT_KEYS, true);
      (void)w.set_events(field, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
                         NV_INTERACTION_EVENT_SET_FOCUS | NV_INTERACTION_EVENT_SET_BLUR);
    }
    (void)w.set_bool(kDisabled, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
    (void)w.set_bool(kReadOnly, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_READ_ONLY, true);
    for (const uint32_t button : {kButton, kKeeper}) {
      (void)w.set_bool(button, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
      (void)w.set_events(button, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
                         NV_INTERACTION_EVENT_SET_PRESS | NV_INTERACTION_EVENT_SET_FOCUS | NV_INTERACTION_EVENT_SET_BLUR);
      (void)w.set_str(button + 1u, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "Label");
    }
    (void)w.set_bool(kKeeper, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_KEEP_FOCUS_ON_PRESS, true);
    // What a field opens, such as its suggestions, is a part of the edit.
    (void)w.set_bool(kPopover, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_KEEP_FOCUS_ON_PRESS, true);
    (void)w.set(kPopover, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_LAYER, NV_OVERLAY_LAYER_POPOVER);
    set_popover(w, false);
  }

  struct Case {
    const char* name;
    uint32_t press;
    /// What has the focus after the press while people edit `kField` (0: nothing).
    uint32_t focus;
    /// The button that hears of the press (0: none).
    uint32_t pressed;
  };

  static constexpr std::array<Case, 10> kCases{{
      {"an empty place", kEmpty, 0u, 0u},
      {"the page behind everything", kRoot, 0u, 0u},
      {"a button", kButton, kButton, kButton},
      {"the label in a button", kButtonLabel, kButton, kButton},
      {"a button that keeps the focus", kKeeper, kField, kKeeper},
      {"the label in a button that keeps the focus", kKeeperLabel, kField, kKeeper},
      {"a disabled field", kDisabled, 0u, 0u},
      {"the field itself", kField, kField, 0u},
      {"another field", kOther, kOther, 0u},
      {"a field that is read only", kReadOnly, kReadOnly, 0u},
  }};

  /// Presses every place while people edit `kField`. `Driver`: `focus(node)`, `press(x, y)` (a whole click or tap),
  /// `focused()`, `is_editing(node)` (whether the native field takes what people type), and `kFocusesReadOnly` (whether the
  /// toolkit gives a field that is read only the focus at all).
  template <class Driver, class Check>
  static void check(ScriptedApp& app, Driver& driver, Check&& expect) {
    for (const Case& c : kCases) {
      const std::string name = c.name;
      const uint32_t focus = c.focus == kReadOnly && !Driver::kFocusesReadOnly ? 0u : c.focus;
      driver.focus(kField);
      expect(driver.is_editing(kField), name + ": the field is not being edited before the press");
      app.events.clear();
      press(driver, c.press);
      expect(driver.focused() == focus,
             name + ": node " + std::to_string(driver.focused()) + " has the focus instead of " + std::to_string(focus));
      expect(driver.is_editing(kField) == (focus == kField), name + ": the native field does not follow the focus");
      std::vector<Heard> expected;
      if (focus != kField) expected.push_back({kField, NV_INTERACTION_EVENT_BLUR});
      if (focus != kField && focus != 0u) expected.push_back({focus, NV_INTERACTION_EVENT_FOCUS});
      if (c.pressed != 0u) expected.push_back({c.pressed, NV_INTERACTION_EVENT_PRESS});
      const std::vector<Heard> found = heard(app);
      expect(found == expected, name + ": the app heard " + spell(found) + " instead of " + spell(expected));
    }
  }

  /// One finger. `Driver` also has `touch(event, id, x, y, ms)`.
  template <class Driver, class Check>
  static void check_touch(Driver& driver, Check&& expect) {
    const Box at = box(kEmpty);
    const float x = at.mid_x(), y = at.mid_y();
    const auto down = [&](uint32_t id, float dx, uint64_t ms) { driver.touch(NV_INTERACTION_EVENT_POINTER_DOWN, id, x + dx, y, ms); };
    const auto move = [&](uint32_t id, float dy, uint64_t ms) { driver.touch(NV_INTERACTION_EVENT_POINTER_MOVE, id, x, y + dy, ms); };
    const auto up = [&](uint32_t id, float dx, uint64_t ms) { driver.touch(NV_INTERACTION_EVENT_POINTER_UP, id, x + dx, y, ms); };
    const auto stays = [&](const char* what) {
      expect(driver.focused() == kField && driver.is_editing(kField), std::string(what) + " ends the edit");
      driver.focus(kField);
    };
    driver.focus(kField);
    down(7u, 0.0f, 1'000u);
    expect(driver.is_editing(kField), "a finger that goes down ends the edit");
    move(7u, NV_TOUCH_SLOP_DP * 3.0f, 1'020u);
    move(7u, 0.0f, 1'040u);
    up(7u, 0.0f, 1'060u);
    stays("a drag that comes back");
    down(8u, 0.0f, 2'000u);
    up(8u, 0.0f, 2'000u + NV_LONG_PRESS_MS * 2u);
    stays("a finger that rests");
    for (const uint32_t first : {9u, 10u}) {
      const uint64_t since = first * 1'000u;
      down(9u, 0.0f, since);
      down(10u, 60.0f, since + 20u);
      up(first, first == 9u ? 0.0f : 60.0f, since + 40u);
      up(19u - first, first == 9u ? 60.0f : 0.0f, since + 60u);
      stays("a press with two fingers");
    }
    down(11u, 0.0f, 12'000u);
    up(11u, 0.0f, 12'050u);
    expect(driver.focused() == 0u && !driver.is_editing(kField), "a tap leaves the edit going");
  }

  /// A press in what the field opened belongs to the edit. One outside closes it once, moves the focus as ever, and the
  /// field does not get it back. `Driver` also has `flush()` (renders what the app changed) and `has_overlay()`.
  template <class Driver, class Check>
  static void check_popover(ScriptedApp& app, Driver& driver, Check&& expect) {
    app.on_event = [](ScriptedApp& self, const RecordedEvent& e) {
      if (e.ev.table == NV_TABLE_CUSTOM && e.custom_name() == "close") set_popover(self.w, false);
    };
    for (const Case& c : kCases) {
      if (c.press != kEmpty && c.press != kOther && c.press != kButton && c.press != kKeeper) continue;
      const std::string name = std::string("a popover and ") + c.name;
      driver.focus(kField);
      set_popover(app.w, true);
      driver.flush();
      expect(driver.has_overlay() && driver.is_editing(kField), name + ": it opens and leaves the focus");
      app.events.clear();
      press(driver, kPopover);
      expect(driver.has_overlay() && driver.is_editing(kField), name + ": a press in it ends the edit or closes it");
      press(driver, c.press);
      expect(!driver.has_overlay() && app.close_count(kPopover) == 1u,
             name + ": it closes " + std::to_string(app.close_count(kPopover)) + " times");
      expect(driver.focused() == c.focus, name + ": node " + std::to_string(driver.focused()) + " has the focus");
    }
    app.on_event = nullptr;
  }

  /// The app answers the blur: the editor of a cell goes away once what was typed is written.
  template <class Driver, class Check>
  static void check_removal(ScriptedApp& app, Driver& driver, Check&& expect) {
    app.on_event = [](ScriptedApp& self, const RecordedEvent& e) {
      if (e.ev.table != NV_TABLE_INTERACTION || e.ev.event != NV_INTERACTION_EVENT_BLUR || e.ev.node != kField) return;
      self.w.set_children(kRoot, std::vector<uint32_t>{kOther, kButton});
      for (const uint32_t gone : {kField, kKeeperLabel, kKeeper, kDisabled, kReadOnly, kEmpty, kPopover}) self.w.remove(gone);
    };
    driver.focus(kField);
    app.events.clear();
    press(driver, kButton);
    app.on_event = nullptr;
    const std::vector<Heard> expected{
        {kField, NV_INTERACTION_EVENT_BLUR}, {kButton, NV_INTERACTION_EVENT_FOCUS}, {kButton, NV_INTERACTION_EVENT_PRESS}};
    const std::vector<Heard> found = heard(app);
    expect(found == expected, "a field that goes away: the app heard " + spell(found) + " instead of " + spell(expected));
    expect(driver.focused() == kButton, "a field that goes away: the button does not have the focus");
    driver.focus(kOther);
    press(driver, kRoot);
    expect(driver.focused() == 0u, "after a field that went away, the edit does not end");
  }

 private:
  static void set_popover(Nv02Writer& w, bool is_open) {
    (void)w.set(kPopover, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS,
                is_open ? NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_LIGHT_DISMISS : 0u);
  }

  template <class Driver>
  static void press(Driver& driver, uint32_t node) {
    const Box at = box(node);
    driver.press(node == kRoot ? kWidth - 6.0f : at.mid_x(), node == kRoot ? kHeight - 6.0f : at.mid_y());
  }

  struct Heard {
    uint32_t node;
    uint32_t event;
    friend bool operator==(const Heard&, const Heard&) = default;
  };

  static void place(Nv02Writer& w, uint32_t node, Box at) {
    if (node != kRoot) {
      (void)w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
      (void)w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, length_points(at.x));
      (void)w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, length_points(at.y));
    }
    (void)w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(at.width));
    (void)w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(at.height));
  }

  [[nodiscard]] static std::vector<Heard> heard(const ScriptedApp& app) {
    std::vector<Heard> out;
    for (const RecordedEvent& e : app.events) {
      if (e.ev.table != NV_TABLE_INTERACTION) continue;
      const bool is_button = e.ev.node == kButton || e.ev.node == kKeeper;
      if (e.ev.event == NV_INTERACTION_EVENT_FOCUS || e.ev.event == NV_INTERACTION_EVENT_BLUR ||
          (e.ev.event == NV_INTERACTION_EVENT_PRESS && is_button)) {
        out.push_back({e.ev.node, e.ev.event});
      }
    }
    return out;
  }

  [[nodiscard]] static std::string spell(const std::vector<Heard>& events) {
    std::string out = "[";
    for (const Heard& e : events) {
      if (out.size() > 1u) out += ", ";
      out += e.event == NV_INTERACTION_EVENT_PRESS ? "press " : e.event == NV_INTERACTION_EVENT_FOCUS ? "focus " : "blur ";
      out += std::to_string(e.node);
    }
    return out + "]";
  }
};

}  // namespace nv::host::testing
