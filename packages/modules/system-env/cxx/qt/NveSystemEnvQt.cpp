#include "NveSystemEnvQt.hpp"

#include <nve/os_modules/ui_dispatch_qt.hpp>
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

#include <cmath>

namespace nve::system_env_qt {

namespace {

constexpr uint32_t kDefaultQtAccentRgba = 0x007AFFFFu;

double read_gui_font_pt() noexcept {
  if (qobject_cast<QGuiApplication*>(QCoreApplication::instance()) == nullptr) return 0.0;
  const QFont font = QGuiApplication::font();
  const double pt = font.pointSizeF();
  return (std::isfinite(pt) && pt > 0.0) ? pt : 0.0;
}

}  // namespace

struct QtSystemEnvHost::Watcher final : public QObject {
  explicit Watcher(QtSystemEnvHost& owner) : owner_(owner) {}

  ~Watcher() override { detach(); }

  void attach_screen(QScreen* screen) {
    if (logical_dpi_conn) {
      QObject::disconnect(logical_dpi_conn);
      logical_dpi_conn = {};
    }
    if (physical_dpi_conn) {
      QObject::disconnect(physical_dpi_conn);
      physical_dpi_conn = {};
    }
    if (screen != nullptr) {
      logical_dpi_conn = QObject::connect(
          screen, &QScreen::logicalDotsPerInchChanged, this,
          [this](qreal) { owner_.notify_theme_changed(false); });
      physical_dpi_conn = QObject::connect(
          screen, &QScreen::physicalDotsPerInchChanged, this,
          [this](qreal) { owner_.notify_theme_changed(false); });
    }
  }

  void attach() {
    auto* app = qobject_cast<QGuiApplication*>(QCoreApplication::instance());
    if (app == nullptr) return;
    if (QStyleHints* hints = QGuiApplication::styleHints(); hints != nullptr) {
#if QT_VERSION >= QT_VERSION_CHECK(6, 5, 0)
      scheme_conn = QObject::connect(
          hints, &QStyleHints::colorSchemeChanged, this,
          [this](Qt::ColorScheme) { owner_.notify_theme_changed(false); });
#endif
#if QT_VERSION >= QT_VERSION_CHECK(6, 10, 0)
      if (const QAccessibilityHints* a11y = hints->accessibility(); a11y != nullptr) {
        contrast_conn = QObject::connect(
            a11y, &QAccessibilityHints::contrastPreferenceChanged, this,
            [this](Qt::ContrastPreference) { owner_.notify_theme_changed(false); });
      }
#endif
    }
    primary_screen_conn = QObject::connect(
        app, &QGuiApplication::primaryScreenChanged, this,
        [this](QScreen* screen) {
          attach_screen(screen);
          owner_.notify_theme_changed(false);
        });
    attach_screen(QGuiApplication::primaryScreen());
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
    if (primary_screen_conn) {
      QObject::disconnect(primary_screen_conn);
      primary_screen_conn = {};
    }
    if (logical_dpi_conn) {
      QObject::disconnect(logical_dpi_conn);
      logical_dpi_conn = {};
    }
    if (physical_dpi_conn) {
      QObject::disconnect(physical_dpi_conn);
      physical_dpi_conn = {};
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
  QMetaObject::Connection primary_screen_conn;
  QMetaObject::Connection logical_dpi_conn;
  QMetaObject::Connection physical_dpi_conn;
  bool installed_filter = false;
};

QtSystemEnvHost::QtSystemEnvHost(std::shared_ptr<nve::os_modules::UiDispatchGate> gate)
    : gate_(gate != nullptr ? std::move(gate) : std::make_shared<nve::os_modules::UiDispatchGate>()) {}

void QtSystemEnvHost::set_dispatch_gate(
    std::shared_ptr<nve::os_modules::UiDispatchGate> gate) noexcept {
  if (gate != nullptr) gate_ = std::move(gate);
}

QtSystemEnvHost::~QtSystemEnvHost() {
  alive_->store(false, std::memory_order_release);
  stop_watching();
}

void QtSystemEnvHost::start_watching(
    NveDirectEventSink sink, NveSurfaceToken target, bool emit_initial) {
  stop_watching();
  const double base_pt = read_gui_font_pt();
  {
    std::lock_guard<std::mutex> lock(mu_);
    event_sink_ = sink;
    event_target_ = nve::host::canonicalize_surface_token(target);
    if (base_pt > 0.0 && baseline_font_pt_ <= 0.0) {
      baseline_font_pt_ = base_pt;
    }
  }
  watcher_ = std::make_unique<Watcher>(*this);
  watcher_->attach();
  if (emit_initial) {
    notify_theme_changed(true);
    notify_locale_changed(true);
  } else {
    const nve::hybrid::RawThemeSnapshot snap = sample_theme_on_ui_thread();
    std::lock_guard<std::mutex> lock(mu_);
    last_theme_ = snap;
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

nve::hybrid::RawThemeSnapshot QtSystemEnvHost::sample_theme_on_ui_thread() const {
  nve::hybrid::RawThemeSnapshot snap{};
  snap.colorScheme = nve::hybrid::RawColorScheme::Unspecified;
  snap.contrast = nve::hybrid::RawContrastLevel::Standard;
  snap.reducedMotion = false;
  snap.reducedTransparency = false;
  snap.accentRgba = kDefaultQtAccentRgba;
  snap.fontScaleX1000 = 1000u;
  snap.scaleFactorX100 = 100u;

  auto* gui_app = qobject_cast<QGuiApplication*>(QCoreApplication::instance());
  if (gui_app == nullptr) return snap;

  if (const QStyleHints* hints = QGuiApplication::styleHints(); hints != nullptr) {
#if QT_VERSION >= QT_VERSION_CHECK(6, 5, 0)
    switch (hints->colorScheme()) {
      case Qt::ColorScheme::Dark: snap.colorScheme = nve::hybrid::RawColorScheme::Dark; break;
      case Qt::ColorScheme::Light: snap.colorScheme = nve::hybrid::RawColorScheme::Light; break;
      case Qt::ColorScheme::Unknown:
      default: snap.colorScheme = nve::hybrid::RawColorScheme::Unspecified; break;
    }
#endif
#if QT_VERSION >= QT_VERSION_CHECK(6, 10, 0)
    if (const QAccessibilityHints* a11y = hints->accessibility(); a11y != nullptr) {
      if (a11y->contrastPreference() == Qt::ContrastPreference::HighContrast) {
        snap.contrast = nve::hybrid::RawContrastLevel::High;
      }
    }
#endif
  }

#if QT_VERSION >= QT_VERSION_CHECK(6, 6, 0)
  const QColor accent = QGuiApplication::palette().color(QPalette::Accent);
#else
  const QColor accent = QGuiApplication::palette().color(QPalette::Highlight);
#endif
  if (accent.isValid() && accent.alpha() > 0) {
    snap.accentRgba = nve::system_env_cxx::pack_rgba8(
        static_cast<uint8_t>(accent.red()), static_cast<uint8_t>(accent.green()),
        static_cast<uint8_t>(accent.blue()), static_cast<uint8_t>(accent.alpha()));
  }

  double base_pt = 0.0;
  {
    std::lock_guard<std::mutex> lock(mu_);
    base_pt = baseline_font_pt_;
  }
  const double cur_pt = read_gui_font_pt();
  if (base_pt > 0.0 && cur_pt > 0.0) {
    snap.fontScaleX1000 = nve::system_env_cxx::clamp_font_scale_x1000(cur_pt / base_pt);
  }

  if (const QScreen* screen = QGuiApplication::primaryScreen(); screen != nullptr) {
    snap.scaleFactorX100 = nve::system_env_cxx::clamp_scale_factor_x100(screen->devicePixelRatio());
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
  if (nve::os_modules::is_on_qt_main_thread(*gate_)) {
    const nve::hybrid::RawThemeSnapshot snap = sample_theme_on_ui_thread();
    std::lock_guard<std::mutex> lock(mu_);
    last_theme_ = snap;
    return snap;
  }
  // Lock-only fast path for off-thread callers (`nve pair`, workers): zero UI-thread hop.
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (last_theme_.has_value()) return *last_theme_;
  }
  return nve::os_modules::run_sync_on_qt_main(gate_, [this]() {
    const nve::hybrid::RawThemeSnapshot snap = sample_theme_on_ui_thread();
    std::lock_guard<std::mutex> lock(mu_);
    last_theme_ = snap;
    return snap;
  });
}

nve::hybrid::LocaleSnapshot QtSystemEnvHost::getLocale(NveSurfaceToken /*surface*/) {
  return sample_locale();
}

void QtSystemEnvHost::notify_theme_changed(bool force) {
  if (!nve::os_modules::is_on_qt_main_thread(*gate_)) {
    const auto alive = alive_;
    nve::os_modules::post_to_qt_main(
        gate_,
        [this, alive, force]() {
          if (alive->load(std::memory_order_acquire)) notify_theme_changed(force);
        },
        []() {});
    return;
  }
  const nve::hybrid::RawThemeSnapshot snap = sample_theme_on_ui_thread();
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
