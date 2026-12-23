#include <nv/image/qt/widget.hpp>

#include <QColor>
#include <QPainter>
#include <QString>

namespace nv::image_qt {

ImageWidget::ImageWidget(QWidget* parent, size_t max_cache_entries)
    : QWidget(parent), cache_(max_cache_entries) {}

void ImageWidget::set_url(std::string_view url) {
  if (has_source_ && is_url_ && url_ == url) return;
  has_source_ = !url.empty();
  is_url_ = true;
  url_.assign(url);
  encoded_.clear();
  refresh_image();
  update();
}

void ImageWidget::set_encoded_bytes(std::span<const uint8_t> bytes) {
  has_source_ = !bytes.empty();
  is_url_ = false;
  url_.clear();
  encoded_.assign(bytes.begin(), bytes.end());
  refresh_image();
  update();
}

void ImageWidget::set_framing(const nv::media_fit::Framing& framing) {
  if (framing_ == framing) return;
  framing_ = framing;
  update();
}

void ImageWidget::set_sampling(uint8_t sampling) {
  if (sampling_ == sampling) return;
  sampling_ = sampling;
  update();
}

void ImageWidget::set_tint(std::optional<uint32_t> rgba) {
  if (tint_ == rgba) return;
  tint_ = rgba;
  refresh_image();
  update();
}

void ImageWidget::set_alt(std::string_view alt) {
  setAccessibleName(QString::fromUtf8(alt.data(), static_cast<qsizetype>(alt.size())));
}

void ImageWidget::refresh_image() {
  if (!has_source_) {
    resolved_ = QImage();
    return;
  }
  const nv::image::ImageSource src =
      is_url_ ? nv::image::ImageSource::from_url(url_) : nv::image::ImageSource::from_encoded(encoded_);
  QImage base = cache_.get(src);
  if (base.isNull()) {
    resolved_ = QImage();
    return;
  }
  if (tint_.has_value()) {
    const uint32_t c = *tint_;
    resolved_ = tinted_image(base, QColor(static_cast<int>(c & 0xFFu), static_cast<int>((c >> 8) & 0xFFu),
                                          static_cast<int>((c >> 16) & 0xFFu), static_cast<int>((c >> 24) & 0xFFu)));
  } else {
    resolved_ = std::move(base);
  }
}

void ImageWidget::paintEvent(QPaintEvent*) {
  if (resolved_.isNull()) return;
  QPainter painter(this);
  (void)paint_image(painter, QRectF(0.0, 0.0, static_cast<qreal>(width()), static_cast<qreal>(height())), resolved_,
                    framing_, sampling_);
}

}  // namespace nv::image_qt
