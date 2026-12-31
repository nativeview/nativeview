// NV host runtime: the one top-layer overlay policy every C++ host (GTK, Qt Widgets, Qt Quick,
// Windows, Apple) reads instead of re-deriving it per host.
//
// Input: the open top-layer overlays in back-to-front paint order (`NvSceneView::overlays`,
// validated by `SceneReader`, which rejects duplicate node ids at ingress) and the runtime's
// published top-layer facts (ABI v12 `close_target` / `topmost_modal`: the runtime decides them,
// hosts never re-derive them from flags). Every query is allocation-free and O(open overlays)
// (`press_outcome`: plus O(depth) tree walks of `Tree`). The policy keeps only what needs the
// press position or the hit node.
//
// - `topmost_modal()`: the modal barrier. Content outside it (and outside overlays painted above
//   it) is inert: non-targetable, non-focusable, hidden from accessibility, never disabled.
// - `close_target()`: the overlay the runtime closes for an unconsumed `Escape` / `GoBack`
//   ([INV:close-request-single-path]). Hosts never send `close` for those keys; a host that must
//   answer synchronously whether it consumed the key (AppKit `cancelOperation:`) consumes it iff
//   this is non-zero (`owns_close_request`) and forwards the `KeyDown` like any other key.
// - `press_outcome(x, y, hit, tree, dismiss)`: primary pointer DOWN light dismiss, the HTML "hide
//   popovers until" rule of the Rust reference (`nativeview_layout::hide_popovers_until`), pinned by the
//   generated conformance vectors ([INV:top-layer-policy-conformance]). Only `LIGHT_DISMISS`
//   overlays and the topmost modal take part; any other overlay (a manual toast) never stops the
//   walk and never closes, but a press inside it lands in an open overlay (`Inside` when nothing
//   closes; never blocked by the modal below it). Front to back the walk stops at the first
//   overlay taking part that contains the press (hit node within it, or inside its rect), at the
//   first `LIGHT_DISMISS` overlay whose active anchor holds the hit node (an anchor made inert by
//   a modal is no anchor), and at the topmost modal (the barrier). The backmost `LIGHT_DISMISS`
//   overlay it passed and every `LIGHT_DISMISS` overlay above it close in one batch (`dismiss`,
//   front to back): outside a menu and its submenu closes both, inside the menu only the submenu.
#pragma once

#include <algorithm>
#include <concepts>
#include <cstddef>
#include <cstdint>
#include <span>
#include <string_view>
#include <utility>
#include <vector>

#include "../generated/nv_runtime_abi.generated.h"
#include "../generated/nv_scene_facts.generated.hpp"

// A view's accessor whose result borrows the viewed storage, never the (often temporary) view:
// GCC's `-Wdangling-reference` otherwise flags `tree.top_layer().overlays()` in a range-for.
#if defined(__has_cpp_attribute)
#if __has_cpp_attribute(gnu::no_dangling)
#define NV_BORROWS_VIEWED [[gnu::no_dangling]]
#endif
#endif
#ifndef NV_BORROWS_VIEWED
#define NV_BORROWS_VIEWED
#endif

namespace nv::host {

[[nodiscard]] constexpr bool overlay_is_modal(const NvOverlayItem& ov) noexcept {
  return (ov.flags & NV_OVERLAY_FLAG_MODAL) != 0u;
}
[[nodiscard]] constexpr bool overlay_has_scrim(const NvOverlayItem& ov) noexcept {
  return (ov.flags & NV_OVERLAY_FLAG_BACKDROP_SCRIM) != 0u;
}
[[nodiscard]] constexpr bool overlay_light_dismiss(const NvOverlayItem& ov) noexcept {
  return (ov.flags & NV_OVERLAY_FLAG_LIGHT_DISMISS) != 0u;
}
/// The overlay requests platform-native OS popover presentation (`NSPopover` / `UIPopoverPresentationController`).
[[nodiscard]] constexpr bool overlay_is_native(const NvOverlayItem& ov) noexcept {
  return (ov.flags & NV_OVERLAY_FLAG_NATIVE) != 0u;
}
/// The overlay blocks input to everything painted below it (modal barrier or backdrop scrim).
[[nodiscard]] constexpr bool overlay_blocks_input(const NvOverlayItem& ov) noexcept {
  return (ov.flags & (NV_OVERLAY_FLAG_MODAL | NV_OVERLAY_FLAG_BACKDROP_SCRIM)) != 0u;
}
static_assert(sizeof(NvOverlayItem) == 32u, "same_overlay compares every NvOverlayItem field: extend it");
/// Field-wise equality (the C struct has no `operator==`).
[[nodiscard]] constexpr bool same_overlay(const NvOverlayItem& a, const NvOverlayItem& b) noexcept {
  return a.node_id == b.node_id && a.x == b.x && a.y == b.y && a.width == b.width && a.height == b.height &&
         a.flags == b.flags && a.layer == b.layer && a.placement == b.placement &&
         a.backdrop_color == b.backdrop_color && a.anchor_node_id == b.anchor_node_id;
}
/// Scrim color as straight-alpha channels (`backdrop_color` is RGBA8888 `r | g<<8 | b<<16 | a<<24`).
/// The one scrim rule: an item paints its `backdrop_color` only with `BACKDROP_SCRIM`; otherwise
/// (and for a zero-alpha color) nothing is painted (`a == 0`).
struct ScrimColor {
  uint8_t r = 0u, g = 0u, b = 0u, a = 0u;
  [[nodiscard]] static constexpr ScrimColor of(const NvOverlayItem& ov) noexcept {
    if (!overlay_has_scrim(ov)) return {};
    const uint32_t c = ov.backdrop_color;
    return {static_cast<uint8_t>(c), static_cast<uint8_t>(c >> 8u), static_cast<uint8_t>(c >> 16u),
            static_cast<uint8_t>(c >> 24u)};
  }
  [[nodiscard]] constexpr bool painted() const noexcept { return a != 0u; }
  /// Packed RGBA8888 (`r | g<<8 | b<<16 | a<<24`).
  [[nodiscard]] constexpr uint32_t rgba() const noexcept {
    return uint32_t{r} | (uint32_t{g} << 8u) | (uint32_t{b} << 16u) | (uint32_t{a} << 24u);
  }
  [[nodiscard]] constexpr bool operator==(const ScrimColor&) const noexcept = default;
};

/// `true` when no two overlays share a node id (O(n^2) over the few open overlays; `SceneReader`
/// rejects a scene otherwise).
[[nodiscard]] constexpr bool overlay_ids_unique(std::span<const NvOverlayItem> overlays) noexcept {
  for (size_t i = 1u; i < overlays.size(); ++i) {
    for (size_t j = 0u; j < i; ++j) {
      if (overlays[i].node_id == overlays[j].node_id) return false;
    }
  }
  return true;
}

enum class PressOutcome : uint8_t {
  None,            ///< no overlay claims the press: normal hit-testing
  Inside,          ///< inside an open overlay (or on an active anchor): normal hit-testing
  LightDismiss,    ///< dispatch a non-bubbling `close` to every dismissed overlay, one batch
  BlockedByModal,  ///< outside a modal without `LIGHT_DISMISS`: the press is swallowed
};

struct PressResult {
  PressOutcome outcome = PressOutcome::None;
  uint32_t target = 0u;      ///< `LightDismiss`: the backmost overlay to close
  bool modal_barrier = false;  ///< the press must not reach anything below (a modal stopped it)
  [[nodiscard]] constexpr bool operator==(const PressResult&) const noexcept = default;
};

/// Tree containment a `press_outcome` needs: `is_within(node, ancestor)` (inclusive). Anchors are
/// the items' `anchor_node_id`.
template <class Tree>
concept TopLayerTree = requires(const Tree& t, uint32_t a, uint32_t b) {
  { t.is_within(a, b) } -> std::convertible_to<bool>;
};
/// A `TopLayerTree` that also knows which node ids are live, and which of them take the focus.
template <class Tree>
concept TopLayerFocusTree = TopLayerTree<Tree> && requires(const Tree& t, uint32_t a) {
  { t.is_live(a) } -> std::convertible_to<bool>;
  { t.is_focusable(a) } -> std::convertible_to<bool>;
};

/// The runtime's top-layer scene facts a policy reads (`SceneFacts` minus the per-node states,
/// so a retained copy never borrows a released frame).
struct TopLayerFacts {
  uint32_t topmost_modal = 0u;  ///< the topmost open modal overlay (0: none)
  uint32_t close_target = 0u;   ///< the overlay an unconsumed close request closes (0: none)
  [[nodiscard]] static constexpr TopLayerFacts of(const SceneFacts& f) noexcept {
    return {f.topmost_modal(), f.close_target()};
  }
  [[nodiscard]] constexpr bool operator==(const TopLayerFacts&) const noexcept = default;
};

/// Read-only policy view over open overlays in back-to-front order (see the file docs).
class TopLayerPolicy {
 public:
  constexpr TopLayerPolicy() noexcept = default;
  constexpr TopLayerPolicy(std::span<const NvOverlayItem> overlays, TopLayerFacts facts) noexcept
      : overlays_(overlays), facts_(facts) {}

  NV_BORROWS_VIEWED [[nodiscard]] constexpr std::span<const NvOverlayItem> overlays() const noexcept {
    return overlays_;
  }
  [[nodiscard]] constexpr bool empty() const noexcept { return overlays_.empty(); }

  [[nodiscard]] constexpr const NvOverlayItem* find(uint32_t node_id) const noexcept {
    for (const NvOverlayItem& ov : overlays_) {
      if (ov.node_id == node_id) return &ov;
    }
    return nullptr;
  }

  /// Paint index of the topmost modal overlay (the `topmost_modal` fact); `overlays().size()`
  /// when none. Overlays below it (and all non-overlay content) are inert.
  [[nodiscard]] constexpr size_t topmost_modal_index() const noexcept {
    for (size_t i = overlays_.size(); facts_.topmost_modal != 0u && i-- > 0u;) {
      if (overlays_[i].node_id == facts_.topmost_modal) return i;
    }
    return overlays_.size();
  }
  [[nodiscard]] constexpr uint32_t topmost_modal() const noexcept { return facts_.topmost_modal; }
  /// Overlay `i` sits below the topmost modal (inert like the content); nothing is inert without one.
  [[nodiscard]] constexpr bool is_inert(size_t i) const noexcept {
    const size_t modal = topmost_modal_index();
    return modal < overlays_.size() && i < modal;
  }

  /// The overlay an unconsumed close request closes (the `close_target` fact), 0 when none.
  [[nodiscard]] constexpr uint32_t close_target() const noexcept { return facts_.close_target; }
  /// A pressed `key` is consumed as the close request: a close-request key while an overlay
  /// owns it (`close_target() != 0`). The runtime still receives it as a plain `KeyDown`.
  [[nodiscard]] constexpr bool owns_close_request(std::string_view key) const noexcept {
    return is_close_request_key(key) && facts_.close_target != 0u;
  }

  /// Node `node` takes focus and input: everything without a modal, else only the topmost modal
  /// and the overlays above it (a popover opened inside the modal included).
  template <TopLayerTree Tree>
  [[nodiscard]] bool in_active_layer(uint32_t node, const Tree& tree) const {
    const size_t modal = topmost_modal_index();
    if (modal == overlays_.size()) return true;
    for (size_t i = modal; i < overlays_.size(); ++i) {
      if (node != 0u && tree.is_within(node, overlays_[i].node_id)) return true;
    }
    return false;
  }

  /// Primary pointer-down outcome at viewport `(x, y)` over native hit node `hit` (0: none);
  /// `dismiss(node_id)` receives every overlay to close, front to back (see the file docs).
  template <TopLayerTree Tree, class Dismiss>
  [[nodiscard]] PressResult press_outcome(float x, float y, uint32_t hit, const Tree& tree, Dismiss&& dismiss) const {
    const auto within = [&](uint32_t node) { return hit != 0u && node != 0u && tree.is_within(hit, node); };
    const size_t modal = topmost_modal_index();
    size_t from = overlays_.size();
    bool barrier = false;
    bool inside = false;
    for (size_t i = overlays_.size(); i-- > 0u;) {
      const NvOverlayItem& ov = overlays_[i];
      const bool contained = within(ov.node_id) || contains(ov, x, y);
      if (i != modal && !overlay_light_dismiss(ov)) {
        inside = inside || contained;  // a manual overlay: takes no part, stops nothing
        continue;
      }
      if (contained) {
        inside = true;
        break;
      }
      if (i == modal) {
        barrier = !inside;  // a press inside an overlay above the modal is in the active layer
        if (overlay_light_dismiss(ov)) from = i;
        break;
      }
      if (within(ov.anchor_node_id) && in_active_layer(hit, tree)) {
        inside = true;
        break;
      }
      from = i;
    }
    if (from == overlays_.size()) {
      return {barrier ? PressOutcome::BlockedByModal : inside ? PressOutcome::Inside : PressOutcome::None, 0u, barrier};
    }
    for (size_t i = overlays_.size(); i-- > from;) {
      if (overlay_light_dismiss(overlays_[i])) dismiss(overlays_[i].node_id);
    }
    return {PressOutcome::LightDismiss, overlays_[from].node_id, barrier};
  }
  /// `press_outcome` for a caller that only needs the decision.
  template <TopLayerTree Tree>
  [[nodiscard]] PressResult press_outcome(float x, float y, uint32_t hit, const Tree& tree) const {
    return press_outcome(x, y, hit, tree, [](uint32_t) {});
  }

  /// Inclusive viewport-rect containment of a non-empty overlay box.
  [[nodiscard]] static constexpr bool contains(const NvOverlayItem& ov, float x, float y) noexcept {
    return ov.width > 0.0f && ov.height > 0.0f && x >= ov.x && y >= ov.y && x <= ov.x + ov.width &&
           y <= ov.y + ov.height;
  }

 private:
  std::span<const NvOverlayItem> overlays_;
  TopLayerFacts facts_;
};

/// What a host does with focus after a sync (`OverlayFocusRestore::settle`).
enum class OverlayFocusAction : uint8_t {
  Keep,     // focus stays
  Restore,  // focus `OverlayFocusStep::node` (a closed overlay's opener, or where the engine moved the focus)
  Trap,     // step Tab focus into the topmost modal; still outside (`!in_active_layer`): blur
  Blur,     // clear node focus (keys still reach the root): it sat in a closed overlay
};
struct OverlayFocusStep {
  OverlayFocusAction action = OverlayFocusAction::Keep;
  uint32_t node = 0u;
  friend constexpr bool operator==(const OverlayFocusStep&, const OverlayFocusStep&) noexcept = default;
};

/// The last focus move of the engine (the `focus_target` / `focus_moves` facts): the element it gave the
/// focus to (0: the focus moved on since), and a number that every move changes, odd when the element
/// asked for the focus. Every scene epoch counts on its own.
struct FocusMove {
  uint32_t node = 0u;
  uint32_t moves = 0u;
  uint32_t epoch = 0u;
  [[nodiscard]] constexpr bool asked() const noexcept { return (moves & 1u) != 0u; }
  [[nodiscard]] constexpr bool blur_requested() const noexcept { return (moves & NV_FOCUS_MOVES_BLUR) != 0u; }
};

/// Top-layer focus bookkeeping: remembers the element focused when each overlay opened (its
/// opener) and hands focus back to it when that overlay closes with focus inside (HTML dialog /
/// popover focus restore), nested overlays included; traps focus in the topmost modal; follows the
/// focus moves of the engine. `update`
/// after every sync with the synced overlays and the focus before the host moved it; `settle` once
/// the (outermost) sync is done. Allocation-free after warm-up.
class OverlayFocusRestore {
 public:
  void update(const TopLayerPolicy& policy, uint32_t focused_before) {
    if (!pending_) focused_before_ = focused_before;  // the focus before the first unsettled sync
    pending_ = true;
    for (size_t i = open_.size(); i-- > 0u;) {  // closed: front to back
      if (policy.find(open_[i].overlay) != nullptr) continue;
      closed_.push_back(open_[i]);
      open_.erase(open_.begin() + static_cast<std::ptrdiff_t>(i));
    }
    for (const NvOverlayItem& ov : policy.overlays()) {
      const auto is_it = [&](const Entry& e) { return e.overlay == ov.node_id; };
      if (std::any_of(open_.begin(), open_.end(), is_it)) continue;
      const auto again = std::find_if(closed_.begin(), closed_.end(), is_it);  // closed and opened before a `settle`
      open_.push_back(again != closed_.end() ? *again : Entry{ov.node_id, focused_before_});
      if (again != closed_.end()) closed_.erase(again);
    }
  }

  /// The focus move for the current focus `focused` (0: none) over the synced `policy`, the first that applies:
  /// - an element that asked for the focus since the last call gets it;
  /// - a closed overlay that held focus (or nothing / a removed node held it) hands it back to its
  ///   opener if that takes it (an opener inside another closed overlay resolves to that one's);
  /// - without an element that can have the focus, any other focus move of the engine since the last call is followed
  ///   (the next element after a removed or disabled one, the first one in an opened modal);
  /// - focus outside the active layer is trapped into the topmost modal (without any focus, only when that
  ///   modal opened: an unfocused window is left alone then);
  /// - focus left in a closed overlay (its opener removed) is blurred, never kept in hidden views.
  template <TopLayerFocusTree Tree>
  [[nodiscard]] OverlayFocusStep settle(const TopLayerPolicy& policy, uint32_t focused, const Tree& tree, FocusMove move) {
    const uint32_t last = std::exchange(epoch_, move.epoch);
    if (last != 0u && last != move.epoch) {  // no element of the last scene is one of this
      moves_ = modal_ = 0u;
      closed_.clear();
      for (Entry& e : open_) e.opener = 0u;
    }
    const auto closed_holding = [&](uint32_t node) -> const Entry* {
      for (const Entry& c : closed_) {  // front to back: the innermost first
        if (node != 0u && tree.is_within(node, c.overlay)) return &c;
      }
      return nullptr;
    };
    // An opener inside a closed overlay (hidden now) resolves to that overlay's opener.
    const auto resolve = [&](uint32_t opener) {
      for (size_t hops = 0u; hops <= closed_.size(); ++hops) {
        const Entry* c = closed_holding(opener);
        if (c == nullptr) break;
        opener = c->opener;
      }
      return opener;
    };
    for (Entry& e : open_) e.opener = resolve(e.opener);  // an overlay replacing a closed one
    const auto usable = [&](uint32_t node) {
      return node != 0u && tree.is_live(node) && closed_holding(node) == nullptr && policy.in_active_layer(node, tree);
    };
    const auto takes = [&](uint32_t node) { return usable(node) && tree.is_focusable(node); };
    const uint32_t before = focused_before_;
    const Entry* held = closed_holding(before);
    const bool lost = held != nullptr || before == 0u || !tree.is_live(before);
    // Focus gone with nothing holding it: the backmost closed overlay's opener.
    const uint32_t opener = held != nullptr ? resolve(held->opener) : closed_.empty() ? 0u : resolve(closed_.back().opener);
    const bool moves_changed = std::exchange(moves_, move.moves) != move.moves;
    const bool blur_asked = moves_changed && move.blur_requested();
    const bool moved = moves_changed && !move.blur_requested() && takes(move.node);
    const uint32_t modal = policy.topmost_modal();
    const bool modal_opened = std::exchange(modal_, modal) != modal;
    OverlayFocusStep step;
    if (moved && move.asked()) {
      step = {OverlayFocusAction::Restore, move.node};
    } else if (blur_asked) {
      if (move.node != 0u && focused == move.node) step = {OverlayFocusAction::Blur, 0u};
    } else if (!closed_.empty() && lost && takes(opener)) {
      step = {OverlayFocusAction::Restore, opener};
    } else if (moved && !takes(focused)) {
      step = {OverlayFocusAction::Restore, move.node};
    } else if (!usable(focused) && (focused != 0u || (modal != 0u && modal_opened))) {
      step = {modal != 0u ? OverlayFocusAction::Trap : OverlayFocusAction::Blur, 0u};
    }
    if (step.action == OverlayFocusAction::Restore && step.node == focused) step = {};
    pending_ = false;
    focused_before_ = 0u;
    closed_.clear();
    return step;
  }

  /// Runs `step` for the outermost of nested settles, and once more while a focus callback synced another frame inside
  /// of it (a handler that moves the focus on). `step` returns `false` once the host was destroyed.
  template <class Step>
  void outermost(Step&& step) {
    synced_again_ = true;
    if (settling_) return;
    settling_ = true;
    for (int hops = 0; synced_again_ && hops < 8; ++hops) {
      synced_again_ = false;
      if (!step()) return;
    }
    settling_ = false;
  }
  /// Another frame was synced inside of the `step` that runs now: its focus is not the last word.
  [[nodiscard]] bool synced_again() const noexcept { return synced_again_; }

  /// The opener focus returns to when the topmost tracked overlay closes (0: none).
  [[nodiscard]] uint32_t opener() const noexcept { return open_.empty() ? 0u : open_.back().opener; }
  void clear() noexcept {
    open_.clear();
    closed_.clear();
    pending_ = false;
    focused_before_ = 0u;
    epoch_ = moves_ = modal_ = 0u;
  }

 private:
  struct Entry {
    uint32_t overlay = 0u;
    uint32_t opener = 0u;
  };
  std::vector<Entry> open_;    // tracked open overlays, in open order
  std::vector<Entry> closed_;  // closed since the last `settle`, front to back
  uint32_t focused_before_ = 0u;
  uint32_t epoch_ = 0u;  // `FocusMove::epoch` (0: none yet), `FocusMove::moves` and the topmost modal of the last `settle`
  uint32_t moves_ = 0u;
  uint32_t modal_ = 0u;
  bool pending_ = false;
  bool settling_ = false;
  bool synced_again_ = false;
};

}  // namespace nv::host
