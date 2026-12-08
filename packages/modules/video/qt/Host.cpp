// Real Qt 6 MultimediaWidgets Direct-FFI Video host (`0x001C`, `surface_scoped = true`).
// Backed by `QMediaPlayer` + `QAudioOutput` + `QVideoWidget` when `NV_HAS_QT_MULTIMEDIA == 1`,
// or honest `supported = false` / `NV_MOD_UNSUPPORTED` otherwise.
#include <nv/video/qt/host.hpp>

#include <nv/video/helpers.hpp>
#include <nv/video/nv_video_tables.generated.h>
#include <nv/video/validation.hpp>

#include <QPointer>
#include <QWidget>

#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
#include <QAudioOutput>
#include <QElapsedTimer>
#include <QLayout>
#include <QMediaMetaData>
#include <QMediaPlayer>
#include <QSize>
#include <QUrl>
#include <QVideoWidget>
#endif

#include <algorithm>
#include <mutex>
#include <string>
#include <utility>

namespace nv::video_qt {

namespace hy = nv::hybrid;
namespace vid = nv::video_cxx;

struct QtVideoSession {
  uint32_t session_id = 0u;
  NvSurfaceToken owner{0u, 0u};
  std::weak_ptr<QtVideoRegistry> registry;
  hy::VideoPlaybackSnapshot snapshot{};
  vid::ProgressThrottle progress_throttle{};
  bool autoplay = false;
  bool ready_emitted = false;
  QPointer<QWidget> container;
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  QElapsedTimer clock;
  QPointer<QMediaPlayer> player;
  QPointer<QAudioOutput> audio;
  QPointer<QVideoWidget> video_widget;
#endif
};

class QtVideoRegistry : public std::enable_shared_from_this<QtVideoRegistry> {
 public:
  ~QtVideoRegistry() { teardown_all(); }

  void set_sink(NvDirectEventSink sink) noexcept {
    std::lock_guard<std::mutex> lock(sink_mu_);
    sink_ = sink;
  }

  [[nodiscard]] NvDirectEventSink sink() const noexcept {
    std::lock_guard<std::mutex> lock(sink_mu_);
    return sink_;
  }

  void teardown_session(const std::shared_ptr<QtVideoSession>& s) noexcept {
    if (!s) return;
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
    if (!s->player.isNull()) {
      s->player->disconnect();
      s->player->stop();
      s->player->setVideoOutput(nullptr);
      s->player->setAudioOutput(nullptr);
      s->player->deleteLater();
      s->player.clear();
    }
    if (!s->audio.isNull()) {
      s->audio->deleteLater();
      s->audio.clear();
    }
    if (!s->video_widget.isNull()) {
      QVideoWidget* vw = s->video_widget.data();
      if (QWidget* p = vw->parentWidget(); p != nullptr && p->layout() != nullptr) {
        p->layout()->removeWidget(vw);
      }
      vw->setParent(nullptr);
      vw->hide();
      vw->deleteLater();
      s->video_widget.clear();
    }
#endif
    s->container.clear();
  }

  void teardown_all() noexcept {
    for (auto& s : sessions_.take_all()) teardown_session(s);
  }

  vid::SessionTable<QtVideoSession> sessions_;

 private:
  mutable std::mutex sink_mu_;
  NvDirectEventSink sink_{nullptr, nullptr};
};

#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
namespace {

Qt::AspectRatioMode to_qt_aspect(uint32_t fit) noexcept {
  switch (fit) {
    case NV_VIDEO_RESIZE_MODE_COVER: return Qt::KeepAspectRatioByExpanding;
    case NV_VIDEO_RESIZE_MODE_FILL: return Qt::IgnoreAspectRatio;
    default: return Qt::KeepAspectRatio;
  }
}

void emit_state(const std::shared_ptr<QtVideoRegistry>& reg, QtVideoSession& s,
                hy::VideoPlaybackState next) noexcept {
  if (s.snapshot.state == next) return;
  s.snapshot.state = next;
  const NvDirectEventSink sink = reg->sink();
  if (sink.emit_fn != nullptr && s.owner.surface_id != 0u) {
    (void)hy::VideoHostRegistration::pushStateChanged(sink, s.owner, s.session_id, next);
  }
}

void sync_metadata(QtVideoSession& s) noexcept {
  if (s.player.isNull()) return;
  const qint64 dur = s.player->duration();
  if (dur > 0) s.snapshot.durationMs = static_cast<uint64_t>(dur);
  const QSize res = s.player->metaData().value(QMediaMetaData::Resolution).toSize();
  if (res.isValid() && res.width() > 0 && res.height() > 0) {
    s.snapshot.videoWidth = static_cast<uint32_t>(res.width());
    s.snapshot.videoHeight = static_cast<uint32_t>(res.height());
  }
}

}  // namespace
#endif  // NV_HAS_QT_MULTIMEDIA

std::shared_ptr<QtVideoRegistry> shared_registry() {
  static auto* const kShared = new std::shared_ptr<QtVideoRegistry>(
      std::make_shared<QtVideoRegistry>());
  return *kShared;
}

std::shared_ptr<QtVideoRegistry> create_isolated_registry() {
  return std::make_shared<QtVideoRegistry>();
}

bool attach_session_widget(const std::shared_ptr<QtVideoRegistry>& registry, uint32_t session_id,
                           QWidget* container, uint32_t fit) noexcept {
  if (!registry || container == nullptr || session_id == 0u) return false;
  auto s = registry->sessions_.find_any(session_id);
  if (!s) return false;
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  if (s->video_widget.isNull()) return false;
  QVideoWidget* vw = s->video_widget.data();
  vw->setAspectRatioMode(to_qt_aspect(fit));
  if (vw->parentWidget() != container) {
    if (QWidget* prev = vw->parentWidget(); prev != nullptr && prev->layout() != nullptr) {
      prev->layout()->removeWidget(vw);
    }
    vw->setParent(container);
    if (QLayout* lay = container->layout(); lay != nullptr) {
      lay->addWidget(vw);
    } else {
      vw->setGeometry(container->rect());
    }
    vw->show();
  }
  s->container = container;
  return true;
#else
  (void)fit;
  return false;
#endif
}

void detach_session_widget(const std::shared_ptr<QtVideoRegistry>& registry, uint32_t session_id,
                           QWidget* container) noexcept {
  if (!registry || session_id == 0u) return;
  auto s = registry->sessions_.find_any(session_id);
  if (!s) return;
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  if (!s->video_widget.isNull() && (container == nullptr || s->container == container)) {
    QVideoWidget* vw = s->video_widget.data();
    if (QWidget* prev = vw->parentWidget(); prev != nullptr && prev->layout() != nullptr) {
      prev->layout()->removeWidget(vw);
    }
    vw->setParent(nullptr);
    vw->hide();
    s->container.clear();
    if (!s->snapshot.allowBackgroundAudio && !s->player.isNull()) {
      s->player->pause();
    }
  }
#else
  (void)container;
  s->container.clear();
#endif
}

size_t registry_session_count(const std::shared_ptr<QtVideoRegistry>& registry) noexcept {
  return registry ? registry->sessions_.count() : 0u;
}

QtVideoHost::QtVideoHost() : QtVideoHost(shared_registry()) {}

QtVideoHost::QtVideoHost(std::shared_ptr<QtVideoRegistry> registry)
    : registry_(registry ? std::move(registry) : create_isolated_registry()) {}

QtVideoHost::~QtVideoHost() { set_event_sink(NvDirectEventSink{nullptr, nullptr}); }

void QtVideoHost::set_event_sink(NvDirectEventSink sink) noexcept {
  if (registry_) registry_->set_sink(sink);
}

hy::VideoCapabilities QtVideoHost::capabilities(NvSurfaceToken) {
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  return vid::make_supported_capabilities(true, false, true, false);
#else
  return vid::make_unsupported_capabilities();
#endif
}

uint32_t QtVideoHost::createSession(NvSurfaceToken surface, const hy::VideoPlayerConfig& config) {
  const auto vc = vid::validate_config_or_throw(config);
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  auto s = std::make_shared<QtVideoSession>();
  s->registry = registry_;
  s->snapshot = vid::make_initial_snapshot(config, vc.volume, vc.playback_rate);
  s->progress_throttle.set_interval(config.progressIntervalMs);
  s->autoplay = config.autoplay;
  s->clock.start();

  auto* player = new QMediaPlayer();
  auto* audio = new QAudioOutput();
  auto* video_widget = new QVideoWidget();
  audio->setVolume(vc.volume);
  audio->setMuted(config.muted);
  player->setAudioOutput(audio);
  player->setVideoOutput(video_widget);
  player->setLoops(config.looping ? QMediaPlayer::Infinite : 1);
  player->setPlaybackRate(static_cast<qreal>(vc.playback_rate));

  s->player = player;
  s->audio = audio;
  s->video_widget = video_widget;

  std::weak_ptr<QtVideoSession> weak_s = s;
  QObject::connect(player, &QMediaPlayer::metaDataChanged, player, [weak_s]() {
    if (auto sess = weak_s.lock()) sync_metadata(*sess);
  });

  QObject::connect(player, &QMediaPlayer::mediaStatusChanged, player,
                   [weak_s](QMediaPlayer::MediaStatus st) {
                     auto sess = weak_s.lock();
                     if (!sess) return;
                     auto reg = sess->registry.lock();
                     if (!reg) return;
                     sync_metadata(*sess);
                     switch (st) {
                       case QMediaPlayer::LoadingMedia:
                         emit_state(reg, *sess, hy::VideoPlaybackState::Loading);
                         break;
                       case QMediaPlayer::StalledMedia:
                       case QMediaPlayer::BufferingMedia:
                         emit_state(reg, *sess, hy::VideoPlaybackState::Buffering);
                         break;
                       case QMediaPlayer::LoadedMedia:
                       case QMediaPlayer::BufferedMedia:
                         if (!sess->ready_emitted) {
                           sess->ready_emitted = true;
                           const NvDirectEventSink sink = reg->sink();
                           if (sink.emit_fn != nullptr && sess->owner.surface_id != 0u) {
                             (void)hy::VideoHostRegistration::pushReady(
                                 sink, sess->owner, sess->session_id, sess->snapshot.durationMs,
                                 sess->snapshot.videoWidth, sess->snapshot.videoHeight);
                           }
                           emit_state(reg, *sess,
                                      sess->autoplay ? hy::VideoPlaybackState::Playing
                                                     : hy::VideoPlaybackState::Ready);
                         }
                         break;
                       case QMediaPlayer::EndOfMedia:
                         if (!sess->snapshot.looping) {
                           emit_state(reg, *sess, hy::VideoPlaybackState::Ended);
                           const NvDirectEventSink sink = reg->sink();
                           if (sink.emit_fn != nullptr && sess->owner.surface_id != 0u) {
                             (void)hy::VideoHostRegistration::pushEnded(sink, sess->owner,
                                                                        sess->session_id);
                           }
                         }
                         break;
                       case QMediaPlayer::InvalidMedia:
                         emit_state(reg, *sess, hy::VideoPlaybackState::Failed);
                         break;
                       default:
                         break;
                     }
                   });

  QObject::connect(player, &QMediaPlayer::playbackStateChanged, player,
                   [weak_s](QMediaPlayer::PlaybackState ps) {
                     auto sess = weak_s.lock();
                     if (!sess) return;
                     auto reg = sess->registry.lock();
                     if (!reg) return;
                     if (ps == QMediaPlayer::PlayingState) {
                       emit_state(reg, *sess, hy::VideoPlaybackState::Playing);
                     } else if (ps == QMediaPlayer::PausedState) {
                       emit_state(reg, *sess, hy::VideoPlaybackState::Paused);
                     }
                   });

  QObject::connect(player, &QMediaPlayer::errorOccurred, player,
                   [weak_s](QMediaPlayer::Error err, const QString& msg) {
                     auto sess = weak_s.lock();
                     if (!sess) return;
                     auto reg = sess->registry.lock();
                     if (!reg) return;
                     emit_state(reg, *sess, hy::VideoPlaybackState::Failed);
                     const NvDirectEventSink sink = reg->sink();
                     if (sink.emit_fn != nullptr && sess->owner.surface_id != 0u) {
                       const std::string text =
                           msg.isEmpty() ? "QMediaPlayer playback error" : msg.toStdString();
                       (void)hy::VideoHostRegistration::pushError(
                           sink, sess->owner, sess->session_id, static_cast<int32_t>(err), text);
                     }
                   });

  QObject::connect(player, &QMediaPlayer::positionChanged, player, [weak_s](qint64 pos) {
    auto sess = weak_s.lock();
    if (!sess) return;
    sess->snapshot.positionMs = pos > 0 ? static_cast<uint64_t>(pos) : 0u;
    if (!sess->player.isNull()) {
      const qint64 dur = sess->player->duration();
      if (dur > 0) {
        sess->snapshot.durationMs = static_cast<uint64_t>(dur);
        const float buf = std::clamp(sess->player->bufferProgress(), 0.0f, 1.0f);
        sess->snapshot.bufferedMs = static_cast<uint64_t>(static_cast<double>(dur) * buf);
      }
    }
    if (!sess->progress_throttle.enabled()) return;
    const uint64_t now_ms = static_cast<uint64_t>(std::max<qint64>(0, sess->clock.elapsed()));
    if (!sess->progress_throttle.should_emit(now_ms)) return;
    auto reg = sess->registry.lock();
    if (!reg) return;
    const NvDirectEventSink sink = reg->sink();
    if (sink.emit_fn != nullptr && sess->owner.surface_id != 0u) {
      (void)hy::VideoHostRegistration::pushProgress(
          sink, sess->owner, sess->session_id, sess->snapshot.positionMs, sess->snapshot.durationMs,
          sess->snapshot.bufferedMs);
    }
  });

  const uint32_t sid = registry_->sessions_.insert(surface, s);
  player->setSource(QUrl(QString::fromStdString(vc.source_uri)));
  if (config.autoplay) player->play();
  return sid;
#else
  (void)surface;
  (void)vc;
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED,
                              "Qt6::MultimediaWidgets is not installed on this host");
#endif
}

void QtVideoHost::closeSession(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.take_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  registry_->teardown_session(s);
}

void QtVideoHost::setSource(NvSurfaceToken surface, uint32_t sessionId, std::string_view uri) {
  const std::string clean = vid::validate_uri_or_throw(uri);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  s->ready_emitted = false;
  s->snapshot.positionMs = 0u;
  s->snapshot.durationMs = 0u;
  s->snapshot.bufferedMs = 0u;
  s->snapshot.videoWidth = 0u;
  s->snapshot.videoHeight = 0u;
  emit_state(registry_, *s, hy::VideoPlaybackState::Loading);
  if (!s->player.isNull()) {
    s->player->setSource(QUrl(QString::fromStdString(clean)));
    if (s->autoplay) s->player->play();
  }
#else
  (void)clean;
#endif
}

void QtVideoHost::play(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  if (!s->player.isNull()) s->player->play();
#endif
}

void QtVideoHost::pause(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  if (!s->player.isNull()) s->player->pause();
#endif
}

void QtVideoHost::seekMs(NvSurfaceToken surface, uint32_t sessionId, uint64_t positionMs) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  s->snapshot.positionMs = positionMs;
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  if (!s->player.isNull()) {
    const qint64 clamped = static_cast<qint64>(
        std::min<uint64_t>(positionMs, static_cast<uint64_t>(std::numeric_limits<qint64>::max())));
    s->player->setPosition(clamped);
  }
#endif
}

void QtVideoHost::setVolume(NvSurfaceToken surface, uint32_t sessionId, float volume) {
  const float clamped = vid::validate_volume_or_throw(volume);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  s->snapshot.volume = clamped;
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  if (!s->audio.isNull()) s->audio->setVolume(clamped);
#endif
}

void QtVideoHost::setMuted(NvSurfaceToken surface, uint32_t sessionId, bool muted) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  s->snapshot.muted = muted;
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  if (!s->audio.isNull()) s->audio->setMuted(muted);
#endif
}

void QtVideoHost::setLooping(NvSurfaceToken surface, uint32_t sessionId, bool looping) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  s->snapshot.looping = looping;
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  if (!s->player.isNull()) s->player->setLoops(looping ? QMediaPlayer::Infinite : 1);
#endif
}

void QtVideoHost::setPlaybackRate(NvSurfaceToken surface, uint32_t sessionId, float rate) {
  const float clamped = vid::validate_rate_or_throw(rate);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  s->snapshot.playbackRate = clamped;
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  if (!s->player.isNull()) s->player->setPlaybackRate(static_cast<qreal>(clamped));
#endif
}

void QtVideoHost::setAllowBackgroundAudio(NvSurfaceToken surface, uint32_t sessionId, bool allow) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  s->snapshot.allowBackgroundAudio = allow;
}

void QtVideoHost::setProgressIntervalMs(NvSurfaceToken surface, uint32_t sessionId,
                                        uint32_t intervalMs) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  s->progress_throttle.set_interval(intervalMs);
}

hy::VideoPlaybackSnapshot QtVideoHost::playbackState(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  if (!s->player.isNull()) {
    const qint64 pos = s->player->position();
    if (pos >= 0) s->snapshot.positionMs = static_cast<uint64_t>(pos);
    sync_metadata(*s);
  }
#endif
  return s->snapshot;
}

void QtVideoHost::onSurfaceTeardown(NvSurfaceToken surface) noexcept {
  if (!registry_) return;
  for (auto& s : registry_->sessions_.take_by_surface(surface)) {
    registry_->teardown_session(s);
  }
}

}  // namespace nv::video_qt
