// Standalone Qt 6 Widgets showcase for `nativeview-gauge` (`nv::gauge_qt`).
#include <cstdint>
#include <cstring>
#include <exception>
#include <functional>
#include <iostream>
#include <limits>
#include <memory>
#include <string>
#include <vector>

#include <QApplication>
#include <QButtonGroup>
#include <QFont>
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

#include <nv/gauge/qt/paint_component.hpp>
#include "../scenes.hpp"

namespace {

namespace sc = nv::gauge::showcase;

class GaugeStageWidget final : public QWidget {
 public:
  explicit GaugeStageWidget(QWidget* parent = nullptr) : QWidget(parent) {
    setMinimumSize(static_cast<int>(sc::kStageWidth), static_cast<int>(sc::kStageHeight));
  }

  const sc::GaugeParams& params() const noexcept { return params_; }

  void set_params(const sc::GaugeParams& next) {
    params_ = next;
    if (on_params_changed_) {
      on_params_changed_(params_);
    }
    update();
  }

  void set_on_params_changed(std::function<void(const sc::GaugeParams&)> cb) {
    on_params_changed_ = std::move(cb);
    if (on_params_changed_) {
      on_params_changed_(params_);
    }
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

    const qreal left_cx = panel.left() + panel.width() * 0.28;
    const qreal right_cx = panel.left() + panel.width() * 0.70;
    const qreal cy = panel.center().y();

    const QRectF circ_rect(left_cx - sc::kCircularSize * 0.5, cy - sc::kCircularSize * 0.5 - 8.0, sc::kCircularSize,
                           sc::kCircularSize);
    const nv::gauge::GaugeEntry circ_entry = sc::build_entry(params_, true);
    (void)nv::gauge_qt::paint_gauge(painter, circ_rect, circ_entry);

    const QRectF lin_rect(right_cx - sc::kLinearWidth * 0.5, cy - sc::kLinearHeight * 0.5, sc::kLinearWidth,
                          sc::kLinearHeight);
    const nv::gauge::GaugeEntry lin_entry = sc::build_entry(params_, false);
    (void)nv::gauge_qt::paint_gauge(painter, lin_rect, lin_entry);

    QFont caption_font;
    caption_font.setPixelSize(13);
    caption_font.setWeight(QFont::DemiBold);
    painter.setFont(caption_font);
    painter.setPen(QColor(226, 232, 240));
    const std::string lin_header =
        std::string(sc::range_metric_label(params_.range)) + " - " + sc::format_value(params_.range, params_.step);
    painter.drawText(QRectF(lin_rect.left(), lin_rect.top() - 28.0, lin_rect.width(), 22.0), Qt::AlignCenter,
                     QString::fromStdString(lin_header));

    QFont sub_font;
    sub_font.setPixelSize(12);
    painter.setFont(sub_font);
    painter.setPen(QColor(148, 163, 184));
    painter.drawText(QRectF(circ_rect.left(), circ_rect.bottom() + 6.0, circ_rect.width(), 20.0), Qt::AlignCenter,
                     params_.capacity_style ? "CircularCapacity" : "Circular");
    painter.drawText(QRectF(lin_rect.left(), lin_rect.bottom() + 8.0, lin_rect.width(), 20.0), Qt::AlignCenter,
                     params_.capacity_style ? "LinearCapacity" : "Linear");
  }

 private:
  sc::GaugeParams params_{};
  std::function<void(const sc::GaugeParams&)> on_params_changed_;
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

std::vector<uint8_t> rasterize_qt_gauge(const nv::gauge::GaugeEntry& entry, int width, int height) {
  if (width <= 0 || height <= 0) return {};
  QImage img(width, height, QImage::Format_RGBA8888);
  img.fill(QColor(sc::kPanelBgRgb[0], sc::kPanelBgRgb[1], sc::kPanelBgRgb[2]));
  {
    QPainter painter(&img);
    const bool ok = nv::gauge_qt::paint_gauge(
        painter, QRectF(0.0, 0.0, static_cast<qreal>(width), static_cast<qreal>(height)), entry);
    if (!ok) return {};
  }
  return image_to_tight_rgba(img);
}

int run_self_test_impl(int& argc, char** argv) {
  if (qEnvironmentVariableIsEmpty("QT_QPA_PLATFORM")) {
    qputenv("QT_QPA_PLATFORM", "offscreen");
  }
  QApplication app(argc, argv);

  // 1-5. Shared normalization, 0/50/100% fill+track, tints, thermal range, and NaN/inverted-bounds entry tests.
  if (!sc::run_shared_pixel_self_test(rasterize_qt_gauge)) return 1;

  // 5b. Qt paint_gauge finite coordinate, degenerate dimension, and float-range guards.
  {
    const nv::gauge::GaugeEntry entry = sc::build_entry(sc::GaugeParams{}, true);
    QImage guard_img(32, 32, QImage::Format_RGBA8888);
    QPainter guard_painter(&guard_img);
    const double nan_d = std::numeric_limits<double>::quiet_NaN();
    const double inf_d = std::numeric_limits<double>::infinity();
    const double huge_d = static_cast<double>(std::numeric_limits<float>::max()) * 2.0;
    if (nv::gauge_qt::paint_gauge(guard_painter, QRectF(nan_d, 0.0, 32.0, 32.0), entry) ||
        nv::gauge_qt::paint_gauge(guard_painter, QRectF(0.0, inf_d, 32.0, 32.0), entry) ||
        nv::gauge_qt::paint_gauge(guard_painter, QRectF(0.0, 0.0, nan_d, 32.0), entry) ||
        nv::gauge_qt::paint_gauge(guard_painter, QRectF(0.0, 0.0, 32.0, inf_d), entry) ||
        nv::gauge_qt::paint_gauge(guard_painter, QRectF(0.0, 0.0, 0.0, 32.0), entry) ||
        nv::gauge_qt::paint_gauge(guard_painter, QRectF(0.0, 0.0, 32.0, -4.0), entry) ||
        nv::gauge_qt::paint_gauge(guard_painter, QRectF(0.0, 0.0, huge_d, 32.0), entry) ||
        nv::gauge_qt::paint_gauge(guard_painter, QRectF(0.0, 0.0, 32.0, huge_d), entry) ||
        nv::gauge_qt::paint_gauge(guard_painter, QRectF(huge_d, 0.0, 32.0, 32.0), entry) ||
        nv::gauge_qt::paint_gauge(guard_painter, QRectF(0.0, -huge_d, 32.0, 32.0), entry)) {
      std::cerr << "FAIL: paint_gauge accepted invalid bounds\n";
      return 1;
    }
  }

  // 6. Live GaugeStageWidget::render offscreen across state changes + safe destruction.
  QPointer<GaugeStageWidget> watched_stage;
  {
    auto stage = std::make_unique<GaugeStageWidget>();
    watched_stage = stage.get();
    stage->resize(static_cast<int>(sc::kStageWidth), static_cast<int>(sc::kStageHeight));
    auto render_stage = [&]() -> std::vector<uint8_t> {
      QImage img(stage->size(), QImage::Format_RGBA8888);
      img.fill(Qt::transparent);
      stage->render(&img);
      return image_to_tight_rgba(img);
    };
    const auto frame_a = render_stage();
    sc::GaugeParams next = stage->params();
    next.step = sc::GaugeStep::P100;
    next.range = sc::GaugeRange::Thermal;
    next.tint = sc::GaugeTint::Inherited;
    next.capacity_style = true;
    stage->set_params(next);
    const auto frame_b = render_stage();
    if (!sc::has_non_uniform_pixels(frame_a) || !sc::has_non_uniform_pixels(frame_b) ||
        sc::count_differing_pixels(frame_a, frame_b) == 0u) {
      std::cerr << "FAIL: GaugeStageWidget::render did not update visibly\n";
      return 1;
    }
  }
  if (!watched_stage.isNull()) {
    std::cerr << "FAIL: GaugeStageWidget QPointer did not clear on destruction\n";
    return 1;
  }

  std::cout << "PASS: gauge_qt_self_test (0/50/100% fill+track, capacity, -20..120C, explicit+inherited tints)\n";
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
  window.setWindowTitle("NV Gauge Qt 6 Showcase");
  window.resize(680, 380);

  auto* central = new QWidget(&window);
  auto* root = new QVBoxLayout(central);

  auto* stage = new GaugeStageWidget(central);
  auto* status_label = new QLabel(central);
  window.statusBar()->addPermanentWidget(status_label, 1);

  auto* range_btn = new QPushButton(QString("Range: %1").arg(sc::range_label(stage->params().range)), central);
  auto* capacity_btn = new QPushButton("Style: Standard", central);

  QPointer<QLabel> safe_status(status_label);
  QPointer<QPushButton> safe_range(range_btn);
  QPointer<QPushButton> safe_capacity(capacity_btn);
  QPointer<GaugeStageWidget> safe_stage(stage);

  stage->set_on_params_changed([safe_status, safe_range, safe_capacity](const sc::GaugeParams& p) {
    if (safe_status) safe_status->setText(QString::fromStdString(sc::format_status(p)));
    if (safe_range) safe_range->setText(QString("Range: %1").arg(sc::range_label(p.range)));
    if (safe_capacity) safe_capacity->setText(p.capacity_style ? "Style: Capacity" : "Style: Standard");
  });

  // Row 1: Discrete fill percentage steps (0% .. 100%).
  auto* step_row = new QHBoxLayout();
  step_row->addWidget(new QLabel("Step:", central));
  auto* step_group = new QButtonGroup(central);
  step_group->setExclusive(true);
  for (const sc::GaugeStep step : sc::kAllSteps) {
    auto* btn = new QPushButton(sc::step_label(step), central);
    btn->setCheckable(true);
    btn->setChecked(step == stage->params().step);
    step_group->addButton(btn, static_cast<int>(step));
    step_row->addWidget(btn);
    QObject::connect(btn, &QPushButton::clicked, &window, [safe_stage, step]() {
      if (!safe_stage) return;
      sc::GaugeParams next = safe_stage->params();
      next.step = step;
      safe_stage->set_params(next);
    });
  }
  step_row->addStretch(1);
  root->addLayout(step_row);

  // Row 2: Tint presets + Range toggle + Capacity style toggle.
  auto* ctrl_row = new QHBoxLayout();
  ctrl_row->addWidget(new QLabel("Tint:", central));
  auto* tint_group = new QButtonGroup(central);
  tint_group->setExclusive(true);
  for (const sc::GaugeTint tint : sc::kAllTints) {
    auto* btn = new QPushButton(sc::tint_label(tint), central);
    btn->setCheckable(true);
    btn->setChecked(tint == stage->params().tint);
    tint_group->addButton(btn, static_cast<int>(tint));
    ctrl_row->addWidget(btn);
    QObject::connect(btn, &QPushButton::clicked, &window, [safe_stage, tint]() {
      if (!safe_stage) return;
      sc::GaugeParams next = safe_stage->params();
      next.tint = tint;
      safe_stage->set_params(next);
    });
  }

  QObject::connect(range_btn, &QPushButton::clicked, &window, [safe_stage]() {
    if (!safe_stage) return;
    sc::GaugeParams next = safe_stage->params();
    next.range = sc::toggle_range(next.range);
    safe_stage->set_params(next);
  });
  ctrl_row->addWidget(range_btn);

  QObject::connect(capacity_btn, &QPushButton::clicked, &window, [safe_stage]() {
    if (!safe_stage) return;
    sc::GaugeParams next = safe_stage->params();
    next.capacity_style = !next.capacity_style;
    safe_stage->set_params(next);
  });
  ctrl_row->addWidget(capacity_btn);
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
