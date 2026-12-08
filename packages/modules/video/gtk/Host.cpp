// Real GTK4 GStreamer 1.0 Direct-FFI Video host (`0x001C`, `surface_scoped = true`).
// Uses `playbin3` (fallback `playbin`) + `gtk4paintablesink` (fallback `appsink`), `GstBus` watch,
// and `g_timeout_add` progress timer (completely disabled when `progress_interval_ms == 0`).
#include <nv/video/gtk/host.hpp>

#include <nv/video/helpers.hpp>
#include <nv/video/validation.hpp>

#if defined(NV_HAS_GSTREAMER) && NV_HAS_GSTREAMER
#include <gst/gst.h>
#include <gst/video/video.h>
#endif

#include <cmath>
#include <mutex>
#include <string>
#include <utility>

namespace nv::video_gtk {

namespace hy = nv::hybrid;
namespace vid = nv::video_cxx;

struct GtkVideoSession {
  ~GtkVideoSession() {
    if (picture != nullptr) {
      g_object_remove_weak_pointer(G_OBJECT(picture), reinterpret_cast<gpointer*>(&picture));
      picture = nullptr;
    }
  }

  uint32_t session_id = 0u;
  NvSurfaceToken owner{0u, 0u};
  std::weak_ptr<GtkVideoRegistry> registry;
  hy::VideoPlaybackSnapshot snapshot{};
  uint32_t progress_interval_ms = 0u;
  bool autoplay = false;
  bool ready_emitted = false;
  bool initial_rate_applied = false;
  GtkWidget* picture = nullptr;
#if defined(NV_HAS_GSTREAMER) && NV_HAS_GSTREAMER
  GstElement* pipeline = nullptr;
  GstElement* video_sink = nullptr;
  GdkPaintable* paintable = nullptr;
  guint bus_watch_id = 0u;
  guint progress_timer_id = 0u;
#endif
};

namespace {
void clear_session_picture(GtkVideoSession& s, bool clear_paintable) noexcept {
  if (s.picture != nullptr) {
    GtkWidget* prev = s.picture;
    g_object_remove_weak_pointer(G_OBJECT(prev), reinterpret_cast<gpointer*>(&s.picture));
    s.picture = nullptr;
    if (clear_paintable && GTK_IS_PICTURE(prev)) {
      gtk_picture_set_paintable(GTK_PICTURE(prev), nullptr);
    }
  }
}

#if defined(NV_HAS_GSTREAMER) && NV_HAS_GSTREAMER
void bind_session_picture(GtkVideoSession& s, GtkWidget* picture) noexcept {
  if (s.picture == picture) return;
  clear_session_picture(s, true);
  if (picture != nullptr) {
    s.picture = picture;
    g_object_add_weak_pointer(G_OBJECT(picture), reinterpret_cast<gpointer*>(&s.picture));
  }
}
#endif
}  // namespace

class GtkVideoRegistry : public std::enable_shared_from_this<GtkVideoRegistry> {
 public:
  ~GtkVideoRegistry() { teardown_all(); }

  void set_sink(NvDirectEventSink sink) noexcept {
    std::lock_guard<std::mutex> lock(sink_mu_);
    sink_ = sink;
  }

  [[nodiscard]] NvDirectEventSink sink() const noexcept {
    std::lock_guard<std::mutex> lock(sink_mu_);
    return sink_;
  }

  void teardown_session(const std::shared_ptr<GtkVideoSession>& s) noexcept {
    if (!s) return;
#if defined(NV_HAS_GSTREAMER) && NV_HAS_GSTREAMER
    if (s->progress_timer_id != 0u) {
      g_source_remove(s->progress_timer_id);
      s->progress_timer_id = 0u;
    }
    if (s->bus_watch_id != 0u) {
      g_source_remove(s->bus_watch_id);
      s->bus_watch_id = 0u;
    }
    clear_session_picture(*s, true);
    if (s->pipeline != nullptr) {
      gst_element_set_state(s->pipeline, GST_STATE_NULL);
      gst_object_unref(s->pipeline);
      s->pipeline = nullptr;
    }
    if (s->video_sink != nullptr) {
      gst_object_unref(s->video_sink);
      s->video_sink = nullptr;
    }
    if (s->paintable != nullptr) {
      g_object_unref(s->paintable);
      s->paintable = nullptr;
    }
#else
    clear_session_picture(*s, false);
#endif
  }

  void teardown_all() noexcept {
    for (auto& s : sessions_.take_all()) teardown_session(s);
  }

  vid::SessionTable<GtkVideoSession> sessions_;

 private:
  mutable std::mutex sink_mu_;
  NvDirectEventSink sink_{nullptr, nullptr};
};

#if defined(NV_HAS_GSTREAMER) && NV_HAS_GSTREAMER
namespace {

bool ensure_gst_initialized() noexcept {
  static const bool kReady = []() noexcept {
    return gst_init_check(nullptr, nullptr, nullptr) != FALSE;
  }();
  return kReady;
}

void emit_state(const std::shared_ptr<GtkVideoRegistry>& reg, GtkVideoSession& s,
                hy::VideoPlaybackState next) noexcept {
  if (s.snapshot.state == next) return;
  s.snapshot.state = next;
  const NvDirectEventSink sink = reg->sink();
  if (sink.emit_fn != nullptr && s.owner.surface_id != 0u) {
    (void)hy::VideoHostRegistration::pushStateChanged(sink, s.owner, s.session_id, next);
  }
}

void query_live_metrics(GtkVideoSession& s) noexcept {
  if (s.pipeline == nullptr) return;
  gint64 pos = 0;
  if (gst_element_query_position(s.pipeline, GST_FORMAT_TIME, &pos)) {
    s.snapshot.positionMs = vid::ns_to_clamped_ms(pos);
  }
  gint64 dur = 0;
  if (gst_element_query_duration(s.pipeline, GST_FORMAT_TIME, &dur)) {
    s.snapshot.durationMs = vid::ns_to_clamped_ms(dur);
  }
  GstQuery* q = gst_query_new_buffering(GST_FORMAT_TIME);
  if (gst_element_query(s.pipeline, q)) {
    gint64 start = 0;
    gint64 stop = 0;
    gst_query_parse_buffering_range(q, nullptr, &start, &stop, nullptr);
    if (stop > 0) s.snapshot.bufferedMs = vid::ns_to_clamped_ms(stop);
  }
  gst_query_unref(q);
}

void query_video_dimensions(GtkVideoSession& s) noexcept {
  if (s.paintable != nullptr) {
    const int w = gdk_paintable_get_intrinsic_width(s.paintable);
    const int h = gdk_paintable_get_intrinsic_height(s.paintable);
    if (w > 0 && h > 0) {
      s.snapshot.videoWidth = static_cast<uint32_t>(w);
      s.snapshot.videoHeight = static_cast<uint32_t>(h);
      return;
    }
  }
  if (s.video_sink == nullptr) return;
  GstPad* pad = gst_element_get_static_pad(s.video_sink, "sink");
  if (pad == nullptr) return;
  GstCaps* caps = gst_pad_get_current_caps(pad);
  if (caps != nullptr) {
    GstVideoInfo info;
    if (gst_video_info_from_caps(&info, caps)) {
      s.snapshot.videoWidth = static_cast<uint32_t>(GST_VIDEO_INFO_WIDTH(&info));
      s.snapshot.videoHeight = static_cast<uint32_t>(GST_VIDEO_INFO_HEIGHT(&info));
    }
    gst_caps_unref(caps);
  }
  gst_object_unref(pad);
}

void seek_with_rate(GstElement* pipeline, float rate, gint64 ns, GstSeekFlags flags) noexcept {
  if (pipeline == nullptr) return;
  (void)gst_element_seek(pipeline, static_cast<gdouble>(rate), GST_FORMAT_TIME, flags,
                         GST_SEEK_TYPE_SET, ns, GST_SEEK_TYPE_NONE, GST_CLOCK_TIME_NONE);
}

void destroy_weak_session(gpointer p) {
  delete static_cast<std::weak_ptr<GtkVideoSession>*>(p);
}

gboolean on_progress_tick(gpointer data) {
  auto* weak = static_cast<std::weak_ptr<GtkVideoSession>*>(data);
  auto s = weak != nullptr ? weak->lock() : nullptr;
  if (!s) return G_SOURCE_REMOVE;
  if (s->progress_interval_ms == 0u || s->pipeline == nullptr) {
    s->progress_timer_id = 0u;
    return G_SOURCE_REMOVE;
  }
  auto reg = s->registry.lock();
  if (!reg) {
    s->progress_timer_id = 0u;
    return G_SOURCE_REMOVE;
  }
  query_live_metrics(*s);
  const NvDirectEventSink sink = reg->sink();
  if (sink.emit_fn != nullptr && s->owner.surface_id != 0u) {
    (void)hy::VideoHostRegistration::pushProgress(sink, s->owner, s->session_id,
                                                  s->snapshot.positionMs, s->snapshot.durationMs,
                                                  s->snapshot.bufferedMs);
  }
  return G_SOURCE_CONTINUE;
}

void sync_progress_timer(const std::shared_ptr<GtkVideoSession>& s) noexcept {
  if (!s) return;
  if (s->progress_timer_id != 0u) {
    g_source_remove(s->progress_timer_id);
    s->progress_timer_id = 0u;
  }
  if (s->progress_interval_ms > 0u) {
    s->progress_timer_id = g_timeout_add_full(
        G_PRIORITY_DEFAULT, s->progress_interval_ms, &on_progress_tick,
        new std::weak_ptr<GtkVideoSession>(s), &destroy_weak_session);
  }
}

gboolean on_bus_message(GstBus*, GstMessage* msg, gpointer data) {
  auto* weak = static_cast<std::weak_ptr<GtkVideoSession>*>(data);
  auto s = weak != nullptr ? weak->lock() : nullptr;
  if (!s) return G_SOURCE_REMOVE;
  if (msg == nullptr) return G_SOURCE_CONTINUE;
  auto reg = s->registry.lock();
  if (!reg) {
    s->bus_watch_id = 0u;
    return G_SOURCE_REMOVE;
  }

  switch (GST_MESSAGE_TYPE(msg)) {
    case GST_MESSAGE_ASYNC_DONE: {
      query_live_metrics(*s);
      query_video_dimensions(*s);
      if (!s->initial_rate_applied) {
        s->initial_rate_applied = true;
        if (std::abs(s->snapshot.playbackRate - 1.0f) > 1e-4f && s->pipeline != nullptr) {
          gint64 pos = 0;
          (void)gst_element_query_position(s->pipeline, GST_FORMAT_TIME, &pos);
          seek_with_rate(s->pipeline, s->snapshot.playbackRate, pos,
                         static_cast<GstSeekFlags>(GST_SEEK_FLAG_FLUSH | GST_SEEK_FLAG_ACCURATE));
        }
      }
      if (!s->ready_emitted) {
        s->ready_emitted = true;
        const NvDirectEventSink sink = reg->sink();
        if (sink.emit_fn != nullptr && s->owner.surface_id != 0u) {
          (void)hy::VideoHostRegistration::pushReady(sink, s->owner, s->session_id,
                                                     s->snapshot.durationMs, s->snapshot.videoWidth,
                                                     s->snapshot.videoHeight);
        }
        emit_state(reg, *s, s->autoplay ? hy::VideoPlaybackState::Playing
                                        : hy::VideoPlaybackState::Ready);
      }
      break;
    }
    case GST_MESSAGE_STATE_CHANGED: {
      if (GST_MESSAGE_SRC(msg) == GST_OBJECT(s->pipeline)) {
        GstState new_state = GST_STATE_NULL;
        gst_message_parse_state_changed(msg, nullptr, &new_state, nullptr);
        if (new_state == GST_STATE_PLAYING) {
          emit_state(reg, *s, hy::VideoPlaybackState::Playing);
        } else if (new_state == GST_STATE_PAUSED && s->ready_emitted) {
          emit_state(reg, *s, hy::VideoPlaybackState::Paused);
        }
      }
      break;
    }
    case GST_MESSAGE_BUFFERING: {
      gint pct = 100;
      gst_message_parse_buffering(msg, &pct);
      if (pct < 100) {
        emit_state(reg, *s, hy::VideoPlaybackState::Buffering);
      }
      break;
    }
    case GST_MESSAGE_EOS: {
      if (s->snapshot.looping && s->pipeline != nullptr) {
        seek_with_rate(s->pipeline, s->snapshot.playbackRate, 0,
                       static_cast<GstSeekFlags>(GST_SEEK_FLAG_FLUSH | GST_SEEK_FLAG_KEY_UNIT));
        gst_element_set_state(s->pipeline, GST_STATE_PLAYING);
      } else {
        emit_state(reg, *s, hy::VideoPlaybackState::Ended);
        const NvDirectEventSink sink = reg->sink();
        if (sink.emit_fn != nullptr && s->owner.surface_id != 0u) {
          (void)hy::VideoHostRegistration::pushEnded(sink, s->owner, s->session_id);
        }
      }
      break;
    }
    case GST_MESSAGE_ERROR: {
      GError* err = nullptr;
      gst_message_parse_error(msg, &err, nullptr);
      emit_state(reg, *s, hy::VideoPlaybackState::Failed);
      const NvDirectEventSink sink = reg->sink();
      if (sink.emit_fn != nullptr && s->owner.surface_id != 0u) {
        const int32_t code = err != nullptr ? static_cast<int32_t>(err->code) : -1;
        const char* text = (err != nullptr && err->message != nullptr) ? err->message
                                                                       : "GStreamer playback error";
        (void)hy::VideoHostRegistration::pushError(sink, s->owner, s->session_id, code, text);
      }
      if (err != nullptr) g_error_free(err);
      break;
    }
    default:
      break;
  }
  return G_SOURCE_CONTINUE;
}

}  // namespace
#endif  // NV_HAS_GSTREAMER

std::shared_ptr<GtkVideoRegistry> shared_registry() {
  static auto* const kShared = new std::shared_ptr<GtkVideoRegistry>(
      std::make_shared<GtkVideoRegistry>());
  return *kShared;
}

std::shared_ptr<GtkVideoRegistry> create_isolated_registry() {
  return std::make_shared<GtkVideoRegistry>();
}

bool attach_session_picture(const std::shared_ptr<GtkVideoRegistry>& registry, uint32_t session_id,
                            GtkWidget* picture) noexcept {
  if (!registry || picture == nullptr || !GTK_IS_PICTURE(picture) || session_id == 0u) {
    return false;
  }
  auto s = registry->sessions_.find_any(session_id);
  if (!s) return false;
#if defined(NV_HAS_GSTREAMER) && NV_HAS_GSTREAMER
  bind_session_picture(*s, picture);
  gtk_picture_set_paintable(GTK_PICTURE(picture), s->paintable);
  return true;
#else
  return false;
#endif
}

void detach_session_picture(const std::shared_ptr<GtkVideoRegistry>& registry, uint32_t session_id,
                            GtkWidget* picture) noexcept {
  if (!registry || session_id == 0u) return;
  auto s = registry->sessions_.find_any(session_id);
  if (!s) return;
  if (picture == nullptr || s->picture == picture) {
    clear_session_picture(*s, true);
#if defined(NV_HAS_GSTREAMER) && NV_HAS_GSTREAMER
    if (!s->snapshot.allowBackgroundAudio && s->pipeline != nullptr) {
      gst_element_set_state(s->pipeline, GST_STATE_PAUSED);
    }
#endif
  }
}

size_t registry_session_count(const std::shared_ptr<GtkVideoRegistry>& registry) noexcept {
  return registry ? registry->sessions_.count() : 0u;
}

GtkVideoHost::GtkVideoHost() : GtkVideoHost(shared_registry()) {}

GtkVideoHost::GtkVideoHost(std::shared_ptr<GtkVideoRegistry> registry)
    : registry_(registry ? std::move(registry) : create_isolated_registry()) {}

GtkVideoHost::~GtkVideoHost() { set_event_sink(NvDirectEventSink{nullptr, nullptr}); }

void GtkVideoHost::set_event_sink(NvDirectEventSink sink) noexcept {
  if (registry_) registry_->set_sink(sink);
}

hy::VideoCapabilities GtkVideoHost::capabilities(NvSurfaceToken) {
#if defined(NV_HAS_GSTREAMER) && NV_HAS_GSTREAMER
  if (ensure_gst_initialized()) {
    return vid::make_supported_capabilities(true, false, true, false);
  }
#endif
  return vid::make_unsupported_capabilities();
}

uint32_t GtkVideoHost::createSession(NvSurfaceToken surface, const hy::VideoPlayerConfig& config) {
  const auto vc = vid::validate_config_or_throw(config);
#if defined(NV_HAS_GSTREAMER) && NV_HAS_GSTREAMER
  if (!ensure_gst_initialized()) {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "GStreamer initialization failed");
  }
  GstElement* pipeline = gst_element_factory_make("playbin3", nullptr);
  if (pipeline == nullptr) pipeline = gst_element_factory_make("playbin", nullptr);
  if (pipeline == nullptr) {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED,
                                "GStreamer playbin3/playbin element unavailable");
  }

  GdkPaintable* paintable = nullptr;
  GstElement* vsink = gst_element_factory_make("gtk4paintablesink", nullptr);
  if (vsink != nullptr) {
    g_object_get(vsink, "paintable", &paintable, nullptr);
    g_object_set(pipeline, "video-sink", vsink, nullptr);
  } else if (GstElement* appsink = gst_element_factory_make("appsink", nullptr)) {
    g_object_set(appsink, "drop", TRUE, "max-buffers", 1u, nullptr);
    g_object_set(pipeline, "video-sink", appsink, nullptr);
    vsink = appsink;
  }

  auto s = std::make_shared<GtkVideoSession>();
  s->registry = registry_;
  s->snapshot = vid::make_initial_snapshot(config, vc.volume, vc.playback_rate);
  s->progress_interval_ms = config.progressIntervalMs;
  s->autoplay = config.autoplay;
  s->pipeline = pipeline;
  if (vsink != nullptr) s->video_sink = GST_ELEMENT(gst_object_ref(vsink));
  s->paintable = paintable;

  g_object_set(pipeline, "uri", vc.source_uri.c_str(), "volume", static_cast<gdouble>(vc.volume),
               "mute", config.muted ? TRUE : FALSE, nullptr);

  GstBus* bus = gst_element_get_bus(pipeline);
  if (bus != nullptr) {
    s->bus_watch_id = gst_bus_add_watch_full(
        bus, G_PRIORITY_DEFAULT, &on_bus_message, new std::weak_ptr<GtkVideoSession>(s),
        &destroy_weak_session);
    gst_object_unref(bus);
  }
  const uint32_t sid = registry_->sessions_.insert(surface, s);
  sync_progress_timer(s);
  gst_element_set_state(pipeline, config.autoplay ? GST_STATE_PLAYING : GST_STATE_PAUSED);
  return sid;
#else
  (void)surface;
  (void)vc;
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED,
                              "GStreamer 1.0 (gstreamer-1.0) is not installed on this host");
#endif
}

void GtkVideoHost::closeSession(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.take_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  registry_->teardown_session(s);
}

void GtkVideoHost::setSource(NvSurfaceToken surface, uint32_t sessionId, std::string_view uri) {
  const std::string clean = vid::validate_uri_or_throw(uri);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
#if defined(NV_HAS_GSTREAMER) && NV_HAS_GSTREAMER
  gst_element_set_state(s->pipeline, GST_STATE_READY);
  s->ready_emitted = false;
  s->initial_rate_applied = false;
  s->snapshot.positionMs = 0u;
  s->snapshot.durationMs = 0u;
  s->snapshot.bufferedMs = 0u;
  s->snapshot.videoWidth = 0u;
  s->snapshot.videoHeight = 0u;
  emit_state(registry_, *s, hy::VideoPlaybackState::Loading);
  g_object_set(s->pipeline, "uri", clean.c_str(), nullptr);
  gst_element_set_state(s->pipeline, s->autoplay ? GST_STATE_PLAYING : GST_STATE_PAUSED);
#else
  (void)clean;
#endif
}

void GtkVideoHost::play(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
#if defined(NV_HAS_GSTREAMER) && NV_HAS_GSTREAMER
  gst_element_set_state(s->pipeline, GST_STATE_PLAYING);
#endif
}

void GtkVideoHost::pause(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
#if defined(NV_HAS_GSTREAMER) && NV_HAS_GSTREAMER
  gst_element_set_state(s->pipeline, GST_STATE_PAUSED);
#endif
}

void GtkVideoHost::seekMs(NvSurfaceToken surface, uint32_t sessionId, uint64_t positionMs) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  s->snapshot.positionMs = positionMs;
#if defined(NV_HAS_GSTREAMER) && NV_HAS_GSTREAMER
  const gint64 ns = vid::ms_to_clamped_ns(positionMs);
  seek_with_rate(s->pipeline, s->snapshot.playbackRate, ns,
                 static_cast<GstSeekFlags>(GST_SEEK_FLAG_FLUSH | GST_SEEK_FLAG_KEY_UNIT));
#endif
}

void GtkVideoHost::setVolume(NvSurfaceToken surface, uint32_t sessionId, float volume) {
  const float clamped = vid::validate_volume_or_throw(volume);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  s->snapshot.volume = clamped;
#if defined(NV_HAS_GSTREAMER) && NV_HAS_GSTREAMER
  g_object_set(s->pipeline, "volume", static_cast<gdouble>(clamped), nullptr);
#endif
}

void GtkVideoHost::setMuted(NvSurfaceToken surface, uint32_t sessionId, bool muted) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  s->snapshot.muted = muted;
#if defined(NV_HAS_GSTREAMER) && NV_HAS_GSTREAMER
  g_object_set(s->pipeline, "mute", muted ? TRUE : FALSE, nullptr);
#endif
}

void GtkVideoHost::setLooping(NvSurfaceToken surface, uint32_t sessionId, bool looping) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  s->snapshot.looping = looping;
}

void GtkVideoHost::setPlaybackRate(NvSurfaceToken surface, uint32_t sessionId, float rate) {
  const float clamped = vid::validate_rate_or_throw(rate);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  s->snapshot.playbackRate = clamped;
#if defined(NV_HAS_GSTREAMER) && NV_HAS_GSTREAMER
  gint64 pos = 0;
  (void)gst_element_query_position(s->pipeline, GST_FORMAT_TIME, &pos);
  seek_with_rate(s->pipeline, clamped, pos,
                 static_cast<GstSeekFlags>(GST_SEEK_FLAG_FLUSH | GST_SEEK_FLAG_ACCURATE));
#endif
}

void GtkVideoHost::setAllowBackgroundAudio(NvSurfaceToken surface, uint32_t sessionId, bool allow) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  s->snapshot.allowBackgroundAudio = allow;
}

void GtkVideoHost::setProgressIntervalMs(NvSurfaceToken surface, uint32_t sessionId,
                                         uint32_t intervalMs) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  s->progress_interval_ms = intervalMs;
#if defined(NV_HAS_GSTREAMER) && NV_HAS_GSTREAMER
  sync_progress_timer(s);
#endif
}

hy::VideoPlaybackSnapshot GtkVideoHost::playbackState(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
#if defined(NV_HAS_GSTREAMER) && NV_HAS_GSTREAMER
  query_live_metrics(*s);
#endif
  return s->snapshot;
}

void GtkVideoHost::onSurfaceTeardown(NvSurfaceToken surface) noexcept {
  if (!registry_) return;
  for (auto& s : registry_->sessions_.take_by_surface(surface)) {
    registry_->teardown_session(s);
  }
}

}  // namespace nv::video_gtk
