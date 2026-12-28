#include <nv/qt/host.hpp>
#include <nv/qt/motion.hpp>

#include <nv/qt/text.hpp>

#include <nv/host/drag_events.hpp>

#include <QApplication>
#include <QEvent>
#include <QGuiApplication>
#include <QMetaObject>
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
  delete motion_filter_; motion_filter_ = nullptr;
  if (tick_timer_ != nullptr) { tick_timer_->stop(); delete tick_timer_; tick_timer_ = nullptr; }
  if (live_paint_timer_ != nullptr) { live_paint_timer_->stop(); delete live_paint_timer_; live_paint_timer_ = nullptr; }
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
  (void)session_->runtime().set_paragraph_placeholder_measurer(&QtHost::layout_placeholders_trampoline, this);
  leaf_measurers_.bind_all(session_->runtime());
  push_host_environment();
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
    const bool reduced = query_reduced_motion(hints);
    paint_components_.set_reduced_motion(reduced);
    update_live_paint_timer();
    (void)session_->set_reduced_motion(reduced);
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
  pending_scrolls_.clear();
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
  push_host_environment();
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
  (void)session_->runtime().set_paragraph_measurer(&QtHost::measure_trampoline, &QtHost::hit_test_trampoline, this);
  (void)session_->runtime().set_paragraph_placeholder_measurer(&QtHost::layout_placeholders_trampoline, this);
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
  const auto alive = alive_;
  after_sync();
  if (alive->load(std::memory_order_acquire)) drain_pending_scrolls();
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
  if (const auto interval = paint_components_.live_paint_interval_ms(); interval != 0u) {
    if (live_paint_timer_ == nullptr) {
      live_paint_timer_ = new QTimer();
      live_paint_timer_->setTimerType(Qt::PreciseTimer);
      QObject::connect(live_paint_timer_, &QTimer::timeout, live_paint_timer_, [this] {
        if (!tick_live_paint() && live_paint_timer_ != nullptr) live_paint_timer_->stop();
      });
    }
    const int ms = static_cast<int>(interval);
    if (!live_paint_timer_->isActive() || live_paint_timer_->interval() != ms) live_paint_timer_->start(ms);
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
  return dispatch_synced([&](host::HostSession& s) { return s.dispatch(batch); });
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
  return dispatch_synced([&](host::HostSession& s) { return s.dispatch_table_event_text(table, node_id, event_id, text, flags, words); });
}

bool QtHost::dispatch_focus(uint32_t node_id, bool focused) {
  return dispatch(session_->events().focus(node_id, focused));
}

bool QtHost::dispatch_key_ex(uint32_t node_id, NvInteractionEvent kind, std::string_view key, std::string_view code,
                             uint32_t flags, uint32_t key_code, uint32_t* out_disposition) {
  return dispatch_synced([&](host::HostSession& s) {
    return s.dispatch_key_ex(node_id, kind, key, code, flags, key_code, out_disposition);
  });
}

bool QtHost::dispatch_key(uint32_t node_id, NvInteractionEvent kind, std::string_view key, std::string_view code,
                          uint32_t flags, uint32_t key_code) {
  return dispatch_key_ex(node_id, kind, key, code, flags, key_code, nullptr);
}

bool QtHost::dispatch_paste_ex(uint32_t node_id, std::optional<std::string_view> text,
                               std::optional<std::string_view> html, std::span<const host::PasteFileSpan> files,
                               bool truncated, uint32_t flags, uint32_t* out_disposition) {
  return dispatch_synced([&](host::HostSession& s) {
    return s.dispatch_paste_ex(node_id, text, html, files, truncated, flags, out_disposition);
  });
}

bool QtHost::dispatch_scroll(uint32_t node_id, float offset_x, float offset_y, float content_width,
                             float content_height) {
  if (node_id == 0u || !std::isfinite(offset_x) || !std::isfinite(offset_y)) return false;
  if (syncing_) {
    pending_scrolls_.push(host::PendingScroll{node_id, offset_x, offset_y, content_width, content_height});
    return true;
  }
  (void)set_scroll_offset(node_id, offset_x, offset_y);
  return dispatch(session_->events().scroll(node_id, offset_x, offset_y, content_width, content_height));
}

uint32_t QtHost::dispatch_pointer_raw(NvInteractionEvent kind, float x, float y, uint32_t pointer_id,
                                      uint8_t pointer_type, uint8_t button, uint16_t buttons, uint64_t timestamp_us) {
  return dispatch_synced([&](host::HostSession& s) { return s.dispatch_pointer_raw(kind, x, y, pointer_id, pointer_type, button, buttons, nullptr, timestamp_us); });
}

uint32_t QtHost::dispatch_pointer_scrub(NvInteractionEvent kind, float x, float y, uint32_t pointer_id,
                                        uint8_t pointer_type, uint32_t node) {
  return dispatch_synced([&](host::HostSession& s) { return s.dispatch_pointer_scrub(kind, x, y, pointer_id, pointer_type, node); });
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
  pending_scrolls_.clear();
  clear_views();
  paint_components_.clear_plugins();
  paint_components_.reset_binding();
  syncing_ = false;
  delete motion_filter_;
  motion_filter_ = nullptr;
  leaf_measurers_.clear_from_session(session_->runtime(), /*keep_sources=*/true);
  session_.reset();
  last_display_corners_ = {};
  config_.surface_id = surface_id;
  create_session();
  if (on_surface_recreated_) on_surface_recreated_();
}

std::span<const uint8_t> QtHost::scene_resource(uint32_t id, host::Key64 kind) const noexcept {
  return host::scene_resource_bytes(scene_, id, kind);
}

bool QtHost::resource_unchanged(uint32_t id, uint32_t applied) const noexcept {
  return scene_ != nullptr && resource_unchanged_fn_ != nullptr &&
         resource_unchanged_fn_(active_tree_, scene_->reader(), id, applied);
}

bool QtHost::resolve_visual(BoxVisual& target, const host::NodeData& node, AppliedResources& applied) const {
  bool changed = false;
  if (const uint32_t id = node.visual.box_shadows; !resource_unchanged(id, applied.box_shadows)) {
    changed |= host::assign_box_shadows(
        target.shadows, id != 0u ? scene_resource(id, host::kBoxShadowsKind) : std::span<const uint8_t>{});
    applied.box_shadows = id;
  }
  const auto update_bytes = [&](uint32_t res_id, host::Key64 kind, uint32_t& applied_id, std::vector<uint8_t>& bytes) {
    if (!resource_unchanged(res_id, applied_id)) {
      const auto raw = res_id != 0u ? scene_resource(res_id, kind) : std::span<const uint8_t>{};
      if (!std::ranges::equal(bytes, raw)) { bytes.assign(raw.begin(), raw.end()); changed = true; }
      applied_id = res_id;
    }
  };
  update_bytes(node.visual.clip_path, host::kBoxShapeKind, applied.clip_path, target.clip_path_bytes);
  update_bytes(node.visual.border_shape, host::kBoxShapeKind, applied.border_shape, target.border_shape_bytes);
  update_bytes(node.visual.mask_image, host::kMaskImageKind, applied.mask_image, target.mask_image_bytes);
  auto update_filters = [&](uint32_t res_id, uint32_t& aid, host::FilterStages& dst) {
    if (resource_unchanged(res_id, aid)) return;
    const auto next = res_id != 0u ? host::read_filter_stages(scene_resource(res_id, host::kFilterListKind)) : host::FilterStages{};
    if (!(dst == next)) { dst = next; changed = true; }
    aid = res_id;
  };
  update_filters(node.visual.filter, applied.filter, target.filter);
  update_filters(node.visual.backdrop_filter, applied.backdrop_filter, target.backdrop_filter);
  if (const uint32_t bf_id = node.visual.background_fill; bf_id == 0u) {
    applied.background_fill_override.reset(); applied.background_fill = 0u;
    if (target.background_fill.has_value()) { target.background_fill.reset(); changed = true; }
  } else if (!resource_unchanged(bf_id, applied.background_fill)) {
    auto fill = host::decode_background_fill(scene_resource(bf_id, host::kBackgroundFillKind));
    applied.background_fill_override = background_fill_override_color(fill); applied.background_fill = bf_id;
    if (target.background_fill != fill) { target.background_fill = std::move(fill); changed = true; }
  }
  if (const uint32_t bb_id = node.visual.box_borders; !resource_unchanged(bb_id, applied.box_borders)) {
    applied.box_borders = bb_id;
    applied.box_borders_decoded = bb_id != 0u ? host::decode_box_borders(scene_resource(bb_id, host::kBoxBordersKind)) : std::nullopt;
  }
  const bool rtl = scene_ != nullptr && host::effective_is_rtl(scene_->reader(), tables_.layout, node.index);
  return update_box_visual_scalars(target, node, applied.background_fill_override, applied.box_borders_decoded ? &*applied.box_borders_decoded : nullptr, rtl) || changed;
}

bool QtHost::resolve_content(NodePaint& paint, AppliedResources&, const host::NodeData& node) {
  const auto become = [&paint](NodeContent kind) {
    if (kind != NodeContent::Text) { paint.text.clear(); paint.text_formats.clear(); }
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
    const auto settings = [&](uint32_t id, host::Key64 kind, bool features) {
      return host::decode_font_settings(scene_resource(id, kind), features).value_or(std::vector<host::FontSetting>{});
    };
    const std::vector<host::FontSetting> variations =
        settings(node.text_style.font_variations, host::kFontVariationsKind, false);
    const std::vector<host::FontSetting> features =
        settings(node.text_style.font_features, host::kFontFeaturesKind, true);
    if (node.paragraph.has_value() && host::paragraph_needs_runs(*node.paragraph, node.text_style)) {
      const auto resolved_para = host::resolve_paragraph_font_settings(
          *node.paragraph, [&](uint32_t id, host::Key64 kind) { return scene_resource(id, kind); });
      build_paragraph_formats(resolved_para.view, true, text, formats);
    } else {
      text = display_text(node.text);
    }
    QtTextStyle style = text_style(node.text_style, variations, features);
    std::vector<host::TextHighlightSpan> highlights;
    const uint32_t hl_res = scene_ != nullptr ? host::read_text_highlight_res(scene_->reader(), node.index) : 0u;
    if (hl_res != 0u) (void)host::decode_text_highlights(scene_resource(hl_res, host::kTextHighlightsResKind), highlights);
    const bool dark_scheme = scene_ != nullptr && host::resolve_node_is_dark(scene_->reader(), node.index);
    const uint32_t area_id = scene_ != nullptr ? host::enclosing_selection_area_id(scene_->reader(), node.index) : 0u;
    const bool meta_same = paint.user_select == node.text_style.user_select && paint.selection_area_id == area_id &&
                           paint.dark_scheme == dark_scheme && paint.highlights == highlights && paint.text_utf8 == node.text;
    if (paint.content == NodeContent::Text && text == paint.text && style == paint.style &&
        formats_equal(formats, paint.text_formats) && meta_same) return component_changed;
    become(NodeContent::Text);
    paint.text = std::move(text); paint.text_utf8.assign(node.text);
    paint.style = std::move(style); paint.text_formats = std::move(formats);
    paint.user_select = node.text_style.user_select; paint.selection_area_id = area_id;
    paint.dark_scheme = dark_scheme; paint.highlights = std::move(highlights);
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
  const NvIntrinsicSize size = self->measurer_ ? self->measurer_(*para, max_width) : measure_paragraph(*para, max_width);
  *out_width = size.width; *out_height = size.height;
}

uint32_t QtHost::hit_test_trampoline(void*, const NvTextParagraphView* para, float box_width, float x, float y) {
  return para != nullptr ? hit_test_paragraph(*para, box_width, x, y) : 0u;
}

}  // namespace nv::qt
