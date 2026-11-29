#include "NveLinkingQt.hpp"

#include <nve/linking/linking_validate.hpp>
#include <nve/os_modules/ui_dispatch_qt.hpp>

#include <QByteArray>
#include <QCoreApplication>
#include <QDesktopServices>
#include <QEvent>
#include <QFileOpenEvent>
#include <QObject>
#include <QString>
#include <QUrl>

#if defined(__APPLE__)
namespace nve::linking_qt::detail {
bool macos_can_open_url(std::string_view url) noexcept;
}
#elif defined(_WIN32)
#include <windows/NveLinkingWinDetail.hpp>
#elif defined(NVE_LINKING_QT_HAS_GIO)
#include <gio/gio.h>
#endif

namespace nve::linking_qt {

class QtLinkingHost::FileOpenFilter final : public QObject {
 public:
  explicit FileOpenFilter(QtLinkingHost& owner) : owner_(owner) {}

 protected:
  bool eventFilter(QObject* watched, QEvent* event) override {
    if (event != nullptr && event->type() == QEvent::FileOpen) {
      const auto* open_ev = static_cast<const QFileOpenEvent*>(event);
      const QUrl url = open_ev->url();
      const QString str = url.isValid() ? url.toString() : open_ev->file();
      if (!str.isEmpty()) {
        const QByteArray utf8 = str.toUtf8();
        try {
          (void)owner_.deliver_incoming_url(
              std::string_view(utf8.constData(), static_cast<size_t>(utf8.size())));
        } catch (...) {
        }
      }
      return true;
    }
    return QObject::eventFilter(watched, event);
  }

 private:
  QtLinkingHost& owner_;
};

QtLinkingHost::QtLinkingHost(std::shared_ptr<nve::os_modules::UiDispatchGate> gate)
    : gate_(gate != nullptr ? std::move(gate) : std::make_shared<nve::os_modules::UiDispatchGate>()) {}

QtLinkingHost::~QtLinkingHost() { remove_app_event_filter(); }

void QtLinkingHost::set_dispatch_gate(
    std::shared_ptr<nve::os_modules::UiDispatchGate> gate) noexcept {
  if (gate != nullptr) gate_ = std::move(gate);
}

void QtLinkingHost::set_event_sink(NveDirectEventSink sink, NveSurfaceToken target) noexcept {
  std::lock_guard<std::mutex> lock(mu_);
  event_sink_ = sink;
  event_target_ = nve::host::canonicalize_surface_token(target);
}

void QtLinkingHost::set_initial_url(std::optional<std::string> url) {
  if (url.has_value()) {
    const std::string valid = pending_urls_.enqueue(*url, 0u);
    std::lock_guard<std::mutex> lock(mu_);
    initial_url_ = valid;
  } else {
    std::lock_guard<std::mutex> lock(mu_);
    initial_url_.reset();
  }
}

void QtLinkingHost::install_app_event_filter() {
  QCoreApplication* app = QCoreApplication::instance();
  if (app == nullptr) return;
  if (filter_ == nullptr) {
    filter_ = std::make_unique<FileOpenFilter>(*this);
    app->installEventFilter(filter_.get());
  }
}

void QtLinkingHost::remove_app_event_filter() noexcept {
  if (filter_ != nullptr) {
    if (QCoreApplication* app = QCoreApplication::instance(); app != nullptr) {
      app->removeEventFilter(filter_.get());
    }
    filter_.reset();
  }
}

int32_t QtLinkingHost::deliver_incoming_url(std::string_view url, NveSurfaceToken target) {
  const std::string_view valid = nve::linking_cxx::validate_linking_url(url);
  NveDirectEventSink sink{nullptr, nullptr};
  NveSurfaceToken effective_target = nve::host::canonicalize_surface_token(target);
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (!initial_url_.has_value()) {
      initial_url_ = std::string(valid);
    }
    sink = event_sink_;
    if (effective_target.surface_id == 0u) {
      effective_target = event_target_;
    }
  }
  (void)pending_urls_.enqueue(valid, effective_target.surface_id);
  if (sink.emit_fn == nullptr) return NVE_MOD_OK;
  return nve::hybrid::LinkingHostRegistration::pushUrlReceived(sink, effective_target, valid);
}

void QtLinkingHost::openUrl(NveSurfaceToken /*surface*/, std::string_view url) {
  const std::string_view valid = nve::linking_cxx::validate_linking_url(url);
#if defined(_WIN32)
  if (!nve::linking_cxx::is_win32_safe_open_url(valid)) {
    throw nve::host::DirectError(NVE_MOD_PERMISSION_DENIED, "URL scheme blocked by Windows linking policy");
  }
#endif
  const QUrl qurl(QString::fromUtf8(valid.data(), static_cast<qsizetype>(valid.size())), QUrl::TolerantMode);
  if (!qurl.isValid()) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "QUrl failed to parse URL");
  }
  nve::os_modules::run_sync_on_qt_main(gate_, [qurl]() {
    if (!QDesktopServices::openUrl(qurl)) {
      throw nve::host::DirectError(NVE_MOD_IO_ERROR, "QDesktopServices::openUrl returned false");
    }
  });
}

bool QtLinkingHost::canOpenUrl(NveSurfaceToken /*surface*/, std::string_view url) {
  const std::string_view valid = nve::linking_cxx::validate_linking_url(url);
  const QUrl qurl(QString::fromUtf8(valid.data(), static_cast<qsizetype>(valid.size())), QUrl::TolerantMode);
  if (!qurl.isValid()) return false;
#if defined(__APPLE__)
  return detail::macos_can_open_url(valid);
#elif defined(_WIN32)
  if (!nve::linking_cxx::is_win32_safe_open_url(valid)) return false;
  return nve::linking_win_detail::win32_assoc_has_protocol_handler(
      nve::linking_cxx::extract_url_scheme(valid));
#elif defined(NVE_LINKING_QT_HAS_GIO)
  const std::string scheme(nve::linking_cxx::extract_url_scheme(valid));
  GAppInfo* app = g_app_info_get_default_for_uri_scheme(scheme.c_str());
  if (app != nullptr) {
    g_object_unref(app);
    return true;
  }
  return false;
#else
  const std::string_view scheme = nve::linking_cxx::extract_url_scheme(valid);
  return nve::host::ascii_iequals(scheme, "http") || nve::host::ascii_iequals(scheme, "https") ||
         nve::host::ascii_iequals(scheme, "mailto");
#endif
}

std::optional<std::string> QtLinkingHost::initialUrl(NveSurfaceToken /*surface*/) {
  std::lock_guard<std::mutex> lock(mu_);
  return initial_url_;
}

std::optional<std::string> QtLinkingHost::takePendingUrl(NveSurfaceToken surface) {
  return pending_urls_.take(surface);
}

}  // namespace nve::linking_qt
