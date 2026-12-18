#include <nv/system_env/qt/host.hpp>

#include <nv/os_modules/ui_dispatch_qt.hpp>
#include <nv/system_env/locale_parser.hpp>
#include <nv/system_env/theme_helpers_c.h>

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

namespace nv::system_env_qt {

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

QtSystemEnvHost::QtSystemEnvHost(std::shared_ptr<nv::os_modules::UiDispatchGate> gate)
    : gate_(gate != nullptr ? std::move(gate) : std::make_shared<nv::os_modules::UiDispatchGate>()) {}

void QtSystemEnvHost::set_dispatch_gate(
    std::shared_ptr<nv::os_modules::UiDispatchGate> gate) noexcept {
  if (gate != nullptr) gate_ = std::move(gate);
}

QtSystemEnvHost::~QtSystemEnvHost() {
  alive_->store(false, std::memory_order_release);
  stop_watching();
}

void QtSystemEnvHost::start_watching(
    NvDirectEventSink sink, NvSurfaceToken target, bool emit_initial) {
  stop_watching();
  const double base_pt = read_gui_font_pt();
  {
    std::lock_guard<std::mutex> lock(mu_);
    event_sink_ = sink;
    event_target_ = nv::host::canonicalize_surface_token(target);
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
    const nv::hybrid::RawThemeSnapshot snap = sample_theme_on_ui_thread();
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
  event_sink_ = NvDirectEventSink{nullptr, nullptr};
}

nv::hybrid::RawThemeSnapshot QtSystemEnvHost::sample_theme_on_ui_thread() const {
  nv::hybrid::RawThemeSnapshot snap{};
  snap.colorScheme = nv::hybrid::RawColorScheme::Unspecified;
  snap.contrast = nv::hybrid::RawContrastLevel::Standard;
  snap.reducedMotion = false;
  snap.reducedTransparency = false;
  snap.accentRgba = kDefaultQtAccentRgba;
  snap.fontScaleX1000 = 1000u;
  snap.scaleFactorX100 = 100u;

  const auto apply_env_override = [&snap]() noexcept {
    if (const uint8_t env_scheme = nv_sysenv_c_env_color_scheme_override(); env_scheme != 0u) {
      snap.colorScheme = env_scheme == 2u ? nv::hybrid::RawColorScheme::Dark
                                          : nv::hybrid::RawColorScheme::Light;
    }
  };

  auto* gui_app = qobject_cast<QGuiApplication*>(QCoreApplication::instance());
  if (gui_app == nullptr) {
    apply_env_override();
    return snap;
  }

  if (const QStyleHints* hints = QGuiApplication::styleHints(); hints != nullptr) {
#if QT_VERSION >= QT_VERSION_CHECK(6, 5, 0)
    switch (hints->colorScheme()) {
      case Qt::ColorScheme::Dark: snap.colorScheme = nv::hybrid::RawColorScheme::Dark; break;
      case Qt::ColorScheme::Light: snap.colorScheme = nv::hybrid::RawColorScheme::Light; break;
      case Qt::ColorScheme::Unknown:
      default: snap.colorScheme = nv::hybrid::RawColorScheme::Unspecified; break;
    }
#endif
#if QT_VERSION >= QT_VERSION_CHECK(6, 10, 0)
    if (const QAccessibilityHints* a11y = hints->accessibility(); a11y != nullptr) {
      if (a11y->contrastPreference() == Qt::ContrastPreference::HighContrast) {
        snap.contrast = nv::hybrid::RawContrastLevel::High;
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
    snap.accentRgba = nv::system_env_cxx::pack_rgba8(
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
    snap.fontScaleX1000 = nv::system_env_cxx::clamp_font_scale_x1000(cur_pt / base_pt);
  }

  if (const QScreen* screen = QGuiApplication::primaryScreen(); screen != nullptr) {
    snap.scaleFactorX100 = nv::system_env_cxx::clamp_scale_factor_x100(screen->devicePixelRatio());
  }
  apply_env_override();
  return snap;
}

nv::hybrid::LocaleSnapshot QtSystemEnvHost::sample_locale() const {
  const QLocale loc = QLocale::system();
  const QByteArray bcp47 = loc.bcp47Name().toUtf8();
  const QByteArray tz = QTimeZone::systemTimeZoneId();
  const QString short_time = loc.timeFormat(QLocale::ShortFormat);
  const bool uses_24h = !short_time.contains(QStringLiteral("AP"), Qt::CaseInsensitive);
  nv::hybrid::LocaleSnapshot snap = nv::system_env_cxx::parse_locale_tag(
      std::string_view(bcp47.constData(), static_cast<size_t>(bcp47.size())),
      std::string_view(tz.constData(), static_cast<size_t>(tz.size())), uses_24h);
  if (loc.textDirection() == Qt::RightToLeft) {
    snap.textDirection = nv::hybrid::TextDirection::Rtl;
  }
  return snap;
}

nv::hybrid::RawThemeSnapshot QtSystemEnvHost::getTheme(NvSurfaceToken /*surface*/) {
  if (nv::os_modules::is_on_qt_main_thread(*gate_)) {
    const nv::hybrid::RawThemeSnapshot snap = sample_theme_on_ui_thread();
    std::lock_guard<std::mutex> lock(mu_);
    last_theme_ = snap;
    return snap;
  }
  // Lock-only fast path for off-thread callers (`nv pair`, workers): zero UI-thread hop.
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (last_theme_.has_value()) return *last_theme_;
  }
  return nv::os_modules::run_sync_on_qt_main(gate_, [this]() {
    const nv::hybrid::RawThemeSnapshot snap = sample_theme_on_ui_thread();
    std::lock_guard<std::mutex> lock(mu_);
    last_theme_ = snap;
    return snap;
  });
}

nv::hybrid::LocaleSnapshot QtSystemEnvHost::getLocale(NvSurfaceToken /*surface*/) {
  return sample_locale();
}

void QtSystemEnvHost::notify_theme_changed(bool force) {
  if (!nv::os_modules::is_on_qt_main_thread(*gate_)) {
    const auto alive = alive_;
    nv::os_modules::post_to_qt_main(
        gate_,
        [this, alive, force]() {
          if (alive->load(std::memory_order_acquire)) notify_theme_changed(force);
        },
        []() {});
    return;
  }
  const nv::hybrid::RawThemeSnapshot snap = sample_theme_on_ui_thread();
  (void)nv::system_env_cxx::push_theme_if_changed(
      mu_, last_theme_, event_sink_, event_target_, snap, force);
}

void QtSystemEnvHost::notify_locale_changed(bool force) {
  const nv::hybrid::LocaleSnapshot loc = sample_locale();
  (void)nv::system_env_cxx::push_locale_if_changed(
      mu_, last_locale_, event_sink_, event_target_, loc, force);
}

namespace {
struct SystemEnvQtAutoRegister {
  SystemEnvQtAutoRegister() {
    auto shared_host = std::make_shared<std::shared_ptr<QtSystemEnvHost>>();
    auto shared_mu = std::make_shared<std::mutex>();
    auto ensure_host = [shared_host, shared_mu]() -> std::shared_ptr<QtSystemEnvHost> {
      std::lock_guard<std::mutex> lock(*shared_mu);
      if (!*shared_host) *shared_host = std::make_shared<QtSystemEnvHost>();
      return *shared_host;
    };
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::SystemEnvProvider>(
        nv::hybrid::SystemEnvClient::kServiceId,
        [ensure_host]() -> std::shared_ptr<nv::hybrid::SystemEnvProvider> {
          return ensure_host();
        });
    nv::host::ServiceRegistry::register_default_event_transport_factory(
        nv::hybrid::SystemEnvClient::kServiceId,
        [ensure_host]() -> std::shared_ptr<nv::host::ServiceTransport> {
          auto host = ensure_host();
          auto hub = std::make_shared<nv::host::LocalEventHub>();
          host->start_watching(hub->direct_event_sink());
          return hub;
        });
  }
};
const SystemEnvQtAutoRegister g_system_env_qt_autoregister{};
}  // namespace

}  // namespace nv::system_env_qt

extern "C" void nv_system_env_qt_autoregister_anchor() noexcept {}
