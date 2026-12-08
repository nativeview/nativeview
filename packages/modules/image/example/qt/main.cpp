// Standalone Qt 6 Widgets showcase for `nativeview-image` (`nv::image_qt`).
#include <algorithm>
#include <cstdint>
#include <functional>
#include <iostream>
#include <limits>
#include <memory>
#include <string>
#include <vector>

#include <QApplication>
#include <QButtonGroup>
#include <QColor>
#include <QFont>
#include <QHBoxLayout>
#include <QImage>
#include <QLabel>
#include <QMainWindow>
#include <QPaintEvent>
#include <QPainter>
#include <QPainterPath>
#include <QPen>
#include <QPointer>
#include <QPushButton>
#include <QRectF>
#include <QStatusBar>
#include <QString>
#include <QVBoxLayout>
#include <QWidget>
#include <QtGlobal>

#include <nv/host/testing/showcase_pixels.hpp>
#include <nv/host/testing/showcase_qt.hpp>
#include <nv/image/qt/paint_component.hpp>
#include <nv/qt/paint.hpp>
#include "../scenes.hpp"

namespace {

namespace sc = nv::image::showcase;
namespace test = nv::host::testing;

QImage resolve_preset_image(nv::image_qt::NvQtImageCache& cache, sc::ImagePreset preset,
                            sc::TintPreset tint, bool via_data_uri = false) {
  const sc::PresetAsset& asset = sc::preset_asset(preset);
  const nv::image::ImageSource src =
      via_data_uri ? nv::image::ImageSource::from_url(asset.data_uri)
                   : nv::image::ImageSource::from_encoded(asset.png_bytes);
  QImage img = cache.get(src);
  if (!img.isNull()) {
    if (const auto rgba = sc::tint_rgba(tint)) {
      img = nv::image_qt::tinted_image(img, nv::qt::qcolor(*rgba));
    }
  }
  return img;
}

bool paint_stage_image(QPainter& p, const QRectF& box, const QImage& img, uint8_t fit,
                       uint8_t sampling, bool rounded) {
  p.save();
  if (rounded) {
    QPainterPath clip;
    clip.addRoundedRect(box, 18.0, 18.0);
    p.setClipPath(clip);
  } else {
    p.setClipRect(box);
  }
  const bool ok = nv::image_qt::paint_image(p, box, img, fit, sampling);
  p.restore();
  return ok;
}

class StageWidget final : public QWidget {
 public:
  explicit StageWidget(QWidget* parent = nullptr) : QWidget(parent) {
    setMinimumSize(static_cast<int>(sc::kCanvasWidth), static_cast<int>(sc::kCanvasHeight));
  }

  const sc::ImageShowcaseParams& params() const noexcept { return params_; }

  void set_params(const sc::ImageShowcaseParams& next) {
    params_ = next;
    if (on_params_changed_) on_params_changed_(params_);
    update();
  }

  void set_on_params_changed(std::function<void(const sc::ImageShowcaseParams&)> cb) {
    on_params_changed_ = std::move(cb);
    if (on_params_changed_) on_params_changed_(params_);
  }

  [[nodiscard]] QRectF primary_stage_rect() const noexcept {
    const QRectF panel = QRectF(rect()).adjusted(8.0, 8.0, -8.0, -8.0);
    const QRectF primary_card(panel.left() + 14.0, panel.top() + 14.0,
                              std::max(160.0, panel.width() - 28.0), 218.0);
    const auto [sw, sh] = sc::stage_size(params_.stage);
    const qreal box_w = std::min<qreal>(sw, std::max(32.0, primary_card.width() - 28.0));
    const qreal box_h = std::min<qreal>(sh, std::max(32.0, primary_card.height() - 24.0));
    return QRectF(primary_card.center().x() - box_w * 0.5,
                  primary_card.center().y() - box_h * 0.5, box_w, box_h);
  }

 protected:
  void paintEvent(QPaintEvent*) override {
    if (width() <= 0 || height() <= 0) return;
    QPainter painter(this);
    painter.setRenderHint(QPainter::Antialiasing, true);
    painter.setRenderHint(QPainter::TextAntialiasing, true);

    const QRectF panel = QRectF(rect()).adjusted(8.0, 8.0, -8.0, -8.0);
    painter.setPen(QPen(QColor(51, 65, 85), 1.0));
    painter.setBrush(QColor(sc::kPanelBgRgb[0], sc::kPanelBgRgb[1], sc::kPanelBgRgb[2]));
    painter.drawRoundedRect(panel, 10.0, 10.0);

    const QImage img = resolve_preset_image(cache_, params_.preset, params_.tint);

    // Primary stage card.
    const QRectF primary_card(panel.left() + 14.0, panel.top() + 14.0,
                              std::max(160.0, panel.width() - 28.0), 218.0);
    painter.setPen(QPen(QColor(51, 65, 85), 1.0));
    painter.setBrush(QColor(sc::kCardBgRgb[0], sc::kCardBgRgb[1], sc::kCardBgRgb[2]));
    painter.drawRoundedRect(primary_card, 8.0, 8.0);

    const QRectF stage_rect = primary_stage_rect();

    painter.setPen(Qt::NoPen);
    painter.setBrush(QColor(sc::kStageBgRgb[0], sc::kStageBgRgb[1], sc::kStageBgRgb[2]));
    if (params_.rounded) {
      painter.drawRoundedRect(stage_rect, 18.0, 18.0);
    } else {
      painter.drawRect(stage_rect);
    }
    (void)paint_stage_image(painter, stage_rect, img, params_.fit, params_.sampling,
                            params_.rounded);
    painter.setPen(QPen(QColor(56, 189, 248), 1.25));
    painter.setBrush(Qt::NoBrush);
    if (params_.rounded) {
      painter.drawRoundedRect(stage_rect, 18.0, 18.0);
    } else {
      painter.drawRect(stage_rect);
    }

    // 5-fit live comparison strip.
    const qreal strip_top = primary_card.bottom() + 14.0;
    const qreal strip_left = panel.left() + 14.0;
    const qreal strip_w = std::max(160.0, panel.width() - 28.0);
    const qreal gap = 10.0;
    const qreal card_w = std::max(64.0, (strip_w - gap * 4.0) / 5.0);
    const qreal card_h = std::max(84.0, panel.bottom() - 14.0 - strip_top);

    QFont title_font;
    title_font.setPixelSize(11);
    title_font.setWeight(QFont::DemiBold);

    for (size_t i = 0u; i < sc::kAllFits.size(); ++i) {
      const uint8_t item_fit = sc::kAllFits[i];
      const bool selected = item_fit == params_.fit;
      const QRectF card(strip_left + static_cast<qreal>(i) * (card_w + gap), strip_top, card_w,
                        card_h);
      painter.setPen(QPen(selected ? QColor(56, 189, 248) : QColor(51, 65, 85),
                          selected ? 1.5 : 1.0));
      painter.setBrush(QColor(sc::kCardBgRgb[0], sc::kCardBgRgb[1], sc::kCardBgRgb[2]));
      painter.drawRoundedRect(card, 8.0, 8.0);

      painter.setFont(title_font);
      painter.setPen(selected ? QColor(56, 189, 248) : QColor(148, 163, 184));
      painter.drawText(QRectF(card.left() + 8.0, card.top() + 6.0, card.width() - 16.0, 18.0),
                       Qt::AlignLeft | Qt::AlignVCenter | Qt::TextSingleLine,
                       sc::fit_label(item_fit));

      const QRectF thumb(card.left() + 8.0, card.top() + 26.0, std::max(24.0, card.width() - 16.0),
                         std::max(24.0, card.height() - 34.0));
      painter.setPen(Qt::NoPen);
      painter.setBrush(QColor(sc::kStageBgRgb[0], sc::kStageBgRgb[1], sc::kStageBgRgb[2]));
      painter.drawRect(thumb);
      (void)paint_stage_image(painter, thumb, img, item_fit, params_.sampling, false);
    }
  }

 private:
  sc::ImageShowcaseParams params_{};
  nv::image_qt::NvQtImageCache cache_{16u};
  std::function<void(const sc::ImageShowcaseParams&)> on_params_changed_;
};

int run_self_test_impl(int& argc, char** argv) {
  if (qEnvironmentVariableIsEmpty("QT_QPA_PLATFORM")) {
    qputenv("QT_QPA_PLATFORM", "offscreen");
  }
  QApplication app(argc, argv);

  nv::image_qt::NvQtImageCache cache(16u);
  auto rasterize = [&](const sc::ImageShowcaseParams& params, int w, int h) -> std::vector<uint8_t> {
    if (w <= 0 || h <= 0) return {};
    const QImage src_img = resolve_preset_image(cache, params.preset, params.tint);
    if (src_img.isNull()) return {};
    QImage target(w, h, QImage::Format_RGBA8888);
    target.fill(QColor(sc::kStageBgRgb[0], sc::kStageBgRgb[1], sc::kStageBgRgb[2]));
    {
      QPainter painter(&target);
      const bool ok = paint_stage_image(
          painter, QRectF(0.0, 0.0, static_cast<qreal>(w), static_cast<qreal>(h)), src_img,
          params.fit, params.sampling, params.rounded);
      if (!ok) return {};
    }
    return test::qimage_to_tight_rgba(target);
  };

  // 1-5. Shared pixel assertions across presets, 5 fits, sampling, alpha+tints, rounded clip.
  if (!sc::run_shared_pixel_self_test(rasterize)) return 1;

  // 6. NvQtImageCache hit/miss, data:image/png;base64 URI decoding, and memory pressure trim.
  {
    const sc::PresetAsset& asset = sc::preset_asset(sc::ImagePreset::LandscapeBands);
    const nv::image::ImageSource uri_src = nv::image::ImageSource::from_url(asset.data_uri);
    const uint64_t misses_before = cache.misses();
    const QImage first = cache.get(uri_src);
    const uint64_t hits_before = cache.hits();
    const QImage second = cache.get(uri_src);
    if (first.isNull() || second.isNull() || first.width() != 64 || first.height() != 32 ||
        cache.misses() != misses_before + 1u || cache.hits() != hits_before + 1u) {
      std::cerr << "FAIL: NvQtImageCache data URI decode/hit check failed\n";
      return 1;
    }
    cache.trim_memory(NV_MEMORY_PRESSURE_CRITICAL);
    if (cache.size() != 0u) {
      std::cerr << "FAIL: NvQtImageCache did not clear on NV_MEMORY_PRESSURE_CRITICAL\n";
      return 1;
    }
  }

  // 7. paint_image and image_fit_rects degenerate / non-finite / inactive painter guards.
  {
    const QImage valid = resolve_preset_image(cache, sc::ImagePreset::PixelSprite,
                                              sc::TintPreset::Original);
    QImage canvas(32, 32, QImage::Format_RGBA8888);
    QPainter active(&canvas);
    QPainter inactive;
    const double nan_d = std::numeric_limits<double>::quiet_NaN();
    const double inf_d = std::numeric_limits<double>::infinity();
    const double huge_d = static_cast<double>(std::numeric_limits<float>::max()) * 2.0;
    QRectF dst, src;
    if (nv::image_qt::paint_image(inactive, QRectF(0, 0, 32, 32), valid, NV_IMAGE_FIT_COVER) ||
        nv::image_qt::paint_image(active, QRectF(nan_d, 0, 32, 32), valid, NV_IMAGE_FIT_COVER) ||
        nv::image_qt::paint_image(active, QRectF(0, inf_d, 32, 32), valid, NV_IMAGE_FIT_COVER) ||
        nv::image_qt::paint_image(active, QRectF(0, 0, 0, 32), valid, NV_IMAGE_FIT_COVER) ||
        nv::image_qt::paint_image(active, QRectF(0, 0, 32, -4), valid, NV_IMAGE_FIT_COVER) ||
        nv::image_qt::paint_image(active, QRectF(0, 0, huge_d, 32), valid, NV_IMAGE_FIT_COVER) ||
        nv::image_qt::image_fit_rects(NV_IMAGE_FIT_COVER, QRectF(0, 0, 0, 32), QSizeF(8, 8), dst,
                                      src) ||
        nv::image_qt::image_fit_rects(NV_IMAGE_FIT_COVER, QRectF(huge_d, 0, 32, 32), QSizeF(8, 8),
                                      dst, src) ||
        !nv::image_qt::tinted_image(QImage(), QColor(255, 0, 0)).isNull()) {
      std::cerr << "FAIL: Qt paint_image / image_fit_rects / tinted_image guard accepted invalid input\n";
      return 1;
    }
  }

  // 8. Plugin factory + live StageWidget grab smoke check.
  {
    auto plugin = nv::image_qt::make_image_paint_component();
    if (!plugin || plugin->table_key() != NV_TABLE_IMAGE_KEY) {
      std::cerr << "FAIL: make_image_paint_component() table_key mismatch\n";
      return 1;
    }
    plugin->on_memory_pressure(NV_MEMORY_PRESSURE_MODERATE);
    plugin->prune_resources();
    plugin->clear();

    StageWidget widget;
    widget.resize(static_cast<int>(sc::kCanvasWidth), static_cast<int>(sc::kCanvasHeight));

    sc::ImageShowcaseParams p1 = widget.params();
    p1.preset = sc::ImagePreset::LandscapeBands;
    p1.fit = NV_IMAGE_FIT_CONTAIN;
    widget.set_params(p1);
    const QImage grab1 = widget.grab().toImage().convertToFormat(QImage::Format_RGBA8888);

    sc::ImageShowcaseParams p2 = p1;
    p2.preset = sc::ImagePreset::AlphaBadge;
    widget.set_params(p2);
    const QImage grab2 = widget.grab().toImage().convertToFormat(QImage::Format_RGBA8888);

    // Compare cropped primary stage interior so chrome/borders alone cannot satisfy the check.
    const QRectF stage_rect = widget.primary_stage_rect().adjusted(4.0, 4.0, -4.0, -4.0);
    const qreal dpr = grab1.devicePixelRatio();
    const QRect interior(static_cast<int>(stage_rect.x() * dpr),
                         static_cast<int>(stage_rect.y() * dpr),
                         static_cast<int>(stage_rect.width() * dpr),
                         static_cast<int>(stage_rect.height() * dpr));
    const std::vector<uint8_t> px1 = test::qimage_to_tight_rgba(grab1.copy(interior));
    const std::vector<uint8_t> px2 = test::qimage_to_tight_rgba(grab2.copy(interior));
    if (!test::verify_distinct("StageWidget grab LandscapeBands vs AlphaBadge", px1, px2, 500u)) {
      return 1;
    }
  }

  std::cout << "PASS: image Qt 6 showcase self-test (4 presets, 5 fits, sampling, alpha+tint, rounded clip, cache, bounds guards, widget grab)\n";
  return 0;
}

int run_gui(int& argc, char** argv) {
  QApplication app(argc, argv);
  QMainWindow win;
  win.setWindowTitle(QStringLiteral("nativeview-image · Qt 6 Showcase"));
  win.resize(900, 620);

  auto* central = new QWidget(&win);
  auto* root = new QVBoxLayout(central);
  root->setContentsMargins(14, 14, 14, 10);
  root->setSpacing(8);

  auto* title = new QLabel(QStringLiteral("nativeview-image (Qt 6 Widgets)"), central);
  QFont tf = title->font();
  tf.setPixelSize(18);
  tf.setWeight(QFont::Bold);
  title->setFont(tf);
  root->addWidget(title);

  auto* stage = new StageWidget(central);

  auto add_row = [&](const char* label_text, auto&& populate) {
    auto* row = new QHBoxLayout();
    row->setSpacing(6);
    auto* lbl = new QLabel(QString::fromUtf8(label_text), central);
    lbl->setFixedWidth(74);
    row->addWidget(lbl);
    populate(row);
    row->addStretch(1);
    root->addLayout(row);
  };

  QPointer<StageWidget> safe_stage(stage);

  add_row("Preset:", [&](QHBoxLayout* row) {
    auto* group = new QButtonGroup(central);
    group->setExclusive(true);
    for (const sc::ImagePreset p : sc::kAllPresets) {
      auto* btn = new QPushButton(QString::fromUtf8(sc::preset_label(p)), central);
      btn->setCheckable(true);
      btn->setChecked(p == stage->params().preset);
      group->addButton(btn);
      row->addWidget(btn);
      QObject::connect(btn, &QPushButton::clicked, central, [safe_stage, p]() {
        if (!safe_stage) return;
        auto next = safe_stage->params();
        next.preset = p;
        safe_stage->set_params(next);
      });
    }
  });

  add_row("Fit:", [&](QHBoxLayout* row) {
    auto* group = new QButtonGroup(central);
    group->setExclusive(true);
    for (const uint8_t f : sc::kAllFits) {
      auto* btn = new QPushButton(QString::fromUtf8(sc::fit_label(f)), central);
      btn->setCheckable(true);
      btn->setChecked(f == stage->params().fit);
      group->addButton(btn);
      row->addWidget(btn);
      QObject::connect(btn, &QPushButton::clicked, central, [safe_stage, f]() {
        if (!safe_stage) return;
        auto next = safe_stage->params();
        next.fit = f;
        safe_stage->set_params(next);
      });
    }
  });

  add_row("Sampling:", [&](QHBoxLayout* row) {
    auto* group = new QButtonGroup(central);
    group->setExclusive(true);
    for (const uint8_t s : sc::kAllSamplings) {
      auto* btn = new QPushButton(QString::fromUtf8(sc::sampling_label(s)), central);
      btn->setCheckable(true);
      btn->setChecked(s == stage->params().sampling);
      group->addButton(btn);
      row->addWidget(btn);
      QObject::connect(btn, &QPushButton::clicked, central, [safe_stage, s]() {
        if (!safe_stage) return;
        auto next = safe_stage->params();
        next.sampling = s;
        safe_stage->set_params(next);
      });
    }
  });

  add_row("Tint:", [&](QHBoxLayout* row) {
    auto* group = new QButtonGroup(central);
    group->setExclusive(true);
    for (const sc::TintPreset t : sc::kAllTints) {
      auto* btn = new QPushButton(QString::fromUtf8(sc::tint_label(t)), central);
      btn->setCheckable(true);
      btn->setChecked(t == stage->params().tint);
      group->addButton(btn);
      row->addWidget(btn);
      QObject::connect(btn, &QPushButton::clicked, central, [safe_stage, t]() {
        if (!safe_stage) return;
        auto next = safe_stage->params();
        next.tint = t;
        safe_stage->set_params(next);
      });
    }
  });

  add_row("Stage:", [&](QHBoxLayout* row) {
    auto* group = new QButtonGroup(central);
    group->setExclusive(true);
    for (const sc::StageShape sh : sc::kAllStages) {
      auto* btn = new QPushButton(QString::fromUtf8(sc::stage_label(sh)), central);
      btn->setCheckable(true);
      btn->setChecked(sh == stage->params().stage);
      group->addButton(btn);
      row->addWidget(btn);
      QObject::connect(btn, &QPushButton::clicked, central, [safe_stage, sh]() {
        if (!safe_stage) return;
        auto next = safe_stage->params();
        next.stage = sh;
        safe_stage->set_params(next);
      });
    }
    auto* round_btn = new QPushButton(QStringLiteral("Rounded 18px"), central);
    round_btn->setCheckable(true);
    round_btn->setChecked(stage->params().rounded);
    row->addWidget(round_btn);
    QObject::connect(round_btn, &QPushButton::toggled, central, [safe_stage](bool on) {
      if (!safe_stage) return;
      auto next = safe_stage->params();
      next.rounded = on;
      safe_stage->set_params(next);
    });
  });

  root->addWidget(stage, 1);

  QPointer<QStatusBar> bar(win.statusBar());
  stage->set_on_params_changed([bar](const sc::ImageShowcaseParams& p) {
    if (bar) bar->showMessage(QString::fromStdString(sc::format_status(p)));
  });

  win.setCentralWidget(central);
  win.show();
  return app.exec();
}

}  // namespace

int main(int argc, char** argv) {
  return test::run_showcase_entry(argc, argv, run_self_test_impl, run_gui);
}
