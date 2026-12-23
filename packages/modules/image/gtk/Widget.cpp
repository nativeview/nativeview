#include <nv/image/gtk/paintable.hpp>
#include <nv/image/gtk/widget.hpp>

namespace nv::image_gtk {

ImageWidget::ImageWidget(size_t max_cache_entries) : cache_(max_cache_entries) {
  picture_ = gtk_picture_new();
  g_object_ref_sink(picture_);
  gtk_picture_set_can_shrink(GTK_PICTURE(picture_), TRUE);
  gtk_picture_set_content_fit(GTK_PICTURE(picture_), GTK_CONTENT_FIT_FILL);
  destroy_handler_ =
      g_signal_connect(picture_, "destroy", G_CALLBACK(&ImageWidget::on_destroy), this);
}

ImageWidget::~ImageWidget() {
  if (picture_ != nullptr) {
    if (destroy_handler_ != 0u) {
      g_signal_handler_disconnect(picture_, destroy_handler_);
      destroy_handler_ = 0u;
    }
    gtk_picture_set_paintable(GTK_PICTURE(picture_), nullptr);
    g_object_unref(picture_);
    picture_ = nullptr;
  }
}

void ImageWidget::set_url(std::string_view url) {
  if (has_source_ && is_url_ && url_ == url) return;
  has_source_ = !url.empty();
  is_url_ = true;
  url_.assign(url);
  encoded_.clear();
  refresh_texture();
}

void ImageWidget::set_encoded_bytes(std::span<const uint8_t> bytes) {
  has_source_ = !bytes.empty();
  is_url_ = false;
  url_.clear();
  encoded_.assign(bytes.begin(), bytes.end());
  refresh_texture();
}

void ImageWidget::set_framing(const nv::media_fit::Framing& framing) {
  if (framing_ == framing) return;
  framing_ = framing;
  if (picture_ == nullptr) return;
  if (GdkPaintable* p = gtk_picture_get_paintable(GTK_PICTURE(picture_));
      p != nullptr && is_framed_paintable(p)) {
    framed_paintable_set(p, framing_, sampling_ == NV_IMAGE_SAMPLING_NEAREST);
  }
}

void ImageWidget::set_sampling(uint8_t sampling) {
  if (sampling_ == sampling) return;
  sampling_ = sampling;
  if (picture_ == nullptr) return;
  if (GdkPaintable* p = gtk_picture_get_paintable(GTK_PICTURE(picture_));
      p != nullptr && is_framed_paintable(p)) {
    framed_paintable_set(p, framing_, sampling_ == NV_IMAGE_SAMPLING_NEAREST);
  }
}

void ImageWidget::set_tint(std::optional<uint32_t> rgba) {
  if (tint_ == rgba) return;
  tint_ = rgba;
  refresh_texture();
}

void ImageWidget::set_alt(std::string_view alt) {
  if (picture_ == nullptr) return;
  std::string z(alt);
  gtk_picture_set_alternative_text(GTK_PICTURE(picture_), z.empty() ? nullptr : z.c_str());
}

void ImageWidget::refresh_texture() {
  if (picture_ == nullptr) return;
  if (!has_source_) {
    gtk_picture_set_paintable(GTK_PICTURE(picture_), nullptr);
    return;
  }
  const nv::image::ImageSource src =
      is_url_ ? nv::image::ImageSource::from_url(url_) : nv::image::ImageSource::from_encoded(encoded_);
  GdkTexture* base = cache_.get(src);
  if (base == nullptr) {
    gtk_picture_set_paintable(GTK_PICTURE(picture_), nullptr);
    return;
  }
  GdkTexture* owned_tinted = tint_.has_value() ? tint_texture(base, *tint_) : nullptr;
  GdkTexture* active = owned_tinted != nullptr ? owned_tinted : base;
  GdkPaintable* paintable = framed_paintable_new(active, framing_, sampling_ == NV_IMAGE_SAMPLING_NEAREST);
  gtk_picture_set_paintable(GTK_PICTURE(picture_), paintable);
  if (paintable != nullptr) g_object_unref(paintable);
  if (owned_tinted != nullptr) g_object_unref(owned_tinted);
}

void ImageWidget::on_destroy(GtkWidget*, gpointer data) {
  auto* self = static_cast<ImageWidget*>(data);
  if (self == nullptr) return;
  self->destroy_handler_ = 0u;
  self->picture_ = nullptr;
}

}  // namespace nv::image_gtk
