// NV text-input module: controlled native text fields (`nv::text_input::ControlledText`).
//
// A native text widget (`GtkEntry`, a Win32 `EDIT`, a Qt `QLineEdit`, ...) displays the app's
// `nv.text_input.value` while being edited by the user at the same time. `ControlledText`
// decides, per published value (and optional `value_gen`) and per native edit, whether the widget
// must show the app's value and whether an edit is dispatched as `TextInputEvent::Change`: an app
// that echoes, transforms, or rejects input never fights the user's caret or IME composition, and
// host writes are never reported as user edits.
#pragma once

#include "nv/text_input/nv_text_input_controlled_policy.generated.h"
#include "nv/text_input/selection.hpp"

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace nv::text_input {

class ControlledText {
 public:
  /// Records an app publish received while IME composition is active without advancing
  /// `app_value()` or `last_value_gen()` until composition ends or cancels.
  void defer_app_value(std::string_view value, uint32_t value_gen) {
    pending_app_.assign(value.data(), value.size());
    pending_value_gen_ = value_gen;
    has_pending_publish_ = true;
  }

  /// Drops any publish deferred during active IME composition.
  void clear_pending_publish() noexcept {
    has_pending_publish_ = false;
    pending_app_.clear();
  }

  [[nodiscard]] bool has_pending_publish() const noexcept { return has_pending_publish_; }

  /// Replays a publish deferred during active IME composition once composition ends without
  /// emitting a new user edit; `true` when `app_value()` must be written into the widget.
  [[nodiscard]] bool replay_pending_publish(std::string_view shown) {
    if (!has_pending_publish_) return false;
    std::string next = std::move(pending_app_);
    const uint32_t gen = pending_value_gen_;
    clear_pending_publish();
    return app_published_with_gen(next, gen, shown);
  }

  /// The widget now shows `text` after a change notification; `true` when it is a user edit to
  /// dispatch as `TextInputEvent::Change` (not a host write, not a repeat of the last dispatched
  /// text).
  [[nodiscard]] bool user_edited(std::string_view text) {
    if (writing_ || text == dispatched_) return false;
    dispatched_.assign(text);
    clear_pending_publish();
    if (in_flight_.size() == kMaxInFlight) in_flight_.erase(in_flight_.begin());
    in_flight_.emplace_back(text);
    return true;
  }

  /// The app published `value` while the widget shows `shown`; `true` when the host must write
  /// `value` into the widget (wrap the write in `host_write()`): on the first publish, and when
  /// the app changed the value to something that is neither its last value nor the shown text.
  /// Echoes of in-flight edits (the latest or, paired, an older one) are absorbed, and unrelated
  /// frames carrying an unchanged `app_value_` never evict `in_flight_`.
  [[nodiscard]] bool app_published(std::string_view value, std::string_view shown) {
    clear_pending_publish();
    if (synced_ && value == app_value_) return false;
    bool write = false;
    if (const auto echo = std::find(in_flight_.begin(), in_flight_.end(), value); echo != in_flight_.end()) {
      in_flight_.erase(in_flight_.begin(), echo + 1);
    } else if (!synced_ || value != shown) {
      dispatched_.assign(value);
      in_flight_.clear();
      write = true;
    }
    app_value_.assign(value);
    synced_ = true;
    return write;
  }

  /// Fast check: whether `app_published_with_gen` / `app_published_with_gen_lazy` can possibly
  /// need to inspect the widget's displayed text or write back to it. Returns `false` on unchanged
  /// steady-state frames so hosts avoid allocating a widget-text read.
  [[nodiscard]] bool needs_publish_sync(std::string_view value, uint32_t value_gen) const noexcept {
    return !synced_ || value_gen != last_value_gen_ || value != app_value_;
  }

  /// Generation-aware publish sync with a lazy `read_shown()` callback (invoked only when `value`
  /// is neither unchanged, a same-generation in-flight echo, nor the initial sync).
  template <class ReadShown>
  [[nodiscard]] bool app_published_with_gen_lazy(std::string_view value, uint32_t value_gen,
                                                 ReadShown&& read_shown) {
    clear_pending_publish();
    if (!needs_publish_sync(value, value_gen)) return false;
    if (synced_ && value_gen != last_value_gen_) {
      last_value_gen_ = value_gen;
      dispatched_.assign(value);
      in_flight_.clear();
      app_value_.assign(value);
      return value != read_shown();
    }
    last_value_gen_ = value_gen;
    if (const auto echo = std::find(in_flight_.begin(), in_flight_.end(), value); echo != in_flight_.end()) {
      in_flight_.erase(in_flight_.begin(), echo + 1);
      app_value_.assign(value);
      synced_ = true;
      return false;
    }
    const bool write = !synced_ || value != read_shown();
    if (write) {
      dispatched_.assign(value);
      in_flight_.clear();
    }
    app_value_.assign(value);
    synced_ = true;
    return write;
  }

  /// Generation-aware publish sync using an explicit app-reset generation (`value_gen`).
  ///
  /// `value_gen` is strictly an explicit application reset generation (unsigned 32-bit, wrapping).
  /// When `value_gen` changes after the initial sync, the app explicitly requested a controlled
  /// reset: in-flight echoes are bypassed and cleared, `dispatched_` and `app_value_` reset to
  /// `value`, and `true` is returned whenever the widget does not already display `value` — even
  /// if `value` matches an earlier locally emitted edit or the previous `app_value_`. When
  /// `value_gen` is unchanged, in-flight echoes are absorbed so delayed echoes never clobber
  /// newer user typing.
  [[nodiscard]] bool app_published_with_gen(std::string_view value, uint32_t value_gen, std::string_view shown) {
    return app_published_with_gen_lazy(value, value_gen, [shown]() noexcept { return shown; });
  }

  /// Synchronous answer: the `Change` dispatch for the last edit returned and the app's current
  /// value is `value` (republished or not), optionally accompanied by an explicit reset
  /// `value_gen` token. `true` when the host must write `value` into the widget (the app
  /// transformed or rejected the edit).
  [[nodiscard]] bool app_answered(std::string_view value, std::optional<uint32_t> value_gen = std::nullopt) {
    std::string answer(value);  // `value` may view `app_value_` itself
    clear_pending_publish();
    if (value_gen.has_value()) last_value_gen_ = *value_gen;
    synced_ = true;
    in_flight_.clear();
    const bool write = answer != dispatched_;
    if (write) dispatched_ = answer;
    app_value_ = std::move(answer);
    return write;
  }

  [[nodiscard]] const std::string& app_value() const noexcept { return app_value_; }
  [[nodiscard]] uint32_t last_value_gen() const noexcept { return last_value_gen_; }

  /// Scope of a host write into the widget: change notifications raised inside are not edits.
  class HostWrite {
   public:
    explicit HostWrite(ControlledText& t) noexcept : t_(t), prev_(t.writing_) { t_.writing_ = true; }
    ~HostWrite() { t_.writing_ = prev_; }
    HostWrite(const HostWrite&) = delete;
    HostWrite& operator=(const HostWrite&) = delete;

   private:
    ControlledText& t_;
    bool prev_;
  };
  [[nodiscard]] HostWrite host_write() noexcept { return HostWrite(*this); }

  [[nodiscard]] bool writing() const noexcept { return writing_; }

 private:
  static constexpr size_t kMaxInFlight = NV_TEXT_INPUT_MAX_IN_FLIGHT;

  std::string app_value_;               // last value the app published
  std::string dispatched_;              // last text sent as `Change` (or written by the host)
  std::vector<std::string> in_flight_;  // dispatched edits not yet echoed, oldest first
  uint32_t last_value_gen_ = 0u;        // last `nv.text_input.value_gen` observed
  bool synced_ = false;
  bool writing_ = false;
  bool has_pending_publish_ = false;
  std::string pending_app_;
  uint32_t pending_value_gen_ = 0u;
};

/// A controlled field re-found after a `Change` dispatch, with the app's current value.
template <class Field>
struct ControlledAnswer {
  Field* field = nullptr;                  // null: the field is gone, or the app answers asynchronously
  ControlledText* text = nullptr;          // `field`'s text controller
  ControlledSelection* selection = nullptr;  // `field`'s selection controller
  std::string_view value;                  // the app's value now (republished or kept)
  std::optional<uint32_t> value_gen = std::nullopt;  // optional explicit reset generation counter
};

/// Outcome of `dispatch_controlled_edit`.
struct ControlledEdit {
  bool dispatched = false;  // the widget's text was a user edit, sent as `Change`
  bool changed = false;     // the dispatch changed the scene
  bool alive = false;       // the field survived the dispatch (and the app answered synchronously)
  bool written = false;     // the app transformed or rejected the edit: its value was written back
};

/// The shared controlled-edit path for `field` showing `current` with post-edit selection `sel`
/// after a native change notification:
///  1. a selection request deferred during composition is superseded by the edit
///     (`ControlledSelection::consume_pending`); a no-op edit replays it instead;
///  2. `text.user_edited(current)`: host writes and repeats are not edits;
///  3. `dispatch(sent, payload)` sends `Change` with `sel` attached and pumps. It may destroy the
///     field (the app removes the input), so neither `field`, `text`, `selection` nor `current`
///     is touched afterwards;
///  4. `refind()` returns the field by node id as a `ControlledAnswer` (null when gone, or when
///     the app answers asynchronously: a paired client);
///  5. a transformed or rejected edit (`ControlledText::app_answered`) is written back through
///     `write(field, value)` inside a `HostWrite` scope, then the selection settles against the
///     final text (`settle_edit_selection`) through `selection_io(field)`.
template <class Field, class Dispatch, class Refind, class Write, class SelectionIo>
ControlledEdit dispatch_controlled_edit(Field& field, ControlledText& text, ControlledSelection& selection,
                                        std::string_view current, TextSelection sel, Dispatch&& dispatch,
                                        Refind&& refind, Write&& write, SelectionIo&& selection_io) {
  ControlledEdit out;
  const auto superseded = selection.consume_pending();
  const uint32_t prev_gen = selection.last_selection_gen();
  if (!text.user_edited(current)) {
    if (superseded) apply_selection_request(selection, *superseded, selection_io(field));
    return out;
  }
  selection.record_emitted(sel);
  const std::string sent(current);  // `current` may view the field's own storage
  out.dispatched = true;
  out.changed = dispatch(std::string_view(sent), encode_selection_payload(sel));
  const ControlledAnswer<Field> answer = refind();
  if (answer.field == nullptr || answer.text == nullptr || answer.selection == nullptr) return out;
  out.alive = true;
  if (answer.text->app_answered(answer.value, answer.value_gen)) {
    const auto scope = answer.text->host_write();
    write(*answer.field, std::string_view(answer.text->app_value()));
    out.written = true;
  }
  settle_edit_selection(*answer.selection, prev_gen, out.written, selection_io(*answer.field));
  return out;
}

}  // namespace nv::text_input
