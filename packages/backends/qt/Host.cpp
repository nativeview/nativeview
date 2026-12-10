#include <nv/qt/host.hpp>

#include <nv/qt/text.hpp>

#include <nv/host/drag_events.hpp>

#include <QApplication>
#include <QEvent>
#include <QGuiApplication>
#include <QMetaObject>
#include <QNativeGestureEvent>
#include <QObject>
#include <QScreen>
#include <QStyle>
#include <QStyleHints>
#include <QTimer>
#if QT_VERSION >= QT_VERSION_CHECK(6, 12, 0)
#include <QAccessibilityHints>
#endif

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <utility>

namespace nv::qt {

namespace {

using host::positive_or;

bool query_reduced_motion(const QStyleHints* hints) {
#if QT_VERSION >= QT_VERSION_CHECK(6, 12, 0)
  if (hints != nullptr) {
    if (const QAccessibilityHints* a11y = hints->accessibility(); a11y != nullptr) {
      return a11y->motionPreference() == Qt::MotionPreference::ReducedMotion;
    }
  }
#else
  (void)hints;
#endif
  const QStyle* style = QApplication::style();
  return style != nullptr && style->styleHint(QStyle::SH_Widget_Animation_Duration) == 0;
}

#if QT_VERSION < QT_VERSION_CHECK(6, 12, 0)
class StyleChangeFilter final : public QObject {
 public:
  explicit StyleChangeFilter(std::function<void()> cb, QObject* parent = nullptr)
      : QObject(parent), cb_(std::move(cb)) {}
  ~StyleChangeFilter() override {
    if (QCoreApplication* app = QCoreApplication::instance(); app != nullptr) {
      app->removeEventFilter(this);
    }
  }

 protected:
  bool eventFilter(QObject* watched, QEvent* event) override {
    if (event != nullptr) {
      const QEvent::Type t = event->type();
      if (t == QEvent::StyleChange || t == QEvent::ThemeChange || t == QEvent::ApplicationPaletteChange) {
        cb_();
      }
    }
    return QObject::eventFilter(watched, event);
  }

 private:
  std::function<void()> cb_;
};
#endif

}  // namespace

QtHost::QtHost(QObject* ui, QtHostConfig config) : ui_(ui), config_(config) {
  config_.surface_id = config_.surface_id != 0u ? config_.surface_id : 1u;
  config_.width = positive_or(config_.width, 640.0f);
  config_.height = positive_or(config_.height, 420.0f);
  config_.scale_factor = positive_or(config_.scale_factor, 1.0f);
  create_session();
}

void QtHost::clear_timers() noexcept {
  delete motion_filter_;
  motion_filter_ = nullptr;
  if (tick_timer_ != nullptr) {
    tick_timer_->stop();
    delete tick_timer_;
    tick_timer_ = nullptr;
  }
  if (live_paint_timer_ != nullptr) {
    live_paint_timer_->stop();
    delete live_paint_timer_;
    live_paint_timer_ = nullptr;
  }
}

QtHost::~QtHost() {
  alive_->store(false, std::memory_order_release);
  clear_timers();
  if (session_) {
    session_->set_wake_poster({});
    session_->set_event_sink({});
    leaf_measurers_.clear_from_session(session_->runtime());
    (void)session_->runtime().clear_paragraph_measurer();
  }
  session_.reset();
}

void QtHost::create_session() {
  NvRuntimeConfig rc = host::RuntimeSession::default_config(config_.surface_id, config_.width, config_.height);
  rc.scale_factor = config_.scale_factor;
  std::string error;
  session_ = host::HostSession::create(rc, &error);
  if (!session_) {  // libnv_runtime is linked in: an ABI mismatch is a build bug
    std::fprintf(stderr, "nv-qt-shell: %s\n", error.c_str());
    std::abort();
  }
  (void)session_->runtime().set_paragraph_measurer(&QtHost::measure_trampoline, &QtHost::hit_test_trampoline, this);
  leaf_measurers_.bind_all(session_->runtime());
  session_->set_event_sink(sink_);
  std::weak_ptr<std::atomic<bool>> alive = alive_;
  auto report_gestures = [alive, this] {
    const auto a = alive.lock();
    if (!a || !a->load(std::memory_order_acquire) || !session_) return;
    const QStyleHints* hints = QGuiApplication::styleHints();
    if (hints != nullptr) {
      NvGestureSettings s{};
      s.mouse_drag_slop_px = static_cast<float>(std::max(0, hints->startDragDistance()));
      s.double_tap_ms = static_cast<NvDurationMs>(std::max(0, hints->mouseDoubleClickInterval()));
      s.long_press_ms = static_cast<NvDurationMs>(std::max(0, hints->mousePressAndHoldInterval()));
      (void)session_->set_gesture_settings(&s);
    }
    (void)session_->set_reduced_motion(query_reduced_motion(hints));
  };
  report_gestures();
  if (QStyleHints* hints = QGuiApplication::styleHints(); hints != nullptr && ui_ != nullptr) {
    QObject::connect(hints, &QStyleHints::startDragDistanceChanged, ui_, [report_gestures](int) { report_gestures(); });
    QObject::connect(hints, &QStyleHints::mouseDoubleClickIntervalChanged, ui_, [report_gestures](int) { report_gestures(); });
    QObject::connect(hints, &QStyleHints::mousePressAndHoldIntervalChanged, ui_, [report_gestures](int) { report_gestures(); });
#if QT_VERSION >= QT_VERSION_CHECK(6, 12, 0)
    if (const QAccessibilityHints* a11y = hints->accessibility(); a11y != nullptr) {
      QObject::connect(a11y, &QAccessibilityHints::motionPreferenceChanged, ui_,
                       [report_gestures](Qt::MotionPreference) { report_gestures(); });
    }
#endif
  }
#if QT_VERSION < QT_VERSION_CHECK(6, 12, 0)
  if (QCoreApplication* app = QCoreApplication::instance(); app != nullptr) {
    delete motion_filter_;
    motion_filter_ = new StyleChangeFilter(report_gestures);
    app->installEventFilter(motion_filter_);
  }
#endif
  // Runtime wakes (paired frames, timers) arrive on any thread, also the owner thread in the
  // middle of `attach` / `restore_state`: always queue a pump on the UI thread (never run it
  // inline, which would re-enter the session), dropped once the host is gone.
  QObject* ui = ui_;
  session_->set_wake_poster([alive, ui, this] {
    QMetaObject::invokeMethod(
        ui,
        [alive, this] {
          if (const auto a = alive.lock(); a && a->load(std::memory_order_acquire)) (void)pump();
        },
        Qt::QueuedConnection);
  });
}

void QtHost::shutdown() noexcept {
  alive_->store(false, std::memory_order_release);
  clear_timers();
  if (!session_) return;
  session_->set_wake_poster({});  // drains in-flight wakes
  session_->set_event_sink({});
  syncing_ = true;
  clear_views();
  paint_components_.clear_plugins();
  paint_components_.reset_binding();
  leaf_measurers_.clear_from_session(session_->runtime());
  (void)session_->runtime().clear_paragraph_measurer();
  session_.reset();
}

// --- App sources -------------------------------------------------------------------------------

// Every source change starts a new runtime `scene_epoch`: the next sync is a full pass that keeps
// views whose node still matches (focus survives a hot reload) and destroys the rest.

bool QtHost::attach_interface(NvGetInterfaceFn get_interface) { if (!session_->attach(get_interface)) return false; (void)pump(); return true; }
bool QtHost::attach_shared_module(NvModuleHandle module, std::string_view entry, std::span<const uint8_t> init_payload,
                                  host::ModuleError* out_error, std::string* out_message) {
  return session_->attach_shared_and_pump(module, entry, init_payload, [this] { return pump(); }, out_error, out_message);
}
bool QtHost::load_dylib(std::string_view path, host::ModuleError* out_error, std::string* out_message) {
  if (!session_->load_module(path, out_error, out_message)) return false;
  (void)pump();
  return true;
}
bool QtHost::reload_dylib(std::string_view path, host::ModuleError* out_error, std::string* out_message) {
  if (!session_->reload_module(path, out_error, out_message)) return false;
  (void)pump();
  return true;
}
bool QtHost::connect_paired(std::string_view uri, std::string_view token, std::string* out_error) {
  if (!session_->pair(uri, token, out_error)) return false;
  (void)pump();
  return true;
}
void QtHost::disconnect_paired() { session_->unpair(); (void)pump(); }

bool QtHost::is_paired() const noexcept { return session_->runtime().pair_is_connected(); }

bool QtHost::submit_frame(std::span<const uint8_t> nv02) {
  return host::submit_frame_and_pump(session_->runtime(), nv02, [this] { return pump(); });
}

bool QtHost::register_paint_component(std::unique_ptr<QtPaintComponent> component) {
  if (component) component->attach_host(this);
  if (!paint_components_.register_paint(std::move(component), &leaf_measurers_, runtime_session())) return false;
  force_resync();
  return true;
}

// --- App state & dev loop ----------------------------------------------------------------------

bool QtHost::save_state(std::string_view path, uint32_t schema_version) { return session_->save_state(path, schema_version); }

bool QtHost::restore_state(std::string_view path, uint32_t schema_version) {
  if (!session_->restore_state_file(path, schema_version)) return false;
  (void)pump();
  return true;
}

bool QtHost::clear_state(std::string_view path) { return session_->clear_state_file(path); }

bool QtHost::save_frame0_file(std::string_view path, uint64_t app_build_id, uint64_t env_hash) {
  return session_->save_frame0_file(path, app_build_id, env_hash);
}

bool QtHost::boot_frame0_file(std::string_view path, uint64_t app_build_id, uint64_t env_hash) {
  if (!session_->boot_frame0_file(path, app_build_id, env_hash)) return false;
  on_frame0_booted();
  (void)pump();
  return true;
}

bool QtHost::boot_frame0_bytes(std::span<const uint8_t> envelope, uint64_t app_build_id, uint64_t env_hash) {
  if (!session_->boot_frame0_bytes(envelope, app_build_id, env_hash)) return false;
  on_frame0_booted();
  (void)pump();
  return true;
}

bool QtHost::apply_props(std::span<const NvMapEntry> props) { const bool ok = session_->set_props(props); (void)sync(); return ok; }
bool QtHost::apply_hot_patch(std::span<const uint8_t> patch) { const bool changed = session_->apply_hot_patch(patch); (void)sync(); return changed; }
void QtHost::set_event_callback(EventCallback callback) { sink_ = std::move(callback); session_->set_event_sink(sink_); }

void QtHost::set_paragraph_measurer(TextMeasurer measurer) {
  measurer_ = std::move(measurer);
  (void)session_->runtime().set_paragraph_measurer(&QtHost::measure_trampoline, &QtHost::hit_test_trampoline, this);  // invalidates measured text
  (void)pump();
}

size_t QtHost::pump() {
  if (syncing_) return 0u;  // re-entrant wake from a widget signal raised during sync
  const auto alive = alive_;  // the event sink may destroy this host during the pump
  (void)session_->pump();
  return alive->load(std::memory_order_acquire) ? sync() : 0u;
}

size_t QtHost::sync() {
  if (syncing_) return 0u;
  syncing_ = true;
  size_t touched = 0u;
  for (int pass = 0; pass < 2; ++pass) {
    bool had_scene = false;
    {
      const auto guard = session_->runtime().acquire_scene();
      if (guard) {
        had_scene = true;
        scene_ = &*guard;
        touched += sync_views(*guard);
        scene_ = nullptr;
      }
    }
    if (pass == 0 && had_scene) {
      const bool dirty_paint = paint_components_.drain_leaf_measure_dirty(leaf_measurers_, session_->runtime());
      const bool dirty_native = drain_native_leaf_measure_dirty();
      if ((dirty_paint || dirty_native) && session_->runtime().tick(0.0f) == NV_RUNTIME_OK) continue;
    }
    break;
  }
  update_live_paint_timer();
  sync_tick_timer();
  syncing_ = false;
  after_sync();
  return touched;
}

bool QtHost::has_tick_timer() const noexcept { return tick_timer_ != nullptr && tick_timer_->isActive(); }
int QtHost::tick_timer_interval_ms() const noexcept { return tick_timer_ != nullptr && tick_timer_->isActive() ? tick_timer_->interval() : 0; }

int QtHost::frame_interval_ms() const noexcept {
  double hz = 60.0;
  QScreen* screen = host_screen();
  if (screen == nullptr) screen = QGuiApplication::primaryScreen();
  if (screen != nullptr) {
    const double r = screen->refreshRate();
    if (std::isfinite(r) && r >= 1.0 && r <= 1000.0) hz = r;
  }
  return std::max(1, static_cast<int>(std::lround(1000.0 / hz)));
}

void QtHost::stop_tick_timer() noexcept {
  if (tick_timer_ != nullptr && tick_timer_->isActive()) tick_timer_->stop();
}

void QtHost::sync_tick_timer() {
  if (!alive_->load(std::memory_order_acquire) || !session_) {
    stop_tick_timer();
    return;
  }
  const NvTickOutcome& out = session_->last_tick_outcome();
  int delay_ms = 0;
  if (out.demand == NV_TICK_DEMAND_NEXT_FRAME) {
    delay_ms = frame_interval_ms();
  } else if (out.demand == NV_TICK_DEMAND_AFTER_MS) {
    delay_ms = static_cast<int>(std::clamp<uint32_t>(out.next_tick_ms, 1u, 0x7FFFFFFFu));
  } else {
    stop_tick_timer();
    return;
  }
  if (tick_timer_ == nullptr) {
    tick_timer_ = new QTimer();
    tick_timer_->setSingleShot(true);
    tick_timer_->setTimerType(Qt::PreciseTimer);
    std::weak_ptr<std::atomic<bool>> alive = alive_;
    QObject::connect(tick_timer_, &QTimer::timeout, tick_timer_, [alive, this] {
      if (const auto a = alive.lock(); a && a->load(std::memory_order_acquire)) (void)pump();
    });
  }
  tick_timer_->start(delay_ms);
}

bool QtHost::tick_live_paint() noexcept {
  if (!paint_components_.has_live_paint()) return false;
  const host::PaintInvalidator inv{
      [](void* ctx, uint32_t nid) noexcept { static_cast<QtHost*>(ctx)->invalidate_node_paint(nid); }, this};
  paint_components_.invalidate_live_nodes(inv);
  return paint_components_.has_live_paint();
}

bool QtHost::has_live_paint_timer() const noexcept {
  return live_paint_timer_ != nullptr && live_paint_timer_->isActive();
}

void QtHost::update_live_paint_timer() {
  if (paint_components_.has_live_paint()) {
    if (live_paint_timer_ == nullptr) {
      live_paint_timer_ = new QTimer();
      live_paint_timer_->setInterval(1000);
      QObject::connect(live_paint_timer_, &QTimer::timeout, live_paint_timer_, [this] {
        if (!tick_live_paint() && live_paint_timer_ != nullptr) live_paint_timer_->stop();
      });
    }
    if (!live_paint_timer_->isActive()) live_paint_timer_->start();
  } else if (live_paint_timer_ != nullptr && live_paint_timer_->isActive()) {
    live_paint_timer_->stop();
  }
}

// --- Input -------------------------------------------------------------------------------------

bool QtHost::dispatch(const NvEvent& ev) {
  if (syncing_) return false;
  const auto alive = alive_;  // the event sink may destroy this host during the dispatch
  const bool changed = session_->dispatch(ev);
  if (alive->load(std::memory_order_acquire)) (void)sync();
  return changed;
}

bool QtHost::dispatch(NvEventBatch batch) {
  if (syncing_) return false;
  const auto alive = alive_;
  const bool changed = session_->dispatch(batch);
  if (alive->load(std::memory_order_acquire)) (void)sync();
  return changed;
}

bool QtHost::simulate_press(uint32_t node_id, float x, float y) {
  return dispatch(session_->events().press(node_id, x, y));
}

bool QtHost::dispatch_custom(uint32_t node_id, std::string_view name, std::span<const uint8_t> data, uint32_t flags) {
  if (syncing_ || node_id == 0u || name.empty()) return false;
  const auto alive = alive_;
  const bool changed = session_->dispatch_custom(node_id, name, data, flags);
  if (alive->load(std::memory_order_acquire)) (void)sync();
  return changed;
}

bool QtHost::dispatch_table_event_text(uint64_t table, uint32_t node_id, uint32_t event_id,
                                       std::string_view text, uint32_t flags, std::array<uint32_t, 6> words) {
  if (syncing_) return false;
  const auto alive = alive_;
  const bool changed = session_->dispatch_table_event_text(table, node_id, event_id, text, flags, words);
  if (alive->load(std::memory_order_acquire)) (void)sync();
  return changed;
}

bool QtHost::dispatch_focus(uint32_t node_id, bool focused) {
  return dispatch(session_->events().focus(node_id, focused));
}

bool QtHost::dispatch_key(uint32_t node_id, NvInteractionEvent kind, std::string_view key, std::string_view code,
                          uint32_t flags, uint32_t key_code) {
  if (syncing_) return false;
  const auto alive = alive_;
  const bool changed = session_->dispatch_key(node_id, kind, key, code, flags, key_code);
  if (alive->load(std::memory_order_acquire)) (void)sync();
  return changed;
}

bool QtHost::dispatch_scroll(uint32_t node_id, float offset_x, float offset_y, float content_width,
                             float content_height) {
  (void)set_scroll_offset(node_id, offset_x, offset_y);
  return dispatch(session_->events().scroll(node_id, offset_x, offset_y, content_width, content_height));
}

uint32_t QtHost::dispatch_pointer_raw(NvInteractionEvent kind, float x, float y, uint32_t pointer_id,
                                      uint8_t pointer_type, uint8_t button, uint16_t buttons, uint64_t timestamp_us) {
  if (syncing_) return 0u;
  const auto alive = alive_;
  const uint32_t outcome =
      session_->dispatch_pointer_raw(kind, x, y, pointer_id, pointer_type, button, buttons, nullptr, timestamp_us);
  if (alive->load(std::memory_order_acquire)) (void)sync();
  return outcome;
}

uint32_t QtHost::dispatch_native_gesture(const QNativeGestureEvent& event, QPointF pos) {
  if (syncing_) return 0u;
  // Zoom: additive delta (step multiplier `1 + value`); Rotate: clockwise degrees (Cocoa negates
  // `NSEvent.rotation`, Wayland passes libinput's clockwise delta).
  const float x = static_cast<float>(pos.x()), y = static_cast<float>(pos.y());
  const uint32_t flags = qt_modifier_flags(event.modifiers());
  const uint64_t ts = static_cast<uint64_t>(event.timestamp()) * 1000ULL;
  const auto alive = alive_;
  uint32_t outcome = 0u;
  switch (event.gestureType()) {
    case Qt::BeginNativeGesture: native_pinch_.begin(); return 0u;
    case Qt::ZoomNativeGesture: outcome = native_pinch_.magnify(*session_, x, y, host::trackpad_scale_from_delta(event.value()), flags, ts); break;
    case Qt::RotateNativeGesture: outcome = native_pinch_.rotate(*session_, x, y, host::trackpad_rad_from_cw_degrees(event.value()), flags, ts); break;
    case Qt::EndNativeGesture: outcome = native_pinch_.end(*session_, x, y, false, flags, ts); break;
    default: return 0u;
  }
  if (alive->load(std::memory_order_acquire)) (void)sync();
  return outcome;
}

bool QtHost::dispatch_wheel(uint32_t node_id, float dx, float dy, uint32_t flags, uint64_t timestamp_us) {
  if (syncing_ || node_id == 0u) return false;
  const auto alive = alive_;
  const uint32_t outcome = session_->dispatch_wheel(node_id, dx, dy, flags, timestamp_us);
  if (alive->load(std::memory_order_acquire)) (void)sync();
  return (outcome & NV_POINTER_OUTCOME_CONSUMED) != 0u;
}

bool QtHost::dispatch_pointer(uint32_t node_id, NvInteractionEvent kind, float x, float y) {
  return dispatch(session_->events().pointer(node_id, kind, x, y));
}

bool QtHost::dispatch_external_drag(uint32_t node_id, NvDragDropEvent kind, float x, float y, uint32_t session_id,
                                    uint8_t drop_effect, std::span<const std::string> file_paths,
                                    std::string_view text) {
  if (syncing_ || node_id == 0u) return false;
  const uint64_t ts = host::EventFactory::now_us();
  const auto alive = alive_;
  bool ok = false;
  if (host::drag_event_forbids_payload_bytes(kind) || (file_paths.empty() && text.empty())) {
    const uint32_t count =
        !file_paths.empty()
            ? static_cast<uint32_t>(std::min<size_t>(file_paths.size(), size_t{NV_DRAG_MAX_FILES}))
            : (!text.empty() ? 1u : 0u);
    const NvEvent ev =
        host::make_external_drag_event(config_.surface_id, node_id, ts, kind, x, y, session_id, drop_effect, count);
    ok = session_->dispatch_ok(ev);
  } else {
    host::OwnedEvents evs;
    if (!host::push_external_drag_event(evs, config_.surface_id, node_id, ts, kind, x, y, session_id, drop_effect,
                                        file_paths, text)) {
      return false;
    }
    ok = session_->dispatch_ok(evs.batch());
  }
  if (alive->load(std::memory_order_acquire)) (void)sync();
  return ok;
}

bool QtHost::activate(uint32_t node_id, bool wants_press, float x, float y) {
  return wants_press && simulate_press(node_id, x, y);
}

std::optional<QPointF> QtHost::scroll_by(uint32_t node_id, float dx, float dy) {
  float x = 0.0f;
  float y = 0.0f;
  if (session_->runtime().scroll_by(node_id, dx, dy, &x, &y) != NV_RUNTIME_OK) return std::nullopt;
  return QPointF(x, y);
}

std::optional<QPointF> QtHost::set_scroll_offset(uint32_t node_id, float x, float y) {
  const std::optional<QPointF> current = scroll_by(node_id, 0.0f, 0.0f);
  if (!current) return std::nullopt;
  return scroll_by(node_id, x - static_cast<float>(current->x()), y - static_cast<float>(current->y()));
}

// --- Surface -----------------------------------------------------------------------------------

void QtHost::set_surface_size(float width, float height, float scale_factor) {
  if (!std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) return;
  const float scale = positive_or(scale_factor, config_.scale_factor);
  if (width == config_.width && height == config_.height && scale == config_.scale_factor) return;
  config_.width = width;
  config_.height = height;
  config_.scale_factor = scale;
  (void)session_->runtime().set_viewport(width, height, scale);
  (void)pump();
}

void QtHost::set_surface_id(uint32_t surface_id) {
  if (surface_id == 0u || surface_id == config_.surface_id) return;
  session_->set_wake_poster({});
  syncing_ = true;
  clear_views();
  paint_components_.clear_plugins();
  paint_components_.reset_binding();
  syncing_ = false;
  delete motion_filter_;
  motion_filter_ = nullptr;
  leaf_measurers_.clear_from_session(session_->runtime(), /*keep_sources=*/true);
  session_.reset();
  config_.surface_id = surface_id;
  create_session();
}

std::span<const uint8_t> QtHost::scene_resource(uint32_t id, host::Key64 kind) const noexcept {
  return host::scene_resource_bytes(scene_, id, kind);
}

bool QtHost::resource_unchanged(uint32_t id, uint32_t applied) const noexcept {
  return scene_ != nullptr && resource_unchanged_fn_ != nullptr &&
         resource_unchanged_fn_(active_tree_, scene_->reader(), id, applied);
}

BoxVisual QtHost::resolve_visual(const host::NodeData& node, AppliedResources& applied,
                                 const BoxVisual& previous) const {
  const uint32_t id = node.visual.box_shadows;
  std::vector<host::BoxShadow> shadows;
  if (resource_unchanged(id, applied.box_shadows)) shadows = previous.shadows;
  else if (auto decoded = host::decode_box_shadows(scene_resource(id, host::kBoxShadowsKind))) shadows = std::move(*decoded);
  applied.box_shadows = id;
  const uint32_t cp_id = node.visual.clip_path;
  std::optional<host::ClipShape> clip_path;
  if (resource_unchanged(cp_id, applied.clip_path)) clip_path = previous.clip_path;
  else if (cp_id != 0u) clip_path = host::decode_clip_path(scene_resource(cp_id, host::kClipPathKind));
  applied.clip_path = cp_id;
  const uint32_t bf_id = node.visual.background_fill;
  if (bf_id == 0u) applied.background_fill_override.reset();
  else if (!resource_unchanged(bf_id, applied.background_fill)) {
    applied.background_fill_override = resolve_background_fill_color(scene_resource(bf_id, host::kBackgroundFillKind));
  }
  applied.background_fill = bf_id;
  return box_visual(node, std::move(shadows), std::move(clip_path), applied.background_fill_override);
}

bool QtHost::resolve_content(NodePaint& paint, AppliedResources&, const host::NodeData& node) {
  const auto become = [&paint](NodeContent kind) {
    if (kind != NodeContent::Text) {
      paint.text.clear();
      paint.text_formats.clear();
    }
    paint.content = kind;
  };
  paint.node_id = node.id;
  const uint8_t prev_slot = paint.primary_slot;
  const host::SlotMask128 prev_mask = paint.active_paint;
  const NvNodeRow* row = scene_ != nullptr ? scene_->reader().row(node.index) : nullptr;
  paint.primary_slot = row != nullptr ? row->primary_slot : NV_PRIMARY_SLOT_NONE;
  paint.active_paint = row != nullptr ? paint_components_.active_paint_mask(*row) : host::SlotMask128{};
  const bool component_changed =
      (paint.primary_slot != prev_slot &&
       (paint_components_.has_realizing_paint(prev_slot) || paint_components_.has_realizing_paint(paint.primary_slot))) ||
      paint.active_paint != prev_mask;
  if (paint_components_.has_realizing_paint(paint.primary_slot)) {
    const bool was_core = paint.content != NodeContent::None;
    become(NodeContent::None);
    return component_changed || was_core;
  }
  // Text paints on paragraph nodes (single-run leaves or multi-run paragraph roots).
  if (!node.text.empty()) {
    QString text;
    QList<QTextLayout::FormatRange> formats;
    const bool rich_para =
        node.paragraph.has_value() && node.paragraph->runs != nullptr &&
        (node.paragraph->run_count > 1u ||
         (node.paragraph->run_count == 1u &&
          ((node.paragraph->runs[0].run_flags & NV_TEXT_RUN_FLAG_HIDDEN) != 0u ||
           (node.paragraph->runs[0].background >> 24u) != 0u ||
           node.paragraph->runs[0].font_variations != node.text_style.font_variations)));
    std::vector<host::FontVariationAxis> variations;
    if (const uint32_t fv_id = node.text_style.font_variations; fv_id != 0u) {
      if (auto dec = host::decode_font_variations(scene_resource(fv_id, host::kFontVariationsKind))) variations = std::move(*dec);
    }
    if (rich_para) {
      const auto resolved_para = host::resolve_paragraph_variations(
          *node.paragraph, [&](uint32_t id) { return scene_resource(id, host::kFontVariationsKind); });
      build_paragraph_formats(resolved_para.view, true, text, formats);
    } else {
      text = display_text(node.text);
    }
    QtTextStyle style = text_style(node.text_style, variations);
    if (paint.content == NodeContent::Text && text == paint.text && style == paint.style &&
        formats_equal(formats, paint.text_formats)) return component_changed;
    become(NodeContent::Text);
    paint.text = std::move(text); paint.style = std::move(style); paint.text_formats = std::move(formats);
    return true;
  }
  if (paint.content == NodeContent::None) return component_changed;
  become(NodeContent::None);
  return true;
}

void QtHost::measure_trampoline(void* ctx, const NvTextParagraphView* para, float max_width,
                                float* out_width, float* out_height) {
  if (para == nullptr) return;
  const auto* self = static_cast<const QtHost*>(ctx);
  const NvIntrinsicSize size =
      self->measurer_ ? self->measurer_(*para, max_width) : measure_paragraph(*para, max_width);
  *out_width = size.width;
  *out_height = size.height;
}

uint32_t QtHost::hit_test_trampoline(void*, const NvTextParagraphView* para, float box_width, float x, float y) {
  if (para == nullptr) return 0u;
  return hit_test_paragraph(*para, box_width, x, y);
}

}  // namespace nv::qt
