// NV host runtime: validated C++20 RAII wrappers over `NvRuntimeApi` and `NvSceneView`.
//
// `SceneReader` (`scene_reader.hpp`) validates a borrowed scene once on `open()`.
// `RuntimeSceneGuard` pairs `scene_acquire` with automatic `scene_release` (and releases immediately
// if validation ever fails so reader locks can never leak).
// `RuntimeSession` wraps the `NvRuntimeApi` vtable with RAII `destroy` and move-only ownership.
// Borrowed outputs keep their C lifetimes: `RuntimeSceneGuard::resource` bytes live until the
// guard releases; `drain_emitted_events` / `snapshot_state` spans until the next session call.
// App `cdylib` loading and app-state files are the runtime's (`load_app_module`, `*_state_file`):
// hosts never `dlopen` apps or encode state files themselves.
#pragma once

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <mutex>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <utility>

#include "../generated/nv_runtime_abi.generated.h"
#include "../generated/nv_tables.generated.h"
#include "detail/runtime_scene_guard.hpp"
#include "scene_reader.hpp"
#include "table_reader.hpp"
#include "utf8.h"
#include "xxh64.hpp"

namespace nv::host {

/// Move-only RAII host session over a live `NvRuntimeHandle` and validated `NvRuntimeApi`.
class RuntimeSession {
 public:
  [[nodiscard]] static constexpr NvRuntimeConfig default_config(
      uint32_t surface_id = 1u, float width = 800.0f, float height = 600.0f,
      float scale_factor = 1.0f) noexcept {
    return NvRuntimeConfig{surface_id, width, height, scale_factor, 0u, 0u};
  }

  /// Verifies ABI version, struct size, schema hash, and every vtable slot before calling `create`.
  [[nodiscard]] static bool validate_api(const NvRuntimeApi* api) noexcept {
    return nv_runtime_api_slots_complete(api) != 0 && api->abi_version == NV_RUNTIME_ABI_VERSION &&
           api->struct_size == sizeof(NvRuntimeApi) && api->schema_hash == NV_RUNTIME_SCHEMA_HASH;
  }

  [[nodiscard]] static std::optional<RuntimeSession> create(
      const NvRuntimeApi* api,
      const NvRuntimeConfig& cfg = default_config()) noexcept {
    if (!validate_api(api)) return std::nullopt;
    NvRuntimeHandle handle = api->create(&cfg);
    if (handle == nullptr) return std::nullopt;
    return RuntimeSession(api, handle);
  }

  RuntimeSession() noexcept = default;
  RuntimeSession(const RuntimeSession&) = delete;
  RuntimeSession& operator=(const RuntimeSession&) = delete;

  RuntimeSession(RuntimeSession&& other) noexcept
      : api_(std::exchange(other.api_, nullptr)),
        handle_(std::exchange(other.handle_, nullptr)) {
    std::lock_guard<std::mutex> lock(other.validation_cache_mu_);
    validation_cache_ = std::exchange(other.validation_cache_, SceneValidationCache{});
  }

  RuntimeSession& operator=(RuntimeSession&& other) noexcept {
    if (this != &other) {
      reset();
      api_ = std::exchange(other.api_, nullptr);
      handle_ = std::exchange(other.handle_, nullptr);
      std::scoped_lock lock(validation_cache_mu_, other.validation_cache_mu_);
      validation_cache_ = std::exchange(other.validation_cache_, SceneValidationCache{});
    }
    return *this;
  }

  ~RuntimeSession() noexcept { reset(); }

  void reset() noexcept {
    {
      std::lock_guard<std::mutex> lock(validation_cache_mu_);
      validation_cache_.reset();
    }
    if (api_ != nullptr && handle_ != nullptr) {
      api_->destroy(handle_);
      api_ = nullptr;
      handle_ = nullptr;
    }
  }

  [[nodiscard]] bool valid() const noexcept { return api_ != nullptr && handle_ != nullptr; }
  [[nodiscard]] NvRuntimeHandle handle() const noexcept { return handle_; }
  [[nodiscard]] const NvRuntimeApi* api() const noexcept { return api_; }

  [[nodiscard]] NvRuntimeStatus set_wake_callback(NvRuntimeWakeFn cb, void* ctx) noexcept {
    return valid() ? static_cast<NvRuntimeStatus>(api_->set_wake_callback(handle_, cb, ctx)) : NV_RUNTIME_INVALID_ARG;
  }
  [[nodiscard]] NvRuntimeStatus clear_wake_callback() noexcept { return set_wake_callback(nullptr, nullptr); }
  [[nodiscard]] NvRuntimeStatus set_viewport(float width, float height, float scale_factor) noexcept {
    return valid() ? static_cast<NvRuntimeStatus>(api_->set_viewport(handle_, width, height, scale_factor))
                   : NV_RUNTIME_INVALID_ARG;
  }
  [[nodiscard]] NvRuntimeStatus attach_app_interface(NvGetInterfaceFn get_iface) noexcept {
    return valid() ? static_cast<NvRuntimeStatus>(api_->attach_app_interface(handle_, get_iface))
                   : NV_RUNTIME_INVALID_ARG;
  }
  [[nodiscard]] NvRuntimeStatus detach_app() noexcept { return attach_app_interface(nullptr); }

  /// Loads and attaches the app `cdylib` at `utf8_path` from a private staged copy, so a rebuilt
  /// file always runs its new code; `carry_state` moves the running app's state into the new app
  /// before it goes live. `IO`: cannot open, `NOT_FOUND`: no `nv_get_interface`, `UNSUPPORTED`:
  /// no complete `NV_IFACE_SURFACE`. A failure leaves the running app untouched.
  [[nodiscard]] NvRuntimeStatus load_app_module(std::string_view utf8_path, bool carry_state = false) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(
        api_->load_app_module(handle_, str_slice(utf8_path), carry_state ? 1u : 0u));
  }

  /// Validates `symbol_name` (`""` -> `nv_get_interface`, else `nv_get_interface` or
  /// `nv_get_interface_[A-Za-z0-9_]+`), loads it from a staged copy of `utf8_path` (or the
  /// current process image when `utf8_path` is empty), and attaches atomically.
  [[nodiscard]] NvRuntimeStatus load_app_module_symbol(std::string_view utf8_path,
                                                        std::string_view symbol_name,
                                                        bool carry_state = false) noexcept {
    if (!valid() || api_->load_app_module_symbol == nullptr) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(api_->load_app_module_symbol(
        handle_, str_slice(utf8_path), str_slice(symbol_name), carry_state ? 1u : 0u));
  }

  /// Attaches this surface to a shared ref-counted `NvModuleHandle` loaded once via `AppModule`.
  [[nodiscard]] NvRuntimeStatus attach_module(NvModuleHandle module, std::string_view surface_key = {},
                                               std::span<const uint8_t> props_bytes = {}) noexcept {
    if (!valid() || module == nullptr || api_->attach_module == nullptr) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(
        api_->attach_module(handle_, module, str_slice(surface_key), buffer_slice(props_bytes)));
  }

  /// Installs a native multi-run paragraph measurer (and optional glyph hit-tester; `ctx` must
  /// outlive it); the next `tick` relayouts.
  [[nodiscard]] NvRuntimeStatus set_paragraph_measurer(NvRuntimeMeasureParagraphFn measure,
                                                        NvRuntimeHitTestParagraphFn hit_test_fn,
                                                        void* ctx) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(api_->set_paragraph_measurer(handle_, measure, hit_test_fn, ctx));
  }

  /// Installs (NULL clears) an optional native inline placeholder layout callback alongside
  /// `set_paragraph_measurer` so embedded widget boxes match native U+FFFC placeholder boxes.
  [[nodiscard]] NvRuntimeStatus set_paragraph_placeholder_measurer(
      NvRuntimeLayoutParagraphPlaceholdersFn layout_placeholders, void* ctx) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    if (api_->set_paragraph_placeholder_measurer == nullptr) return NV_RUNTIME_UNSUPPORTED;
    return static_cast<NvRuntimeStatus>(
        api_->set_paragraph_placeholder_measurer(handle_, layout_placeholders, ctx));
  }

  /// Restores the built-in heuristic paragraph measurer (and clears any placeholder callback
  /// inside `rt_set_paragraph_measurer`, triggering a single invalidation).
  [[nodiscard]] NvRuntimeStatus clear_paragraph_measurer() noexcept {
    return set_paragraph_measurer(nullptr, nullptr, nullptr);
  }

  /// Forwards `count` embedding-host props (`NV_RUNTIME_UNSUPPORTED` without
  /// `NV_IFACE_COMPONENT`). Pointer + count: `NvMapEntry` is complete only where the caller
  /// includes `nv_abi.generated.h`.
  [[nodiscard]] NvRuntimeStatus set_props(const NvMapEntry* entries, uint32_t count,
                                           bool* out_changed = nullptr) noexcept {
    if (!valid() || (entries == nullptr && count != 0u)) return NV_RUNTIME_INVALID_ARG;
    uint32_t changed = 0u;
    const auto st = static_cast<NvRuntimeStatus>(
        api_->set_props(handle_, count == 0u ? nullptr : entries, count, &changed));
    if (out_changed != nullptr) *out_changed = (changed != 0u);
    return st;
  }

  /// Drains app-emitted events into `out` (`events` NULL when empty; borrowed until the next
  /// session call).
  [[nodiscard]] NvRuntimeStatus drain_emitted_events(NvEventBatch* out) noexcept {
    if (!valid() || out == nullptr) return NV_RUNTIME_INVALID_ARG;
    NvEventBatch batch{nullptr, nullptr, 0u, 0u};
    const auto st = static_cast<NvRuntimeStatus>(api_->drain_emitted_events(handle_, &batch));
    *out = st == NV_RUNTIME_OK && batch.event_count > 0u ? batch : NvEventBatch{nullptr, nullptr, 0u, 0u};
    return st;
  }

  /// App state snapshot into `out` (borrowed until the next session call).
  [[nodiscard]] NvRuntimeStatus snapshot_state(std::span<const uint8_t>* out) noexcept {
    if (!valid() || out == nullptr) return NV_RUNTIME_INVALID_ARG;
    NvBufferSlice state{nullptr, 0u};
    const auto st = static_cast<NvRuntimeStatus>(api_->snapshot_state(handle_, &state));
    *out = st == NV_RUNTIME_OK ? buffer_span(state) : std::span<const uint8_t>();
    return st;
  }

  /// Restores a snapshot; the runtime wakes the host to re-render.
  [[nodiscard]] NvRuntimeStatus restore_state(std::span<const uint8_t> state) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(api_->restore_state(handle_, buffer_slice(state)));
  }

  /// Writes the app state as a crash-atomic, checksummed runtime `StateFile` tagged
  /// `schema_version` (`NOT_FOUND` when the app has no state).
  [[nodiscard]] NvRuntimeStatus save_state_file(std::string_view utf8_path, uint32_t schema_version) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(api_->save_state_file(handle_, str_slice(utf8_path), schema_version));
  }

  /// Restores a `save_state_file` file (`NOT_FOUND` when missing, quarantined as corrupt, or
  /// rotated as an older schema; `IO` for a newer schema).
  [[nodiscard]] NvRuntimeStatus restore_state_file(std::string_view utf8_path, uint32_t schema_version) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(
        api_->restore_state_file(handle_, str_slice(utf8_path), schema_version));
  }

  /// Deletes a state file (cold start; `OK` when already absent).
  [[nodiscard]] NvRuntimeStatus clear_state_file(std::string_view utf8_path) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(api_->clear_state_file(handle_, str_slice(utf8_path)));
  }

  /// Validates and forwards one `NV_HOT_PATCH` hot patch (`NV_RUNTIME_UNSUPPORTED` without `NV_IFACE_DEV`).
  [[nodiscard]] NvRuntimeStatus apply_hot_patch(std::span<const uint8_t> patch,
                                                 bool* out_changed = nullptr) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    uint32_t changed = 0u;
    const auto st = static_cast<NvRuntimeStatus>(
        api_->apply_hot_patch(handle_, buffer_slice(patch), &changed));
    if (out_changed != nullptr) *out_changed = (changed != 0u);
    return st;
  }

  [[nodiscard]] NvRuntimeStatus submit_nv02(std::span<const uint8_t> bytes) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(api_->submit_nv02(handle_, buffer_slice(bytes)));
  }

  [[nodiscard]] NvRuntimeStatus tick(float dt_s, bool* out_changed = nullptr) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    uint32_t changed = 0u;
    const auto st = static_cast<NvRuntimeStatus>(api_->tick(handle_, dt_s, &changed));
    if (out_changed != nullptr) *out_changed = (changed != 0u);
    return st;
  }

  /// Advances one frame at monotonic `now_ms`, writing `NvTickOutcome` (nullable).
  [[nodiscard]] NvRuntimeStatus tick_ex(float dt_s, uint64_t now_ms,
                                        NvTickOutcome* out_outcome = nullptr) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(api_->tick_ex(handle_, dt_s, now_ms, out_outcome));
  }

  [[nodiscard]] NvRuntimeStatus dispatch_events(NvEventBatch batch,
                                                 bool* out_changed = nullptr) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    uint32_t changed = 0u;
    const auto st = static_cast<NvRuntimeStatus>(api_->dispatch_events(handle_, batch, &changed));
    if (out_changed != nullptr) *out_changed = (changed != 0u);
    return st;
  }

  /// Dispatches `batch` through runtime interceptors, attached app, and default actions, writing
  /// `out_changed`, the aggregate `NV_INPUT_DISPOSITION_*` to `out_disposition` and the raw-pointer
  /// `NV_POINTER_OUTCOME_*` bits to `out_pointer_outcome` (all nullable).
  [[nodiscard]] NvRuntimeStatus dispatch_events_ex(NvEventBatch batch,
                                                    bool* out_changed = nullptr,
                                                    uint32_t* out_disposition = nullptr,
                                                    uint32_t* out_pointer_outcome = nullptr) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    uint32_t changed = 0u;
    uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
    const auto st = static_cast<NvRuntimeStatus>(
        api_->dispatch_events_ex(handle_, batch, &changed, &disp));
    if (out_changed != nullptr) *out_changed = (changed != 0u);
    if (out_disposition != nullptr) *out_disposition = disp & NV_INPUT_DISPOSITION_MASK;
    if (out_pointer_outcome != nullptr) *out_pointer_outcome = disp & ~NV_INPUT_DISPOSITION_MASK;
    return st;
  }

  [[nodiscard]] NvRuntimeStatus hit_test(float x, float y, uint32_t* out_node_id) const noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(api_->hit_test(handle_, x, y, out_node_id));
  }

  /// The deepest painted node at `(x, y)`: the press hit of the top-layer policy.
  [[nodiscard]] NvRuntimeStatus hit_test_painted(float x, float y, uint32_t* out_node_id) const noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(api_->hit_test_painted(handle_, x, y, out_node_id));
  }

  [[nodiscard]] NvRuntimeStatus scroll_by(uint32_t node_id, float dx, float dy,
                                           float* out_x = nullptr,
                                           float* out_y = nullptr) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(api_->scroll_by(handle_, node_id, dx, dy, out_x, out_y));
  }

  /// Computes the next focus target in `direction` (`NV_FOCUS_DIR_*`) from `current_focused`
  /// (`0` when unfocused) under the surface's installed `FocusTraversalPolicy`.
  [[nodiscard]] NvRuntimeStatus focus_traverse(uint32_t current_focused, uint8_t direction,
                                                uint32_t flags, uint32_t* out_target,
                                                uint32_t* out_flags = nullptr) noexcept {
    if (!valid() || out_target == nullptr) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(
        api_->focus_traverse(handle_, current_focused, direction, flags, out_target, out_flags));
  }

  /// A native scroller has brought `node_id` to `(x, y)`; `out_x` / `out_y` receive where the runtime has it now, which is as
  /// far as its content goes.
  [[nodiscard]] NvRuntimeStatus scroll_to(uint32_t node_id, float x, float y, float* out_x = nullptr,
                                           float* out_y = nullptr) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(api_->scroll_to(handle_, node_id, x, y, out_x, out_y));
  }

  [[nodiscard]] std::optional<RuntimeSceneGuard> acquire_scene(
      NvRuntimeStatus* out_status = nullptr,
      SceneError* out_scene_error = nullptr) const noexcept {
    if (!valid()) {
      if (out_status != nullptr) *out_status = NV_RUNTIME_INVALID_ARG;
      if (out_scene_error != nullptr) *out_scene_error = SceneError::NullView;
      return std::nullopt;
    }
    NvSceneView raw{};
    const auto st = static_cast<NvRuntimeStatus>(api_->scene_acquire(handle_, &raw));
    if (out_status != nullptr) *out_status = st;
    if (st != NV_RUNTIME_OK) {
      if (out_scene_error != nullptr) *out_scene_error = SceneError::NullView;
      return std::nullopt;
    }
    SceneValidationCache local_cache{};
    {
      std::lock_guard<std::mutex> lock(validation_cache_mu_);
      local_cache = validation_cache_;
    }
    SceneError serr = SceneError::None;
    std::optional<SceneReader> reader =
        SceneReader::open(&raw, Key64{NV_RUNTIME_SCHEMA_HASH}, &serr, &local_cache);
    {
      std::lock_guard<std::mutex> lock(validation_cache_mu_);
      if (reader.has_value()) {
        validation_cache_ = local_cache;
      } else {
        validation_cache_.reset();
      }
    }
    if (out_scene_error != nullptr) *out_scene_error = serr;
    if (!reader.has_value()) {
      (void)api_->scene_release(handle_);
      return std::nullopt;
    }
    reader->set_runtime_resources(api_, handle_);
    return RuntimeSceneGuard(api_, handle_, raw, *reader);
  }

  /// Snapshot of the last validation cache state used by `acquire_scene`.
  [[nodiscard]] SceneValidationCache validation_cache() const noexcept {
    std::lock_guard<std::mutex> lock(validation_cache_mu_);
    return validation_cache_;
  }

  [[nodiscard]] NvRuntimeStatus metrics(NvRuntimeMetrics* out_metrics) const noexcept {
    return valid() ? static_cast<NvRuntimeStatus>(api_->get_metrics(handle_, out_metrics)) : NV_RUNTIME_INVALID_ARG;
  }
  [[nodiscard]] NvRuntimeStatus notify_memory_pressure(
      NvMemoryPressureLevel level, NvMemoryTrimReport* out_report = nullptr) const noexcept {
    return valid() ? static_cast<NvRuntimeStatus>(
                         api_->notify_memory_pressure(handle_, static_cast<uint8_t>(level), out_report))
                   : NV_RUNTIME_INVALID_ARG;
  }

  /// Owner thread; live OS gesture settings (`0` keeps default; `nullptr` resets all).
  [[nodiscard]] NvRuntimeStatus set_gesture_settings(const NvGestureSettings* settings) noexcept {
    return valid() ? static_cast<NvRuntimeStatus>(api_->set_gesture_settings(handle_, settings))
                   : NV_RUNTIME_INVALID_ARG;
  }

  /// Owner thread; forwards live OS `prefers-reduced-motion` (`true` = reduce).
  [[nodiscard]] NvRuntimeStatus set_reduced_motion(bool reduced) noexcept {
    return valid() ? static_cast<NvRuntimeStatus>(api_->set_reduced_motion(handle_, reduced ? 1u : 0u))
                   : NV_RUNTIME_INVALID_ARG;
  }

  /// Owner thread; forwards live OS dynamic text scale (`NV_EVENT_WINDOW_TEXT_SCALE`, clamped to `[0.5, 3.5]`).
  [[nodiscard]] NvRuntimeStatus set_text_scale(float scale) noexcept {
    if (!valid() || !(scale > 0.0f) || !(scale < 1e9f)) return NV_RUNTIME_INVALID_ARG;
    const float clamped = scale < 0.5f ? 0.5f : (scale > 3.5f ? 3.5f : scale);
    uint32_t bits = 0u;
    std::memcpy(&bits, &clamped, sizeof(bits));
    const uint8_t le[4] = {
        static_cast<uint8_t>(bits & 0xFFu),
        static_cast<uint8_t>((bits >> 8u) & 0xFFu),
        static_cast<uint8_t>((bits >> 16u) & 0xFFu),
        static_cast<uint8_t>((bits >> 24u) & 0xFFu),
    };
    return push_host_event(NV_SERVICE_WINDOW, NV_EVENT_WINDOW_TEXT_SCALE, le);
  }

  /// Owner thread; registers a C-ABI `FrameTickHook` plugin vtable (ownership of `ctx` transfers).
  [[nodiscard]] NvRuntimeStatus add_tick_hook(const NvTickHookVtable* hook, void* ctx,
                                              uint64_t* out_hook_id = nullptr) noexcept {
    return valid() ? static_cast<NvRuntimeStatus>(api_->add_tick_hook(handle_, hook, ctx, out_hook_id))
                   : NV_RUNTIME_INVALID_ARG;
  }

  /// Owner thread; removes and destroys a previously registered tick hook by id.
  [[nodiscard]] NvRuntimeStatus remove_tick_hook(uint64_t hook_id) noexcept {
    return valid() ? static_cast<NvRuntimeStatus>(api_->remove_tick_hook(handle_, hook_id))
                   : NV_RUNTIME_INVALID_ARG;
  }

  /// Owner thread; installs (or clears with `nullptr`) a host-provided intrinsic leaf-measurement
  /// callback for nodes carrying `table_key`; `ctx` must outlive the registration.
  [[nodiscard]] NvRuntimeStatus set_leaf_measurer(uint64_t table_key,
                                                  NvRuntimeMeasureLeafFn measure,
                                                  void* ctx) noexcept {
    return valid() ? static_cast<NvRuntimeStatus>(api_->set_leaf_measurer(handle_, table_key, measure, ctx))
                   : NV_RUNTIME_INVALID_ARG;
  }
  [[nodiscard]] NvRuntimeStatus clear_leaf_measurer(uint64_t table_key) noexcept {
    return set_leaf_measurer(table_key, nullptr, nullptr);
  }

  /// Owner thread; advertises the host's `NvCompositorAnimCaps` bitmask (`0` = CPU fallback).
  [[nodiscard]] NvRuntimeStatus set_compositor_anim_caps(uint32_t caps) noexcept {
    return valid() ? static_cast<NvRuntimeStatus>(api_->set_compositor_anim_caps(handle_, caps))
                   : NV_RUNTIME_INVALID_ARG;
  }

  [[nodiscard]] NvRuntimeStatus pair_connect(std::string_view uri, std::string_view token = {}) noexcept {
    return valid() ? static_cast<NvRuntimeStatus>(api_->pair_connect(handle_, str_slice(uri), str_slice(token)))
                   : NV_RUNTIME_INVALID_ARG;
  }
  [[nodiscard]] NvRuntimeStatus pair_disconnect() noexcept {
    return valid() ? static_cast<NvRuntimeStatus>(api_->pair_disconnect(handle_)) : NV_RUNTIME_INVALID_ARG;
  }
  [[nodiscard]] bool pair_is_connected() const noexcept { return valid() && api_->pair_is_connected(handle_) != 0u; }

  /// Measures the surface under `constraints` and `NV_MEASURE_FLAG_*` bits without mutating
  /// committed viewport, rects, or published scene state.
  [[nodiscard]] NvRuntimeStatus measure_surface(const NvSizeConstraints& constraints, uint32_t flags,
                                                 NvSurfaceMeasure* out_measure) noexcept {
    if (!valid() || out_measure == nullptr) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(api_->measure_surface(handle_, &constraints, flags, out_measure));
  }

  /// Registers a callback fired outside internal locks when layout-affecting dirties invalidate
  /// cached intrinsic surface dimensions (`nullptr` clears and drains in-flight calls).
  [[nodiscard]] NvRuntimeStatus set_intrinsic_size_invalidated_callback(
      NvRuntimeIntrinsicSizeInvalidatedFn cb, void* ctx) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(api_->set_intrinsic_size_invalidated_callback(handle_, cb, ctx));
  }

  [[nodiscard]] NvRuntimeStatus clear_intrinsic_size_invalidated_callback() noexcept {
    return set_intrinsic_size_invalidated_callback(nullptr, nullptr);
  }

  /// Atomically persists the active store as a Frame-0 `frame0.nv02` keyframe on disk.
  [[nodiscard]] NvRuntimeStatus save_frame0_file(std::string_view utf8_path, uint64_t app_build_id,
                                                  uint64_t env_hash) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(
        api_->save_frame0_file(handle_, str_slice(utf8_path), app_build_id, env_hash));
  }

  /// Validates and boots a persisted `frame0.nv02` file immediately (`NOT_FOUND` on miss/corrupt/mismatch).
  [[nodiscard]] NvRuntimeStatus boot_frame0_file(std::string_view utf8_path, uint64_t app_build_id,
                                                  uint64_t env_hash) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(
        api_->boot_frame0_file(handle_, str_slice(utf8_path), app_build_id, env_hash));
  }

  /// Validates and boots an in-memory `frame0.nv02` envelope buffer immediately.
  [[nodiscard]] NvRuntimeStatus boot_frame0_bytes(std::span<const uint8_t> envelope, uint64_t app_build_id,
                                                   uint64_t env_hash) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(
        api_->boot_frame0_bytes(handle_, buffer_slice(envelope), app_build_id, env_hash));
  }

  /// Installs or clears (`nullptr`) the host's `NV_IFACE_HOST = 5` callback table.
  [[nodiscard]] NvRuntimeStatus set_host_callbacks(const NvHostCallbacks* callbacks) noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(api_->set_host_callbacks(handle_, callbacks));
  }

  [[nodiscard]] NvRuntimeStatus clear_host_callbacks() noexcept { return set_host_callbacks(nullptr); }

  /// Completes an asynchronous `Pending` host request from ANY thread and wakes the runtime.
  [[nodiscard]] NvRuntimeStatus complete_host_request(uint64_t request_id, int32_t status,
                                                       std::span<const uint8_t> payload = {}) const noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(
        api_->complete_host_request(handle_, request_id, status, buffer_slice(payload)));
  }

  /// Enqueues an unsolicited host push event from ANY thread and wakes the runtime.
  [[nodiscard]] NvRuntimeStatus push_host_event(uint32_t service_id, uint32_t event_id,
                                                 std::span<const uint8_t> payload = {}) const noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(
        api_->push_host_event(handle_, service_id, event_id, buffer_slice(payload)));
  }

  /// Enqueues an inbound host channel message from ANY thread and wakes the runtime.
  [[nodiscard]] NvRuntimeStatus publish_host_channel(uint32_t channel_id, uint32_t flags = 0u,
                                                      std::span<const uint8_t> payload = {}) const noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(
        api_->publish_host_channel(handle_, channel_id, flags, buffer_slice(payload)));
  }

  /// Invokes a host/runtime service from the host side through `RuntimeHostRouter` (or registered
  /// Direct-FFI wire bridges when no router backend handles `service_id`). Returns an `NvHostStatus`.
  [[nodiscard]] int32_t invoke_host_service(
      uint64_t owner_tag, uint32_t service_id, uint32_t method_id,
      std::span<const uint8_t> request, std::span<uint8_t> out_buf, size_t* out_len,
      uint64_t* out_request_id = nullptr, NvHostInvokeCompleteFn on_complete = nullptr,
      void* complete_ctx = nullptr) const noexcept {
    if (!valid()) return NV_HOST_INVALID_ARG;
    return api_->invoke_host_service(
        handle_, owner_tag, service_id, method_id, buffer_slice(request),
        out_buf.empty() ? nullptr : out_buf.data(), out_buf.size(), out_len, out_request_id,
        on_complete, complete_ctx);
  }

  /// Cancels a single host-side request (`request_id != 0`, matching `owner_tag`) or every
  /// in-flight host-side request for `owner_tag` (`request_id == 0`, `owner_tag != 0`).
  [[nodiscard]] uint32_t cancel_host_request(uint64_t owner_tag, uint64_t request_id) const noexcept {
    if (!valid()) return 0u;
    return api_->cancel_host_request(handle_, owner_tag, request_id);
  }

  /// Installs or clears (`nullptr`) a host-side event observer callback receiving push events.
  [[nodiscard]] NvRuntimeStatus set_host_event_callback(NvHostEventCallbackFn cb, void* ctx) const noexcept {
    if (!valid()) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(api_->set_host_event_callback(handle_, cb, ctx));
  }

  [[nodiscard]] NvRuntimeStatus clear_host_event_callback() const noexcept {
    return set_host_event_callback(nullptr, nullptr);
  }

  /// Registers a `NvMod<Name>HostOps` table in the non-reloaded global direct host registry.
  [[nodiscard]] int32_t register_host_ops(NvInterfaceId interface_id, uint64_t schema_hash,
                                          const void* ops, size_t ops_size) const noexcept {
    if (api_ == nullptr) return NV_MOD_INVALID_ARG;
    return api_->register_host_ops(interface_id, schema_hash, ops, ops_size);
  }

  /// Unregisters a previously registered `NvMod<Name>HostOps` table (waits for active leases).
  [[nodiscard]] bool unregister_host_ops(NvInterfaceId interface_id, uint64_t schema_hash,
                                         const void* ops) const noexcept {
    if (api_ == nullptr) return false;
    return api_->unregister_host_ops(interface_id, schema_hash, ops) != 0u;
  }

  /// Looks up a registered `NvMod<Name>HostOps` pointer matching `(interface_id, schema_hash)`.
  [[nodiscard]] const void* get_host_ops(NvInterfaceId interface_id, uint64_t schema_hash,
                                         size_t expected_size) const noexcept {
    if (api_ == nullptr) return nullptr;
    return api_->get_host_ops(interface_id, schema_hash, expected_size);
  }

  /// Returns the non-reloaded `NvDirectEventSink` backed by `api_->direct_event_emit`.
  [[nodiscard]] NvDirectEventSink direct_event_sink() const noexcept {
    return NvDirectEventSink{nullptr, api_ != nullptr ? api_->direct_event_emit : nullptr};
  }

  /// Returns the active attached app's `(surface_id, reload_gen)` token (`{0, 0}` if detached).
  [[nodiscard]] NvRuntimeStatus direct_surface_token(NvSurfaceToken* out_token) const noexcept {
    if (!valid() || out_token == nullptr) return NV_RUNTIME_INVALID_ARG;
    return static_cast<NvRuntimeStatus>(api_->direct_surface_token(handle_, out_token));
  }

  [[nodiscard]] std::string last_error() const {
    if (api_ == nullptr) return {};
    const size_t needed = api_->last_error(nullptr, 0u);
    if (needed == 0u) return {};
    std::string out(needed + 1u, '\0');
    (void)api_->last_error(reinterpret_cast<uint8_t*>(out.data()), out.size());
    const size_t nul = out.find('\0');
    if (nul != std::string::npos) out.resize(nul);
    return out;
  }

 private:
  RuntimeSession(const NvRuntimeApi* api, NvRuntimeHandle handle) noexcept
      : api_(api), handle_(handle) {}

  const NvRuntimeApi* api_ = nullptr;
  NvRuntimeHandle handle_ = nullptr;
  mutable std::mutex validation_cache_mu_;
  mutable SceneValidationCache validation_cache_{};
};

}  // namespace nv::host

#include "detail/app_module.hpp"
