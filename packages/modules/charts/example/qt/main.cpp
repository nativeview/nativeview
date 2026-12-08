// Standalone Qt 6 Widgets showcase for `nativeview-charts` (`nv::charts_qt`).
#include <array>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <exception>
#include <functional>
#include <iostream>
#include <limits>
#include <optional>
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

#include <nv/charts/qt/paint_component.hpp>
#include "../scenes.hpp"

namespace {

namespace sc = nv::charts::showcase;

class ChartStageWidget final : public QWidget {
 public:
  explicit ChartStageWidget(QWidget* parent = nullptr) : QWidget(parent) {
    setMinimumSize(static_cast<int>(sc::kChartWidth), static_cast<int>(sc::kChartHeight));
    rebuild_spec();
  }

  const sc::ChartParams& params() const noexcept { return params_; }
  const sc::EncodedChartSpec& encoded() const noexcept { return encoded_; }
  uint64_t spec_generation() const noexcept { return spec_generation_; }

  void set_params(const sc::ChartParams& next) {
    const bool spec_changed =
        next.kind != params_.kind || next.y_scale != params_.y_scale || next.revision != params_.revision;
    params_ = next;
    if (spec_changed) {
      rebuild_spec();
    } else if (on_metrics_changed_) {
      on_metrics_changed_(params_, encoded_);
    }
    update();
  }

  void set_on_metrics_changed(std::function<void(const sc::ChartParams&, const sc::EncodedChartSpec&)> cb) {
    on_metrics_changed_ = std::move(cb);
    if (on_metrics_changed_) {
      on_metrics_changed_(params_, encoded_);
    }
  }

 protected:
  void paintEvent(QPaintEvent*) override {
    if (width() <= 0 || height() <= 0 || !decoded_spec_) return;
    QPainter painter(this);
    painter.setRenderHint(QPainter::Antialiasing, true);
    const nv::charts::ChartPalette palette = sc::resolve_palette(params_.palette);
    const QRectF bounds(0.0, 0.0, static_cast<qreal>(width()), static_cast<qreal>(height()));
    (void)nv::charts_qt::paint_chart(painter, bounds, *decoded_spec_, palette, &layout_cache_, spec_generation_);
  }

 private:
  void rebuild_spec() {
    decoded_spec_.reset();
    layout_cache_.invalidate();
    encoded_ = sc::build_showcase_spec(params_);
    decoded_spec_ = nv::charts::decode_spec_view(encoded_.bytes);
    ++spec_generation_;
    if (on_metrics_changed_) {
      on_metrics_changed_(params_, encoded_);
    }
  }

  sc::ChartParams params_{};
  sc::EncodedChartSpec encoded_{};
  std::optional<nv::charts::ChartSpecModelView> decoded_spec_;
  nv::charts::ChartLayoutCache layout_cache_{};
  uint64_t spec_generation_ = 0u;
  std::function<void(const sc::ChartParams&, const sc::EncodedChartSpec&)> on_metrics_changed_;
};

std::vector<uint8_t> image_to_tight_rgba(const QImage& img) {
  if (img.isNull() || img.width() <= 0 || img.height() <= 0) return {};
  const QImage rgba = img.format() == QImage::Format_RGBA8888 ? img : img.convertToFormat(QImage::Format_RGBA8888);
  const int w = rgba.width();
  const int h = rgba.height();
  std::vector<uint8_t> out(static_cast<size_t>(w) * static_cast<size_t>(h) * 4u);
  for (int y = 0; y < h; ++y) {
    std::memcpy(out.data() + static_cast<size_t>(y) * static_cast<size_t>(w) * 4u, rgba.constScanLine(y),
                static_cast<size_t>(w) * 4u);
  }
  return out;
}

std::vector<uint8_t> rasterize_qt_chart(const sc::ChartParams& params, int width, int height) {
  if (width <= 0 || height <= 0) return {};
  const sc::EncodedChartSpec spec = sc::build_showcase_spec(params);
  if (!nv::charts::validate_spec(spec.bytes).has_value()) return {};
  const nv::charts::ChartPalette palette = sc::resolve_palette(params.palette);
  QImage img(width, height, QImage::Format_RGBA8888);
  img.fill(Qt::transparent);
  {
    QPainter painter(&img);
    const bool ok = nv::charts_qt::paint_chart(
        painter, QRectF(0.0, 0.0, static_cast<qreal>(width), static_cast<qreal>(height)), spec.bytes, palette);
    if (!ok) return {};
  }
  return image_to_tight_rgba(img);
}

bool verify_distinct(const char* label, const std::vector<uint8_t>& a, const std::vector<uint8_t>& b,
                     size_t min_diff_pixels = 200u) {
  if (a.empty() || b.empty()) {
    std::cerr << "FAIL: empty buffer for " << label << "\n";
    return false;
  }
  const size_t diff = sc::count_differing_pixels(a, b);
  if (diff < min_diff_pixels) {
    std::cerr << "FAIL: insufficient pixel diff for " << label << " (diff=" << diff
              << ", required>=" << min_diff_pixels << ")\n";
    return false;
  }
  return true;
}

int run_self_test_impl(int& argc, char** argv) {
  if (qEnvironmentVariableIsEmpty("QT_QPA_PLATFORM")) {
    qputenv("QT_QPA_PLATFORM", "offscreen");
  }
  QApplication app(argc, argv);

  constexpr int kW = static_cast<int>(sc::kChartWidth);
  constexpr int kH = static_cast<int>(sc::kChartHeight);

  // 1. Validate and rasterize all 7 ChartKinds and assert pairwise distinct non-blank pixels.
  std::array<std::vector<uint8_t>, 7u> kind_buffers{};
  for (size_t i = 0u; i < sc::kAllChartKinds.size(); ++i) {
    sc::ChartParams p{};
    p.kind = sc::kAllChartKinds[i];
    const sc::EncodedChartSpec spec = sc::build_showcase_spec(p);
    if (!nv::charts::validate_spec(spec.bytes).has_value() || !nv::charts::decode_spec_view(spec.bytes).has_value()) {
      std::cerr << "FAIL: invalid ChartSpec for kind " << sc::kind_label(p.kind) << "\n";
      return 1;
    }
    kind_buffers[i] = rasterize_qt_chart(p, kW, kH);
    if (!sc::has_non_uniform_pixels(kind_buffers[i])) {
      std::cerr << "FAIL: uniform/blank output for kind " << sc::kind_label(p.kind) << "\n";
      return 1;
    }
  }
  for (size_t i = 0u; i < kind_buffers.size(); ++i) {
    for (size_t j = i + 1u; j < kind_buffers.size(); ++j) {
      const std::string label =
          std::string(sc::kind_label(sc::kAllChartKinds[i])) + " vs " + sc::kind_label(sc::kAllChartKinds[j]);
      if (!verify_distinct(label.c_str(), kind_buffers[i], kind_buffers[j])) return 1;
    }
  }

  // 2. Verify Linear vs Log10 visibly transforms all 4 Cartesian kinds and round-trips cleanly.
  constexpr std::array<nv::charts::ChartKind, 4u> kCartesianKinds = {
      nv::charts::ChartKind::Line,
      nv::charts::ChartKind::Area,
      nv::charts::ChartKind::Bar,
      nv::charts::ChartKind::StackedBar,
  };
  for (const nv::charts::ChartKind kind : kCartesianKinds) {
    sc::ChartParams lin{};
    lin.kind = kind;
    lin.y_scale = nv::charts::AxisScale::Linear;
    sc::ChartParams log = lin;
    log.y_scale = nv::charts::AxisScale::Log10;
    const auto px_lin = rasterize_qt_chart(lin, kW, kH);
    const auto px_log = rasterize_qt_chart(log, kW, kH);
    const std::string label = std::string(sc::kind_label(kind)) + " Linear vs Log10";
    if (!verify_distinct(label.c_str(), px_lin, px_log)) return 1;
    const auto px_restored = rasterize_qt_chart(lin, kW, kH);
    if (px_restored != px_lin) {
      std::cerr << "FAIL: Linear round-trip mismatch for " << sc::kind_label(kind) << "\n";
      return 1;
    }
  }

  // 3. Verify Dark, Light, and Ocean palettes produce distinct outputs and expected background RGB channels.
  sc::ChartParams p_dark{};
  sc::ChartParams p_light{};
  p_light.palette = sc::PalettePreset::Light;
  sc::ChartParams p_ocean{};
  p_ocean.palette = sc::PalettePreset::Ocean;
  const auto px_dark = rasterize_qt_chart(p_dark, kW, kH);
  const auto px_light = rasterize_qt_chart(p_light, kW, kH);
  const auto px_ocean = rasterize_qt_chart(p_ocean, kW, kH);
  if (!verify_distinct("Dark vs Light", px_dark, px_light) ||
      !verify_distinct("Dark vs Ocean", px_dark, px_ocean) ||
      !verify_distinct("Light vs Ocean", px_light, px_ocean)) {
    return 1;
  }
  const auto dark_bg = sc::sample_rgb(px_dark, kW, kH, kW - 8, 8);
  const auto light_bg = sc::sample_rgb(px_light, kW, kH, kW - 8, 8);
  const auto ocean_bg = sc::sample_rgb(px_ocean, kW, kH, kW - 8, 8);
  if (!(dark_bg[0] < 30u && dark_bg[1] < 30u && dark_bg[2] < 35u)) {
    std::cerr << "FAIL: Dark palette background out of range\n";
    return 1;
  }
  if (!(light_bg[0] > 235u && light_bg[1] > 235u && light_bg[2] > 235u)) {
    std::cerr << "FAIL: Light palette background out of range\n";
    return 1;
  }
  if (!(ocean_bg[2] > ocean_bg[0] + 15u)) {
    std::cerr << "FAIL: Ocean palette background not blue-tinted\n";
    return 1;
  }

  // 4. Verify deterministic live data update (rev 0 -> 1) visibly changes Line, Treemap, and Heatmap.
  constexpr std::array<nv::charts::ChartKind, 3u> kUpdateKinds = {
      nv::charts::ChartKind::Line,
      nv::charts::ChartKind::Treemap,
      nv::charts::ChartKind::Heatmap,
  };
  for (const nv::charts::ChartKind kind : kUpdateKinds) {
    sc::ChartParams rev0{};
    rev0.kind = kind;
    sc::ChartParams rev1 = rev0;
    rev1.revision = 1u;
    const std::string label = std::string(sc::kind_label(kind)) + " rev0 vs rev1";
    if (!verify_distinct(label.c_str(), rasterize_qt_chart(rev0, kW, kH), rasterize_qt_chart(rev1, kW, kH))) {
      return 1;
    }
  }

  // 5. Finite coordinate and degenerate dimension guards.
  {
    const sc::EncodedChartSpec spec = sc::build_showcase_spec(sc::ChartParams{});
    QImage guard_img(32, 32, QImage::Format_RGBA8888);
    QPainter guard_painter(&guard_img);
    const double nan = std::numeric_limits<double>::quiet_NaN();
    const double inf = std::numeric_limits<double>::infinity();
    if (nv::charts_qt::paint_chart(guard_painter, QRectF(nan, 0.0, 32.0, 32.0), spec.bytes,
                                   nv::charts::kDefaultDarkPalette) ||
        nv::charts_qt::paint_chart(guard_painter, QRectF(0.0, inf, 32.0, 32.0), spec.bytes,
                                   nv::charts::kDefaultDarkPalette) ||
        nv::charts_qt::paint_chart(guard_painter, QRectF(0.0, 0.0, 0.0, 32.0), spec.bytes,
                                   nv::charts::kDefaultDarkPalette) ||
        nv::charts_qt::paint_chart(guard_painter, QRectF(0.0, 0.0, 32.0, -5.0), spec.bytes,
                                   nv::charts::kDefaultDarkPalette)) {
      std::cerr << "FAIL: finite/degenerate coordinate guard accepted invalid bounds\n";
      return 1;
    }
  }

  // 6. Live ChartStageWidget::render offscreen + palette switch without spec rebuild + safe destruction.
  QPointer<ChartStageWidget> watched_stage;
  {
    auto stage = std::make_unique<ChartStageWidget>();
    watched_stage = stage.get();
    stage->resize(kW, kH);
    const uint64_t gen_before = stage->spec_generation();

    auto render_stage = [&]() -> std::vector<uint8_t> {
      QImage img(stage->size(), QImage::Format_RGBA8888);
      img.fill(Qt::transparent);
      stage->render(&img);
      return image_to_tight_rgba(img);
    };

    const auto stage_line_dark = render_stage();
    sc::ChartParams light_params = stage->params();
    light_params.palette = sc::PalettePreset::Light;
    stage->set_params(light_params);
    if (stage->spec_generation() != gen_before) {
      std::cerr << "FAIL: palette switch unexpectedly rebuilt ChartSpec\n";
      return 1;
    }
    const auto stage_line_light = render_stage();
    if (!verify_distinct("ChartStageWidget Dark vs Light", stage_line_dark, stage_line_light)) return 1;

    sc::ChartParams heat_params = stage->params();
    heat_params.kind = nv::charts::ChartKind::Heatmap;
    stage->set_params(heat_params);
    const auto stage_heatmap = render_stage();
    if (!verify_distinct("ChartStageWidget Line vs Heatmap", stage_line_light, stage_heatmap)) return 1;
  }
  if (!watched_stage.isNull()) {
    std::cerr << "FAIL: ChartStageWidget QPointer did not clear on destruction\n";
    return 1;
  }

  std::cout << "PASS: charts_qt_self_test (7 kinds, Linear/Log10, 3 palettes, live updates, guards)\n";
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
  window.setWindowTitle("NV Charts Qt 6 Showcase");
  window.resize(820, 480);

  auto* central = new QWidget(&window);
  auto* root = new QVBoxLayout(central);

  auto* stage = new ChartStageWidget(central);
  auto* status_label = new QLabel(central);
  window.statusBar()->addPermanentWidget(status_label, 1);

  auto* scale_btn = new QPushButton(QString::fromStdString(sc::format_scale_label(stage->params())), central);
  auto* update_btn = new QPushButton("Update Data (#0)", central);

  QPointer<QLabel> safe_status(status_label);
  QPointer<QPushButton> safe_scale(scale_btn);
  QPointer<QPushButton> safe_update(update_btn);
  QPointer<ChartStageWidget> safe_stage(stage);

  auto sync_controls = [safe_status, safe_scale, safe_update](const sc::ChartParams& p,
                                                              const sc::EncodedChartSpec& spec) {
    if (safe_status) {
      safe_status->setText(QString::fromStdString(sc::format_status(p, spec)));
    }
    if (safe_scale) {
      safe_scale->setEnabled(sc::is_cartesian(p.kind));
      safe_scale->setText(QString::fromStdString(sc::format_scale_label(p)));
    }
    if (safe_update) {
      safe_update->setText(QString("Update Data (#%1)").arg(p.revision));
    }
  };
  stage->set_on_metrics_changed(sync_controls);

  // Row 1: All 7 ChartKind buttons.
  auto* kind_row = new QHBoxLayout();
  kind_row->addWidget(new QLabel("Kind:", central));
  auto* kind_group = new QButtonGroup(central);
  kind_group->setExclusive(true);
  for (const nv::charts::ChartKind kind : sc::kAllChartKinds) {
    auto* btn = new QPushButton(sc::kind_label(kind), central);
    btn->setCheckable(true);
    btn->setChecked(kind == stage->params().kind);
    kind_group->addButton(btn, static_cast<int>(kind));
    kind_row->addWidget(btn);
    QObject::connect(btn, &QPushButton::clicked, &window, [safe_stage, kind]() {
      if (!safe_stage) return;
      sc::ChartParams next = safe_stage->params();
      next.kind = kind;
      safe_stage->set_params(next);
    });
  }
  kind_row->addStretch(1);
  root->addLayout(kind_row);

  // Row 2: Palette presets + Y-Axis scale toggle + live data update.
  auto* ctrl_row = new QHBoxLayout();
  ctrl_row->addWidget(new QLabel("Palette:", central));
  auto* palette_group = new QButtonGroup(central);
  palette_group->setExclusive(true);
  for (const sc::PalettePreset preset : sc::kAllPalettes) {
    auto* btn = new QPushButton(sc::palette_label(preset), central);
    btn->setCheckable(true);
    btn->setChecked(preset == stage->params().palette);
    palette_group->addButton(btn, static_cast<int>(preset));
    ctrl_row->addWidget(btn);
    QObject::connect(btn, &QPushButton::clicked, &window, [safe_stage, preset]() {
      if (!safe_stage) return;
      sc::ChartParams next = safe_stage->params();
      next.palette = preset;
      safe_stage->set_params(next);
    });
  }

  QObject::connect(scale_btn, &QPushButton::clicked, &window, [safe_stage]() {
    if (!safe_stage) return;
    sc::ChartParams next = safe_stage->params();
    if (!sc::is_cartesian(next.kind)) return;
    next.y_scale = next.y_scale == nv::charts::AxisScale::Linear ? nv::charts::AxisScale::Log10
                                                                 : nv::charts::AxisScale::Linear;
    safe_stage->set_params(next);
  });
  ctrl_row->addWidget(scale_btn);

  QObject::connect(update_btn, &QPushButton::clicked, &window, [safe_stage]() {
    if (!safe_stage) return;
    sc::ChartParams next = safe_stage->params();
    ++next.revision;
    safe_stage->set_params(next);
  });
  ctrl_row->addWidget(update_btn);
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
