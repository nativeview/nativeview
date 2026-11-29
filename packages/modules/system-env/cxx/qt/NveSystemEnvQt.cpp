#include "NveSystemEnvQt.hpp"

#include <nve/system_env/locale_parser.hpp>

#include <QByteArray>
#include <QColor>
#include <QEvent>
#include <QFont>
#include <QGuiApplication>
#include <QLocale>
#include <QMetaObject>
#include <QObject>
#include <QPalette>
#include <QScreen>
#include <QString>
#include <QStyleHints>
#include <QTimeZone>
#include <QtGlobal>

#if QT_VERSION >= QT_VERSION_CHECK(6, 10, 0)
#include <QAccessibilityHints>
#endif

namespace nve::system_env_qt {

namespace {

constexpr uint32_t kDefaultQtAccentRgba = 0x007AFFFFu;

}  // namespace

struct QtSystemEnvHost::Watcher final : public QObject {
  explicit Watcher(QtSystemEnvHost& owner) : owner_(owner) {}

  ~Watcher() override { detach(); }

  void attach() {
    QGuiApplication* app = qobject_cast<QGuiApplication*>(QCoreApplication::instance());
    if (app == nullptr) return;
    if (QStyleHints* hints = QGuiApplication::styleHints(); hints != nullptr) {
      scheme_conn = QObject::connect(
          hints, &QStyleHints::colorSchemeChanged, this,
          [this](Qt::ColorScheme) { owner_.notify_theme_changed(false); });
#if QT_VERSION >= QT_VERSION_CHECK(6, 10, 0)
      if (const QAccessibilityHints* a11y = hints->accessibility(); a11y != nullptr) {
        contrast_conn = QObject::connect(
            a11y, &QAccessibilityHints::contrastPreferenceChanged, this,
            [this](Qt::ContrastPreference) { owner_.notify_theme_changed(false); });
      }
#endif
    }
    app->installEventFilter(this);
    installed_filter = true;
  }

  void detach() noexcept {
    if (scheme_conn) {
      QObject::disconnect(scheme_conn);
      scheme_conn = {};
    }
    if (contrast_conn) {
      QObject::disconnect(contrast_conn);
      contrast_conn = {};
    }
    if (installed_filter) {
      if (QCoreApplication* app = QCoreApplication::instance(); app != nullptr) {
        app->removeEventFilter(this);
      }
      installed_filter = false;
    }
  }

 protected:
  bool eventFilter(QObject* watched, QEvent* event) override {
    if (event != nullptr) {
      if (event->type() == QEvent::ApplicationPaletteChange ||
          event->type() == QEvent::ApplicationFontChange) {
        owner_.notify_theme_changed(false);
      } else if (event->type() == QEvent::LocaleChange) {
        owner_.notify_locale_changed(false);
      }
    }
    return QObject::eventFilter(watched, event);
  }

 private:
  QtSystemEnvHost& owner_;
  QMetaObject::Connection scheme_conn;
  QMetaObject::Connection contrast_conn;
  bool installed_filter = false;
};

QtSystemEnvHost::QtSystemEnvHost() = default;

QtSystemEnvHost::~QtSystemEnvHost() { stop_watching(); }

void QtSystemEnvHost::start_watching(
    NveDirectEventSink sink, NveSurfaceToken target, bool emit_initial) {
  stop_watching();
  {
    std::lock_guard<std::mutex> lock(mu_);
    event_sink_ = sink;
    event_target_ = nve::host::canonicalize_surface_token(target);
  }
  watcher_ = std::make_unique<Watcher>(*this);
  watcher_->attach();
  if (emit_initial) {
    notify_theme_changed(true);
    notify_locale_changed(true);
  }
}

void QtSystemEnvHost::stop_watching() noexcept {
  if (watcher_ != nullptr) {
    watcher_->detach();
    watcher_.reset();
  }
  std::lock_guard<std::mutex> lock(mu_);
  event_sink_ = NveDirectEventSink{nullptr, nullptr};
}

nve::hybrid::RawThemeSnapshot QtSystemEnvHost::sample_theme() const {
  nve::hybrid::RawThemeSnapshot snap{};
  snap.colorScheme = nve::hybrid::RawColorScheme::Unspecified;
  snap.contrast = nve::hybrid::RawContrastLevel::Standard;
  snap.reducedMotion = false;
  snap.reducedTransparency = false;
  snap.accentRgba = kDefaultQtAccentRgba;
  snap.fontScaleX1000 = 1000u;
  snap.scaleFactorX100 = 100u;

  if (const QStyleHints* hints = QGuiApplication::styleHints(); hints != nullptr) {
    switch (hints->colorScheme()) {
      case Qt::ColorScheme::Dark: snap.colorScheme = nve::hybrid::RawColorScheme::Dark; break;
      case Qt::ColorScheme::Light: snap.colorScheme = nve::hybrid::RawColorScheme::Light; break;
      case Qt::ColorScheme::Unknown:
      default: snap.colorScheme = nve::hybrid::RawColorScheme::Unspecified; break;
    }
#if QT_VERSION >= QT_VERSION_CHECK(6, 10, 0)
    if (const QAccessibilityHints* a11y = hints->accessibility(); a11y != nullptr) {
      if (a11y->contrastPreference() == Qt::ContrastPreference::HighContrast) {
        snap.contrast = nve::hybrid::RawContrastLevel::High;
      }
    }
#endif
  }

  if (QGuiApplication::instance() != nullptr) {
    const QColor accent = QGuiApplication::palette().color(QPalette::Accent);
    if (accent.isValid() && accent.alpha() > 0) {
      snap.accentRgba = nve::system_env_cxx::pack_rgba8(
          static_cast<uint8_t>(accent.red()), static_cast<uint8_t>(accent.green()),
          static_cast<uint8_t>(accent.blue()), static_cast<uint8_t>(accent.alpha()));
    }
    if (const QScreen* screen = QGuiApplication::primaryScreen(); screen != nullptr) {
      snap.scaleFactorX100 = nve::system_env_cxx::clamp_scale_factor_x100(screen->devicePixelRatio());
    }
  }
  return snap;
}

nve::hybrid::LocaleSnapshot QtSystemEnvHost::sample_locale() const {
  const QLocale loc = QLocale::system();
  const QByteArray bcp47 = loc.bcp47Name().toUtf8();
  const QByteArray tz = QTimeZone::systemTimeZoneId();
  const QString short_time = loc.timeFormat(QLocale::ShortFormat);
  const bool uses_24h = !short_time.contains(QStringLiteral("AP"), Qt::CaseInsensitive);
  nve::hybrid::LocaleSnapshot snap = nve::system_env_cxx::parse_locale_tag(
      std::string_view(bcp47.constData(), static_cast<size_t>(bcp47.size())),
      std::string_view(tz.constData(), static_cast<size_t>(tz.size())), uses_24h);
  if (loc.textDirection() == Qt::RightToLeft) {
    snap.textDirection = nve::hybrid::TextDirection::Rtl;
  }
  return snap;
}

nve::hybrid::RawThemeSnapshot QtSystemEnvHost::getTheme(NveSurfaceToken /*surface*/) {
  return sample_theme();
}

nve::hybrid::LocaleSnapshot QtSystemEnvHost::getLocale(NveSurfaceToken /*surface*/) {
  return sample_locale();
}

void QtSystemEnvHost::notify_theme_changed(bool force) {
  const nve::hybrid::RawThemeSnapshot snap = sample_theme();
  NveDirectEventSink sink{nullptr, nullptr};
  NveSurfaceToken target{0u, 0u};
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (!force && last_theme_.has_value() &&
        nve::system_env_cxx::theme_snapshots_equal(*last_theme_, snap)) {
      return;
    }
    last_theme_ = snap;
    sink = event_sink_;
    target = event_target_;
  }
  if (sink.emit_fn != nullptr) {
    (void)nve::hybrid::SystemEnvHostRegistration::pushThemeChanged(sink, target, snap);
  }
}

void QtSystemEnvHost::notify_locale_changed(bool force) {
  const nve::hybrid::LocaleSnapshot loc = sample_locale();
  NveDirectEventSink sink{nullptr, nullptr};
  NveSurfaceToken target{0u, 0u};
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (!force && last_locale_.has_value() &&
        nve::system_env_cxx::locale_snapshots_equal(*last_locale_, loc)) {
      return;
    }
    last_locale_ = loc;
    sink = event_sink_;
    target = event_target_;
  }
  if (sink.emit_fn != nullptr) {
    (void)nve::hybrid::SystemEnvHostRegistration::pushLocaleChanged(sink, target, loc);
  }
}

}  // namespace nve::system_env_qt
