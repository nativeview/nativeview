// Standalone Qt 6 Widgets showcase for `nativeview-svg` (`nv::svg_qt`).
#include <array>
#include <cstdint>
#include <cstring>
#include <exception>
#include <functional>
#include <iostream>
#include <string>
#include <vector>

#include <QApplication>
#include <QButtonGroup>
#include <QHBoxLayout>
#include <QImage>
#include <QLabel>
#include <QMainWindow>
#include <QPainter>
#include <QPen>
#include <QPointer>
#include <QPushButton>
#include <QStatusBar>
#include <QVBoxLayout>
#include <QWidget>
#include <QtGlobal>

#include <nv/svg/qt/paint_component.hpp>
#include "../scenes.hpp"

namespace {

namespace sc = nv::svg::showcase;

class SvgStageWidget final : public QWidget {
 public:
  explicit SvgStageWidget(QWidget* parent = nullptr) : QWidget(parent) {
    setMinimumSize(static_cast<int>(sc::kStageWidth), static_cast<int>(sc::kStageHeight));
    rebuild_picture();
  }

  const sc::SceneParams& params() const noexcept { return params_; }
  const sc::EncodedPicture& picture() const noexcept { return picture_; }

  void set_params(const sc::SceneParams& next) {
    params_ = next;
    rebuild_picture();
    update();
  }

  void set_on_metrics_changed(std::function<void(const sc::SceneParams&, const sc::EncodedPicture&)> cb) {
    on_metrics_changed_ = std::move(cb);
    if (on_metrics_changed_) {
      on_metrics_changed_(params_, picture_);
    }
  }

 protected:
  void paintEvent(QPaintEvent*) override {
    QPainter painter(this);
    painter.setRenderHint(QPainter::Antialiasing, true);
    painter.fillRect(rect(), QColor(15, 23, 42));

    const sc::RectF fit = sc::compute_fit_rect(static_cast<float>(width()), static_cast<float>(height()), params_.fit);
    const QRectF bounds(fit.x, fit.y, fit.w, fit.h);
    painter.fillRect(bounds, QColor(22, 34, 56));
    painter.setPen(QPen(QColor(148, 163, 184, 90), 1.0));
    painter.drawRect(bounds);

    (void)nv::svg_qt::paint_svg(
        painter, bounds, picture_.bytes, sc::effective_tint(params_.tint), params_.rtl_mirror);
  }

 private:
  void rebuild_picture() {
    picture_ = sc::build_showcase_picture(params_);
    if (on_metrics_changed_) {
      on_metrics_changed_(params_, picture_);
    }
  }

  sc::SceneParams params_{};
  sc::EncodedPicture picture_{};
  std::function<void(const sc::SceneParams&, const sc::EncodedPicture&)> on_metrics_changed_;
};

std::vector<uint8_t> image_to_tight_rgba(const QImage& img) {
  if (img.isNull() || img.width() <= 0 || img.height() <= 0) return {};
  const QImage premul = img.format() == QImage::Format_RGBA8888_Premultiplied
                            ? img
                            : img.convertToFormat(QImage::Format_RGBA8888_Premultiplied);
  const int w = premul.width();
  const int h = premul.height();
  std::vector<uint8_t> out(static_cast<size_t>(w) * static_cast<size_t>(h) * 4u);
  for (int y = 0; y < h; ++y) {
    std::memcpy(out.data() + static_cast<size_t>(y) * static_cast<size_t>(w) * 4u, premul.constScanLine(y),
                static_cast<size_t>(w) * 4u);
  }
  return out;
}

std::vector<uint8_t> rasterize_qt_svg(const sc::SceneParams& params, int width, int height) {
  if (width <= 0 || height <= 0) return {};
  const sc::EncodedPicture pic = sc::build_showcase_picture(params);
  QImage img(width, height, QImage::Format_RGBA8888_Premultiplied);
  img.fill(Qt::transparent);
  {
    QPainter p(&img);
    const sc::RectF fit = sc::compute_fit_rect(static_cast<float>(width), static_cast<float>(height), params.fit);
    const bool ok = nv::svg_qt::paint_svg(
        p, QRectF(fit.x, fit.y, fit.w, fit.h), pic.bytes, sc::effective_tint(params.tint), params.rtl_mirror);
    if (!ok) return {};
  }
  return image_to_tight_rgba(img);
}

bool verify_distinct(const char* label, const std::vector<uint8_t>& a, const std::vector<uint8_t>& b) {
  if (a.empty() || b.empty()) {
    std::cerr << "FAIL: empty buffer for " << label << "\n";
    return false;
  }
  if (sc::count_differing_pixels(a, b) == 0u) {
    std::cerr << "FAIL: buffers identical for " << label << "\n";
    return false;
  }
  return true;
}

int run_self_test_impl(int& argc, char** argv) {
  if (qEnvironmentVariableIsEmpty("QT_QPA_PLATFORM")) {
    qputenv("QT_QPA_PLATFORM", "offscreen");
  }
  QApplication app(argc, argv);

  constexpr int kW = 320;
  constexpr int kH = 140;

  // 1. Validate all 4 scenes and verify distinct non-empty rasterized pixel buffers.
  std::array<std::vector<uint8_t>, 4> scene_buffers{};
  for (size_t i = 0u; i < sc::kAllScenes.size(); ++i) {
    sc::SceneParams p{};
    p.scene = sc::kAllScenes[i];
    const sc::EncodedPicture pic = sc::build_showcase_picture(p);
    const nv::svg::picture::DecodeResult validated = nv::svg::picture::validate(pic.bytes);
    if (!validated.ok() || validated.ops_decoded != pic.op_count || !nv::svg::validated_header(pic.bytes).has_value()) {
      std::cerr << "FAIL: invalid nv.res.svg_picture payload for scene " << sc::scene_label(p.scene) << "\n";
      return 1;
    }
    scene_buffers[i] = rasterize_qt_svg(p, kW, kH);
    if (sc::count_non_zero_bytes(scene_buffers[i]) == 0u) {
      std::cerr << "FAIL: blank pixel buffer for scene " << sc::scene_label(p.scene) << "\n";
      return 1;
    }
  }
  for (size_t i = 0u; i < scene_buffers.size(); ++i) {
    for (size_t j = i + 1u; j < scene_buffers.size(); ++j) {
      if (!verify_distinct("scene pair", scene_buffers[i], scene_buffers[j])) return 1;
    }
  }

  // 2. Verify all 4 tints produce distinct non-empty pixel buffers.
  std::array<std::vector<uint8_t>, 4> tint_buffers{};
  for (size_t i = 0u; i < sc::kAllTints.size(); ++i) {
    sc::SceneParams p{};
    p.scene = sc::SvgScene::IconsTint;
    p.tint = sc::kAllTints[i];
    tint_buffers[i] = rasterize_qt_svg(p, kW, kH);
    if (sc::count_non_zero_bytes(tint_buffers[i]) == 0u) {
      std::cerr << "FAIL: blank pixel buffer for tint " << sc::tint_label(p.tint) << "\n";
      return 1;
    }
  }
  for (size_t i = 0u; i < tint_buffers.size(); ++i) {
    for (size_t j = i + 1u; j < tint_buffers.size(); ++j) {
      if (!verify_distinct("tint pair", tint_buffers[i], tint_buffers[j])) return 1;
    }
  }

  // 3. Verify zoom (75%, 100%, 125%) and fit (Wide, Square, Letterbox) visibly change output.
  sc::SceneParams z75{};
  z75.zoom_percent = 75u;
  sc::SceneParams z100{};
  sc::SceneParams z125{};
  z125.zoom_percent = 125u;
  const auto px_z75 = rasterize_qt_svg(z75, kW, kH);
  const auto px_z100 = rasterize_qt_svg(z100, kW, kH);
  const auto px_z125 = rasterize_qt_svg(z125, kW, kH);
  if (!verify_distinct("Zoom 75% vs 100%", px_z75, px_z100) ||
      !verify_distinct("Zoom 100% vs 125%", px_z100, px_z125)) {
    return 1;
  }

  sc::SceneParams fit_sq{};
  fit_sq.fit = sc::FitMode::Square;
  sc::SceneParams fit_lb{};
  fit_lb.fit = sc::FitMode::Letterbox;
  if (!verify_distinct("Fit Wide vs Square", px_z100, rasterize_qt_svg(fit_sq, kW, kH)) ||
      !verify_distinct("Fit Wide vs Letterbox", px_z100, rasterize_qt_svg(fit_lb, kW, kH))) {
    return 1;
  }

  // 4. Verify horizontal pixel symmetry flip for RTL mirroring.
  sc::SceneParams rtl_ltr{};
  rtl_ltr.scene = sc::SvgScene::RtlMirroring;
  rtl_ltr.rtl_mirror = false;
  sc::SceneParams rtl_mirrored = rtl_ltr;
  rtl_mirrored.rtl_mirror = true;
  const auto px_ltr = rasterize_qt_svg(rtl_ltr, kW, kH);
  const auto px_rtl = rasterize_qt_svg(rtl_mirrored, kW, kH);
  if (!verify_distinct("RTL LTR vs Mirrored", px_ltr, px_rtl)) return 1;
  std::string failure;
  if (!sc::verify_horizontal_mirror_flip(px_ltr, px_rtl, kW, kH, &failure)) {
    std::cerr << "FAIL: RTL horizontal mirror symmetry failed: " << failure << "\n";
    return 1;
  }

  // 5. Verify live QWidget::paintEvent path offscreen via QWidget::render across two distinct scenes.
  SvgStageWidget stage;
  stage.resize(static_cast<int>(sc::kStageWidth), static_cast<int>(sc::kStageHeight));
  auto render_stage = [&](sc::SvgScene scene) -> std::vector<uint8_t> {
    sc::SceneParams p = stage.params();
    p.scene = scene;
    stage.set_params(p);
    QImage widget_img(stage.size(), QImage::Format_RGBA8888_Premultiplied);
    widget_img.fill(Qt::transparent);
    stage.render(&widget_img);
    return image_to_tight_rgba(widget_img);
  };
  const std::vector<uint8_t> stage_a = render_stage(sc::kAllScenes[0]);
  const std::vector<uint8_t> stage_b = render_stage(sc::kAllScenes[1]);
  if (sc::count_non_zero_bytes(stage_a) == 0u || sc::count_non_zero_bytes(stage_b) == 0u) {
    std::cerr << "FAIL: SvgStageWidget::render produced blank output\n";
    return 1;
  }
  if (!verify_distinct("SvgStageWidget::render scene A vs B", stage_a, stage_b)) return 1;

  std::cout << "PASS: svg_qt_self_test (4 scenes, 4 tints, zoom/fit, RTL horizontal symmetry)\n";
  return 0;
}

int run_self_test(int& argc, char** argv) noexcept {
  try {
    return run_self_test_impl(argc, argv);
  } catch (const std::exception& err) {
    std::cerr << "FAIL: unexpected exception: " << err.what() << "\n";
    return 1;
  } catch (...) {
    std::cerr << "FAIL: unexpected unknown exception\n";
    return 1;
  }
}

int run_gui(int& argc, char** argv) {
  QApplication app(argc, argv);

  QMainWindow window;
  window.setWindowTitle("NV SVG Qt 6 Showcase");
  window.resize(780, 480);

  auto* central = new QWidget(&window);
  auto* root = new QVBoxLayout(central);

  auto* stage = new SvgStageWidget(central);
  auto* status_label = new QLabel(central);
  window.statusBar()->addPermanentWidget(status_label, 1);

  QPointer<QLabel> safe_status(status_label);
  stage->set_on_metrics_changed([safe_status](const sc::SceneParams& p, const sc::EncodedPicture& pic) {
    if (safe_status) {
      safe_status->setText(QString::fromStdString(sc::format_status(p, pic)));
    }
  });

  // Scene selector row.
  auto* scene_row = new QHBoxLayout();
  scene_row->addWidget(new QLabel("Scene:", central));
  auto* scene_group = new QButtonGroup(central);
  scene_group->setExclusive(true);
  for (sc::SvgScene scene : sc::kAllScenes) {
    auto* btn = new QPushButton(sc::scene_label(scene), central);
    btn->setCheckable(true);
    btn->setChecked(scene == stage->params().scene);
    scene_group->addButton(btn, static_cast<int>(scene));
    scene_row->addWidget(btn);
    QObject::connect(btn, &QPushButton::clicked, &window, [stage, scene]() {
      sc::SceneParams next = stage->params();
      next.scene = scene;
      stage->set_params(next);
    });
  }
  scene_row->addStretch(1);
  root->addLayout(scene_row);

  // Tint + RTL/Zoom/Fit controls row.
  auto* ctrl_row = new QHBoxLayout();
  ctrl_row->addWidget(new QLabel("Tint:", central));
  auto* tint_group = new QButtonGroup(central);
  tint_group->setExclusive(true);
  for (sc::ShowcaseTint tint : sc::kAllTints) {
    auto* btn = new QPushButton(sc::tint_label(tint), central);
    btn->setCheckable(true);
    btn->setChecked(tint == stage->params().tint);
    tint_group->addButton(btn, static_cast<int>(tint));
    ctrl_row->addWidget(btn);
    QObject::connect(btn, &QPushButton::clicked, &window, [stage, tint]() {
      sc::SceneParams next = stage->params();
      next.tint = tint;
      stage->set_params(next);
    });
  }

  auto* rtl_btn = new QPushButton("RTL Mirror", central);
  rtl_btn->setCheckable(true);
  QObject::connect(rtl_btn, &QPushButton::toggled, &window, [stage](bool checked) {
    sc::SceneParams next = stage->params();
    next.rtl_mirror = checked;
    stage->set_params(next);
  });
  ctrl_row->addWidget(rtl_btn);

  auto* zoom_btn = new QPushButton("Zoom: 100%", central);
  QObject::connect(zoom_btn, &QPushButton::clicked, &window, [stage, zoom_btn]() {
    sc::SceneParams next = stage->params();
    next.zoom_percent = sc::SceneParams::next_zoom(next.zoom_percent);
    zoom_btn->setText(QString("Zoom: %1%").arg(next.zoom_percent));
    stage->set_params(next);
  });
  ctrl_row->addWidget(zoom_btn);

  auto* fit_btn = new QPushButton("Fit: Wide", central);
  QObject::connect(fit_btn, &QPushButton::clicked, &window, [stage, fit_btn]() {
    sc::SceneParams next = stage->params();
    next.fit = sc::next_fit(next.fit);
    fit_btn->setText(QString("Fit: %1").arg(sc::fit_label(next.fit)));
    stage->set_params(next);
  });
  ctrl_row->addWidget(fit_btn);
  ctrl_row->addStretch(1);
  root->addLayout(ctrl_row);

  root->addWidget(stage, 1);
  window.setCentralWidget(central);
  window.show();
  return app.exec();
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
