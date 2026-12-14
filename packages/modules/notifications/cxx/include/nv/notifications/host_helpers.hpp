#pragma once

#include <nv/notifications/NotificationsHybridSpec.generated.hpp>
#include <nv/notifications/nv_notifications_policy.generated.h>
#include <nv/notifications/validation.h>

#include <array>
#include <atomic>
#include <condition_variable>
#include <cstddef>
#include <cstdint>
#include <deque>
#include <functional>
#include <iterator>
#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_map>
#include <unordered_set>
#include <utility>
#include <variant>
#include <vector>

namespace nv::notifications_detail {

inline void throw_if_status_error(int32_t rc, const char* context) {
  if (rc != NV_MOD_OK) {
    throw nv::host::DirectError(rc, context);
  }
}

[[nodiscard]] inline const uint8_t* bytes_or_null(std::string_view s) noexcept {
  return s.empty() ? nullptr : reinterpret_cast<const uint8_t*>(s.data());
}

using PendingList = std::vector<nv::hybrid::PendingNotificationInfo>;

/// Appends the entry `make()` builds to the `PendingList` behind a C `list_pending` callback's
/// `ctx`, keeping at most `NV_MAX_NOTIFICATION_PENDING_LIST` entries like every other host; an
/// allocation failure drops the entry instead of unwinding through the C core.
template <class Make>
void append_pending(void* ctx, Make&& make) noexcept {
  auto* list = static_cast<PendingList*>(ctx);
  if (list->size() >= NV_MAX_NOTIFICATION_PENDING_LIST) return;
  try {
    list->push_back(std::forward<Make>(make)());
  } catch (...) {
  }
}

/// Throws `NV_MOD_INVALID_ARG` with `message` unless `ok`.
inline void require_valid(bool ok, const char* message) {
  if (!ok) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, message);
  }
}

inline void validate_id(std::string_view id) {
  require_valid(
      nv_notif_validate_id(bytes_or_null(id), id.size()) != 0,
      "notification id must be 1..=128 valid UTF-8 bytes without whitespace/control/bidi");
}

inline void validate_tag(std::string_view tag) {
  require_valid(
      nv_notif_validate_tag(bytes_or_null(tag), tag.size()) != 0,
      "notification tag must be 1..=128 valid UTF-8 bytes without whitespace/control/bidi");
}

inline void validate_channel_id(std::string_view id) {
  require_valid(
      nv_notif_validate_channel_id(bytes_or_null(id), id.size()) != 0,
      "notification channel id must be 1..=64 valid UTF-8 bytes without whitespace/control/bidi");
}

[[nodiscard]] inline bool is_valid_text(std::string_view text, size_t max_bytes,
                                        bool require_visible) noexcept {
  return nv_notif_validate_text(bytes_or_null(text), text.size(), max_bytes,
                                require_visible ? 1 : 0) != 0;
}

/// Ties the C11 `NV_NOTIF_TRIGGER_*` values in `validation.h` to the generated spec enum.
[[nodiscard]] constexpr bool trigger_kind_matches(int c_value,
                                                  nv::hybrid::NotificationTriggerKind kind) noexcept {
  return c_value == static_cast<int>(kind);
}
static_assert(trigger_kind_matches(NV_NOTIF_TRIGGER_IMMEDIATE,
                                   nv::hybrid::NotificationTriggerKind::Immediate));
static_assert(trigger_kind_matches(NV_NOTIF_TRIGGER_DELAY_SECONDS,
                                   nv::hybrid::NotificationTriggerKind::DelaySeconds));
static_assert(trigger_kind_matches(NV_NOTIF_TRIGGER_UNIX_TIMESTAMP_MS,
                                   nv::hybrid::NotificationTriggerKind::UnixTimestampMs));
static_assert(trigger_kind_matches(NV_NOTIF_TRIGGER_CALENDAR_DAILY,
                                   nv::hybrid::NotificationTriggerKind::CalendarDaily));
static_assert(trigger_kind_matches(NV_NOTIF_TRIGGER_CALENDAR_WEEKLY,
                                   nv::hybrid::NotificationTriggerKind::CalendarWeekly));

inline void validate_trigger(const nv::hybrid::NotificationTrigger& trigger) {
  require_valid(nv_notif_validate_trigger(static_cast<uint8_t>(trigger.kind), trigger.valueI64,
                                          trigger.hour, trigger.minute, trigger.weekday,
                                          trigger.repeats ? 1 : 0) != 0,
                "notification trigger has out-of-range fields");
}

[[nodiscard]] inline std::string sanitize_single_line_str(std::string_view input) {
  std::string out(input.size(), '\0');
  size_t out_len = 0u;
  if (!nv_notif_sanitize_single_line(
          bytes_or_null(input), input.size(), reinterpret_cast<uint8_t*>(out.data()), out.size(),
          &out_len)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid UTF-8 notification text");
  }
  out.resize(out_len);
  return out;
}

[[nodiscard]] inline std::string sanitize_body_str(std::string_view input) {
  std::string out(input.size(), '\0');
  size_t out_len = 0u;
  if (!nv_notif_sanitize_body(
          bytes_or_null(input), input.size(), reinterpret_cast<uint8_t*>(out.data()), out.size(),
          &out_len)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid UTF-8 notification body");
  }
  out.resize(out_len);
  return out;
}

/// Sanitizes optional single-line text, normalizing control-only/blank values to `nullopt`.
[[nodiscard]] inline std::optional<std::string> sanitize_optional_line(
    const std::optional<std::string>& input) {
  if (!input.has_value()) return std::nullopt;
  std::string clean = sanitize_single_line_str(*input);
  if (!nv_notif_has_visible_content(bytes_or_null(clean), clean.size())) return std::nullopt;
  return clean;
}

/// Zero-allocation stack-backed view of sanitized action labels.
struct ActionSlicePack {
  std::array<const uint8_t*, NV_MAX_NOTIFICATION_ACTIONS> ptrs{};
  std::array<size_t, NV_MAX_NOTIFICATION_ACTIONS> lens{};
  size_t count = 0u;

  /// Points into `actions[i].label`; `actions` must outlive the pack and never reallocate.
  static ActionSlicePack pack(const std::vector<nv::hybrid::NotificationAction>& actions) {
    require_valid(actions.size() <= NV_MAX_NOTIFICATION_ACTIONS, "too many notification actions");
    ActionSlicePack out{};
    out.count = actions.size();
    for (size_t i = 0u; i < out.count; ++i) {
      out.ptrs[i] = bytes_or_null(actions[i].label);
      out.lens[i] = actions[i].label.size();
    }
    return out;
  }
};

/// Validates one action (id, visible label, `TextInput`-only placeholder/submit label) and returns
/// its sanitized copy with blank placeholder/submit label normalized to `nullopt`.
[[nodiscard]] inline nv::hybrid::NotificationAction sanitize_action(
    const nv::hybrid::NotificationAction& action) {
  require_valid(nv_notif_validate_action_id(bytes_or_null(action.id), action.id.size()) != 0,
                "invalid notification action id");
  require_valid(is_valid_text(action.label, NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES, true),
                "invalid notification action label");
  for (const auto* field : {&action.inputPlaceholder, &action.submitLabel}) {
    require_valid(!field->has_value() ||
                      is_valid_text(**field, NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES, false),
                  "invalid notification action input placeholder or submit label");
  }
  require_valid(action.kind != nv::hybrid::NotificationActionKind::Button ||
                    (!action.inputPlaceholder.has_value() && !action.submitLabel.has_value()),
                "button action must not set inputPlaceholder or submitLabel");
  nv::hybrid::NotificationAction out = action;
  out.label = sanitize_single_line_str(action.label);
  out.inputPlaceholder = sanitize_optional_line(action.inputPlaceholder);
  out.submitLabel = sanitize_optional_line(action.submitLabel);
  return out;
}

inline void validate_attachment(const nv::hybrid::NotificationAttachment& att) {
  require_valid(nv_notif_validate_attachment_uri(bytes_or_null(att.uri), att.uri.size()) != 0,
                "attachment uri must be a non-empty file://, asset://, or https:// URI");
  require_valid(!att.mimeType.has_value() ||
                    nv_notif_validate_mime_type(bytes_or_null(*att.mimeType),
                                                att.mimeType->size()) != 0,
                "invalid notification attachment mimeType");
}

/// Validates bounded metadata entries and returns them with sanitized values.
[[nodiscard]] inline std::vector<nv::hybrid::NotificationDataEntry> sanitize_data(
    const std::vector<nv::hybrid::NotificationDataEntry>& entries) {
  require_valid(entries.size() <= NV_MAX_NOTIFICATION_DATA_ENTRIES,
                "too many notification data entries");
  std::vector<nv::hybrid::NotificationDataEntry> out;
  out.reserve(entries.size());
  for (const auto& entry : entries) {
    require_valid(nv_notif_validate_data_entry(bytes_or_null(entry.key), entry.key.size(),
                                               bytes_or_null(entry.value), entry.value.size()) != 0,
                  "invalid notification data entry");
    out.push_back({entry.key, sanitize_body_str(entry.value)});
  }
  return out;
}

/// Validated & sanitized notification request owned by C++ host wrappers before calling C cores.
struct SanitizedShowRequest {
  std::string id;
  std::string title;
  std::string body;
  std::optional<std::string> subtitle;
  std::optional<std::string> tag;
  std::optional<std::string> channel_id;
  std::optional<std::string> url;
  std::optional<nv::hybrid::NotificationTrigger> trigger;
  std::vector<nv::hybrid::NotificationAction> action_specs;
  std::vector<nv::hybrid::NotificationAttachment> attachments;
  std::vector<nv::hybrid::NotificationDataEntry> data;
  /// Label views into `action_specs` for the C cores.
  ActionSlicePack actions{};
};

/// Mirrors Rust `sanitize_notification_request`: validates every v2 field, then strips
/// control/Bidi characters and normalizes blank optional text to `nullopt`.
[[nodiscard]] inline SanitizedShowRequest sanitize_show_request(
    const nv::hybrid::NotificationRequest& request) {
  validate_id(request.id);
  require_valid(is_valid_text(request.title, NV_MAX_NOTIFICATION_TITLE_BYTES, true),
                "invalid notification title");
  require_valid(is_valid_text(request.body, NV_MAX_NOTIFICATION_BODY_BYTES, false),
                "invalid notification body");
  require_valid(!request.subtitle.has_value() ||
                    is_valid_text(*request.subtitle, NV_MAX_NOTIFICATION_SUBTITLE_BYTES, false),
                "invalid notification subtitle");
  if (request.tag.has_value()) validate_tag(*request.tag);
  if (request.channelId.has_value()) validate_channel_id(*request.channelId);
  require_valid(!request.url.has_value() ||
                    nv_notif_validate_url(bytes_or_null(*request.url), request.url->size()) != 0,
                "notification url must be a non-empty URI without control characters, edge "
                "whitespace, or javascript:/vbscript:/data: schemes");
  if (request.trigger.has_value()) validate_trigger(*request.trigger);
  require_valid(request.actions.size() <= NV_MAX_NOTIFICATION_ACTIONS,
                "too many notification actions");
  require_valid(request.attachments.size() <= NV_MAX_NOTIFICATION_ATTACHMENTS,
                "too many notification attachments");
  for (const auto& att : request.attachments) validate_attachment(att);
  if (request.live.has_value()) {
    const auto& lv = *request.live;
    require_valid(!lv.compactLabel.has_value() ||
                      is_valid_text(*lv.compactLabel, NV_MAX_NOTIFICATION_LIVE_COMPACT_LABEL_BYTES, false),
                  "invalid live compact_label");
    if (lv.kind.has_value()) validate_id(*lv.kind);
    require_valid(lv.stateBytes.size() <= NV_MAX_NOTIFICATION_LIVE_STATE_BYTES,
                  "live state_bytes exceeds budget");
    if (lv.progress.has_value()) {
      const auto& p = *lv.progress;
      require_valid(!p.value.has_value() || (*p.value >= 0.0f && *p.value <= 1.0f),
                    "live progress value out of range");
      require_valid(p.segments.size() <= NV_MAX_NOTIFICATION_LIVE_SEGMENTS, "too many live segments");
      require_valid(p.milestones.size() <= NV_MAX_NOTIFICATION_LIVE_MILESTONES, "too many live milestones");
      for (const auto& ms : p.milestones) {
        require_valid(ms.position >= 0.0f && ms.position <= 1.0f, "live milestone out of range");
      }
    }
  }

  SanitizedShowRequest out{};
  out.action_specs.reserve(request.actions.size());
  for (size_t i = 0u; i < request.actions.size(); ++i) {
    for (size_t j = 0u; j < i; ++j) {
      require_valid(request.actions[j].id != request.actions[i].id,
                    "duplicate notification action id");
    }
    out.action_specs.push_back(sanitize_action(request.actions[i]));
  }
  out.data = sanitize_data(request.data);
  out.id = request.id;
  out.title = sanitize_single_line_str(request.title);
  out.body = sanitize_body_str(request.body);
  out.subtitle = sanitize_optional_line(request.subtitle);
  out.tag = request.tag;
  out.channel_id = request.channelId;
  out.url = request.url;
  out.trigger = request.trigger;
  out.attachments = request.attachments;
  out.actions = ActionSlicePack::pack(out.action_specs);
  return out;
}

/// Mirrors Rust `validate_push_register_config` (VAPID key and Service Worker path).
inline void validate_push_register_config(const nv::hybrid::PushRegisterConfig& config) {
  require_valid(!config.vapidPublicKey.has_value() ||
                    nv_notif_validate_push_key(bytes_or_null(*config.vapidPublicKey),
                                               config.vapidPublicKey->size()) != 0,
                "invalid push VAPID public key");
  require_valid(!config.serviceWorkerPath.has_value() ||
                    nv_notif_validate_uri(bytes_or_null(*config.serviceWorkerPath),
                                          config.serviceWorkerPath->size(),
                                          (size_t)NV_MAX_NOTIFICATION_URL_BYTES) != 0,
                "invalid push service worker path");
}

/// Mirrors Rust `sanitize_notification_channel`: validates id/name/description/group id and returns
/// the channel with a sanitized name and blank description normalized to `nullopt`.
[[nodiscard]] inline nv::hybrid::NotificationChannelSpec sanitize_channel_spec(
    const nv::hybrid::NotificationChannelSpec& channel) {
  validate_channel_id(channel.id);
  require_valid(is_valid_text(channel.name, NV_MAX_NOTIFICATION_CHANNEL_NAME_BYTES, true),
                "invalid notification channel name");
  require_valid(!channel.description.has_value() ||
                    is_valid_text(*channel.description, NV_MAX_NOTIFICATION_CHANNEL_DESC_BYTES,
                                  false),
                "invalid notification channel description");
  if (channel.groupId.has_value()) validate_channel_id(*channel.groupId);
  nv::hybrid::NotificationChannelSpec out = channel;
  out.name = sanitize_single_line_str(channel.name);
  out.description = sanitize_optional_line(channel.description);
  return out;
}

/// Thread-safe bounded FIFO event ring + optional Direct-FFI push event sink shared by Apple,
/// Linux, and Windows C++ notification hosts.
///
/// `set_event_sink` blocks until every in-flight emit on other threads returns, so the previous
/// `sink_ctx` may be freed as soon as it returns. It waits on every call (a concurrent second clear
/// must not return early while an emit started under the first sink still runs) and excludes only
/// this thread's own emit frames, tracked per ring on a per-thread stack, so re-entrant clears from
/// inside `emit_fn` (including via another ring: `ring_1 -> ring_2 -> ring_1.set_event_sink`)
/// never self-deadlock.
class PendingEventRing final {
 public:
  /// Replaces the sink and blocks until every emit on other threads has returned (always, not
  /// only when a sink was present). Emits on this thread's own stack are excluded so re-entrant
  /// clears from inside `emit_fn` cannot self-deadlock. Attaching a sink replays the backlog of
  /// emissions that arrived while none was bound (cold-launch taps, early pushes, latest token).
  void set_event_sink(NvDirectEventSink sink) noexcept {
    const size_t own_emits = emits_on_this_thread();
    std::deque<Emission> replay;
    {
      std::unique_lock<std::mutex> lock(mu_);
      sink_ = sink;
      cv_.wait(lock, [this, own_emits]() noexcept { return in_flight_emits_ <= own_emits; });
      if (sink_.emit_fn != nullptr) replay.swap(backlog_);
    }
    for (auto& emission : replay) deliver(std::move(emission));
  }

  /// Validates and queues a primitive OS event (Linux / Windows cores).
  void push(uint8_t kind_raw, const uint8_t* id_ptr, size_t id_len, uint32_t action_index_raw,
            uint32_t no_action_sentinel) noexcept {
    if (!nv_notif_validate_id(id_ptr, id_len)) return;
    if (!nv::hybrid::is_valid_NotificationEventKind(kind_raw)) return;
    try {
      nv::hybrid::NotificationEventRecord rec{};
      rec.kind = static_cast<nv::hybrid::NotificationEventKind>(kind_raw);
      rec.id.assign(reinterpret_cast<const char*>(id_ptr), id_len);
      // The primitive cores cannot tell background actions apart: default to foreground.
      rec.foreground = true;
      if (rec.kind != nv::hybrid::NotificationEventKind::Dismissed &&
          action_index_raw != no_action_sentinel &&
          action_index_raw < static_cast<uint32_t>(NV_MAX_NOTIFICATION_ACTIONS)) {
        rec.actionIndex = action_index_raw;
      }
      push_record(std::move(rec));
    } catch (...) {
      // Never propagate C++ exceptions across C callback boundaries.
    }
  }

  /// Validates the id, normalizes the record (dismissals carry only the id and are never
  /// `foreground`; out-of-range action indices are dropped; body clicks are always `foreground`),
  /// queues it for `drain()`, and emits it.
  void push_record(nv::hybrid::NotificationEventRecord rec) noexcept {
    if (!nv_notif_validate_id(bytes_or_null(rec.id), rec.id.size())) return;
    try {
      if (rec.kind == nv::hybrid::NotificationEventKind::Dismissed) {
        rec.actionId.reset();
        rec.actionIndex.reset();
        rec.replyText.reset();
        rec.url.reset();
        rec.data.clear();
        rec.foreground = false;
      } else if (rec.actionIndex.has_value() &&
                 *rec.actionIndex >= static_cast<uint32_t>(NV_MAX_NOTIFICATION_ACTIONS)) {
        rec.actionIndex.reset();
      }
      if (rec.kind == nv::hybrid::NotificationEventKind::Clicked && !rec.actionIndex.has_value() &&
          !rec.actionId.has_value()) {
        rec.foreground = true;
      }
      // Mirrors `queues.rs`: replies only on `Replied`, validated, then control/Bidi-stripped.
      if (rec.kind != nv::hybrid::NotificationEventKind::Replied ||
          (rec.replyText.has_value() &&
           !nv_notif_validate_reply(bytes_or_null(*rec.replyText), rec.replyText->size()))) {
        rec.replyText.reset();
      }
      if (rec.replyText.has_value()) rec.replyText = sanitize_body_str(*rec.replyText);
      {
        std::lock_guard<std::mutex> lock(mu_);
        bounded_push(queue_, rec);
      }
      deliver(Emission{std::move(rec)});
    } catch (...) {
    }
  }

  /// Queues a remote push for `drain_push()` and emits `push_received`. Title and body are
  /// sanitized like notification text and must fit the title/body caps.
  void push_message(nv::hybrid::PushMessageRecord msg) noexcept {
    if (!nv_notif_validate_id(bytes_or_null(msg.id), msg.id.size())) return;
    try {
      if ((msg.title.has_value() && !is_valid_text(*msg.title, NV_MAX_NOTIFICATION_TITLE_BYTES, false)) ||
          (msg.body.has_value() && !is_valid_text(*msg.body, NV_MAX_NOTIFICATION_BODY_BYTES, false))) {
        return;
      }
      msg.title = sanitize_optional_line(msg.title);
      if (msg.body.has_value()) msg.body = sanitize_body_str(*msg.body);
      {
        std::lock_guard<std::mutex> lock(mu_);
        bounded_push(push_queue_, msg);
      }
      deliver(Emission{std::move(msg)});
    } catch (...) {
    }
  }

  /// Retains `reg` for `registration()` and emits the retained `push_token_changed`.
  void push_token_changed(nv::hybrid::PushRegistration reg) noexcept {
    try {
      {
        std::lock_guard<std::mutex> lock(mu_);
        registration_ = reg;
        std::erase_if(backlog_, [](const Emission& e) {
          return std::holds_alternative<nv::hybrid::PushRegistration>(e);
        });
      }
      deliver(Emission{std::move(reg)});
    } catch (...) {
    }
  }

  /// Forgets the registration, including a `push_token_changed` still waiting for a sink.
  void clear_registration() {
    std::lock_guard<std::mutex> lock(mu_);
    registration_.reset();
    std::erase_if(backlog_, [](const Emission& e) {
      return std::holds_alternative<nv::hybrid::PushRegistration>(e);
    });
  }

  [[nodiscard]] std::optional<nv::hybrid::PushRegistration> registration() {
    std::lock_guard<std::mutex> lock(mu_);
    return registration_;
  }

  [[nodiscard]] std::vector<nv::hybrid::NotificationEventRecord> drain() { return take(queue_); }
  [[nodiscard]] std::vector<nv::hybrid::PushMessageRecord> drain_push() { return take(push_queue_); }

 private:
  using Emission = std::variant<nv::hybrid::NotificationEventRecord, nv::hybrid::PushMessageRecord,
                                nv::hybrid::PushRegistration>;

  template <typename T>
  static void bounded_push(std::deque<T>& q, T item) {
    while (q.size() >= NV_MAX_NOTIFICATION_PENDING_EVENTS) q.pop_front();
    q.push_back(std::move(item));
  }

  template <typename T>
  [[nodiscard]] std::vector<T> take(std::deque<T>& q) {
    std::deque<T> taken;
    {
      std::lock_guard<std::mutex> lock(mu_);
      taken.swap(q);
    }
    return {std::make_move_iterator(taken.begin()), std::make_move_iterator(taken.end())};
  }

  /// May throw only before `in_flight_emits_` grows (stack reservation / backlog append).
  void deliver(Emission emission) {
    // Reserve the stack slot first so `EmitGuard` can never throw after `in_flight_emits_` grows.
    active_emits().reserve(active_emits().size() + 1u);
    NvDirectEventSink sink{nullptr, nullptr};
    {
      std::lock_guard<std::mutex> lock(mu_);
      sink = sink_;
      if (sink.emit_fn == nullptr) {
        bounded_push(backlog_, std::move(emission));
        return;
      }
      in_flight_emits_ += 1u;
    }
    EmitGuard guard(*this);
    constexpr NvSurfaceToken kBroadcast{0u, 0u};
    using Reg = nv::hybrid::NotificationsHostRegistration;
    if (auto* rec = std::get_if<nv::hybrid::NotificationEventRecord>(&emission)) {
      if (rec->kind == nv::hybrid::NotificationEventKind::Dismissed) {
        (void)Reg::pushDismissed(sink, kBroadcast, rec->id);
      } else {
        (void)Reg::pushClicked(sink, kBroadcast, *rec);
      }
    } else if (auto* msg = std::get_if<nv::hybrid::PushMessageRecord>(&emission)) {
      (void)Reg::pushPushReceived(sink, kBroadcast, *msg);
    } else if (auto* reg = std::get_if<nv::hybrid::PushRegistration>(&emission)) {
      (void)Reg::pushPushTokenChanged(sink, kBroadcast, *reg);
    }
  }

  /// Rings whose emits are on this thread's stack, innermost last.
  static std::vector<const PendingEventRing*>& active_emits() noexcept {
    static thread_local std::vector<const PendingEventRing*> stack;
    return stack;
  }

  [[nodiscard]] size_t emits_on_this_thread() const noexcept {
    size_t n = 0u;
    for (const PendingEventRing* owner : active_emits()) {
      if (owner == this) ++n;
    }
    return n;
  }

  struct EmitGuard final {
    PendingEventRing& ring;

    /// Requires a reserved slot in `active_emits()` (never reallocates, never throws).
    explicit EmitGuard(PendingEventRing& r) noexcept : ring(r) { active_emits().push_back(&ring); }

    ~EmitGuard() noexcept {
      active_emits().pop_back();
      std::lock_guard<std::mutex> lock(ring.mu_);
      ring.in_flight_emits_ -= 1u;
      ring.cv_.notify_all();
    }
  };

  std::mutex mu_;
  std::condition_variable cv_;
  NvDirectEventSink sink_{nullptr, nullptr};
  size_t in_flight_emits_ = 0u;
  std::deque<nv::hybrid::NotificationEventRecord> queue_;
  std::deque<nv::hybrid::PushMessageRecord> push_queue_;
  std::deque<Emission> backlog_;
  std::optional<nv::hybrid::PushRegistration> registration_;
};

/// Bounded cancellation tracker for in-flight and pre-cancelled `requestPermission` calls.
class PermCancelTracker final {
 public:
  static constexpr size_t kMaxTombstones = 256u;

  /// Registers `request_id` and returns a cancellation token, or `nullptr` if already cancelled or
  /// the host is being destroyed. Superseding a duplicate active `request_id` cancels the prior token.
  [[nodiscard]] std::shared_ptr<std::atomic<bool>> register_or_suppress(uint64_t request_id) {
    std::lock_guard<std::mutex> lock(mu_);
    if (destroyed_) return nullptr;
    if (tombstones_.erase(request_id) > 0u) return nullptr;
    if (auto existing = active_.find(request_id); existing != active_.end()) {
      existing->second->store(true, std::memory_order_release);
    }
    auto flag = std::make_shared<std::atomic<bool>>(false);
    active_[request_id] = flag;
    return flag;
  }

  /// Removes an active request token on completion and returns `true` if suppressed.
  [[nodiscard]] bool finish_and_check_suppressed(uint64_t request_id,
                                                 const std::shared_ptr<std::atomic<bool>>& flag) {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = active_.find(request_id);
    if (it != active_.end() && it->second == flag) {
      active_.erase(it);
    }
    return destroyed_ || (flag != nullptr && flag->load(std::memory_order_acquire));
  }

  void cancel(uint64_t request_id) {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = active_.find(request_id);
    if (it != active_.end()) {
      it->second->store(true, std::memory_order_release);
      active_.erase(it);
      return;
    }
    if (tombstones_.insert(request_id).second) {
      tombstone_order_.push_back(request_id);
      if (tombstone_order_.size() > kMaxTombstones) {
        tombstones_.erase(tombstone_order_.front());
        tombstone_order_.pop_front();
      }
    }
  }

  void mark_destroyed() {
    std::lock_guard<std::mutex> lock(mu_);
    destroyed_ = true;
    for (auto& [_, flag] : active_) {
      flag->store(true, std::memory_order_release);
    }
    active_.clear();
    tombstones_.clear();
    tombstone_order_.clear();
  }

 private:
  std::mutex mu_;
  bool destroyed_ = false;
  std::unordered_map<uint64_t, std::shared_ptr<std::atomic<bool>>> active_;
  std::unordered_set<uint64_t> tombstones_;
  std::deque<uint64_t> tombstone_order_;
};

/// Shared synchronous permission-request helper for OS backends whose permission check is sync.
/// Registers `request_id` before invoking `checkPermission` so an in-flight `cancel()` suppresses
/// `on_done`.
template <typename Host>
inline void run_sync_request_permission(
    Host& host,
    PermCancelTracker& tracker,
    NvSurfaceToken surface,
    uint64_t request_id,
    std::function<void(int32_t, nv::hybrid::NotificationPermission)> on_done) {
  auto flag = tracker.register_or_suppress(request_id);
  if (!flag || !on_done) return;
  int32_t status = NV_MOD_OK;
  auto perm = nv::hybrid::NotificationPermission::NotDetermined;
  try {
    perm = host.checkPermission(surface);
  } catch (const nv::host::DirectError& err) {
    status = err.code();
  } catch (...) {
    status = NV_MOD_INTERNAL_ERROR;
  }
  if (tracker.finish_and_check_suppressed(request_id, flag)) return;
  on_done(status, perm);
}

}  // namespace nv::notifications_detail
