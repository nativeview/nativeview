// Standalone Qt 6 Widgets showcase for `nativeview-system-env` (`QtSystemEnvHost`).
#include <cstring>
#include <iostream>
#include <string>
#include <string_view>
#include <vector>

#include <QApplication>
#include <QColor>
#include <QFont>
#include <QGuiApplication>
#include <QHBoxLayout>
#include <QLabel>
#include <QMainWindow>
#include <QPalette>
#include <QPlainTextEdit>
#include <QPushButton>
#include <QScreen>
#include <QVBoxLayout>
#include <QWidget>
#include <QtGlobal>

#include <nv/system_env/qt/host.hpp>
#include "../presets.hpp"

namespace {

using nv::system_env_qt::QtSystemEnvHost;
namespace sc = nv::system_env::showcase;

double primary_screen_refresh_hz() noexcept {
  if (const QScreen* screen = QGuiApplication::primaryScreen(); screen != nullptr) {
    return screen->refreshRate();
  }
  return 0.0;
}

struct EventCollector {
  std::vector<sc::DecodedEvent> events;
  QPlainTextEdit* log_view = nullptr;
  QLabel* snapshot_label = nullptr;
  QtSystemEnvHost* host = nullptr;

  static int32_t on_direct_event(
      void* ctx, NvSurfaceToken, NvHostServiceId service_id, uint32_t event_id, uint32_t,
      const uint8_t* ptr, size_t len) noexcept {
    if (ctx == nullptr || service_id != NV_MOD_SYSTEM_ENV_SERVICE_ID) {
      return NV_MOD_OK;
    }
    auto* self = static_cast<EventCollector*>(ctx);
    try {
      auto decoded = sc::decode_wire_event(event_id, ptr, len);
      if (self->log_view != nullptr) {
        self->log_view->appendPlainText(QString::fromStdString(decoded.summary));
      }
      if (self->snapshot_label != nullptr && self->host != nullptr) {
        const auto theme = self->host->getTheme(sc::kSurface);
        const auto loc = self->host->getLocale(sc::kSurface);
        self->snapshot_label->setText(QString::fromStdString(
            sc::format_snapshot_panel(theme, loc, primary_screen_refresh_hz())));
      }
      self->events.push_back(std::move(decoded));
      return NV_MOD_OK;
    } catch (...) {
      return NV_MOD_CODEC;
    }
  }
};

struct WireCapture {
  bool done = false;
  uint64_t req_id = 0u;
  int32_t status = -999;
  std::vector<uint8_t> bytes;
};

void safe_append_log(
    QPlainTextEdit* log_view, std::string_view prefix, const char* detail = nullptr) noexcept {
  if (log_view == nullptr) return;
  try {
    std::string line(prefix);
    if (detail != nullptr) {
      line += detail;
    }
    log_view->appendPlainText(QString::fromStdString(line));
  } catch (...) {
  }
}

void on_wire_done(
    void* ctx, uint64_t req_id, int32_t status, const uint8_t* ptr, size_t len) noexcept {
  auto* cap = static_cast<WireCapture*>(ctx);
  if (cap == nullptr) return;
  try {
    cap->done = true;
    cap->req_id = req_id;
    cap->status = status;
    cap->bytes.clear();
    if (ptr != nullptr && len > 0u) {
      cap->bytes.assign(ptr, ptr + len);
    }
  } catch (...) {
    cap->done = true;
    cap->req_id = req_id;
    cap->status = NV_MOD_INTERNAL_ERROR;
    cap->bytes.clear();
  }
}

int run_self_test(int& argc, char** argv) {
  QApplication app(argc, argv);

  struct AppearanceRestore {
    QPalette palette = QGuiApplication::palette();
    QFont font = QGuiApplication::font();
    ~AppearanceRestore() {
      QGuiApplication::setPalette(palette);
      QGuiApplication::setFont(font);
    }
  } restore_appearance;

  QtSystemEnvHost host;

  // 1. Direct snapshot queries validate theme & locale invariants.
  const auto theme = host.getTheme(sc::kSurface);
  const auto locale = host.getLocale(sc::kSurface);
  std::string err;
  if (!sc::validate_theme_snapshot(theme, &err)) {
    std::cerr << "FAIL: initial theme snapshot invalid: " << err << "\n";
    return 1;
  }
  if (!sc::validate_locale_snapshot(locale, &err)) {
    std::cerr << "FAIL: initial locale snapshot invalid: " << err << "\n";
    return 1;
  }

  // 2. Generated C-ABI registration + wire bridge round-trip (`GET_THEME`, `GET_LOCALE`, invalid).
  nv::hybrid::SystemEnvHostRegistration reg(host);
  WireCapture theme_wire{};
  if (nv::hybrid::SystemEnvHostRegistration::wire_to_direct_system_env(
          reg.ops(), sc::kSurface, 101u, NV_MOD_SYSTEM_ENV_METHOD_GET_THEME, nullptr, 0u,
          &on_wire_done, &theme_wire) != NV_MOD_OK ||
      !theme_wire.done || theme_wire.status != NV_MOD_OK) {
    std::cerr << "FAIL: wire GET_THEME failed\n";
    return 1;
  }
  {
    nv::host::WireReader reader(theme_wire.bytes);
    const auto decoded = nv::hybrid::RawThemeSnapshot::decode_wire(reader);
    if (!reader.require_end() || !sc::validate_theme_snapshot(decoded, &err)) {
      std::cerr << "FAIL: wire GET_THEME decode invalid: " << err << "\n";
      return 1;
    }
  }
  WireCapture locale_wire{};
  if (nv::hybrid::SystemEnvHostRegistration::wire_to_direct_system_env(
          reg.ops(), sc::kSurface, 102u, NV_MOD_SYSTEM_ENV_METHOD_GET_LOCALE, nullptr, 0u,
          &on_wire_done, &locale_wire) != NV_MOD_OK ||
      !locale_wire.done || locale_wire.status != NV_MOD_OK) {
    std::cerr << "FAIL: wire GET_LOCALE failed\n";
    return 1;
  }
  {
    nv::host::WireReader reader(locale_wire.bytes);
    const auto decoded = nv::hybrid::LocaleSnapshot::decode_wire(reader);
    if (!reader.require_end() || !sc::validate_locale_snapshot(decoded, &err)) {
      std::cerr << "FAIL: wire GET_LOCALE decode invalid: " << err << "\n";
      return 1;
    }
  }
  WireCapture invalid_wire{};
  const int32_t bad_rc = nv::hybrid::SystemEnvHostRegistration::wire_to_direct_system_env(
      reg.ops(), sc::kSurface, 103u, 9999u, nullptr, 0u, &on_wire_done, &invalid_wire);
  if (bad_rc != NV_MOD_UNSUPPORTED) {
    std::cerr << "FAIL: invalid method returned " << bad_rc << " (expected NV_MOD_UNSUPPORTED)\n";
    return 1;
  }

  // 3. Subscription (`start_watching`) emits initial retained theme + locale wire events.
  EventCollector collector{};
  NvDirectEventSink sink{&collector, &EventCollector::on_direct_event};
  host.start_watching(sink, sc::kSurface, true);
  app.processEvents();
  if (collector.events.size() < 2u || !collector.events[0].theme.has_value() ||
      !collector.events[1].locale.has_value()) {
    std::cerr << "FAIL: start_watching did not emit initial theme + locale wire events\n";
    host.stop_watching();
    return 1;
  }

  // 4. Live QGuiApplication::setPalette triggers QEvent::ApplicationPaletteChange -> themeChanged.
  const size_t before_palette = collector.events.size();
  QPalette updated_pal = QGuiApplication::palette();
  const uint32_t expected_accent =
      (theme.accentRgba == 0x2266AAFFu) ? 0x3377BBFFu : 0x2266AAFFu;
  updated_pal.setColor(
#if QT_VERSION >= QT_VERSION_CHECK(6, 6, 0)
      QPalette::Accent,
#else
      QPalette::Highlight,
#endif
      QColor(static_cast<int>((expected_accent >> 24u) & 0xFFu),
             static_cast<int>((expected_accent >> 16u) & 0xFFu),
             static_cast<int>((expected_accent >> 8u) & 0xFFu),
             static_cast<int>(expected_accent & 0xFFu)));
  QGuiApplication::setPalette(updated_pal);
  app.processEvents();
  if (collector.events.size() <= before_palette ||
      !collector.events.back().theme.has_value() ||
      collector.events.back().theme->accentRgba != expected_accent) {
    std::cerr << "FAIL: palette mutation did not emit updated accentRgba wire event\n";
    host.stop_watching();
    return 1;
  }

  // 5. Unsubscribe (`stop_watching`) suppresses subsequent notifications.
  host.stop_watching();
  const size_t after_stop = collector.events.size();
  host.notify_theme_changed(true);
  host.notify_locale_changed(true);
  app.processEvents();
  if (collector.events.size() != after_stop) {
    std::cerr << "FAIL: events emitted after stop_watching\n";
    return 1;
  }

  // 6. Locale parser RTL / POSIX normalization sanity check.
  const auto rtl = nv::system_env_cxx::parse_locale_tag("ar_EG.UTF-8", "Africa/Cairo", true);
  if (rtl.tag != "ar-EG" || rtl.textDirection != nv::hybrid::TextDirection::Rtl ||
      !sc::validate_locale_snapshot(rtl, &err)) {
    std::cerr << "FAIL: RTL locale normalization check failed: " << err << "\n";
    return 1;
  }

  std::cout << "PASS: system_env_qt_self_test (" << collector.events.size() << " wire events)\n";
  return 0;
}

int run_gui(int& argc, char** argv) {
  QApplication app(argc, argv);
  QMainWindow window;
  window.setWindowTitle("NV SystemEnv Qt 6 Showcase");
  window.resize(740, 520);

  QtSystemEnvHost host;
  auto* central = new QWidget(&window);
  auto* layout = new QVBoxLayout(central);

  layout->addWidget(new QLabel(
      "QtSystemEnvHost: QStyleHints + QPalette::Accent + QLocale + QScreen + retained events",
      central));

  auto* snapshot_label = new QLabel(central);
  snapshot_label->setTextInteractionFlags(Qt::TextSelectableByMouse);
  QFont mono("monospace");
  mono.setStyleHint(QFont::TypeWriter);
  snapshot_label->setFont(mono);
  layout->addWidget(snapshot_label);

  auto* log_view = new QPlainTextEdit(central);
  log_view->setReadOnly(true);

  EventCollector collector{};
  collector.log_view = log_view;
  collector.snapshot_label = snapshot_label;
  collector.host = &host;
  NvDirectEventSink sink{&collector, &EventCollector::on_direct_event};
  bool subscribed = false;

  auto refresh_panel = [&]() noexcept -> bool {
    try {
      const auto theme = host.getTheme(sc::kSurface);
      const auto loc = host.getLocale(sc::kSurface);
      snapshot_label->setText(QString::fromStdString(
          sc::format_snapshot_panel(theme, loc, primary_screen_refresh_hz())));
      return true;
    } catch (const nv::host::DirectError& err) {
      try {
        const std::string code_str = std::to_string(err.code());
        safe_append_log(log_view, "snapshot -> status=", code_str.c_str());
      } catch (...) {
      }
      return false;
    } catch (const std::exception& err) {
      safe_append_log(log_view, "snapshot -> ", err.what());
      return false;
    } catch (...) {
      safe_append_log(log_view, "snapshot -> unknown error");
      return false;
    }
  };

  auto* row = new QHBoxLayout();
  auto* refresh_btn = new QPushButton("Refresh Snapshot", central);
  auto* toggle_sub_btn = new QPushButton("Stop Subscription", central);
  auto* force_theme_btn = new QPushButton("Emit Theme Event", central);
  auto* force_locale_btn = new QPushButton("Emit Locale Event", central);
  row->addWidget(refresh_btn);
  row->addWidget(toggle_sub_btn);
  row->addWidget(force_theme_btn);
  row->addWidget(force_locale_btn);
  layout->addLayout(row);
  layout->addWidget(log_view);
  window.setCentralWidget(central);

  QObject::connect(refresh_btn, &QPushButton::clicked, &window, [&]() {
    try {
      if (refresh_panel()) {
        log_view->appendPlainText("refresh -> snapshot updated");
      }
    } catch (const std::exception& err) {
      safe_append_log(log_view, "refresh -> ", err.what());
    } catch (...) {
      safe_append_log(log_view, "refresh -> unknown error");
    }
  });

  QObject::connect(toggle_sub_btn, &QPushButton::clicked, &window, [&]() {
    try {
      if (subscribed) {
        host.stop_watching();
        subscribed = false;
        toggle_sub_btn->setText("Start Subscription");
        log_view->appendPlainText("subscription -> stopped");
      } else {
        host.start_watching(sink, sc::kSurface, true);
        subscribed = true;
        toggle_sub_btn->setText("Stop Subscription");
        log_view->appendPlainText("subscription -> started");
      }
    } catch (const std::exception& err) {
      safe_append_log(log_view, "subscription -> ", err.what());
    } catch (...) {
      safe_append_log(log_view, "subscription -> unknown error");
    }
  });

  QObject::connect(force_theme_btn, &QPushButton::clicked, &window, [&]() {
    try {
      host.notify_theme_changed(true);
    } catch (const std::exception& err) {
      safe_append_log(log_view, "notify_theme_changed -> ", err.what());
    } catch (...) {
      safe_append_log(log_view, "notify_theme_changed -> unknown error");
    }
  });

  QObject::connect(force_locale_btn, &QPushButton::clicked, &window, [&]() {
    try {
      host.notify_locale_changed(true);
    } catch (const std::exception& err) {
      safe_append_log(log_view, "notify_locale_changed -> ", err.what());
    } catch (...) {
      safe_append_log(log_view, "notify_locale_changed -> unknown error");
    }
  });

  host.start_watching(sink, sc::kSurface, true);
  subscribed = true;
  refresh_panel();

  window.show();
  const int rc = app.exec();
  host.stop_watching();
  return rc;
}

}  // namespace

int main(int argc, char** argv) {
  for (int i = 1; i < argc; ++i) {
    if (std::strcmp(argv[i], "--self-test") == 0) {
      return run_self_test(argc, argv);
    }
  }
  return run_gui(argc, argv);
}
