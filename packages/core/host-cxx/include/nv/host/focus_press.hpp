// Which press moves the focus, and where to: the port of `nativeview_engine::press_focus`
// ([INV:press-focus-conformance]). As in a browser, a press ends what people edit unless it lands on something that
// leaves the focus alone.
#pragma once

#include <nv/generated/nv_gesture_policy.generated.h>
#include <nv/generated/nv_tables.generated.h>
#include <nv/host/bound_table.hpp>
#include <nv/host/runtime_session.hpp>
#include <nv/host/scene_reader.hpp>

#include <algorithm>
#include <array>
#include <atomic>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <optional>

namespace nv::host {

/// Focus target of a primary press on `hit` (the deepest painted node, 0: nothing): the nearest focusable
/// ancestor-or-self, 0 to blur, or `current` when the walk reaches an `Interaction.keep_focus_on_press` node first. The
/// keeper itself never takes the focus.
[[nodiscard]] inline uint32_t press_focus_target(const SceneReader& scene, uint32_t hit, uint32_t current) noexcept {
  BoundTable interaction;
  interaction.bind(scene, NV_TABLE_INTERACTION_DESC);
  uint32_t id = hit;
  for (uint32_t depth = 0u; id != 0u && depth < NV_MAX_TREE_DEPTH; ++depth) {
    const uint32_t index = node_index(id);
    if (scene.node_id(index) != id) return 0u;
    const NvNodeRow& row = *scene.row(index);
    if (const RowRef r = interaction.at(index, row); r.present() && r.boolean(NV_TABLE_INTERACTION_KEEP_FOCUS_ON_PRESS)) {
      return current;
    }
    if (scene.facts().focusable_at(index) != 0u) return id;
    if (row.parent == id) return 0u;
    id = row.parent;
  }
  return 0u;
}

/// Finds the press that moves the focus among the samples of all contacts.
///
/// - A mouse presses on the way down, with its primary button.
/// - A finger or a pen presses when it lifts: scrolling a page does not end an edit. It was the only contact, stayed
///   within the slop, lifted before the time of a long press, and no gesture took it.
///
/// Ask twice for each sample. `before` comes before the app hears of it, so that what the app focuses in answer to the
/// release of a finger keeps the focus. `after` comes with the answer of the core. Samples that go to a native control and
/// not to the core count too, with an empty answer.
class FocusPress {
 public:
  /// One sample as the OS reports it (`event`: `NV_INTERACTION_EVENT_POINTER_*`, `x` and `y` in logical points).
  struct Sample {
    uint8_t event = 0u;
    uint32_t id = 0u;
    uint8_t pointer_type = NV_POINTER_TYPE_TOUCH;
    uint8_t button = 0u;
    float x = 0.0f;
    float y = 0.0f;
    uint64_t timestamp_us = 0u;
  };

  /// What the OS calls a tap, as the host reports it to the runtime (0: the default of the engine).
  void set_limits(const NvGestureSettings& os) noexcept {
    slop_ = os.touch_slop_dp > 0.0f ? os.touch_slop_dp : static_cast<float>(NV_TOUCH_SLOP_DP);
    long_press_us_ = (os.long_press_ms > 0u ? os.long_press_ms : NV_LONG_PRESS_MS) * uint64_t{1'000};
  }

  /// Whether `s` ends the press of a finger or pen that moves the focus.
  [[nodiscard]] bool before(const Sample& s) noexcept {
    if (s.pointer_type == NV_POINTER_TYPE_MOUSE) return false;
    switch (s.event) {
      case NV_INTERACTION_EVENT_POINTER_DOWN: {
        lift(s.id);  // its release was lost
        const bool is_alone = count_ == 0u;
        if (count_ < down_.size()) down_[count_++] = s.id;
        candidate_ = is_alone ? std::optional<Candidate>{Candidate{s.id, s.x, s.y, s.timestamp_us, std::nullopt}} : std::nullopt;
        return false;
      }
      case NV_INTERACTION_EVENT_POINTER_MOVE:
        if (candidate_ && candidate_->id == s.id && !is_near(s)) candidate_.reset();
        return false;
      case NV_INTERACTION_EVENT_POINTER_UP: {
        lift(s.id);
        if (!candidate_ || candidate_->id != s.id) return false;
        const bool is_short = s.timestamp_us < candidate_->since_us + long_press_us_;
        const bool is_press = is_near(s) && is_short;
        candidate_.reset();
        return is_press;
      }
      case NV_INTERACTION_EVENT_POINTER_CANCEL:
        lift(s.id);
        candidate_.reset();
        return false;
      default:
        return false;
    }
  }

  /// Whether `s`, which the core answered with the `NV_POINTER_OUTCOME_*` bits `outcome`, is the press of a mouse that
  /// moves the focus.
  [[nodiscard]] bool after(const Sample& s, uint32_t outcome) noexcept {
    const bool is_taken = (outcome & (NV_POINTER_OUTCOME_CONSUMED | NV_POINTER_OUTCOME_MODAL_BARRIER)) != 0u;
    if (s.pointer_type == NV_POINTER_TYPE_MOUSE) {
      return s.event == NV_INTERACTION_EVENT_POINTER_DOWN && s.button == 0u && !is_taken;
    }
    if (candidate_) {
      // What captures every contact that goes down still gets presses. What captures one later started a gesture.
      const bool is_captured = (outcome & NV_POINTER_OUTCOME_CLAIMED) != 0u;
      if (!candidate_->is_captured) candidate_->is_captured = is_captured;
      if (is_taken || (is_captured && !*candidate_->is_captured)) candidate_.reset();
    }
    return false;
  }

  /// Forgets all contacts: the OS took them away, or the surface is gone.
  void clear() noexcept {
    count_ = 0u;
    candidate_.reset();
  }

 private:
  /// A finger that can still turn out to be a press.
  struct Candidate {
    uint32_t id;
    float x;
    float y;
    uint64_t since_us;
    /// Whether the app captured the contact when it went down (empty: it has not answered yet).
    std::optional<bool> is_captured;
  };

  [[nodiscard]] bool is_near(const Sample& s) const noexcept {
    const float dx = s.x - candidate_->x, dy = s.y - candidate_->y;
    return dx * dx + dy * dy <= slop_ * slop_;
  }

  void lift(uint32_t id) noexcept {
    const auto end = down_.begin() + static_cast<std::ptrdiff_t>(count_);
    if (const auto at = std::find(down_.begin(), end, id); at != end) *at = down_[--count_];
  }

  std::array<uint32_t, NV_MAX_ACTIVE_POINTERS> down_{};
  size_t count_ = 0u;
  std::optional<Candidate> candidate_;
  float slop_ = static_cast<float>(NV_TOUCH_SLOP_DP);
  uint64_t long_press_us_ = NV_LONG_PRESS_MS * uint64_t{1'000};
};

/// Lets the app have `sample`, and moves the focus if it is the press that does:
/// - `focused()`: the focused node (0: none);
/// - `focus(node)`: gives `node` the focus, 0 takes it away;
/// - `send()`: gives the sample to the core, brings the views up to date, and returns the answer. For a sample that only a
///   native control gets, it does nothing and returns 0.
/// A finger moves the focus before `send` and a mouse after it, like a browser. Returns the answer of `send`. Nothing is
/// touched any more once `alive` (null: always) says that a callback destroyed the host.
template <class Focused, class Focus, class Send>
uint32_t dispatch_focus_press(FocusPress& press, const FocusPress::Sample& sample, const RuntimeSession& runtime,
                              std::shared_ptr<std::atomic<bool>> alive, Focused&& focused, Focus&& focus, Send&& send) {
  const auto live = [&alive] { return !alive || alive->load(std::memory_order_acquire); };
  const auto hit_test = [&] {
    uint32_t node = 0u;
    return runtime.hit_test_painted(sample.x, sample.y, &node) == NV_RUNTIME_OK ? node : 0u;
  };
  const auto move = [&](uint32_t hit) {
    const uint32_t current = focused();
    uint32_t target = current;
    if (const auto guard = runtime.acquire_scene()) target = press_focus_target(guard->reader(), hit, current);
    if (target != current) (void)focus(target);
  };
  if (sample.id == NV_POINTER_ID_ALL) press.clear();
  if (press.before(sample)) {
    move(hit_test());
    if (!live()) return 0u;
  }
  // The app may take away what the mouse went down on, in answer to it.
  const bool is_mouse_down =
      sample.event == NV_INTERACTION_EVENT_POINTER_DOWN && sample.pointer_type == NV_POINTER_TYPE_MOUSE;
  const uint32_t under_mouse = is_mouse_down ? hit_test() : 0u;
  const uint32_t outcome = send();
  if (live() && press.after(sample, outcome)) move(under_mouse);
  return outcome;
}

}  // namespace nv::host
