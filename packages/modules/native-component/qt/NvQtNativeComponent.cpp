// Qt 6 toolkit adapters of `nv::native_component::Component`: custom events through
// `QtHost::dispatch_custom`, a styled `QLabel` (Widgets) / painted item (Quick) placeholder,
// `qWarning` diagnostics.
#include <nv/native_component/qt/native_component.hpp>

#include <QColor>
#include <QLabel>
#include <QString>
#include <QWidget>
#include <QtGlobal>

#if defined(NV_QT_HAS_QUICK)
#include <QPainter>
#include <QQuickItem>
#include <QQuickPaintedItem>
#endif

#include <string>

namespace nv::native_component_qt {
namespace {

using nv::native_component::kPlaceholderFill;
using nv::native_component::kPlaceholderStroke;
using nv::native_component::Rgba8;

QColor qcolor(Rgba8 c) { return QColor(c.r, c.g, c.b, c.a); }

QString css(Rgba8 c) { return QStringLiteral("rgba(%1,%2,%3,%4)").arg(c.r).arg(c.g).arg(c.b).arg(c.a); }

/// Shared by the Widgets and Quick toolkits.
struct QtCommon {
  using Host = nv::qt::QtHost*;
  static bool send_event(Host host, uint32_t node_id, std::string_view name, std::span<const uint8_t> data) {
    return host != nullptr && host->dispatch_custom(node_id, name, data);
  }
  static void warn(std::string_view message) noexcept {
    qWarning("%.*s", static_cast<int>(message.size()), message.data());
  }
};

struct WidgetToolkit : QtCommon {
  using Parent = QWidget*;
  static Host host(nv::qt::QtWidgetSyncContext& ctx) noexcept { return ctx.host; }
  static Parent parent(nv::qt::QtWidgetSyncContext& ctx) noexcept { return ctx.root_widget; }
  static QWidget* make_placeholder(nv::qt::QtWidgetSyncContext&, std::string_view label) {
    auto* w = new QLabel(QString::fromUtf8(label.data(), static_cast<qsizetype>(label.size())));
    w->setWordWrap(true);
    w->setAlignment(Qt::AlignCenter);
    w->setStyleSheet(QStringLiteral("QLabel { background-color: %1; border: 1px dashed %2; color: %2; padding: 4px; }")
                         .arg(css(kPlaceholderFill), css(kPlaceholderStroke)));
    return w;
  }
  static void unmounted(QWidget*) noexcept {}  // the host deletes it
};

#if defined(NV_QT_HAS_QUICK)
class PlaceholderItem final : public QQuickPaintedItem {
 public:
  explicit PlaceholderItem(QString label) : label_(std::move(label)) {}
  void paint(QPainter* p) override {
    const QRectF r = boundingRect().adjusted(0.5, 0.5, -0.5, -0.5);
    p->fillRect(r, qcolor(kPlaceholderFill));
    QPen pen(qcolor(kPlaceholderStroke));
    pen.setStyle(Qt::DashLine);
    p->setPen(pen);
    p->drawRect(r);
    p->drawText(r, Qt::AlignCenter | Qt::TextWordWrap, label_);
  }

 private:
  QString label_;
};

struct QuickToolkit : QtCommon {
  using Parent = QQuickItem*;
  static Host host(nv::qt::QtQuickSyncContext& ctx) noexcept { return ctx.host; }
  static Parent parent(nv::qt::QtQuickSyncContext& ctx) noexcept { return ctx.root_item; }
  static QQuickItem* make_placeholder(nv::qt::QtQuickSyncContext&, std::string_view label) {
    return new PlaceholderItem(QString::fromUtf8(label.data(), static_cast<qsizetype>(label.size())));
  }
  static void unmounted(QQuickItem*) noexcept {}  // the host destroys it
};
#endif

}  // namespace

std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_native_component() {
  return std::make_unique<nv::native_component::Component<QWidget*, nv::qt::QtWidgetSyncContext, WidgetToolkit>>(
      widget_registry());
}

std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_native_component() {
#if defined(NV_QT_HAS_QUICK)
  return std::make_unique<nv::native_component::Component<QQuickItem*, nv::qt::QtQuickSyncContext, QuickToolkit>>(
      quick_registry());
#else
  return nullptr;
#endif
}

}  // namespace nv::native_component_qt
