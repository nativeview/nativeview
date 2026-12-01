// Thin pure-Qt `QEvent::FileOpen` forwarder feeding any canonical OS `LinkingHostBase`.
#pragma once

#include <nve/linking/incoming_urls.hpp>

#include <QByteArray>
#include <QCoreApplication>
#include <QEvent>
#include <QFileOpenEvent>
#include <QObject>
#include <QString>
#include <QUrl>

#include <memory>
#include <string_view>

namespace nve::linking_qt {

/// Installs a `QCoreApplication` event filter forwarding `QEvent::FileOpen` URLs into the
/// canonical OS `LinkingHostBase` (`AppleLinkingHost`, `WinLinkingHost`, or `LinuxLinkingHost`).
class QtFileOpenBridge final {
 public:
  explicit QtFileOpenBridge(nve::linking_cxx::LinkingHostBase& target) noexcept
      : target_(target) {}
  ~QtFileOpenBridge() noexcept { remove(); }

  QtFileOpenBridge(const QtFileOpenBridge&) = delete;
  QtFileOpenBridge& operator=(const QtFileOpenBridge&) = delete;

  void install() {
    QCoreApplication* app = QCoreApplication::instance();
    if (app == nullptr || filter_ != nullptr) return;
    filter_ = std::make_unique<Filter>(target_);
    app->installEventFilter(filter_.get());
  }

  void remove() noexcept {
    if (filter_ == nullptr) return;
    if (QCoreApplication* app = QCoreApplication::instance(); app != nullptr) {
      app->removeEventFilter(filter_.get());
    }
    filter_.reset();
  }

 private:
  class Filter final : public QObject {
   public:
    explicit Filter(nve::linking_cxx::LinkingHostBase& target) : target_(target) {}

   protected:
    bool eventFilter(QObject* watched, QEvent* event) override {
      if (event != nullptr && event->type() == QEvent::FileOpen) {
        const auto* open_ev = static_cast<const QFileOpenEvent*>(event);
        const QUrl url = open_ev->url();
        const QString str = url.isValid() ? url.toString() : open_ev->file();
        if (!str.isEmpty()) {
          const QByteArray utf8 = str.toUtf8();
          (void)target_.deliver_incoming_url(
              std::string_view(utf8.constData(), static_cast<size_t>(utf8.size())));
        }
        return true;
      }
      return QObject::eventFilter(watched, event);
    }

   private:
    nve::linking_cxx::LinkingHostBase& target_;
  };

  nve::linking_cxx::LinkingHostBase& target_;
  std::unique_ptr<Filter> filter_;
};

}  // namespace nve::linking_qt
