// Test support shared by the native host suites (GTK, Qt, Windows): a C ABI app (`nv_get_interface`)
// that a test scripts directly. Ops written to `w` are flushed as one `NV02` frame on the runtime's
// next render; dispatched events are recorded (companion arena bytes copied) and handed to `on_event`,
// which may write more ops (e.g. echo a controlled input's value). Like an app whose listeners
// consume nothing, an `Escape` / `GoBack` key down reports `NV_DISPATCH_RESULT_CLOSE_REQUEST`
// (`report_close_requests`), so the runtime routes its one `close`. Like any C ABI app it is rendered
// only after it accepts an event: tests push ops written outside `on_event` by dispatching
// `flush_event()` (not recorded).
//
//   ScriptedApp app;                   // must outlive the attached runtime surface
//   app.w.create(1); ...               // first frame: ROOT + tree
//   host.attach_interface(&ScriptedApp::get_interface);  // binds `ScriptedApp::current()`
#pragma once

#include <cstdint>
#include <functional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_scene_facts.generated.hpp>
#include <nv/host/nv02_writer.hpp>
#include <nv/host/owned_events.hpp>

namespace nv::host::testing {

struct RecordedEvent {
  NvEvent ev{};
  std::vector<uint8_t> bytes;  // owned copy of `event_bytes(ev, batch)`
  std::string text;            // owned copy of `event_text(ev, batch)`

  [[nodiscard]] NvEventBatch single_batch() const noexcept {
    return NvEventBatch{&ev, bytes.empty() ? nullptr : bytes.data(), 1u, static_cast<uint32_t>(bytes.size())};
  }
  [[nodiscard]] std::string_view key() const noexcept { return event_key(ev, single_batch()); }
  [[nodiscard]] std::string_view code() const noexcept { return event_code(ev, single_batch()); }
  [[nodiscard]] std::string_view custom_name() const noexcept { return event_custom_name(ev, single_batch()); }
  [[nodiscard]] std::span<const uint8_t> custom_data() const noexcept { return event_custom_data(ev, single_batch()); }
};

class ScriptedApp {
 public:
  ScriptedApp() { slot() = this; }
  ~ScriptedApp() {
    if (slot() == this) slot() = nullptr;
    // The runtime may destroy its app handle after this object (e.g. a host declared first):
    // detach every live handle so later callbacks see no app.
    for (Instance* inst : instances_) inst->app = nullptr;
  }
  ScriptedApp(const ScriptedApp&) = delete;
  ScriptedApp& operator=(const ScriptedApp&) = delete;

  /// The instance the next `create` binds (the most recently constructed live one).
  [[nodiscard]] static ScriptedApp*& slot() {
    static ScriptedApp* current = nullptr;
    return current;
  }

  static const void* get_interface(uint32_t interface_id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch_events, nullptr, nullptr};
    return interface_id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }

  /// Node id of the unrecorded "render my pending ops" event.
  static constexpr uint32_t kFlushNode = 0x00FFFFFFu;

  [[nodiscard]] static NvEvent flush_event(uint32_t surface_id = 1u) noexcept {
    NvEvent ev{};
    ev.table = NV_TABLE_CUSTOM;
    ev.surface = surface_id;
    ev.node = kFlushNode;
    return ev;
  }

  /// Dispatches [`flush_event`] to `host` (`session()`, `surface_id()`, `pump()`) and pumps it, so
  /// ops written outside `on_event` render.
  template <class Host>
  static void flush(Host& host) {
    (void)host.session().dispatch(flush_event(host.surface_id()));
    (void)host.pump();
  }

  Nv02Writer w;
  std::vector<RecordedEvent> events;
  std::function<void(ScriptedApp&, const RecordedEvent&)> on_event;
  bool report_close_requests = true;
  bool prevent_default_keys = false;
  /// Queues a prebuilt `NV02` frame (e.g. a host conformance case's) served on the next render
  /// instead of `w`'s ops.
  void serve(std::span<const uint8_t> frame) { raw_.assign(frame.begin(), frame.end()); }

  /// Drains the recorded interaction events as `(node, NvInteractionEvent)` pairs without dropping
  /// pending custom `"close"` events.
  template <class Out>
  [[nodiscard]] std::vector<Out> take_interaction_events() {
    std::vector<Out> out;
    std::erase_if(events, [&](const RecordedEvent& e) {
      if (e.ev.table != NV_TABLE_INTERACTION) return false;
      out.push_back(Out{e.ev.node, e.ev.event});
      return true;
    });
    return out;
  }

  /// Drains recorded custom `"close"` events as raw node ids in order.
  [[nodiscard]] std::vector<uint32_t> take_close_events() {
    std::vector<uint32_t> out;
    std::erase_if(events, [&](const RecordedEvent& e) {
      if (e.ev.table != NV_TABLE_CUSTOM || e.custom_name() != "close") return false;
      out.push_back(e.ev.node);
      return true;
    });
    return out;
  }

  uint32_t creates = 0u;
  uint32_t destroys = 0u;
  uint32_t renders = 0u;  // non-empty frames produced

  [[nodiscard]] size_t count(uint64_t table, uint32_t event_id, uint32_t node = 0u) const noexcept {
    size_t n = 0u;
    for (const RecordedEvent& e : events) {
      n += e.ev.table == table && e.ev.event == event_id && (node == 0u || e.ev.node == node) ? 1u : 0u;
    }
    return n;
  }
  [[nodiscard]] size_t count(NvInteractionEvent kind, uint32_t node = 0u) const noexcept {
    return count(NV_TABLE_INTERACTION, static_cast<uint32_t>(kind), node);
  }
  [[nodiscard]] size_t count(NvScrollEvent kind, uint32_t node = 0u) const noexcept {
    return count(NV_TABLE_SCROLL, static_cast<uint32_t>(kind), node);
  }
  [[nodiscard]] size_t count(NvLayoutEvent kind, uint32_t node = 0u) const noexcept {
    return count(NV_TABLE_LAYOUT, static_cast<uint32_t>(kind), node);
  }
  [[nodiscard]] size_t count(NvDragDropEvent kind, uint32_t node = 0u) const noexcept {
    return count(NV_TABLE_DRAG_DROP, static_cast<uint32_t>(kind), node);
  }

  [[nodiscard]] const RecordedEvent* last(uint64_t table, uint32_t event_id) const noexcept {
    for (auto it = events.rbegin(); it != events.rend(); ++it) {
      if (it->ev.table == table && it->ev.event == event_id) return &*it;
    }
    return nullptr;
  }
  [[nodiscard]] const RecordedEvent* last(NvInteractionEvent kind) const noexcept {
    return last(NV_TABLE_INTERACTION, static_cast<uint32_t>(kind));
  }
  [[nodiscard]] const RecordedEvent* last(NvScrollEvent kind) const noexcept {
    return last(NV_TABLE_SCROLL, static_cast<uint32_t>(kind));
  }
  [[nodiscard]] const RecordedEvent* last(NvLayoutEvent kind) const noexcept {
    return last(NV_TABLE_LAYOUT, static_cast<uint32_t>(kind));
  }
  [[nodiscard]] const RecordedEvent* last(NvDragDropEvent kind) const noexcept {
    return last(NV_TABLE_DRAG_DROP, static_cast<uint32_t>(kind));
  }

 private:
  /// One runtime app handle: owned by the runtime, pointing at its (possibly gone) app.
  struct Instance {
    ScriptedApp* app;
  };

  [[nodiscard]] static ScriptedApp* app_of(NvAppHandle h) noexcept {
    return h != nullptr ? static_cast<Instance*>(h)->app : nullptr;
  }

  static NvAppHandle create(uint32_t) {
    ScriptedApp* self = slot();
    if (self == nullptr) return nullptr;
    ++self->creates;
    self->instances_.push_back(new Instance{self});
    return self->instances_.back();
  }
  static void destroy(NvAppHandle h) {
    auto* inst = static_cast<Instance*>(h);
    if (inst == nullptr) return;
    if (ScriptedApp* self = inst->app) {
      ++self->destroys;
      std::erase(self->instances_, inst);
    }
    delete inst;
  }
  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    ScriptedApp* self = app_of(h);
    if (self != nullptr && !self->raw_.empty()) {
      self->served_.swap(self->raw_);
      self->raw_.clear();
      ++self->renders;
      return NvBufferSlice{self->served_.data(), self->served_.size()};
    }
    if (self == nullptr || !self->w.pending()) return NvBufferSlice{nullptr, 0u};
    const std::span<const uint8_t> frame = self->w.finish(frame_id);
    ++self->renders;
    return NvBufferSlice{frame.data(), frame.size()};
  }
  static uint32_t dispatch_events(NvAppHandle h, NvEventBatch batch) {
    ScriptedApp* self = app_of(h);
    if (self == nullptr) return 0u;
    bool close_request = false;
    bool key_default_prevented = false;
    for (uint32_t i = 0u; batch.events != nullptr && i < batch.event_count; ++i) {
      const NvEvent& raw = batch.events[i];
      if (raw.node == kFlushNode) continue;
      if (raw.table == NV_TABLE_INTERACTION && raw.event == NV_INTERACTION_EVENT_KEY_DOWN) {
        const std::string_view key = event_key(raw, batch);
        close_request = close_request || (self->report_close_requests && is_close_request_key(key));
        key_default_prevented = key_default_prevented || self->prevent_default_keys;
      }
      const std::span<const uint8_t> b = event_bytes(raw, batch);
      RecordedEvent rec{};
      rec.ev = raw;
      rec.bytes.assign(b.begin(), b.end());
      rec.ev.bytes = RawEventBytes{0u, static_cast<uint32_t>(rec.bytes.size())};
      rec.text = std::string(event_text(raw, batch));
      self->events.push_back(std::move(rec));
      if (self->on_event) self->on_event(*self, self->events.back());
    }
    const bool dirty = self->w.pending() || !self->raw_.empty();
    return (dirty ? NV_DISPATCH_RESULT_DIRTY : 0u) | (close_request ? NV_DISPATCH_RESULT_CLOSE_REQUEST : 0u) |
           (key_default_prevented ? NV_DISPATCH_RESULT_KEY_DEFAULT_PREVENTED : 0u);
  }

 public:
  /// Custom `close` events received (from the runtime's close request or a light dismiss).
  [[nodiscard]] size_t close_count(uint32_t node = 0u) const noexcept {
    size_t n = 0u;
    for (const RecordedEvent& e : events) {
      n += e.ev.table == NV_TABLE_CUSTOM && e.custom_name() == "close" && (node == 0u || e.ev.node == node) ? 1u : 0u;
    }
    return n;
  }

 private:

  std::vector<Instance*> instances_;
  std::vector<uint8_t> raw_;     // queued prebuilt frame
  std::vector<uint8_t> served_;  // the last served one (alive until the next render)
};

}  // namespace nv::host::testing
