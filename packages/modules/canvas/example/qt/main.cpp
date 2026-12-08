// Standalone Qt 6 Widgets showcase for `nativeview-canvas` (`nv::canvas_qt`).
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
#include <QPointer>
#include <QPushButton>
#include <QStatusBar>
#include <QVBoxLayout>
#include <QWidget>
#include <QtGlobal>

#include <nv/canvas/qt/paint_component.hpp>
#include <nv/canvas/testing/parity_96x96.hpp>
#include "../scenes.hpp"

namespace {

namespace sc = nv::canvas::showcase;

class CanvasStageWidget final : public QWidget {
 public:
  explicit CanvasStageWidget(QWidget* parent = nullptr) : QWidget(parent) {
    setMinimumSize(static_cast<int>(sc::kCanvasWidth), static_cast<int>(sc::kCanvasHeight));
    rebuild_scene();
  }

  const sc::SceneParams& params() const noexcept { return params_; }
  const sc::EncodedScene& encoded() const noexcept { return encoded_; }

  void set_params(const sc::SceneParams& next) {
    params_ = next;
    rebuild_scene();
    update();
  }

  void set_on_metrics_changed(std::function<void(const sc::SceneParams&, const sc::EncodedScene&)> cb) {
    on_metrics_changed_ = std::move(cb);
    if (on_metrics_changed_) {
      on_metrics_changed_(params_, encoded_);
    }
  }

 protected:
  void resizeEvent(QResizeEvent* event) override {
    QWidget::resizeEvent(event);
    rebuild_scene();
  }

  void paintEvent(QPaintEvent*) override {
    QPainter painter(this);
    (void)nv::canvas_qt::paint_draw_list(
        painter, QRectF(0.0, 0.0, static_cast<qreal>(width()), static_cast<qreal>(height())), encoded_.bytes);
  }

 private:
  void rebuild_scene() {
    const float w = width() > 1 ? static_cast<float>(width()) : sc::kCanvasWidth;
    const float h = height() > 1 ? static_cast<float>(height()) : sc::kCanvasHeight;
    encoded_ = sc::build_showcase_draw_list(w, h, params_);
    if (on_metrics_changed_) {
      on_metrics_changed_(params_, encoded_);
    }
  }

  sc::SceneParams params_{};
  sc::EncodedScene encoded_{};
  std::function<void(const sc::SceneParams&, const sc::EncodedScene&)> on_metrics_changed_;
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
    const uint8_t* row = premul.constScanLine(y);
    std::memcpy(out.data() + static_cast<size_t>(y) * static_cast<size_t>(w) * 4u, row,
                static_cast<size_t>(w) * 4u);
  }
  return out;
}

std::array<uint8_t, 4> fetch_unpremul_qt(const QImage& img, int x, int y) noexcept {
  if (img.isNull() || x < 0 || y < 0 || x >= img.width() || y >= img.height()) return {0u, 0u, 0u, 0u};
  const uint8_t* px = img.constScanLine(y) + static_cast<size_t>(x) * 4u;
  return nv::canvas::testing::unpremul_rgba(px[0], px[1], px[2], px[3]);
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

  // 1. Validate all 4 showcase scenes and rasterize distinct non-empty pixel buffers.
  std::array<std::vector<uint8_t>, 4> scene_buffers{};
  for (size_t i = 0u; i < sc::kAllScenes.size(); ++i) {
    sc::SceneParams p{};
    p.scene = sc::kAllScenes[i];
    const sc::EncodedScene encoded = sc::build_showcase_draw_list(sc::kCanvasWidth, sc::kCanvasHeight, p);
    const nv::canvas::DrawListDecodeResult validated = nv::canvas::validate_draw_list(encoded.bytes);
    if (!validated.ok() || validated.ops_decoded != encoded.op_count) {
      std::cerr << "FAIL: validate_draw_list failed for scene " << sc::scene_label(p.scene) << "\n";
      return 1;
    }
    const QImage img = nv::canvas_qt::rasterize_draw_list(
        encoded.bytes, QSizeF(sc::kCanvasWidth, sc::kCanvasHeight), 1.0);
    if (img.isNull() || img.width() != static_cast<int>(sc::kCanvasWidth) ||
        img.height() != static_cast<int>(sc::kCanvasHeight)) {
      std::cerr << "FAIL: rasterize_draw_list returned invalid image for " << sc::scene_label(p.scene) << "\n";
      return 1;
    }
    scene_buffers[i] = image_to_tight_rgba(img);
    if (sc::count_non_zero_bytes(scene_buffers[i]) == 0u) {
      std::cerr << "FAIL: blank pixel buffer for " << sc::scene_label(p.scene) << "\n";
      return 1;
    }
  }
  for (size_t i = 0u; i < scene_buffers.size(); ++i) {
    for (size_t j = i + 1u; j < scene_buffers.size(); ++j) {
      if (!verify_distinct("scene pair", scene_buffers[i], scene_buffers[j])) return 1;
    }
  }

  // 2. Verify palette, clip mask, zoom, and phase step visibly change rasterized pixels.
  auto raster_params = [](const sc::SceneParams& p) -> std::vector<uint8_t> {
    const sc::EncodedScene enc = sc::build_showcase_draw_list(sc::kCanvasWidth, sc::kCanvasHeight, p);
    return image_to_tight_rgba(
        nv::canvas_qt::rasterize_draw_list(enc.bytes, QSizeF(sc::kCanvasWidth, sc::kCanvasHeight), 1.0));
  };

  sc::SceneParams base{};
  const std::vector<uint8_t> ocean = raster_params(base);

  sc::SceneParams sunset = base;
  sunset.palette = sc::ShowcasePalette::Sunset;
  const std::vector<uint8_t> sunset_px = raster_params(sunset);

  sc::SceneParams forest = base;
  forest.palette = sc::ShowcasePalette::Forest;
  const std::vector<uint8_t> forest_px = raster_params(forest);

  if (!verify_distinct("Ocean vs Sunset", ocean, sunset_px) ||
      !verify_distinct("Ocean vs Forest", ocean, forest_px) ||
      !verify_distinct("Sunset vs Forest", sunset_px, forest_px)) {
    return 1;
  }

  sc::SceneParams clipped = base;
  clipped.clip_enabled = true;
  if (!verify_distinct("Clip Mask off vs on", ocean, raster_params(clipped))) return 1;

  sc::SceneParams zoom75 = base;
  zoom75.zoom_percent = 75u;
  sc::SceneParams zoom125 = base;
  zoom125.zoom_percent = 125u;
  const std::vector<uint8_t> z75_px = raster_params(zoom75);
  const std::vector<uint8_t> z125_px = raster_params(zoom125);
  if (!verify_distinct("Zoom 75% vs 100%", z75_px, ocean) ||
      !verify_distinct("Zoom 100% vs 125%", ocean, z125_px) ||
      !verify_distinct("Zoom 75% vs 125%", z75_px, z125_px)) {
    return 1;
  }

  sc::SceneParams stepped = base;
  stepped.phase_step = 1u;
  if (!verify_distinct("Step Frame 0 vs 1", ocean, raster_params(stepped))) return 1;

  // 3. Verify all 12 canonical 96x96 parity probes via single-source fixture.
  const std::vector<uint8_t> parity_bytes = nv::canvas::testing::build_canonical_parity_96x96();
  if (parity_bytes.size() != nv::canvas::testing::kParityByteLen) {
    std::cerr << "FAIL: canonical parity byte length mismatch\n";
    return 1;
  }
  const QImage parity_img = nv::canvas_qt::rasterize_draw_list(
      parity_bytes, QSizeF(nv::canvas::testing::kParityWidth, nv::canvas::testing::kParityHeight), 1.0);
  if (parity_img.isNull() || parity_img.width() < nv::canvas::testing::kParityWidth ||
      parity_img.height() < nv::canvas::testing::kParityHeight) {
    std::cerr << "FAIL: rasterize_draw_list returned invalid canonical parity image\n";
    return 1;
  }
  std::string failure;
  if (!nv::canvas::testing::verify_canonical_parity_96x96(
          [&](int x, int y) { return fetch_unpremul_qt(parity_img, x, y); }, &failure)) {
    std::cerr << "FAIL: canonical parity_96x96 probe failed: " << failure << "\n";
    return 1;
  }

  // Also verify the top-left 96x96 of the showcase Parity 96x96 scene satisfies all 12 probes.
  sc::SceneParams parity_scene_params{};
  parity_scene_params.scene = sc::CanvasScene::Parity96;
  const sc::EncodedScene parity_scene =
      sc::build_showcase_draw_list(sc::kCanvasWidth, sc::kCanvasHeight, parity_scene_params);
  const QImage parity_stage_img = nv::canvas_qt::rasterize_draw_list(
      parity_scene.bytes, QSizeF(sc::kCanvasWidth, sc::kCanvasHeight), 1.0);
  if (parity_stage_img.isNull() || parity_stage_img.width() < nv::canvas::testing::kParityWidth ||
      parity_stage_img.height() < nv::canvas::testing::kParityHeight) {
    std::cerr << "FAIL: rasterize_draw_list returned invalid showcase parity image\n";
    return 1;
  }
  if (!nv::canvas::testing::verify_canonical_parity_96x96(
          [&](int x, int y) { return fetch_unpremul_qt(parity_stage_img, x, y); }, &failure)) {
    std::cerr << "FAIL: showcase Parity 96x96 probe failed: " << failure << "\n";
    return 1;
  }

  // 4. Verify live QWidget::paintEvent path offscreen via QWidget::render across two distinct scenes.
  CanvasStageWidget stage;
  stage.resize(static_cast<int>(sc::kCanvasWidth), static_cast<int>(sc::kCanvasHeight));
  auto render_stage = [&](sc::CanvasScene scene) -> std::vector<uint8_t> {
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
    std::cerr << "FAIL: CanvasStageWidget::render produced blank output\n";
    return 1;
  }
  if (!verify_distinct("CanvasStageWidget::render scene A vs B", stage_a, stage_b)) return 1;

  std::cout << "PASS: canvas_qt_self_test (4 scenes, 3 palettes, clip/zoom/step, 12 parity probes)\n";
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
  window.setWindowTitle("NV Canvas Qt 6 Showcase");
  window.resize(760, 460);

  auto* central = new QWidget(&window);
  auto* root = new QVBoxLayout(central);

  auto* stage = new CanvasStageWidget(central);
  auto* status_label = new QLabel(central);
  window.statusBar()->addPermanentWidget(status_label, 1);

  QPointer<QLabel> safe_status(status_label);
  stage->set_on_metrics_changed([safe_status](const sc::SceneParams& p, const sc::EncodedScene& enc) {
    if (safe_status) {
      safe_status->setText(QString::fromStdString(sc::format_status(p, enc)));
    }
  });

  // Scene selector row.
  auto* scene_row = new QHBoxLayout();
  scene_row->addWidget(new QLabel("Scene:", central));
  auto* scene_group = new QButtonGroup(central);
  scene_group->setExclusive(true);
  for (sc::CanvasScene scene : sc::kAllScenes) {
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

  // Palette + interactive controls row.
  auto* ctrl_row = new QHBoxLayout();
  ctrl_row->addWidget(new QLabel("Palette:", central));
  auto* palette_group = new QButtonGroup(central);
  palette_group->setExclusive(true);
  for (sc::ShowcasePalette palette : sc::kAllPalettes) {
    auto* btn = new QPushButton(sc::palette_label(palette), central);
    btn->setCheckable(true);
    btn->setChecked(palette == stage->params().palette);
    palette_group->addButton(btn, static_cast<int>(palette));
    ctrl_row->addWidget(btn);
    QObject::connect(btn, &QPushButton::clicked, &window, [stage, palette]() {
      sc::SceneParams next = stage->params();
      next.palette = palette;
      stage->set_params(next);
    });
  }

  auto* zoom_btn = new QPushButton("Zoom: 100%", central);
  QObject::connect(zoom_btn, &QPushButton::clicked, &window, [stage, zoom_btn]() {
    sc::SceneParams next = stage->params();
    next.zoom_percent = sc::SceneParams::next_zoom(next.zoom_percent);
    zoom_btn->setText(QString("Zoom: %1%").arg(next.zoom_percent));
    stage->set_params(next);
  });
  ctrl_row->addWidget(zoom_btn);

  auto* clip_btn = new QPushButton("Clip Mask", central);
  clip_btn->setCheckable(true);
  QObject::connect(clip_btn, &QPushButton::toggled, &window, [stage](bool checked) {
    sc::SceneParams next = stage->params();
    next.clip_enabled = checked;
    stage->set_params(next);
  });
  ctrl_row->addWidget(clip_btn);

  auto* step_btn = new QPushButton("Step Frame (+1)", central);
  QObject::connect(step_btn, &QPushButton::clicked, &window, [stage]() {
    sc::SceneParams next = stage->params();
    ++next.phase_step;
    stage->set_params(next);
  });
  ctrl_row->addWidget(step_btn);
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
