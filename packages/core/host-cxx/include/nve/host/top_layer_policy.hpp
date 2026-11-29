// NVE host runtime: the one top-layer overlay policy every C++ host (GTK, Qt Widgets, Qt Quick,
// Windows, Apple) reads instead of re-deriving it per host.
//
// Input: the open top-layer overlays in back-to-front paint order (`NveSceneView::overlays`,
// validated by `SceneReader`, which rejects duplicate node ids at ingress). Every query is
// allocation-free and O(open overlays) (`press_outcome`: plus O(depth) tree walks of `Tree`).
//
// - `topmost_modal()`: the modal barrier. Content outside it (and outside overlays painted above
//   it) is inert: non-targetable, non-focusable, hidden from accessibility, never disabled.
// - `topmost_close_request_target()`: the overlay the runtime closes for an unconsumed `Escape` /
//   `GoBack` ([INV:close-request-single-path]). Hosts never send `close` for those keys; a host
//   that must answer synchronously whether it consumed the key (AppKit `cancelOperation:`)
//   consumes it iff this is non-zero and forwards the `KeyDown` like any other key.
// - `press_outcome(x, y, hit, tree)`: primary pointer DOWN light-dismiss, exactly the skia-shell
//   reference (`hosts/skia-shell/src/window/pointer.rs`): front to back, a press inside an overlay
//   (hit node within it, or inside its rect) stops; a modal stops (closing itself when
//   `LIGHT_DISMISS`, blocking the press either way); a non-modal `LIGHT_DISMISS` overlay closes
//   unless the press is on its anchor and lets the press through; any other overlay is skipped.
#pragma once

#include <concepts>
#include <cstddef>
#include <cstdint>
#include <span>
#include <string_view>
#include <vector>

#include "../generated/nve_runtime_abi.generated.h"

// A view's accessor whose result borrows the viewed storage, never the (often temporary) view:
// GCC's `-Wdangling-reference` otherwise flags `tree.top_layer().overlays()` in a range-for.
#if defined(__has_cpp_attribute)
#if __has_cpp_attribute(gnu::no_dangling)
#define NVE_BORROWS_VIEWED [[gnu::no_dangling]]
#endif
#endif
#ifndef NVE_BORROWS_VIEWED
#define NVE_BORROWS_VIEWED
#endif

namespace nve::host {

[[nodiscard]] constexpr bool overlay_is_modal(const NveOverlayItem& ov) noexcept {
  return (ov.flags & NVE_OVERLAY_FLAG_MODAL) != 0u;
}
[[nodiscard]] constexpr bool overlay_has_scrim(const NveOverlayItem& ov) noexcept {
  return (ov.flags & NVE_OVERLAY_FLAG_BACKDROP_SCRIM) != 0u;
}
[[nodiscard]] constexpr bool overlay_light_dismiss(const NveOverlayItem& ov) noexcept {
  return (ov.flags & NVE_OVERLAY_FLAG_LIGHT_DISMISS) != 0u;
}
[[nodiscard]] constexpr bool overlay_close_on_escape(const NveOverlayItem& ov) noexcept {
  return (ov.flags & NVE_OVERLAY_FLAG_CLOSE_ON_ESCAPE) != 0u;
}
/// The overlay blocks input to everything painted below it (modal barrier or backdrop scrim).
[[nodiscard]] constexpr bool overlay_blocks_input(const NveOverlayItem& ov) noexcept {
  return (ov.flags & (NVE_OVERLAY_FLAG_MODAL | NVE_OVERLAY_FLAG_BACKDROP_SCRIM)) != 0u;
}
/// A key whose unconsumed `KeyDown` is the runtime's close request: hosts must dispatch it to the
/// app even when no node listens for keys (the focused node, else the root).
[[nodiscard]] constexpr bool is_close_request_key(std::string_view key) noexcept {
  return key == "Escape" || key == "GoBack";
}
/// Field-wise equality (the C struct has no `operator==`; `_pad` is validated zero).
[[nodiscard]] constexpr bool same_overlay(const NveOverlayItem& a, const NveOverlayItem& b) noexcept {
  return a.node_id == b.node_id && a.x == b.x && a.y == b.y && a.width == b.width && a.height == b.height &&
         a.flags == b.flags && a.layer == b.layer && a.backdrop_color == b.backdrop_color;
}
/// Scrim color as straight-alpha channels (`backdrop_color` is RGBA8888 `r | g<<8 | b<<16 | a<<24`).
struct ScrimColor {
  uint8_t r = 0u, g = 0u, b = 0u, a = 0u;
  [[nodiscard]] static constexpr ScrimColor of(const NveOverlayItem& ov) noexcept {
    const uint32_t c = ov.backdrop_color;
    return {static_cast<uint8_t>(c), static_cast<uint8_t>(c >> 8u), static_cast<uint8_t>(c >> 16u),
            static_cast<uint8_t>(c >> 24u)};
  }
  [[nodiscard]] constexpr bool operator==(const ScrimColor&) const noexcept = default;
};

/// `true` when no two overlays share a node id (O(n^2) over the few open overlays; `SceneReader`
/// rejects a scene otherwise).
[[nodiscard]] constexpr bool overlay_ids_unique(std::span<const NveOverlayItem> overlays) noexcept {
  for (size_t i = 1u; i < overlays.size(); ++i) {
    for (size_t j = 0u; j < i; ++j) {
      if (overlays[i].node_id == overlays[j].node_id) return false;
    }
  }
  return true;
}

enum class PressOutcome : uint8_t {
  None,            ///< no overlay claims the press: normal hit-testing
  Inside,          ///< inside an open overlay: normal hit-testing
  LightDismiss,    ///< dispatch a non-bubbling `close` to `target`
  BlockedByModal,  ///< outside a modal without `LIGHT_DISMISS`: the press is swallowed
};

struct PressResult {
  PressOutcome outcome = PressOutcome::None;
  uint32_t target = 0u;      ///< `LightDismiss`: the overlay to close
  bool modal_barrier = false;  ///< the press must not reach anything below (a modal stopped it)
  [[nodiscard]] constexpr bool operator==(const PressResult&) const noexcept = default;
};

/// Tree containment a `press_outcome` needs: `is_within(node, ancestor)` (inclusive) and
/// `is_within_anchor(node, overlay_id)` (the node is the overlay's anchor or inside it).
template <class Tree>
concept TopLayerTree = requires(const Tree& t, uint32_t a, uint32_t b) {
  { t.is_within(a, b) } -> std::convertible_to<bool>;
  { t.is_within_anchor(a, b) } -> std::convertible_to<bool>;
};

/// Read-only policy view over open overlays in back-to-front order (see the file docs).
class TopLayerPolicy {
 public:
  constexpr TopLayerPolicy() noexcept = default;
  constexpr explicit TopLayerPolicy(std::span<const NveOverlayItem> overlays) noexcept : overlays_(overlays) {}

  NVE_BORROWS_VIEWED [[nodiscard]] constexpr std::span<const NveOverlayItem> overlays() const noexcept {
    return overlays_;
  }
  [[nodiscard]] constexpr bool empty() const noexcept { return overlays_.empty(); }

  [[nodiscard]] constexpr const NveOverlayItem* find(uint32_t node_id) const noexcept {
    for (const NveOverlayItem& ov : overlays_) {
      if (ov.node_id == node_id) return &ov;
    }
    return nullptr;
  }

  /// Paint index of the topmost modal overlay; `overlays().size()` when none. Overlays below it
  /// (and all non-overlay content) are inert.
  [[nodiscard]] constexpr size_t topmost_modal_index() const noexcept {
    for (size_t i = overlays_.size(); i-- > 0u;) {
      if (overlay_is_modal(overlays_[i])) return i;
    }
    return overlays_.size();
  }
  [[nodiscard]] constexpr uint32_t topmost_modal() const noexcept {
    const size_t i = topmost_modal_index();
    return i < overlays_.size() ? overlays_[i].node_id : 0u;
  }
  /// Overlay `i` sits below the topmost modal (inert like the content); nothing is inert without one.
  [[nodiscard]] constexpr bool is_inert(size_t i) const noexcept {
    const size_t modal = topmost_modal_index();
    return modal < overlays_.size() && i < modal;
  }

  /// The overlay an unconsumed close request closes (front to back, the first modal or
  /// `CLOSE_ON_ESCAPE` overlay owns it; it closes only with `CLOSE_ON_ESCAPE`), 0 when none.
  [[nodiscard]] constexpr uint32_t topmost_close_request_target() const noexcept {
    for (size_t i = overlays_.size(); i-- > 0u;) {
      const NveOverlayItem& ov = overlays_[i];
      if (overlay_is_modal(ov) || overlay_close_on_escape(ov)) {
        return overlay_close_on_escape(ov) ? ov.node_id : 0u;
      }
    }
    return 0u;
  }

  /// Primary pointer-down outcome at viewport `(x, y)` over native hit node `hit` (0: none).
  template <TopLayerTree Tree>
  [[nodiscard]] PressResult press_outcome(float x, float y, uint32_t hit, const Tree& tree) const {
    for (size_t i = overlays_.size(); i-- > 0u;) {
      const NveOverlayItem& ov = overlays_[i];
      if ((hit != 0u && tree.is_within(hit, ov.node_id)) || contains(ov, x, y)) {
        return {PressOutcome::Inside, 0u, false};
      }
      if (overlay_is_modal(ov)) {
        return overlay_light_dismiss(ov) ? PressResult{PressOutcome::LightDismiss, ov.node_id, true}
                                         : PressResult{PressOutcome::BlockedByModal, 0u, true};
      }
      if (overlay_light_dismiss(ov)) {
        if (hit != 0u && tree.is_within_anchor(hit, ov.node_id)) return {};
        return {PressOutcome::LightDismiss, ov.node_id, false};
      }
    }
    return {};
  }

  /// Inclusive viewport-rect containment of a non-empty overlay box.
  [[nodiscard]] static constexpr bool contains(const NveOverlayItem& ov, float x, float y) noexcept {
    return ov.width > 0.0f && ov.height > 0.0f && x >= ov.x && y >= ov.y && x <= ov.x + ov.width &&
           y <= ov.y + ov.height;
  }

 private:
  std::span<const NveOverlayItem> overlays_;
};

/// Modal focus bookkeeping: remembers the element focused when each modal opened (its opener) and
/// hands it back when that modal closes, nested modals included. Call `update` after every sync
/// with the synced overlays and the focus before the host moves it.
class ModalFocusRestore {
 public:
  /// Node focus returns to (0: leave focus alone).
  uint32_t update(const TopLayerPolicy& policy, uint32_t focused) {
    uint32_t restore = 0u;
    while (!stack_.empty()) {
      const NveOverlayItem* ov = policy.find(stack_.back().modal);
      if (ov != nullptr && overlay_is_modal(*ov)) break;
      restore = stack_.back().opener;
      stack_.pop_back();
    }
    const uint32_t top = policy.topmost_modal();
    if (top != 0u && (stack_.empty() || stack_.back().modal != top)) {
      // A modal replacing a closed one in the same frame inherits its opener.
      stack_.push_back(Entry{top, restore != 0u ? restore : focused});
      restore = 0u;
    }
    return restore;
  }
  /// The opener focus returns to when the topmost tracked modal closes (0: none).
  [[nodiscard]] uint32_t opener() const noexcept { return stack_.empty() ? 0u : stack_.back().opener; }
  void clear() noexcept { stack_.clear(); }

 private:
  struct Entry {
    uint32_t modal = 0u;
    uint32_t opener = 0u;
  };
  std::vector<Entry> stack_;
};

}  // namespace nve::host
