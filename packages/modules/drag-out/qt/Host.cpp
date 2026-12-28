#include <nv/drag_out/provider.hpp>

#include <QApplication>
#include <QByteArray>
#include <QColor>
#include <QDrag>
#include <QFont>
#include <QFontMetrics>
#include <QImage>
#include <QList>
#include <QMetaObject>
#include <QMimeData>
#include <QPainter>
#include <QPainterPath>
#include <QPixmap>
#include <QPoint>
#include <QPointer>
#include <QString>
#include <QUrl>
#include <QWidget>

#include <cmath>
#include <atomic>
#include <memory>
#include <optional>
#include <string>

namespace nv::drag_out {
namespace {

Qt::DropActions qt_actions(uint8_t m) noexcept {
  Qt::DropActions a = Qt::IgnoreAction;
  if (m & kAllowCopy) a |= Qt::CopyAction;
  if (m & kAllowMove) a |= Qt::MoveAction;
  if (m & kAllowLink) a |= Qt::LinkAction;
  return a;
}

hybrid::DragOperation from_qt_action(Qt::DropAction a) noexcept {
  if (a == Qt::CopyAction) return hybrid::DragOperation::Copy;
  if (a == Qt::MoveAction) return hybrid::DragOperation::Move;
  if (a == Qt::LinkAction) return hybrid::DragOperation::Link;
  return hybrid::DragOperation::None;
}

QMimeData* build_mime_data(const hybrid::DragOutRequest& req) {
  auto* mime = new QMimeData();
  QList<QUrl> urls;
  for (const auto& item : req.items) {
    if (item.filename && !safe_filename(*item.filename)) { delete mime; return nullptr; }
    if (item.kind == hybrid::DragItemKind::Text && item.text && !item.text->empty()) {
      const QString s = QString::fromUtf8(item.text->data(), static_cast<qsizetype>(item.text->size()));
      if (item.mimeType == "text/html") mime->setHtml(s); else mime->setText(s);
      if (!item.mimeType.empty() && item.mimeType != "text/plain") {
        mime->setData(QString::fromUtf8(item.mimeType.data(), static_cast<qsizetype>(item.mimeType.size())),
                      QByteArray(item.text->data(), static_cast<qsizetype>(item.text->size())));
      }
    } else if (item.kind == hybrid::DragItemKind::Uri && item.text && allowed_drag_uri(*item.text)) {
      urls.append(QUrl(QString::fromUtf8(item.text->data(), static_cast<qsizetype>(item.text->size()))));
    } else if (item.kind == hybrid::DragItemKind::File && item.text) {
      const auto path = local_file_path(*item.text);
      if (!path) { delete mime; return nullptr; }
      urls.append(QUrl::fromLocalFile(QString::fromUtf8(path->data(), static_cast<qsizetype>(path->size()))));
    } else if ((item.kind == hybrid::DragItemKind::Image || item.kind == hybrid::DragItemKind::Bytes) && !item.bytes.empty()) {
      const QByteArray raw(reinterpret_cast<const char*>(item.bytes.data()), static_cast<qsizetype>(item.bytes.size()));
      if (item.kind == hybrid::DragItemKind::Image) {
        QImage img;
        if (img.loadFromData(raw)) mime->setImageData(img);
      }
      if (!item.mimeType.empty()) {
        mime->setData(QString::fromUtf8(item.mimeType.data(), static_cast<qsizetype>(item.mimeType.size())), raw);
      }
    }
  }
  if (!urls.isEmpty()) mime->setUrls(urls);
  return mime;
}

QPixmap build_preview_pixmap(const std::optional<hybrid::DragPreview>& p, size_t item_count) {
  if (!p) return {};
  if (p->kind == hybrid::DragPreviewKind::RgbaImage) {
    const auto expected = checked_rgba_bytes(p->width, p->height);
    if (!expected || p->bytes.size() != *expected) return {};
    QImage img(p->bytes.data(), static_cast<int>(p->width), static_cast<int>(p->height),
               static_cast<int>(p->width * 4u), QImage::Format_RGBA8888);
    QPixmap px = QPixmap::fromImage(img.copy());
    if (p->scaleFactor > 0.0f) px.setDevicePixelRatio(p->scaleFactor);
    return px;
  }
  if (p->kind == hybrid::DragPreviewKind::EncodedImage && !p->bytes.empty()) {
    QPixmap px;
    if (!px.loadFromData(p->bytes.data(), static_cast<unsigned int>(p->bytes.size()))) return {};
    if (p->width > 0 && p->height > 0) {
      px = px.scaled(static_cast<int>(p->width), static_cast<int>(p->height), Qt::KeepAspectRatio, Qt::SmoothTransformation);
    }
    return px;
  }
  if (p->kind == hybrid::DragPreviewKind::LabelBadge && p->label && !p->label->empty()) {
    QString text = QString::fromUtf8(p->label->data(), static_cast<qsizetype>(p->label->size()));
    const uint32_t badge = p->badgeCount > 0 ? p->badgeCount : (item_count > 1 ? static_cast<uint32_t>(item_count) : 0u);
    if (badge > 1) text += QStringLiteral(" (%1)").arg(badge);
    QFont font; font.setPointSize(11); font.setWeight(QFont::Medium);
    const QFontMetrics fm(font);
    const int w = fm.horizontalAdvance(text) + 24, h = fm.height() + 12;
    QPixmap px(w, h); px.fill(Qt::transparent);
    QPainter pt(&px); pt.setRenderHint(QPainter::Antialiasing, true);
    QPainterPath path; path.addRoundedRect(QRectF(0, 0, w, h), h * 0.5, h * 0.5);
    pt.fillPath(path, QColor(24, 24, 27, 235));
    pt.setPen(Qt::white); pt.setFont(font);
    pt.drawText(QRect(0, 0, w, h), Qt::AlignCenter, text);
    return px;
  }
  return {};
}

}  // namespace

class QtDragOutHost final : public DragOutBase {
 public:
  explicit QtDragOutHost(NvDirectEventSink sink)
      : DragOutBase(sink, {true, true, true, true, true, true, 0, 0}) {}

  void startDrag(NvSurfaceToken, uint64_t, const hybrid::DragOutRequest& req,
                 std::function<void(int32_t, hybrid::DragOutResult)> on_done) override {
    QWidget* anchor = QApplication::activeWindow();
    if (!anchor) {
      const auto all = QApplication::topLevelWidgets();
      if (!all.isEmpty()) anchor = all.first();
    }
    if (!anchor) return on_done(NV_MOD_NOT_FOUND, {});
    const Qt::DropActions supported = qt_actions(req.allowedOperations);
    if (supported == Qt::IgnoreAction) return on_done(NV_MOD_INVALID_ARG, {});
    QMimeData* mime = build_mime_data(req);
    if (!mime) return on_done(NV_MOD_INVALID_ARG, {});

    const uint32_t sid = allocate_session_id();
    emit_session(sid, hybrid::DragOutPhase::Started, hybrid::DragOperation::None, req.originX, req.originY);
    drag_active_.store(true, std::memory_order_release);
    QPointer<QDrag> drag(new QDrag(anchor));
    if (!drag) { drag_active_.store(false, std::memory_order_release); return on_done(NV_MOD_IO_ERROR, {}); }
    drag->setMimeData(mime);
    const QPixmap px = build_preview_pixmap(req.preview, req.items.size());
    if (!px.isNull()) {
      drag->setPixmap(px);
      if (req.preview) {
        drag->setHotSpot(QPoint(static_cast<int>(std::lround(req.preview->hotspotX)),
                                static_cast<int>(std::lround(req.preview->hotspotY))));
      }
    }
    const auto op = drag ? from_qt_action(drag->exec(supported)) : hybrid::DragOperation::None;
    if (drag) delete drag.data();
    drag_active_.store(false, std::memory_order_release);
    const bool cancelled = (op == hybrid::DragOperation::None);
    emit_session(sid, cancelled ? hybrid::DragOutPhase::Cancelled : hybrid::DragOutPhase::Ended, op, req.originX, req.originY);
    on_done(NV_MOD_OK, make_result(sid, op, cancelled));
  }

  bool cancelDrag(NvSurfaceToken) override {
    if (!qApp || !drag_active_.load(std::memory_order_acquire)) return false;
    QMetaObject::invokeMethod(qApp, [] { QDrag::cancel(); }, Qt::QueuedConnection);
    return true;
  }

 private:
  std::atomic<bool> drag_active_{false};
};

std::unique_ptr<hybrid::DragOutProvider> make_qt_host(NvDirectEventSink sink) {
  return std::make_unique<QtDragOutHost>(sink);
}

}  // namespace nv::drag_out
