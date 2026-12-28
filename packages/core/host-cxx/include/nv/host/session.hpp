// NV host runtime: one native host surface over `libnv_runtime`.
//
// `HostSession` owns a `RuntimeSession`, the app it runs (an in-process `nv_get_interface`, a
// runtime-loaded `cdylib` with state-preserving hot reload, or a paired remote via `pair_connect`),
// the wake marshaling to the host's UI thread, typed 64-byte `NvEvent` input dispatch, and
// app-state files (the runtime's checksummed, crash-atomic `StateFile`).
// Every call except `post_wake` runs on the thread that created the session (the runtime's owner
// thread); a host drives it with `pump()` from its UI loop whenever the wake callback fires.
#pragma once

#include <array>
#include <bit>
#include <cstdint>
#include <cstring>
#include <functional>
#include <limits>
#include <memory>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include "../generated/nv_abi.generated.h"
#include "clock.hpp"
#include "owned_events.hpp"
#include "runtime_session.hpp"
#include "service_registry.hpp"
#include "top_layer_scene.hpp"

namespace nv::host {

/// Why loading an app module failed (`load_app_module` statuses; details in `last_error`).
enum class ModuleError : uint8_t {
  None = 0,
  Open = 1,            // NV_RUNTIME_IO: missing / unreadable / not a loadable library
  MissingEntry = 2,    // NV_RUNTIME_NOT_FOUND: no `nv_get_interface` export
  MissingSurface = 3,  // NV_RUNTIME_UNSUPPORTED: no complete `NV_IFACE_SURFACE`
  Attach = 4,          // any other status: the runtime refused the app (create failed, busy, ...)
};

[[nodiscard]] constexpr ModuleError module_error(NvRuntimeStatus status) noexcept {
  switch (status) {
    case NV_RUNTIME_OK: return ModuleError::None;
    case NV_RUNTIME_IO: return ModuleError::Open;
    case NV_RUNTIME_NOT_FOUND: return ModuleError::MissingEntry;
    case NV_RUNTIME_UNSUPPORTED: return ModuleError::MissingSurface;
    default: return ModuleError::Attach;
  }
}

/// Builds uniform 64-byte pointer-free `NvEvent`s for one surface.
struct EventFactory {
  uint32_t surface_id = 1u;

  [[nodiscard]] static uint64_t now_us() noexcept { return steady_now_us(); }

  [[nodiscard]] static uint64_t now_ms() noexcept { return steady_now_ms(); }

  [[nodiscard]] NvEvent base(uint64_t table, uint32_t node_id, uint32_t event_id, uint32_t flags = 0u) const noexcept {
    NvEvent ev{};
    ev.timestamp = now_us();
    ev.table = table;
    ev.surface = canonical_event_handle(surface_id);
    ev.node = canonical_event_handle(node_id);
    ev.event = event_id;
    ev.flags = flags;
    return ev;
  }

  /// Pointer event (`Press`, `ContextMenu`, `Pointer*`) at node-local `(x, y)`.
  [[nodiscard]] NvEvent pointer(uint32_t node, NvInteractionEvent kind, float x, float y, uint32_t pointer_id = 0u,
                                 uint32_t flags = 0u) const noexcept {
    NvEvent ev = base(NV_TABLE_INTERACTION, node, static_cast<uint32_t>(kind), flags & ~kEventInternalFramingMask);
    ev.payload[0] = std::bit_cast<uint32_t>(x);
    ev.payload[1] = std::bit_cast<uint32_t>(y);
    ev.payload[2] = pointer_id;
    return ev;
  }

  [[nodiscard]] NvEvent press(uint32_t node, float x, float y) const noexcept {
    return pointer(node, NV_INTERACTION_EVENT_PRESS, x, y);
  }

  [[nodiscard]] NvEvent context_menu(uint32_t node, float x, float y) const noexcept {
    return pointer(node, NV_INTERACTION_EVENT_CONTEXT_MENU, x, y);
  }

  [[nodiscard]] NvEvent focus(uint32_t node, bool focused) const noexcept {
    return base(NV_TABLE_INTERACTION, node, focused ? NV_INTERACTION_EVENT_FOCUS : NV_INTERACTION_EVENT_BLUR);
  }

  [[nodiscard]] NvEvent wheel(uint32_t node, float delta_x, float delta_y, uint32_t flags = 0u) const noexcept {
    NvEvent ev = base(NV_TABLE_INTERACTION, node, NV_INTERACTION_EVENT_WHEEL, flags & ~kEventInternalFramingMask);
    ev.payload[0] = std::bit_cast<uint32_t>(delta_x);
    ev.payload[1] = std::bit_cast<uint32_t>(delta_y);
    return ev;
  }

  [[nodiscard]] NvEvent scroll(uint32_t node, float x, float y, float content_w, float content_h) const noexcept {
    NvEvent ev = base(NV_TABLE_SCROLL, node, NV_SCROLL_EVENT_SCROLL);
    ev.payload[0] = std::bit_cast<uint32_t>(x);
    ev.payload[1] = std::bit_cast<uint32_t>(y);
    ev.payload[2] = std::bit_cast<uint32_t>(content_w);
    ev.payload[3] = std::bit_cast<uint32_t>(content_h);
    return ev;
  }

  [[nodiscard]] NvEvent scroll_snap(uint32_t node, float x, float y, float content_w, float content_h,
                                    uint32_t item_index_plus_one = 0u) const noexcept {
    NvEvent ev = base(NV_TABLE_SCROLL, node, NV_SCROLL_EVENT_SNAP);
    ev.payload[0] = std::bit_cast<uint32_t>(x);
    ev.payload[1] = std::bit_cast<uint32_t>(y);
    ev.payload[2] = std::bit_cast<uint32_t>(content_w);
    ev.payload[3] = std::bit_cast<uint32_t>(content_h);
    ev.payload[4] = item_index_plus_one;
    return ev;
  }

  [[nodiscard]] NvEvent scroll_prepare(uint32_t node, float x, float y, float width, float height) const noexcept {
    NvEvent ev = base(NV_TABLE_SCROLL, node, NV_SCROLL_EVENT_PREPARE);
    ev.payload[0] = std::bit_cast<uint32_t>(x);
    ev.payload[1] = std::bit_cast<uint32_t>(y);
    ev.payload[2] = std::bit_cast<uint32_t>(width);
    ev.payload[3] = std::bit_cast<uint32_t>(height);
    return ev;
  }

  [[nodiscard]] NvEvent layout(uint32_t node, float x, float y, float width, float height) const noexcept {
    NvEvent ev = base(NV_TABLE_LAYOUT, node, NV_LAYOUT_EVENT_LAYOUT);
    ev.payload[0] = std::bit_cast<uint32_t>(x);
    ev.payload[1] = std::bit_cast<uint32_t>(y);
    ev.payload[2] = std::bit_cast<uint32_t>(width);
    ev.payload[3] = std::bit_cast<uint32_t>(height);
    return ev;
  }

  [[nodiscard]] NvEvent resize(uint32_t node, float width, float height) const noexcept {
    NvEvent ev = base(NV_TABLE_LAYOUT, node, NV_LAYOUT_EVENT_RESIZE);
    ev.payload[0] = std::bit_cast<uint32_t>(0.0f);
    ev.payload[1] = std::bit_cast<uint32_t>(0.0f);
    ev.payload[2] = std::bit_cast<uint32_t>(width);
    ev.payload[3] = std::bit_cast<uint32_t>(height);
    return ev;
  }
};

/// Returns `true` when `disposition` carries `NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT`.
[[nodiscard]] constexpr bool key_default_prevented(uint32_t disposition) noexcept {
  return (disposition & NV_INPUT_DISPOSITION_MASK) == NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT;
}

class HostSession {
 public:
  /// Posts "call `pump()` soon" to the host UI thread. Invoked on ANY thread; must not block.
  using WakePoster = std::function<void()>;
  /// Receives the app's outbound (`NvComponentApi::drain_emitted_events`) batch after each pump.
  using EventSink = std::function<void(NvEventBatch)>;

  /// Creates a runtime surface (`libnv_runtime` linked into the host).
  [[nodiscard]] static std::unique_ptr<HostSession> create(const NvRuntimeConfig& cfg, std::string* out_error = nullptr) {
    return create_with_api(nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION), cfg, out_error);
  }

  /// Creates a `HostSession` over an explicit `NvRuntimeApi` table (useful for mocked host tests).
  [[nodiscard]] static std::unique_ptr<HostSession> create_with_api(const NvRuntimeApi* api, const NvRuntimeConfig& cfg,
                                                                    std::string* out_error = nullptr) {
    std::optional<RuntimeSession> rt = RuntimeSession::create(api, cfg);
    if (!rt) {
      if (out_error != nullptr) *out_error = "libnv_runtime rejected the ABI or surface config";
      return nullptr;
    }
    return std::unique_ptr<HostSession>(new HostSession(std::move(*rt), cfg.surface_id));
  }

  ~HostSession() {
    *alive_ = false;  // a `pump` whose sink destroys the session stops touching it
    (void)runtime_.clear_wake_callback();  // drains in-flight wakes before `wake_` dies
    (void)runtime_.clear_intrinsic_size_invalidated_callback();
    (void)runtime_.clear_host_callbacks();
  }
  HostSession(const HostSession&) = delete;
  HostSession& operator=(const HostSession&) = delete;

  [[nodiscard]] RuntimeSession& runtime() noexcept { return runtime_; }
  [[nodiscard]] const RuntimeSession& runtime() const noexcept { return runtime_; }
  [[nodiscard]] const EventFactory& events() const noexcept { return events_; }
  [[nodiscard]] uint32_t surface_id() const noexcept { return events_.surface_id; }
  [[nodiscard]] bool has_app() const noexcept { return attached_ || runtime_.pair_is_connected(); }
  /// The running app came from `load_module` / `reload_module`.
  [[nodiscard]] bool has_module() const noexcept { return module_; }
  [[nodiscard]] std::string last_error() const { return runtime_.last_error(); }
  [[nodiscard]] const NvTickOutcome& last_tick_outcome() const noexcept { return last_tick_outcome_; }
  [[nodiscard]] FrameClock& frame_clock() noexcept { return frame_clock_; }

  /// Live OS gesture settings; a `0` field keeps the `GESTURE_POLICY` default, `nullptr` resets all.
  [[nodiscard]] NvRuntimeStatus set_gesture_settings(const NvGestureSettings* settings) noexcept {
    return runtime_.set_gesture_settings(settings);
  }

  /// Forwards live OS `prefers-reduced-motion` (`true` = reduce).
  [[nodiscard]] NvRuntimeStatus set_reduced_motion(bool reduced) noexcept {
    return runtime_.set_reduced_motion(reduced);
  }

  /// Registers / removes a C-ABI `FrameTickHook` plugin vtable on this session.
  [[nodiscard]] NvRuntimeStatus add_tick_hook(const NvTickHookVtable* hook, void* ctx,
                                              uint64_t* out_hook_id = nullptr) noexcept {
    return runtime_.add_tick_hook(hook, ctx, out_hook_id);
  }
  [[nodiscard]] NvRuntimeStatus remove_tick_hook(uint64_t hook_id) noexcept {
    return runtime_.remove_tick_hook(hook_id);
  }
  [[nodiscard]] NvRuntimeStatus set_leaf_measurer(uint64_t table_key,
                                                  NvRuntimeMeasureLeafFn measure,
                                                  void* ctx) noexcept {
    return runtime_.set_leaf_measurer(table_key, measure, ctx);
  }
  [[nodiscard]] NvRuntimeStatus clear_leaf_measurer(uint64_t table_key) noexcept {
    return runtime_.clear_leaf_measurer(table_key);
  }

  /// Advertises the host's `NvCompositorAnimCaps` bitmask (`0` = CPU fallback).
  [[nodiscard]] NvRuntimeStatus set_compositor_anim_caps(uint32_t caps) noexcept {
    return runtime_.set_compositor_anim_caps(caps);
  }

  /// Broadcasts OS memory pressure (`NV_MEMORY_PRESSURE_*`) to this surface's `MemoryPressureHub`.
  [[nodiscard]] NvRuntimeStatus notify_memory_pressure(
      NvMemoryPressureLevel level, NvMemoryTrimReport* out_report = nullptr) const noexcept {
    return runtime_.notify_memory_pressure(level, out_report);
  }

  /// Installs (or with `{}` removes) the UI-thread wake poster.
  void set_wake_poster(WakePoster poster) {
    (void)runtime_.clear_wake_callback();
    wake_ = std::move(poster);
    if (wake_) (void)runtime_.set_wake_callback(&HostSession::on_wake, this);
  }

  void set_event_sink(EventSink sink) {
    sink_ = sink ? std::make_shared<const EventSink>(std::move(sink)) : nullptr;
  }

  /// Runs an in-process app (`nv_get_interface` linked into the host).
  bool attach(NvGetInterfaceFn get_interface) {
    if (get_interface == nullptr) return false;
    // A successful attach replaces any paired source; a failed one leaves everything running.
    if (runtime_.attach_app_interface(get_interface) != NV_RUNTIME_OK) return false;
    on_source_changed(true, false);
    return true;
  }

  /// Loads and runs an app `cdylib` (the runtime loads a private copy, so a rebuilt file always
  /// runs its new code). A failure leaves the running app untouched.
  bool load_module(std::string_view path, ModuleError* out_error = nullptr, std::string* out_message = nullptr) {
    return load(path, false, out_error, out_message);
  }

  /// Hot-reloads the app `cdylib` at `path` (typically just rebuilt), carrying its `NvDevApi`
  /// state into the new app before it goes live.
  bool reload_module(std::string_view path, ModuleError* out_error = nullptr, std::string* out_message = nullptr) {
    return load(path, true, out_error, out_message);
  }

  /// Attaches this surface to a shared ref-counted `NvModuleHandle` (`AppModule`), forwarding
  /// optional logical `surface_key` and binary initial `props_bytes`.
  bool attach_shared_module(NvModuleHandle module, std::string_view surface_key = {},
                            std::span<const uint8_t> props_bytes = {}, ModuleError* out_error = nullptr,
                            std::string* out_message = nullptr) {
    const ModuleError e = module_error(runtime_.attach_module(module, surface_key, props_bytes));
    if (out_error != nullptr) *out_error = e;
    if (e != ModuleError::None) {
      if (out_message != nullptr) *out_message = runtime_.last_error();
      return false;
    }
    on_source_changed(true, true);
    return true;
  }

  template <class PumpFn>
  bool attach_shared_and_pump(NvModuleHandle module, std::string_view surface_key,
                              std::span<const uint8_t> props_bytes, PumpFn&& pump_fn,
                              ModuleError* out_error = nullptr, std::string* out_message = nullptr) {
    if (!attach_shared_module(module, surface_key, props_bytes, out_error, out_message)) return false;
    (void)pump_fn();
    return true;
  }

  /// Thin-client mode: frames come from a remote `nv dev` server, input goes upstream.
  bool pair(std::string_view uri, std::string_view token, std::string* out_error = nullptr) {
    if (runtime_.pair_connect(uri, token) != NV_RUNTIME_OK) {
      if (out_error != nullptr) *out_error = runtime_.last_error();
      return false;
    }
    on_source_changed(false, false, true);
    return true;
  }

  /// Leaves paired mode, stopping the pairing worker whether it is connected, still connecting,
  /// or reconnecting (no-op when not paired).
  void unpair() {
    if (!paired_) return;
    paired_ = false;
    (void)runtime_.pair_disconnect();
  }

  /// Advances the runtime (renders the app / applies paired frames) and forwards the app's
  /// outbound events; `true` when the scene changed.
  ///
  /// The sink may re-enter the session (dispatch, pump, attach, reload, `set_event_sink`): it
  /// gets an owned copy of the batch that no nested pump reuses, through a copy of the sink
  /// that replacing it cannot destroy mid-call. It may even destroy the session: `pump` (and the
  /// `dispatch` / `set_props` / `apply_hot_patch` that called it) then touches no member again.
  /// Steady state allocates nothing: the batch slabs are reused.
  bool pump(float dt_s = -1.0f) {
    const float stepped = frame_clock_.step(true);
    const float effective_dt = (dt_s >= 0.0f && std::isfinite(dt_s)) ? clamp_dt_s(dt_s) : stepped;
    return pump_at(effective_dt, FrameClock::now_ms());
  }

  /// Deterministic variant of `pump` forwarding explicit `dt_s` (clamped to `[0, 0.1]`) and `now_ms`.
  bool pump_at(float dt_s, uint64_t now_ms) {
    NvTickOutcome outcome{};
    const bool ok = runtime_.tick_ex(clamp_dt_s(dt_s), now_ms, &outcome) == NV_RUNTIME_OK;
    last_tick_outcome_ = ok ? outcome : NvTickOutcome{};
    if (!ok || last_tick_outcome_.demand != NV_TICK_DEMAND_NEXT_FRAME) frame_clock_.reset();
    const bool changed = ok && outcome.changed != 0u;
    NvEventBatch out{};
    if (sink_ && runtime_.drain_emitted_events(&out) == NV_RUNTIME_OK && out.events != nullptr &&
        out.event_count != 0u) {
      std::unique_ptr<OwnedEvents> batch = std::exchange(drained_, nullptr);  // a nested pump gets its own
      if (!batch) batch = std::make_unique<OwnedEvents>();
      batch->assign(out);
      const std::shared_ptr<bool> alive = alive_;
      const std::shared_ptr<const EventSink> sink = sink_;  // survives `set_event_sink` / `~HostSession`
      (*sink)(batch->batch());
      if (!*alive) return changed;  // the sink destroyed the session
      batch->clear();
      if (!drained_) drained_ = std::move(batch);  // keeps the slabs' capacity for the next batch
    }
    return changed;
  }

  /// Embedded-component props (`NvComponentApi::set_props`), then pump.
  bool set_props(std::span<const NvMapEntry> props) {
    bool changed = false;
    if (runtime_.set_props(props.data(), static_cast<uint32_t>(props.size()), &changed) != NV_RUNTIME_OK) {
      return false;
    }
    (void)pump();
    return true;
  }

  /// One `NV_HOT_PATCH` Tier-1 hot patch (`NvDevApi::apply_hot_patch`), then pump.
  bool apply_hot_patch(std::span<const uint8_t> patch) {
    bool changed = false;
    if (runtime_.apply_hot_patch(patch, &changed) != NV_RUNTIME_OK) return false;
    (void)pump();
    return changed;
  }

  /// Dispatches one event batch with disposition (`NV_INPUT_DISPOSITION_*`) and pumps.
  bool dispatch_ex(NvEventBatch batch, uint32_t* out_disposition = nullptr) {
    bool changed = false;
    uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
    if (runtime_.dispatch_events_ex(batch, &changed, &disp, nullptr) != NV_RUNTIME_OK) {
      if (out_disposition != nullptr) *out_disposition = NV_INPUT_DISPOSITION_PASS_THROUGH;
      return false;
    }
    if (out_disposition != nullptr) *out_disposition = disp;
    return pump() || changed;
  }

  /// Dispatches one event batch and pumps; `true` when the scene changed.
  bool dispatch(NvEventBatch batch) { return dispatch_ex(batch, nullptr); }
  bool dispatch_ok(NvEventBatch batch) {
    bool changed = false;
    if (runtime_.dispatch_events(batch, &changed) != NV_RUNTIME_OK) return false;
    (void)pump();
    return true;
  }
  bool dispatch_ok(const NvEvent& ev) { alignas(NV_EVENT_ALIGN) const NvEvent aligned = ev; return dispatch_ok(NvEventBatch{&aligned, nullptr, 1u, 0u}); }
  bool dispatch(const OwnedEvents& batch) { return dispatch(batch.batch()); }
  bool dispatch(const NvEvent& ev) { alignas(NV_EVENT_ALIGN) const NvEvent aligned = ev; return dispatch(NvEventBatch{&aligned, nullptr, 1u, 0u}); }
  /// Dispatches one keyboard event (`KeyDown` / `KeyUp`) returning scene-changed and optional
  /// runtime disposition (`NV_INPUT_DISPOSITION_*`); zero-alloc for `key <= 16 B`.
  bool dispatch_key_ex(uint32_t node, NvInteractionEvent kind, std::string_view key, std::string_view code = {},
                       uint32_t flags = 0u, uint32_t key_code = 0u, uint32_t* out_disposition = nullptr) {
    if (key.size() <= NV_EVENT_INLINE_KEY_CAP && code.size() <= std::numeric_limits<uint32_t>::max()) {
      alignas(NV_EVENT_ALIGN) NvEvent ev = events_.base(NV_TABLE_INTERACTION, node, static_cast<uint32_t>(kind));
      ev.payload[0] = key_code;
      (void)pack_inline_key(ev.payload, key);
      const auto clen = static_cast<uint32_t>(code.size());
      ev.flags = (flags & ~kEventInternalFramingMask) | NV_EVENT_FLAG_INLINE_KEY_UTF8 | (clen != 0u ? NV_EVENT_FLAG_UTF8_BYTES : 0u);
      ev.bytes = RawEventBytes{0u, clen};
      return dispatch_ex(NvEventBatch{&ev, clen != 0u ? reinterpret_cast<const uint8_t*>(code.data()) : nullptr, 1u, clen}, out_disposition);
    }
    OwnedEvents tmp;
    if (!tmp.push_key(events_.surface_id, node, EventFactory::now_us(), kind, key, code, flags, key_code)) {
      if (out_disposition != nullptr) *out_disposition = NV_INPUT_DISPOSITION_PASS_THROUGH;
      return false;
    }
    return dispatch_ex(tmp.batch(), out_disposition);
  }
  bool dispatch_key(uint32_t node, NvInteractionEvent kind, std::string_view key, std::string_view code = {},
                    uint32_t flags = 0u, uint32_t key_code = 0u) { return dispatch_key_ex(node, kind, key, code, flags, key_code, nullptr); }
  bool dispatch_paste_ex(uint32_t node, std::optional<std::string_view> text, std::optional<std::string_view> html = std::nullopt,
                         std::span<const PasteFileSpan> files = {}, bool truncated = false, uint32_t flags = 0u, uint32_t* out_disposition = nullptr) {
    raw_.clear();
    if (!raw_.push_paste(events_.surface_id, node, EventFactory::now_us(), text, html, files, truncated, flags)) {
      if (out_disposition != nullptr) *out_disposition = NV_INPUT_DISPOSITION_PASS_THROUGH;
      return false;
    }
    return dispatch_ex(raw_.batch(), out_disposition);
  }
  bool dispatch_custom(uint32_t node, std::string_view name, std::span<const uint8_t> data = {}, uint32_t flags = 0u) {
    OwnedEvents tmp;
    return tmp.push_custom(events_.surface_id, node, EventFactory::now_us(), name, data, flags) && dispatch(tmp);
  }

  /// Dispatches one arbitrary table event zero-alloc and pumps; `true` when the scene changed.
  bool dispatch_table_event(uint64_t table, uint32_t node, uint32_t event_id, uint32_t flags = 0u,
                            std::array<uint32_t, 6> words = {}, std::span<const uint8_t> data = {}) {
    return dispatch_table_event_impl(table, node, event_id, flags, 0u, words, data, false);
  }
  /// Dispatches one arbitrary table event zero-alloc and pumps; `true` when delivered (`NV_RUNTIME_OK`).
  bool dispatch_table_event_ok(uint64_t table, uint32_t node, uint32_t event_id, uint32_t flags = 0u,
                               std::array<uint32_t, 6> words = {}, std::span<const uint8_t> data = {}) {
    return dispatch_table_event_impl(table, node, event_id, flags, 0u, words, data, true);
  }
  /// Dispatches one arbitrary table event carrying validated UTF-8 `text` zero-alloc and pumps.
  bool dispatch_table_event_text(uint64_t table, uint32_t node, uint32_t event_id, std::string_view text,
                                 uint32_t flags = 0u, std::array<uint32_t, 6> words = {}) {
    if (text.size() > std::numeric_limits<uint32_t>::max() ||
        (!text.empty() && nv_utf8_valid(reinterpret_cast<const uint8_t*>(text.data()), text.size()) == 0)) return false;
    return dispatch_table_event_impl(table, node, event_id, flags, NV_EVENT_FLAG_UTF8_BYTES, words,
                                     std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(text.data()), text.size()), false);
  }
  bool dispatch_table_event_impl(uint64_t table, uint32_t node, uint32_t event_id, uint32_t flags,
                                 uint32_t internal_flags, std::array<uint32_t, 6> words,
                                 std::span<const uint8_t> data, bool want_ok) {
    if (data.size() > std::numeric_limits<uint32_t>::max()) return false;
    alignas(NV_EVENT_ALIGN) NvEvent ev =
        events_.base(table, node, event_id, (flags & ~kEventInternalFramingMask) | internal_flags);
    for (size_t i = 0u; i < 6u; ++i) ev.payload[i] = words[i];
    const auto len = static_cast<uint32_t>(data.size());
    ev.bytes = RawEventBytes{0u, len};
    const NvEventBatch batch{&ev, len != 0u ? data.data() : nullptr, 1u, len};
    return want_ok ? dispatch_ok(batch) : dispatch(batch);
  }

  /// Dispatches one untargeted OS pointer sample (`push_pointer_raw`) to the core pointer stage,
  /// which runs the top-layer press, hit testing, W3C capture, `:hover` / `:active`, `Press` and
  /// the gesture arena (tap vs touch scroll drag vs long press), and pumps. Returns the
  /// `NV_POINTER_OUTCOME_*` bits (`0` on failure): `CLAIMED | CONSUMED` means the scene keeps the
  /// stream (stop native interception). Allocation-free once warm.
  uint32_t dispatch_pointer_raw(NvInteractionEvent kind, float x, float y, uint32_t pointer_id, uint8_t pointer_type,
                                uint8_t button = 0u, uint16_t buttons = 0u, const NvPointerExt* ext = nullptr,
                                uint64_t timestamp_us = 0u) {
    raw_.clear();
    const uint32_t flags = (static_cast<uint32_t>(button & 7u) << NV_EVENT_FLAG_BUTTON_SHIFT) & NV_EVENT_FLAG_BUTTON_MASK;
    const uint64_t ts = timestamp_us != 0u ? timestamp_us : EventFactory::now_us();
    if (!raw_.push_pointer_raw(events_.surface_id, ts, kind, x, y, pointer_id, flags, buttons, pointer_type, ext)) return 0u;
    return dispatch_raw_batch();
  }

  /// One sample of the pointer that opened a menu, and still holds it (`push_pointer_scrub`), as above.
  uint32_t dispatch_pointer_scrub(NvInteractionEvent kind, float x, float y, uint32_t pointer_id, uint8_t pointer_type,
                                  uint32_t node) {
    raw_.clear();
    const uint64_t ts = EventFactory::now_us();
    if (!raw_.push_pointer_scrub(events_.surface_id, ts, kind, x, y, pointer_id, pointer_type, node)) return 0u;
    return dispatch_raw_batch();
  }

  /// Dispatches one untargeted OS trackpad pinch sample (`push_trackpad_raw`, `scale` multiplier `> 0`) to the
  /// core trackpad stage (hit test at `(x, y)`, the installed gesture engine, targeted `Magnify`) and pumps.
  /// Returns `NV_POINTER_OUTCOME_*` (`0` on failure). Allocation-free once warm.
  uint32_t dispatch_magnify_raw(float x, float y, float scale, NvTrackpadPhase phase, uint32_t flags = 0u,
                                uint64_t timestamp_us = 0u) {
    return dispatch_trackpad_raw(NV_INTERACTION_EVENT_MAGNIFY, x, y, scale, phase, flags, timestamp_us);
  }

  /// [`dispatch_magnify_raw`] for a two-finger rotation sample (`rad`: clockwise radians).
  uint32_t dispatch_rotate_raw(float x, float y, float rad, NvTrackpadPhase phase, uint32_t flags = 0u,
                               uint64_t timestamp_us = 0u) {
    return dispatch_trackpad_raw(NV_INTERACTION_EVENT_ROTATE, x, y, rad, phase, flags, timestamp_us);
  }

  /// Dispatches one wheel delta starting at `node` through the core scroll chain and pumps; returns
  /// `NV_POINTER_OUTCOME_*` (`CONSUMED` when any container consumed it). Allocation-free once warm.
  uint32_t dispatch_wheel(uint32_t node, float dx, float dy, uint32_t flags = 0u, uint64_t timestamp_us = 0u) {
    raw_.clear();
    const uint64_t ts = timestamp_us != 0u ? timestamp_us : EventFactory::now_us();
    if (!raw_.push_wheel(events_.surface_id, node, ts, dx, dy, flags)) return 0u;
    return dispatch_raw_batch();
  }

  /// Primary pointer DOWN against the top layer (`top_layer_press`): dispatches every
  /// light-dismissed overlay's `close` as one batch and pumps. The caller resyncs after a
  /// `LightDismiss` and swallows the press on `modal_barrier`. Allocation-free once warm.
  PressResult press_top_layer(float x, float y, uint32_t hit) {
    const PressResult r = top_layer_press(runtime_, x, y, hit, closes_, events_.surface_id, EventFactory::now_us());
    if (!closes_.empty()) (void)dispatch(closes_);
    return r;
  }

  /// The app's `NvDevApi::snapshot_state` bytes (empty when unsupported).
  [[nodiscard]] std::vector<uint8_t> snapshot_state() {
    std::span<const uint8_t> state;
    if (runtime_.snapshot_state(&state) != NV_RUNTIME_OK) return {};
    return std::vector<uint8_t>(state.begin(), state.end());
  }

  /// Persists the app state to `path` tagged with the host's `schema_version` (runtime
  /// `save_state_file`); `false` (reason in `last_error`) when the app has no state or the write
  /// failed.
  bool save_state(std::string_view path, uint32_t schema_version) {
    return runtime_.save_state_file(path, schema_version) == NV_RUNTIME_OK;
  }

  /// Restores state saved by `save_state` into the running app; `false` when there is no usable
  /// file (missing, corrupt -> quarantined, other schema) or the app takes no state.
  bool restore_state_file(std::string_view path, uint32_t schema_version) {
    return runtime_.restore_state_file(path, schema_version) == NV_RUNTIME_OK;
  }

  /// Deletes the state file at `path` (cold start, e.g. `--reset-state`).
  bool clear_state_file(std::string_view path) { return runtime_.clear_state_file(path) == NV_RUNTIME_OK; }

  /// Measures the surface under `constraints` and `NV_MEASURE_FLAG_*` bits.
  [[nodiscard]] NvRuntimeStatus measure_surface(const NvSizeConstraints& constraints, uint32_t flags,
                                                 NvSurfaceMeasure* out_measure) noexcept {
    return runtime_.measure_surface(constraints, flags, out_measure);
  }

  /// Registers or clears (`nullptr`) the intrinsic-size invalidation callback.
  [[nodiscard]] NvRuntimeStatus set_intrinsic_size_invalidated_callback(NvRuntimeIntrinsicSizeInvalidatedFn cb, void* ctx) noexcept {
    return runtime_.set_intrinsic_size_invalidated_callback(cb, ctx);
  }
  bool save_frame0_file(std::string_view path, uint64_t app_build_id, uint64_t env_hash) { return runtime_.save_frame0_file(path, app_build_id, env_hash) == NV_RUNTIME_OK; }
  bool boot_frame0_file(std::string_view path, uint64_t app_build_id, uint64_t env_hash) { return runtime_.boot_frame0_file(path, app_build_id, env_hash) == NV_RUNTIME_OK; }
  bool boot_frame0_bytes(std::span<const uint8_t> envelope, uint64_t app_build_id, uint64_t env_hash) { return runtime_.boot_frame0_bytes(envelope, app_build_id, env_hash) == NV_RUNTIME_OK; }
  [[nodiscard]] NvRuntimeStatus set_host_callbacks(const NvHostCallbacks* callbacks) noexcept { return runtime_.set_host_callbacks(callbacks); }

  /// Completes an asynchronous `Pending` host request from ANY thread.
  [[nodiscard]] NvRuntimeStatus complete_host_request(uint64_t request_id, int32_t status,
                                                       std::span<const uint8_t> payload = {}) const noexcept {
    return runtime_.complete_host_request(request_id, status, payload);
  }

  /// Enqueues an unsolicited host push event from ANY thread.
  [[nodiscard]] NvRuntimeStatus push_host_event(uint32_t service_id, uint32_t event_id,
                                                 std::span<const uint8_t> payload = {}) const noexcept {
    return runtime_.push_host_event(service_id, event_id, payload);
  }

  /// Enqueues an inbound host channel message from ANY thread.
  [[nodiscard]] NvRuntimeStatus publish_host_channel(uint32_t channel_id, uint32_t flags = 0u,
                                                      std::span<const uint8_t> payload = {}) const noexcept {
    return runtime_.publish_host_channel(channel_id, flags, payload);
  }

  /// Registers a `NvMod<Name>HostOps` table in the non-reloaded direct host registry.
  [[nodiscard]] int32_t register_host_ops(NvInterfaceId interface_id, uint64_t schema_hash,
                                          const void* ops, size_t ops_size) const noexcept {
    return runtime_.register_host_ops(interface_id, schema_hash, ops, ops_size);
  }

  /// Unregisters a previously registered `NvMod<Name>HostOps` table.
  [[nodiscard]] bool unregister_host_ops(NvInterfaceId interface_id, uint64_t schema_hash,
                                         const void* ops) const noexcept {
    return runtime_.unregister_host_ops(interface_id, schema_hash, ops);
  }

  /// Non-reloaded direct-FFI push-event sink for generated `HostRegistration::push*` helpers.
  [[nodiscard]] NvDirectEventSink direct_event_sink() const noexcept { return runtime_.direct_event_sink(); }

  /// Active attached app's `(surface_id, reload_gen)` token (`{0, 0}` if detached).
  [[nodiscard]] NvSurfaceToken direct_surface_token() const noexcept {
    NvSurfaceToken tok{0u, 0u};
    (void)runtime_.direct_surface_token(&tok);
    return tok;
  }

 private:
  /// Dispatches the raw samples in `raw_` and pumps; `NV_POINTER_OUTCOME_*` (`0` on failure).
  uint32_t dispatch_raw_batch() {
    uint32_t outcome = 0u;
    if (runtime_.dispatch_events_ex(raw_.batch(), nullptr, nullptr, &outcome) != NV_RUNTIME_OK) return 0u;
    (void)pump();
    return outcome;
  }
  uint32_t dispatch_trackpad_raw(NvInteractionEvent kind, float x, float y, float delta, NvTrackpadPhase phase,
                                 uint32_t flags, uint64_t timestamp_us) {
    raw_.clear();
    const uint64_t ts = timestamp_us != 0u ? timestamp_us : EventFactory::now_us();
    if (!raw_.push_trackpad_raw(events_.surface_id, ts, kind, x, y, delta, static_cast<uint32_t>(phase), flags)) return 0u;
    return dispatch_raw_batch();
  }
  HostSession(RuntimeSession rt, uint32_t surface_id) : runtime_(std::move(rt)) { events_.surface_id = surface_id; }

  bool load(std::string_view path, bool carry_state, ModuleError* out_error, std::string* out_message) {
    const ModuleError e = module_error(runtime_.load_app_module(path, carry_state));
    if (out_error != nullptr) *out_error = e;
    if (e != ModuleError::None) {
      if (out_message != nullptr) *out_message = runtime_.last_error();
      return false;
    }
    on_source_changed(true, true);
    return true;
  }

  /// Any successful source switch replaces the previous source, pairing included.
  void on_source_changed(bool attached, bool module, bool paired = false) noexcept {
    attached_ = attached;
    module_ = module;
    paired_ = paired;
  }

  static void on_wake(void* ctx) {
    auto* self = static_cast<HostSession*>(ctx);
    if (self->wake_) self->wake_();
  }

  RuntimeSession runtime_;  // owns the app and its staged module
  DefaultTransportGuard default_transport_{runtime_};
  WakePoster wake_;
  std::shared_ptr<const EventSink> sink_;
  std::unique_ptr<OwnedEvents> drained_;
  OwnedEvents closes_;  // `press_top_layer`'s reused light-dismiss batch
  OwnedEvents raw_;     // `dispatch_pointer_raw`'s reused sample batch
  EventFactory events_;
  FrameClock frame_clock_;
  NvTickOutcome last_tick_outcome_{};
  /// `false` once the destructor ran; `pump` holds a copy across its sink call.
  std::shared_ptr<bool> alive_ = std::make_shared<bool>(true);
  bool attached_ = false;
  bool module_ = false;
  bool paired_ = false;  // a pairing worker runs (connected, connecting, or reconnecting)
};

}  // namespace nv::host
