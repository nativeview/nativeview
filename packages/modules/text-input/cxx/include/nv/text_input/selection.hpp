// Controlled `selection_gen` + echo-suppression tracker (`ControlledSelection`) and the leaf-agnostic
// apply / defer / re-baseline steps every native text-input leaf runs through a small selection I/O
// adapter.
#pragma once

#include "nv/text_input/offsets.hpp"

#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <utility>

namespace nv::text_input {

/// A programmatic selection published by the app: `nv.text_input.selection_{start,end}` (unclamped
/// UTF-8 bytes) under `selection_gen`.
struct SelectionRequest {
  uint32_t gen = 0u;
  TextSelection sel;

  friend constexpr bool operator==(const SelectionRequest&, const SelectionRequest&) = default;
};

/// Per-field controlled selection tracker.
///
/// - `selection_gen == 0` is host-owned; any non-zero change commands one host write.
/// - The unclamped request is kept so it can be re-applied against the final text after an edit
///   verdict (an app that rejects an edit and moves the caret in the same frame is answered while
///   the widget still shows the rejected text).
/// - A request that arrives during IME composition is deferred: a committing edit supersedes it
///   (`consume_pending`), a cancelled composition replays it (`take_pending`).
/// - Native `SelectionChange` notifications that repeat the last emitted/applied selection are
///   suppressed (`on_host_selection`).
class ControlledSelection {
 public:
  /// Sync-time (not composing): `true` when `gen` is non-zero and not yet applied. `gen == 0`
  /// returns the field to host ownership so a later `0 -> 1` transition re-triggers.
  [[nodiscard]] bool should_apply(uint32_t gen) noexcept {
    if (gen == 0u) {
      last_gen_ = 0u;
      pending_.reset();
      return false;
    }
    if (gen == last_gen_) {
      pending_.reset();
      return false;
    }
    return true;
  }

  /// Sync-time while composing: keeps `req` until the composition commits or cancels.
  void defer(SelectionRequest req) noexcept {
    if (req.gen == 0u) {
      last_gen_ = 0u;
      pending_.reset();
    } else if (req.gen == last_gen_) {
      pending_.reset();
    } else {
      pending_ = req;
    }
  }

  /// A user edit supersedes a deferred request: its generation counts as handled (the caret stays
  /// where the edit put it). Returns the request so an edit that turns out to be a no-op can
  /// replay it.
  [[nodiscard]] std::optional<SelectionRequest> consume_pending() noexcept {
    auto req = std::exchange(pending_, std::nullopt);
    if (req) last_gen_ = req->gen;
    return req;
  }

  /// Composition ended without a committing edit: the deferred request to apply now.
  [[nodiscard]] std::optional<SelectionRequest> take_pending() noexcept {
    return std::exchange(pending_, std::nullopt);
  }

  /// Records `req` as applied, with `actual` the selection the widget reports afterwards (the echo
  /// baseline).
  void record_applied(SelectionRequest req, TextSelection actual) noexcept {
    last_gen_ = req.gen;
    requested_ = req.sel;
    pending_.reset();
    record_emitted(actual);
  }

  /// The request applied since `prev_gen` (a `selection_gen` published during an edit dispatch),
  /// to re-apply against the post-verdict text.
  [[nodiscard]] std::optional<SelectionRequest> applied_since(uint32_t prev_gen) const noexcept {
    if (last_gen_ == 0u || last_gen_ == prev_gen) return std::nullopt;
    return SelectionRequest{last_gen_, requested_};
  }

  /// Records a selection the app already knows (attached to a `Change`, or the widget's selection
  /// after a host write) so the matching native notification is not re-emitted.
  void record_emitted(TextSelection sel) noexcept {
    has_emitted_ = true;
    last_emitted_ = sel;
  }

  /// Native widget reported user selection `sel` (UTF-8 bytes); `true` when it differs from the
  /// last emitted/applied selection and must be dispatched as `SelectionChange`.
  [[nodiscard]] bool on_host_selection(TextSelection sel) noexcept {
    if (has_emitted_ && last_emitted_ == sel) return false;
    record_emitted(sel);
    return true;
  }

  [[nodiscard]] uint32_t last_selection_gen() const noexcept { return last_gen_; }
  [[nodiscard]] TextSelection last_selection() const noexcept { return last_emitted_; }
  [[nodiscard]] bool has_emitted() const noexcept { return has_emitted_; }
  [[nodiscard]] const std::optional<SelectionRequest>& pending() const noexcept { return pending_; }

 private:
  uint32_t last_gen_ = 0u;
  TextSelection requested_;
  TextSelection last_emitted_;
  bool has_emitted_ = false;
  std::optional<SelectionRequest> pending_;
};

// --- Leaf steps --------------------------------------------------------------------------------
//
// Each leaf provides a selection I/O adapter `io` with:
//   std::string text()                                       the widget's displayed UTF-8 text
//   TextSelection read(std::string_view displayed)           the widget's selection (UTF-8 bytes)
//   void write(std::string_view displayed, TextSelection s)  a host write (raises no user events)

/// Clamps `req` to the displayed text, writes it, and records the widget's resulting selection.
template <class Io>
void apply_selection_request(ControlledSelection& selection, SelectionRequest req, Io&& io) {
  const std::string displayed = io.text();
  io.write(displayed, clamp_text_selection(displayed, req.sel));
  selection.record_applied(req, io.read(displayed));
}

/// Makes the widget's current selection the echo baseline (after a host text write moved it), so
/// a later user move back to the previous offset is not mistaken for an echo.
template <class Io>
void rebaseline_selection(ControlledSelection& selection, Io&& io) {
  const std::string displayed = io.text();
  selection.record_emitted(io.read(displayed));
}

/// Puts a user selection back on a recreated native widget and makes it the echo baseline, unless
/// the same sync applied a newer controlled request (`selection_gen` moved past `prev_gen`, the
/// generation before the recreated widget was synced): the app's request wins over the carry.
template <class Io>
void restore_selection(ControlledSelection& selection, uint32_t prev_gen, TextSelection sel, Io&& io) {
  if (selection.applied_since(prev_gen)) return;
  const std::string displayed = io.text();
  io.write(displayed, clamp_text_selection(displayed, sel));
  selection.record_emitted(io.read(displayed));
}

/// Sync step after the leaf published the app's value (`text_written`: the host wrote the widget).
template <class Io>
void sync_controlled_selection(ControlledSelection& selection, SelectionRequest req, bool composing,
                               bool text_written, Io&& io) {
  if (composing) {
    selection.defer(req);
  } else if (selection.should_apply(req.gen)) {
    apply_selection_request(selection, req, io);
  } else if (text_written) {
    rebaseline_selection(selection, io);
  }
}

/// After an edit verdict: when the app's value was written back (`written`), re-applies a request
/// published during the dispatch against the final text, or re-baselines the moved caret.
template <class Io>
void settle_edit_selection(ControlledSelection& selection, uint32_t prev_gen, bool written, Io&& io) {
  if (!written) return;
  if (const auto req = selection.applied_since(prev_gen)) {
    apply_selection_request(selection, *req, io);
  } else {
    rebaseline_selection(selection, io);
  }
}

/// Composition cancelled (no committing edit): applies the request deferred while composing.
template <class Io>
void replay_pending_selection(ControlledSelection& selection, Io&& io) {
  if (const auto req = selection.take_pending()) apply_selection_request(selection, *req, io);
}

}  // namespace nv::text_input
