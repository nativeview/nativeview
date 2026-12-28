// Real Qt 6 MultimediaWidgets Direct-FFI Video host (`0x001C`, `surface_scoped = true`).
// Backed by `QMediaPlayer` + `QAudioOutput` + `QVideoWidget` when `NV_HAS_QT_MULTIMEDIA == 1`,
// or honest `supported = false` / `NV_MOD_UNSUPPORTED` otherwise.
#include <nv/video/qt/host.hpp>

#include <nv/media_fit/placement.hpp>
#include <nv/video/helpers.hpp>
#include <nv/video/nv_video_tables.generated.h>
#include <nv/video/validation.hpp>

#include <QEvent>
#include <QObject>
#include <QPointer>
#include <QRegion>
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

struct QtVideoSession;

#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
class QtVideoResizeFilter : public QObject {
 public:
  explicit QtVideoResizeFilter(std::weak_ptr<QtVideoSession> session, QObject* parent = nullptr)
      : QObject(parent), session_(std::move(session)) {}

 protected:
  bool eventFilter(QObject* watched, QEvent* event) override;

 private:
  std::weak_ptr<QtVideoSession> session_;
};
#endif

struct QtVideoSession {
  uint32_t session_id = 0u;
  NvSurfaceToken owner{0u, 0u};
  std::weak_ptr<QtVideoRegistry> registry;
  hy::VideoPlaybackSnapshot snapshot{};
  vid::ProgressThrottle progress_throttle{};
  bool autoplay = false;
  bool ready_emitted = false;
  nv::media_fit::Framing framing{NV_IMAGE_FIT_CONTAIN};
  QPointer<QWidget> container;
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  QElapsedTimer clock;
  QPointer<QMediaPlayer> player;
  QPointer<QAudioOutput> audio;
  QPointer<QVideoWidget> video_widget;
  QPointer<QtVideoResizeFilter> resize_filter;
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
    if (!s->resize_filter.isNull()) {
      if (!s->container.isNull()) s->container->removeEventFilter(s->resize_filter.data());
      s->resize_filter->deleteLater();
      s->resize_filter.clear();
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
    nv::host::SessionRegistryOps::teardown_all(*this);
  }

  vid::SessionTable<QtVideoSession> sessions_;

 private:
  mutable std::mutex sink_mu_;
  NvDirectEventSink sink_{nullptr, nullptr};
};

#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
namespace {

Qt::AspectRatioMode to_qt_aspect(uint32_t image_fit) noexcept {
  switch (image_fit) {
    case NV_IMAGE_FIT_COVER: return Qt::KeepAspectRatioByExpanding;
    case NV_IMAGE_FIT_FILL: return Qt::IgnoreAspectRatio;
    default: return Qt::KeepAspectRatio;
  }
}

void apply_qt_video_framing(QtVideoSession& s, QWidget* container) noexcept {
  if (s.video_widget.isNull() || container == nullptr) return;
  QVideoWidget* vw = s.video_widget.data();
  const auto& f = s.framing;
  const bool plain_builtin =
      f.is_plain() && (f.fit == NV_IMAGE_FIT_CONTAIN || f.fit == NV_IMAGE_FIT_COVER ||
                       f.fit == NV_IMAGE_FIT_FILL);
  QLayout* lay = container->layout();
  if (plain_builtin || s.snapshot.videoWidth == 0u || s.snapshot.videoHeight == 0u) {
    if (lay != nullptr && lay->indexOf(vw) < 0) lay->addWidget(vw);
    vw->setAspectRatioMode(to_qt_aspect(f.fit));
    vw->clearMask();
    if (lay == nullptr) vw->setGeometry(container->rect());
    return;
  }
  if (lay != nullptr && lay->indexOf(vw) >= 0) lay->removeWidget(vw);
  const auto placed = nv::media_fit::compute_placement(
      0.0f, 0.0f, static_cast<float>(container->width()), static_cast<float>(container->height()),
      static_cast<float>(s.snapshot.videoWidth), static_cast<float>(s.snapshot.videoHeight), f);
  if (!placed) {
    vw->setGeometry(0, 0, 0, 0);
    return;
  }
  vw->setAspectRatioMode(Qt::IgnoreAspectRatio);
  const int ix = static_cast<int>(std::lround(placed->image_x));
  const int iy = static_cast<int>(std::lround(placed->image_y));
  const int iw = std::max(1, static_cast<int>(std::lround(placed->image_w)));
  const int ih = std::max(1, static_cast<int>(std::lround(placed->image_h)));
  vw->setGeometry(ix, iy, iw, ih);
  const int dx = static_cast<int>(std::lround(placed->dst_x)) - ix;
  const int dy = static_cast<int>(std::lround(placed->dst_y)) - iy;
  const int dw = std::max(1, static_cast<int>(std::lround(placed->dst_w)));
  const int dh = std::max(1, static_cast<int>(std::lround(placed->dst_h)));
  vw->setMask(QRegion(dx, dy, dw, dh));
}

void sync_metadata(QtVideoSession& s) noexcept {
  if (s.player.isNull()) return;
  const qint64 dur = s.player->duration();
  if (dur > 0) s.snapshot.durationMs = static_cast<uint64_t>(dur);
  const QSize res = s.player->metaData().value(QMediaMetaData::Resolution).toSize();
  if (res.isValid() && res.width() > 0 && res.height() > 0) {
    s.snapshot.videoWidth = static_cast<uint32_t>(res.width());
    s.snapshot.videoHeight = static_cast<uint32_t>(res.height());
    if (!s.container.isNull()) apply_qt_video_framing(s, s.container.data());
  }
}

}  // namespace

bool QtVideoResizeFilter::eventFilter(QObject* watched, QEvent* event) {
  if (event != nullptr && event->type() == QEvent::Resize) {
    if (auto sess = session_.lock(); sess && !sess->container.isNull() &&
        watched == sess->container.data()) {
      apply_qt_video_framing(*sess, sess->container.data());
    }
  }
  return QObject::eventFilter(watched, event);
}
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
  return attach_session_widget(registry, session_id, container,
                               nv::media_fit::Framing{vid::video_fit_to_image_fit(fit)});
}

bool attach_session_widget(const std::shared_ptr<QtVideoRegistry>& registry, uint32_t session_id,
                           QWidget* container, const nv::media_fit::Framing& framing) noexcept {
  if (!registry || container == nullptr || session_id == 0u) return false;
  auto s = registry->sessions_.find_any(session_id);
  if (!s) return false;
  s->framing = framing;
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  if (s->video_widget.isNull()) return false;
  QVideoWidget* vw = s->video_widget.data();
  if (vw->parentWidget() != container) {
    if (!s->resize_filter.isNull()) {
      if (!s->container.isNull()) s->container->removeEventFilter(s->resize_filter.data());
      s->resize_filter->deleteLater();
      s->resize_filter.clear();
    }
    if (QWidget* prev = vw->parentWidget(); prev != nullptr && prev->layout() != nullptr) {
      prev->layout()->removeWidget(vw);
    }
    vw->setParent(container);
    auto* filter = new QtVideoResizeFilter(s, container);
    container->installEventFilter(filter);
    s->resize_filter = filter;
    vw->show();
  }
  s->container = container;
  apply_qt_video_framing(*s, container);
  return true;
#else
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
    if (!s->resize_filter.isNull()) {
      if (!s->container.isNull()) s->container->removeEventFilter(s->resize_filter.data());
      s->resize_filter->deleteLater();
      s->resize_filter.clear();
    }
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
                         vid::transition_state(reg->sink(), *sess, hy::VideoPlaybackState::Loading);
                         break;
                       case QMediaPlayer::StalledMedia:
                       case QMediaPlayer::BufferingMedia:
                         vid::transition_state(reg->sink(), *sess, hy::VideoPlaybackState::Buffering);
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
                           vid::transition_state(reg->sink(), *sess,
                                      sess->autoplay ? hy::VideoPlaybackState::Playing
                                                     : hy::VideoPlaybackState::Ready);
                         }
                         break;
                       case QMediaPlayer::EndOfMedia:
                         if (!sess->snapshot.looping) {
                           vid::transition_state(reg->sink(), *sess, hy::VideoPlaybackState::Ended);
                           const NvDirectEventSink sink = reg->sink();
                           if (sink.emit_fn != nullptr && sess->owner.surface_id != 0u) {
                             (void)hy::VideoHostRegistration::pushEnded(sink, sess->owner,
                                                                        sess->session_id);
                           }
                         }
                         break;
                       case QMediaPlayer::InvalidMedia:
                         vid::transition_state(reg->sink(), *sess, hy::VideoPlaybackState::Failed);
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
                       vid::transition_state(reg->sink(), *sess, hy::VideoPlaybackState::Playing);
                     } else if (ps == QMediaPlayer::PausedState) {
                       vid::transition_state(reg->sink(), *sess, hy::VideoPlaybackState::Paused);
                     }
                   });

  QObject::connect(player, &QMediaPlayer::errorOccurred, player,
                   [weak_s](QMediaPlayer::Error err, const QString& msg) {
                     auto sess = weak_s.lock();
                     if (!sess) return;
                     auto reg = sess->registry.lock();
                     if (!reg) return;
                     vid::transition_state(reg->sink(), *sess, hy::VideoPlaybackState::Failed);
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
  nv::host::SessionRegistryOps::close(*registry_, surface, sessionId);
}

void QtVideoHost::setSource(NvSurfaceToken surface, uint32_t sessionId, std::string_view uri) {
  const std::string clean = vid::validate_uri_or_throw(uri);
  auto s = registry_->sessions_.require(surface, sessionId);
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  s->ready_emitted = false;
  s->snapshot.positionMs = 0u;
  s->snapshot.durationMs = 0u;
  s->snapshot.bufferedMs = 0u;
  s->snapshot.videoWidth = 0u;
  s->snapshot.videoHeight = 0u;
  vid::transition_state(registry_->sink(), *s, hy::VideoPlaybackState::Loading);
  if (!s->player.isNull()) {
    s->player->setSource(QUrl(QString::fromStdString(clean)));
    if (s->autoplay) s->player->play();
  }
#else
  (void)clean;
#endif
}

void QtVideoHost::play(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.require(surface, sessionId);
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  if (!s->player.isNull()) s->player->play();
#endif
}

void QtVideoHost::pause(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.require(surface, sessionId);
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  if (!s->player.isNull()) s->player->pause();
#endif
}

void QtVideoHost::seekMs(NvSurfaceToken surface, uint32_t sessionId, uint64_t positionMs) {
  auto s = registry_->sessions_.require(surface, sessionId);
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
  auto s = registry_->sessions_.require(surface, sessionId);
  s->snapshot.volume = clamped;
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  if (!s->audio.isNull()) s->audio->setVolume(clamped);
#endif
}

void QtVideoHost::setMuted(NvSurfaceToken surface, uint32_t sessionId, bool muted) {
  auto s = registry_->sessions_.require(surface, sessionId);
  s->snapshot.muted = muted;
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  if (!s->audio.isNull()) s->audio->setMuted(muted);
#endif
}

void QtVideoHost::setLooping(NvSurfaceToken surface, uint32_t sessionId, bool looping) {
  auto s = registry_->sessions_.require(surface, sessionId);
  s->snapshot.looping = looping;
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  if (!s->player.isNull()) s->player->setLoops(looping ? QMediaPlayer::Infinite : 1);
#endif
}

void QtVideoHost::setPlaybackRate(NvSurfaceToken surface, uint32_t sessionId, float rate) {
  const float clamped = vid::validate_rate_or_throw(rate);
  auto s = registry_->sessions_.require(surface, sessionId);
  s->snapshot.playbackRate = clamped;
#if defined(NV_HAS_QT_MULTIMEDIA) && NV_HAS_QT_MULTIMEDIA
  if (!s->player.isNull()) s->player->setPlaybackRate(static_cast<qreal>(clamped));
#endif
}

void QtVideoHost::setAllowBackgroundAudio(NvSurfaceToken surface, uint32_t sessionId, bool allow) {
  auto s = registry_->sessions_.require(surface, sessionId);
  s->snapshot.allowBackgroundAudio = allow;
}

void QtVideoHost::setProgressIntervalMs(NvSurfaceToken surface, uint32_t sessionId,
                                        uint32_t intervalMs) {
  auto s = registry_->sessions_.require(surface, sessionId);
  s->progress_throttle.set_interval(intervalMs);
}

hy::VideoPlaybackSnapshot QtVideoHost::playbackState(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.require(surface, sessionId);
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
  nv::host::SessionRegistryOps::teardown_surface(registry_, surface);
}

size_t QtVideoHost::sessionCount() const noexcept {
  return nv::host::SessionRegistryOps::count(registry_);
}

}  // namespace nv::video_qt
