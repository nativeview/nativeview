// Portable C++20 Windows widget provider controller (`WidgetProviderCore`).
//
// Owns the complete `IWidgetProvider` / `IWidgetProvider2` state machine with injectable C ABI
// ops (`WidgetCApi`), injectable HTTP runner (`PerformHttp`), and injectable `UpdateWidget` sink,
// so 100% of lifecycle, `IsActive()` refresh gating, `OnCustomizationRequested` (`Input.ChoiceSet`
// -> `nve.config.save`), and `PerformHttp` commit/rollback semantics run natively in CTest on
// macOS, Linux, and Windows with zero WinRT SDK dependency.
#pragma once

#include <chrono>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <map>
#include <mutex>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include <nve/host/scene_reader.hpp>
#include <nve/widgets/windows/adaptive_card_emitter.hpp>
#include <nve/widgets/windows/customization_card.hpp>
#include <nve/widgets/windows/detail/json_parse.hpp>
#include <nve/widgets/windows/widget_c_bridge.hpp>
#include <nve/widgets/windows/widget_codec.hpp>

namespace nve::widgets_windows {

/// Transport-agnostic HTTP request emitted by `WidgetActionResult::PerformHttp`.
struct WidgetHttpRequest {
  std::string method{};
  std::string path{};
  std::string content_type{};
  std::vector<uint8_t> body{};
};

/// Transport-agnostic HTTP outcome fed into `nve_widget_complete_http_action`.
struct WidgetHttpResponse {
  uint16_t http_status = 0u;
  HttpCompletionErrorKind err_kind = HttpCompletionErrorKind::None;
  std::vector<uint8_t> body{};
};

/// Payload pushed to `WidgetManager::GetDefault().UpdateWidget(...)`.
struct WidgetUpdatePayload {
  std::string widget_id{};
  std::string template_json{};
  std::string data_json{"{}"};
  std::string custom_state{};
};

/// Tracked state of one pinned Windows widget instance.
struct TrackedWidget {
  std::string widget_id{};
  std::string definition_id{};
  std::string custom_state{};
  WindowsWidgetSize size = WindowsWidgetSize::Medium;
  bool is_active = false;
  bool is_customizing = false;
  uint64_t generation = 0u;
};

/// Context snapshot extracted from WinRT `WidgetContext` / `WidgetInfo` so callbacks arriving
/// after a COM server restart can upsert widgets seamlessly without requiring `CreateWidget`.
struct WidgetContextSnapshot {
  std::string widget_id{};
  std::string definition_id{};
  WindowsWidgetSize size = WindowsWidgetSize::Medium;
  std::string custom_state{};
  bool is_active = false;
};

using HttpRunnerFn = std::function<WidgetHttpResponse(const WidgetHttpRequest&)>;
using UpdateWidgetFn = std::function<bool(const WidgetUpdatePayload&)>;
using OpenAppRouteFn = std::function<void(std::string_view route)>;
using NowEpochSFn = std::function<int64_t()>;
using NowWallNsFn = std::function<uint64_t()>;

/// Configuration & dependency injection bundle for `WidgetProviderCore`.
struct WidgetProviderConfig {
  WidgetCApi c_api{};
  TableAdapterMap adapters = TableAdapterMap::defaults();
  UpdateWidgetFn update_widget{};
  HttpRunnerFn http_runner{};
  OpenAppRouteFn open_app_route{};
  NowEpochSFn now_epoch_s{};
  NowWallNsFn now_wall_ns{};
  bool is_rtl = false;
  bool prefer_svg_png_fallback = false;
  size_t max_card_bytes = MAX_ADAPTIVE_CARD_BYTES;
};

/// Thread-safe portable widget provider controller implementing `IWidgetProvider` +
/// `IWidgetProvider2` semantics, strict `IsActive()` refresh gating, customization cards, and
/// `PerformHttp` optimistic/rollback settlement.
class WidgetProviderCore final {
 public:
  explicit WidgetProviderCore(WidgetProviderConfig cfg)
      : bridge_(cfg.c_api),
        emitter_(std::move(cfg.adapters)),
        update_widget_(std::move(cfg.update_widget)),
        http_runner_(std::move(cfg.http_runner)),
        open_app_route_(std::move(cfg.open_app_route)),
        now_epoch_s_(std::move(cfg.now_epoch_s)),
        now_wall_ns_(std::move(cfg.now_wall_ns)),
        is_rtl_(cfg.is_rtl),
        prefer_svg_png_fallback_(cfg.prefer_svg_png_fallback),
        max_card_bytes_(cfg.max_card_bytes) {}

  /// Rehydrates existing pinned widgets (e.g. from `WidgetManager::GetDefault().GetWidgetInfos()`
  /// after a COM server restart) without overwriting already-tracked entries.
  void seed_widgets(std::span<const TrackedWidget> existing) {
    std::lock_guard<std::mutex> lock(mu_);
    for (const TrackedWidget& w : existing) {
      if (w.widget_id.empty() || w.definition_id.empty()) continue;
      if (widgets_.contains(w.widget_id)) continue;
      TrackedWidget inserted = w;
      inserted.generation = 1u;
      widgets_.emplace(inserted.widget_id, std::move(inserted));
    }
  }

  /// Registers a newly pinned widget instance (`IWidgetProvider::CreateWidget`).
  /// Renders immediately ONLY when `is_active == true`.
  bool create_widget(const std::string& widget_id, const std::string& definition_id, WindowsWidgetSize size,
                     const std::string& custom_state = {}, bool is_active = true) {
    if (widget_id.empty() || definition_id.empty()) return false;
    TrackedWidget snapshot{};
    {
      std::lock_guard<std::mutex> lock(mu_);
      TrackedWidget& slot = widgets_[widget_id];
      slot.widget_id = widget_id;
      slot.definition_id = definition_id;
      slot.custom_state = custom_state;
      slot.size = size;
      slot.is_active = is_active;
      slot.is_customizing = false;
      ++slot.generation;
      snapshot = slot;
    }
    if (!snapshot.is_active) return true;
    return render_and_push(snapshot);
  }

  /// Removes a deleted widget instance (`IWidgetProvider::DeleteWidget`).
  void delete_widget(const std::string& widget_id, const std::string& /*custom_state*/ = {}) {
    std::lock_guard<std::mutex> lock(mu_);
    widgets_.erase(widget_id);
  }

  /// Updates size and active state (`IWidgetProvider::OnWidgetContextChanged`).
  /// Skips rendering when `is_active == false` or while customization UI is open.
  bool on_widget_context_changed(const std::string& widget_id, WindowsWidgetSize new_size, bool is_active) {
    TrackedWidget snapshot{};
    {
      std::lock_guard<std::mutex> lock(mu_);
      const auto it = widgets_.find(widget_id);
      if (it == widgets_.end()) return false;
      it->second.size = new_size;
      it->second.is_active = is_active;
      ++it->second.generation;
      snapshot = it->second;
    }
    if (!snapshot.is_active || snapshot.is_customizing) return true;
    return render_and_push(snapshot);
  }

  /// Context-aware overload upserting the widget if the COM server restarted without `CreateWidget`.
  bool on_widget_context_changed(const WidgetContextSnapshot& ctx) {
    if (ctx.widget_id.empty()) return false;
    TrackedWidget snapshot{};
    {
      std::lock_guard<std::mutex> lock(mu_);
      TrackedWidget* slot = upsert_locked(ctx);
      if (slot == nullptr) return false;
      slot->size = ctx.size;
      slot->is_active = ctx.is_active;
      ++slot->generation;
      snapshot = *slot;
    }
    if (!snapshot.is_active || snapshot.is_customizing) return true;
    return render_and_push(snapshot);
  }

  /// Marks `widget_id` active (`IWidgetProvider::Activate`) and refreshes immediately.
  bool activate(const std::string& widget_id) {
    TrackedWidget snapshot{};
    {
      std::lock_guard<std::mutex> lock(mu_);
      const auto it = widgets_.find(widget_id);
      if (it == widgets_.end()) return false;
      it->second.is_active = true;
      ++it->second.generation;
      snapshot = it->second;
    }
    if (snapshot.is_customizing) return true;
    return render_and_push(snapshot);
  }

  /// Context-aware `Activate` upserting the widget after a COM server restart.
  bool activate(const WidgetContextSnapshot& ctx) {
    if (ctx.widget_id.empty()) return false;
    TrackedWidget snapshot{};
    {
      std::lock_guard<std::mutex> lock(mu_);
      TrackedWidget* slot = upsert_locked(ctx);
      if (slot == nullptr) return false;
      slot->size = ctx.size;
      slot->is_active = true;
      ++slot->generation;
      snapshot = *slot;
    }
    if (snapshot.is_customizing) return true;
    return render_and_push(snapshot);
  }

  /// Marks `widget_id` inactive (`IWidgetProvider::Deactivate`); subsequent background refreshes
  /// skip this widget until `activate()` is called.
  void deactivate(const std::string& widget_id) {
    std::lock_guard<std::mutex> lock(mu_);
    const auto it = widgets_.find(widget_id);
    if (it != widgets_.end()) {
      it->second.is_active = false;
      ++it->second.generation;
    }
  }

  /// Refreshes a single widget ONLY if it is currently active and not customizing (`IsActive()` gate).
  bool refresh_widget(const std::string& widget_id) {
    TrackedWidget snapshot{};
    {
      std::lock_guard<std::mutex> lock(mu_);
      const auto it = widgets_.find(widget_id);
      if (it == widgets_.end() || !it->second.is_active || it->second.is_customizing) return false;
      snapshot = it->second;
    }
    return render_and_push(snapshot);
  }

  /// Refreshes every active (non-customizing) widget matching `definition_filter` (or all active
  /// widgets when `nullopt`). Returns the number of widgets successfully updated.
  size_t refresh_active_widgets(std::optional<std::string_view> definition_filter = std::nullopt) {
    std::vector<TrackedWidget> targets;
    {
      std::lock_guard<std::mutex> lock(mu_);
      targets.reserve(widgets_.size());
      for (const auto& [id, w] : widgets_) {
        if (!w.is_active || w.is_customizing) continue;
        if (definition_filter.has_value() && !definition_filter->empty() &&
            w.definition_id != *definition_filter) {
          continue;
        }
        targets.push_back(w);
      }
    }
    size_t updated = 0u;
    for (const TrackedWidget& w : targets) {
      if (render_and_push(w)) ++updated;
    }
    return updated;
  }

  /// Emits an AC 1.5 `Input.ChoiceSet` customization card (`IWidgetProvider2::OnCustomizationRequested`).
  bool on_customization_requested(const std::string& widget_id, const std::string& query = {},
                                  const CustomizationCardOptions& card_opts = {}) {
    TrackedWidget snapshot{};
    {
      std::lock_guard<std::mutex> lock(mu_);
      const auto it = widgets_.find(widget_id);
      if (it == widgets_.end()) return false;
      it->second.is_customizing = true;
      ++it->second.generation;
      snapshot = it->second;
    }
    return finish_customization_request(snapshot, query, card_opts);
  }

  /// Context-aware `OnCustomizationRequested` upserting the widget after a COM server restart.
  bool on_customization_requested(const WidgetContextSnapshot& ctx, const std::string& query = {},
                                  const CustomizationCardOptions& card_opts = {}) {
    if (ctx.widget_id.empty()) return false;
    TrackedWidget snapshot{};
    {
      std::lock_guard<std::mutex> lock(mu_);
      TrackedWidget* slot = upsert_locked(ctx);
      if (slot == nullptr) return false;
      slot->is_customizing = true;
      ++slot->generation;
      snapshot = *slot;
    }
    return finish_customization_request(snapshot, query, card_opts);
  }

  /// Handles `IWidgetProvider::OnActionInvoked` for `"nve.config.save"`, `"nve.config.cancel"`,
  /// and `"nve.action"`.
  bool on_action_invoked(const std::string& widget_id, std::string_view verb, std::string_view data_json,
                         const std::string& custom_state = {}) {
    if (verb == kConfigSaveVerb) {
      return handle_config_save(widget_id, data_json);
    }
    if (verb == kConfigCancelVerb) {
      return handle_config_cancel(widget_id);
    }
    if (verb == kWidgetActionVerb) {
      return handle_widget_action(widget_id, data_json, custom_state);
    }
    return false;
  }

  /// Context-aware `OnActionInvoked` upserting the widget after a COM server restart.
  bool on_action_invoked(const WidgetContextSnapshot& ctx, std::string_view verb, std::string_view data_json) {
    if (!ctx.widget_id.empty() && !ctx.definition_id.empty()) {
      std::lock_guard<std::mutex> lock(mu_);
      (void)upsert_locked(ctx);
    }
    return on_action_invoked(ctx.widget_id, verb, data_json, ctx.custom_state);
  }

  /// Returns a consistent snapshot of all tracked widgets.
  [[nodiscard]] std::vector<TrackedWidget> tracked_widgets() const {
    std::lock_guard<std::mutex> lock(mu_);
    std::vector<TrackedWidget> out;
    out.reserve(widgets_.size());
    for (const auto& [id, w] : widgets_) out.push_back(w);
    return out;
  }

  /// Looks up a single tracked widget snapshot by `widget_id`.
  [[nodiscard]] std::optional<TrackedWidget> find_widget(const std::string& widget_id) const {
    std::lock_guard<std::mutex> lock(mu_);
    const auto it = widgets_.find(widget_id);
    return it == widgets_.end() ? std::nullopt : std::optional(it->second);
  }

 private:
  [[nodiscard]] int64_t current_epoch_s() const {
    if (now_epoch_s_) return now_epoch_s_();
    const auto now = std::chrono::system_clock::now().time_since_epoch();
    return std::chrono::duration_cast<std::chrono::seconds>(now).count();
  }

  [[nodiscard]] uint64_t current_wall_ns() const {
    if (now_wall_ns_) return now_wall_ns_();
    const auto now = std::chrono::system_clock::now().time_since_epoch();
    const int64_t ns = std::chrono::duration_cast<std::chrono::nanoseconds>(now).count();
    return ns > 0 ? static_cast<uint64_t>(ns) : 0u;
  }

  bool push_update(const WidgetUpdatePayload& payload) const {
    return update_widget_ ? update_widget_(payload) : false;
  }

  [[nodiscard]] TrackedWidget* upsert_locked(const WidgetContextSnapshot& ctx) {
    const auto it = widgets_.find(ctx.widget_id);
    if (it != widgets_.end()) {
      if (!ctx.definition_id.empty()) it->second.definition_id = ctx.definition_id;
      if (!ctx.custom_state.empty() && it->second.custom_state.empty()) it->second.custom_state = ctx.custom_state;
      return &it->second;
    }
    if (ctx.definition_id.empty()) return nullptr;
    TrackedWidget& slot = widgets_[ctx.widget_id];
    slot.widget_id = ctx.widget_id;
    slot.definition_id = ctx.definition_id;
    slot.custom_state = ctx.custom_state;
    slot.size = ctx.size;
    slot.is_active = ctx.is_active;
    slot.is_customizing = false;
    slot.generation = 1u;
    return &slot;
  }

  void rollback_customizing_if_current(const std::string& widget_id, uint64_t expected_gen) {
    std::lock_guard<std::mutex> lock(mu_);
    if (const auto it = widgets_.find(widget_id);
        it != widgets_.end() && it->second.generation == expected_gen) {
      it->second.is_customizing = false;
      ++it->second.generation;
    }
  }

  [[nodiscard]] bool finish_customization_request(const TrackedWidget& snapshot, const std::string& query,
                                                  const CustomizationCardOptions& card_opts) {
    const auto options = bridge_.list_config_options(snapshot.definition_id, query);
    if (!options.has_value()) {
      rollback_customizing_if_current(snapshot.widget_id, snapshot.generation);
      return false;
    }
    CustomizationCardOptions effective_opts = card_opts;
    if (effective_opts.selected_id.empty()) effective_opts.selected_id = snapshot.custom_state;
    if (effective_opts.max_bytes > max_card_bytes_) effective_opts.max_bytes = max_card_bytes_;
    const auto json = build_customization_card_json(*options, effective_opts);
    if (!json.has_value()) {
      rollback_customizing_if_current(snapshot.widget_id, snapshot.generation);
      return false;
    }
    {
      std::lock_guard<std::mutex> lock(mu_);
      const auto it = widgets_.find(snapshot.widget_id);
      if (it == widgets_.end() || !it->second.is_customizing || it->second.generation != snapshot.generation) {
        return false;
      }
    }
    if (!push_update(WidgetUpdatePayload{snapshot.widget_id, *json, "{}", snapshot.custom_state})) {
      rollback_customizing_if_current(snapshot.widget_id, snapshot.generation);
      return false;
    }
    return true;
  }

  [[nodiscard]] bool render_and_push(const TrackedWidget& w) const {
    const WidgetFamily family = widget_family_from_windows_size(w.size);
    const std::span<const uint8_t> cfg(
        w.custom_state.empty() ? nullptr : reinterpret_cast<const uint8_t*>(w.custom_state.data()),
        w.custom_state.size());
    const int64_t now_s = current_epoch_s();

    const auto meta = bridge_.get_timeline(w.definition_id, family, cfg);
    if (!meta.has_value()) return false;

    int64_t effective_epoch_s = now_s;
    std::vector<uint8_t> state_bytes;
    if (!meta->entries.empty()) {
      const WidgetTimelineEntry* best_past = nullptr;
      const WidgetTimelineEntry* earliest_future = nullptr;
      for (const WidgetTimelineEntry& e : meta->entries) {
        if (e.effective_epoch_s <= now_s) {
          if (best_past == nullptr || e.effective_epoch_s >= best_past->effective_epoch_s) best_past = &e;
        } else {
          if (earliest_future == nullptr || e.effective_epoch_s < earliest_future->effective_epoch_s) {
            earliest_future = &e;
          }
        }
      }
      const WidgetTimelineEntry* chosen = best_past != nullptr ? best_past : earliest_future;
      if (chosen != nullptr) {
        effective_epoch_s = chosen->effective_epoch_s;
        state_bytes = chosen->state_bytes;
      }
    }

    int32_t status = 0;
    ScopedWidgetBatch batch = bridge_.begin_batch(w.definition_id, family, cfg, &status);
    if (!batch || status != 0) return false;

    const NveSceneView* view = batch.render(effective_epoch_s, state_bytes, &status);
    if (view == nullptr || status != 0) return false;

    const auto reader = host::SceneReader::open(view);
    if (!reader.has_value()) return false;

    const ResourceLookupFn lookup = [&batch](uint32_t res_id) -> std::optional<BorrowedResource> {
      return batch.lookup_borrowed_resource(res_id);
    };

    EmitOptions emit_opts{};
    emit_opts.family = family;
    emit_opts.effective_epoch_s = effective_epoch_s;
    emit_opts.is_rtl = is_rtl_;
    emit_opts.prefer_svg_png_fallback = prefer_svg_png_fallback_;
    emit_opts.max_bytes = max_card_bytes_;

    const EmitResult emitted = emitter_.emit(*reader, lookup, emit_opts);
    if (!emitted.ok()) return false;

    {
      std::lock_guard<std::mutex> lock(mu_);
      const auto it = widgets_.find(w.widget_id);
      if (it == widgets_.end() || !it->second.is_active || it->second.is_customizing ||
          it->second.generation != w.generation) {
        return false;
      }
    }
    return push_update(WidgetUpdatePayload{w.widget_id, emitted.json, "{}", w.custom_state});
  }

  bool handle_config_save(const std::string& widget_id, std::string_view data_json) {
    const auto fields = detail::JsonFlatObjectParser::parse(data_json);
    if (!fields.has_value()) return false;
    const auto* choice = detail::JsonFlatObjectParser::find(*fields, kConfigChoiceInputId);
    if (choice == nullptr || choice->kind != detail::JsonFlatField::Kind::String) return false;

    TrackedWidget snapshot{};
    {
      std::lock_guard<std::mutex> lock(mu_);
      const auto it = widgets_.find(widget_id);
      if (it == widgets_.end()) return false;
      it->second.custom_state = choice->str_val;
      it->second.is_customizing = false;
      ++it->second.generation;
      snapshot = it->second;
    }
    if (!snapshot.is_active) return true;
    return render_and_push(snapshot);
  }

  bool handle_config_cancel(const std::string& widget_id) {
    TrackedWidget snapshot{};
    {
      std::lock_guard<std::mutex> lock(mu_);
      const auto it = widgets_.find(widget_id);
      if (it == widgets_.end()) return false;
      it->second.is_customizing = false;
      ++it->second.generation;
      snapshot = it->second;
    }
    if (!snapshot.is_active) return true;
    return render_and_push(snapshot);
  }

  static bool parse_u64_field(const detail::JsonFlatField* f, uint64_t& out) noexcept {
    if (f == nullptr) return false;
    if (f->kind == detail::JsonFlatField::Kind::String) {
      const auto parsed = detail::parse_u64_hex(f->str_val);
      if (!parsed.has_value()) return false;
      out = *parsed;
      return true;
    }
    if (f->kind == detail::JsonFlatField::Kind::Integer) {
      out = f->uint_val;
      return true;
    }
    return false;
  }

  void refresh_after_action(const std::string& widget_id, const std::optional<std::string>& reload_kind) {
    if (reload_kind.has_value() && !reload_kind->empty()) {
      (void)refresh_active_widgets(std::string_view(*reload_kind));
    } else {
      (void)refresh_widget(widget_id);
    }
  }

  bool handle_widget_action(const std::string& widget_id, std::string_view data_json,
                            const std::string& custom_state) {
    const auto fields = detail::JsonFlatObjectParser::parse(data_json);
    if (!fields.has_value()) return false;

    uint64_t action_id = 0u;
    uint64_t schema_hash = 0u;
    if (!parse_u64_field(detail::JsonFlatObjectParser::find(*fields, "actionId"), action_id) ||
        !parse_u64_field(detail::JsonFlatObjectParser::find(*fields, "schemaHash"), schema_hash)) {
      return false;
    }

    std::vector<uint8_t> payload_bytes;
    if (const auto* b64 = detail::JsonFlatObjectParser::find(*fields, "payloadB64"); b64 != nullptr) {
      if (b64->kind != detail::JsonFlatField::Kind::String) return false;
      const auto decoded = detail::base64_decode(b64->str_val, MAX_ACTION_PAYLOAD_BYTES);
      if (!decoded.has_value()) return false;
      payload_bytes = *decoded;
    }

    std::optional<bool> toggle_val;
    if (const auto* has_t = detail::JsonFlatObjectParser::find(*fields, "hasToggleValue");
        has_t != nullptr && has_t->kind == detail::JsonFlatField::Kind::Bool && has_t->bool_val) {
      const auto* t = detail::JsonFlatObjectParser::find(*fields, "toggleValue");
      if (t == nullptr || t->kind != detail::JsonFlatField::Kind::Bool) return false;
      toggle_val = t->bool_val;
    }

    if (!custom_state.empty()) {
      std::lock_guard<std::mutex> lock(mu_);
      if (const auto it = widgets_.find(widget_id); it != widgets_.end() && it->second.custom_state.empty()) {
        it->second.custom_state = custom_state;
      }
    }

    WidgetActionRequest req{};
    req.action_id = action_id;
    req.schema_hash = schema_hash;
    req.payload = std::move(payload_bytes);
    req.toggle_value = toggle_val;
    req.now_ns = current_wall_ns();

    const auto result = bridge_.dispatch_action(req);
    if (!result.has_value()) return false;

    switch (result->kind) {
      case WidgetActionResultKind::Completed:
      case WidgetActionResultKind::SchemaMismatch:
        refresh_after_action(widget_id, result->reload_kind);
        return true;

      case WidgetActionResultKind::OpenApp:
        if (result->reload_kind.has_value() && !result->reload_kind->empty()) {
          (void)refresh_active_widgets(std::string_view(*result->reload_kind));
        }
        if (open_app_route_) open_app_route_(result->route);
        return true;

      case WidgetActionResultKind::PerformHttp: {
        if (result->reload_optimistic) {
          refresh_after_action(widget_id, result->reload_kind);
        }
        WidgetHttpResponse http_resp{};
        if (http_runner_) {
          http_resp = http_runner_(
              WidgetHttpRequest{result->method, result->path, result->content_type, result->body});
        } else {
          http_resp.http_status = 0u;
          http_resp.err_kind = HttpCompletionErrorKind::Network;
        }
        HttpActionCompletion completion{};
        completion.op_id = result->op_id;
        completion.reload_kind = result->reload_kind.value_or("");
        completion.http_status = http_resp.http_status;
        completion.err_kind = http_resp.err_kind;
        completion.body = std::move(http_resp.body);

        const auto settled = bridge_.complete_http_action(completion);
        if (!settled.has_value()) return false;
        refresh_after_action(widget_id, settled->reload_kind.has_value() ? settled->reload_kind : result->reload_kind);
        return true;
      }
    }
    return false;
  }

  WidgetCBridge bridge_;
  AdaptiveCardEmitter emitter_;
  UpdateWidgetFn update_widget_;
  HttpRunnerFn http_runner_;
  OpenAppRouteFn open_app_route_;
  NowEpochSFn now_epoch_s_;
  NowWallNsFn now_wall_ns_;
  bool is_rtl_ = false;
  bool prefer_svg_png_fallback_ = false;
  size_t max_card_bytes_ = MAX_ADAPTIVE_CARD_BYTES;

  mutable std::mutex mu_;
  std::map<std::string, TrackedWidget> widgets_;
};

}  // namespace nve::widgets_windows
