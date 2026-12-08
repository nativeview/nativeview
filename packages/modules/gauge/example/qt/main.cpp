// Standalone Qt 6 Widgets showcase for `nativeview-gauge` (`nv::gauge_qt`).
#include <array>
#include <cmath>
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

bool check_fill_track_ocean(const char* prefix, const sc::GaugeParams& base, bool capacity_style) {
  constexpr int kLinW = static_cast<int>(sc::kLinearWidth);
  constexpr int kLinH = static_cast<int>(sc::kLinearHeight);
  constexpr int kCircS = static_cast<int>(sc::kCircularSize);
  constexpr int kLinY = kLinH / 2;
  constexpr int kCircMid = kCircS / 2;
  constexpr int kCircRightX = kCircS - 6;
  constexpr int kCircLeftX = 6;

  auto render_step = [&](sc::GaugeStep step) {
    sc::GaugeParams p = base;
    p.step = step;
    p.capacity_style = capacity_style;
    return std::pair{
        rasterize_qt_gauge(sc::build_entry(p, false), kLinW, kLinH),
        rasterize_qt_gauge(sc::build_entry(p, true), kCircS, kCircS),
    };
  };

  const auto [lin0, circ0] = render_step(sc::GaugeStep::P0);
  const auto [lin50, circ50] = render_step(sc::GaugeStep::P50);
  const auto [lin100, circ100] = render_step(sc::GaugeStep::P100);

  if (sc::count_differing_pixels(lin0, lin50) == 0u || sc::count_differing_pixels(lin50, lin100) == 0u ||
      sc::count_differing_pixels(circ0, circ50) == 0u || sc::count_differing_pixels(circ50, circ100) == 0u) {
    std::cerr << "FAIL: " << prefix << " 0%/50%/100% frames did not differ\n";
    return false;
  }

  const auto l0_l = sc::sample_rgb(lin0, kLinW, kLinH, 40, kLinY);
  const auto l0_r = sc::sample_rgb(lin0, kLinW, kLinH, 240, kLinY);
  const auto c0_r = sc::sample_rgb(circ0, kCircS, kCircS, kCircRightX, kCircMid);
  const auto c0_l = sc::sample_rgb(circ0, kCircS, kCircS, kCircLeftX, kCircMid);
  if (!(l0_l[2] < 120u && l0_r[2] < 120u && c0_r[2] < 120u && c0_l[2] < 120u)) {
    std::cerr << "FAIL: " << prefix << " 0% should show dim track on both halves\n";
    return false;
  }

  const auto l50_l = sc::sample_rgb(lin50, kLinW, kLinH, 40, kLinY);
  const auto l50_r = sc::sample_rgb(lin50, kLinW, kLinH, 240, kLinY);
  const auto c50_r = sc::sample_rgb(circ50, kCircS, kCircS, kCircRightX, kCircMid);
  const auto c50_l = sc::sample_rgb(circ50, kCircS, kCircS, kCircLeftX, kCircMid);
  if (!(l50_l[2] > 200u && l50_l[1] > 160u && l50_r[2] < 120u && c50_r[2] > 200u && c50_r[1] > 160u &&
        c50_l[2] < 120u)) {
    std::cerr << "FAIL: " << prefix << " 50% fill/track split mismatch\n";
    return false;
  }

  const auto l100_l = sc::sample_rgb(lin100, kLinW, kLinH, 40, kLinY);
  const auto l100_r = sc::sample_rgb(lin100, kLinW, kLinH, 240, kLinY);
  const auto c100_r = sc::sample_rgb(circ100, kCircS, kCircS, kCircRightX, kCircMid);
  const auto c100_l = sc::sample_rgb(circ100, kCircS, kCircS, kCircLeftX, kCircMid);
  if (!(l100_l[2] > 200u && l100_r[2] > 200u && c100_r[2] > 200u && c100_l[2] > 200u)) {
    std::cerr << "FAIL: " << prefix << " 100% should fill both halves\n";
    return false;
  }
  return true;
}

int run_self_test_impl(int& argc, char** argv) {
  if (qEnvironmentVariableIsEmpty("QT_QPA_PLATFORM")) {
    qputenv("QT_QPA_PLATFORM", "offscreen");
  }
  QApplication app(argc, argv);

  constexpr int kLinW = static_cast<int>(sc::kLinearWidth);
  constexpr int kLinH = static_cast<int>(sc::kLinearHeight);
  constexpr int kCircS = static_cast<int>(sc::kCircularSize);
  constexpr int kLinY = kLinH / 2;
  constexpr int kCircMid = kCircS / 2;
  constexpr int kCircRightX = kCircS - 6;
  constexpr int kCircLeftX = 6;

  // 1. Verify normalization across all 5 steps for both 0..100 and -20..120 ranges.
  for (const sc::GaugeStep step : sc::kAllSteps) {
    for (const sc::GaugeRange range : {sc::GaugeRange::Percent, sc::GaugeRange::Thermal}) {
      const auto [lo, hi] = sc::range_bounds(range);
      const float got = nv::gauge::normalize_fraction(sc::value_for(range, step), lo, hi);
      if (std::fabs(got - sc::step_fraction(step)) > 1e-5f) {
        std::cerr << "FAIL: normalize_fraction mismatch for " << sc::range_label(range) << " " << sc::step_label(step)
                  << "\n";
        return 1;
      }
    }
  }

  // 2. Verify 0%/50%/100% fill/track pixel differences for Standard AND Capacity styles.
  sc::GaugeParams ocean_base{};
  ocean_base.tint = sc::GaugeTint::Ocean;
  if (!check_fill_track_ocean("Standard", ocean_base, false)) return 1;
  if (!check_fill_track_ocean("Capacity", ocean_base, true)) return 1;

  // 3. Verify explicit tints (Emerald, Amber) vs Inherited (tint = nullopt -> warm gold text_color).
  {
    sc::GaugeParams p_em{};
    p_em.step = sc::GaugeStep::P100;
    p_em.tint = sc::GaugeTint::Emerald;
    const auto lin_em = rasterize_qt_gauge(sc::build_entry(p_em, false), kLinW, kLinH);
    const auto circ_em = rasterize_qt_gauge(sc::build_entry(p_em, true), kCircS, kCircS);
    const auto em_l = sc::sample_rgb(lin_em, kLinW, kLinH, 40, kLinY);
    const auto em_c = sc::sample_rgb(circ_em, kCircS, kCircS, kCircRightX, kCircMid);
    if (!(em_l[1] > 160u && em_l[0] < 50u && em_l[1] > em_l[2] + 30u && em_c[1] > 160u && em_c[0] < 50u)) {
      std::cerr << "FAIL: Emerald tint did not render green-dominant fill\n";
      return 1;
    }

    sc::GaugeParams p_am = p_em;
    p_am.tint = sc::GaugeTint::Amber;
    const auto lin_am = rasterize_qt_gauge(sc::build_entry(p_am, false), kLinW, kLinH);
    const auto circ_am = rasterize_qt_gauge(sc::build_entry(p_am, true), kCircS, kCircS);
    const auto am_l = sc::sample_rgb(lin_am, kLinW, kLinH, 40, kLinY);
    const auto am_c = sc::sample_rgb(circ_am, kCircS, kCircS, kCircRightX, kCircMid);
    if (!(am_l[0] > 210u && am_l[1] > 90u && am_l[1] < 150u && am_l[2] < 50u && am_c[0] > 210u && am_c[2] < 50u)) {
      std::cerr << "FAIL: Amber tint did not render orange-dominant fill\n";
      return 1;
    }

    sc::GaugeParams p_inh = p_em;
    p_inh.tint = sc::GaugeTint::Inherited;
    const nv::gauge::GaugeEntry lin_inh_entry = sc::build_entry(p_inh, false);
    const nv::gauge::GaugeEntry circ_inh_entry = sc::build_entry(p_inh, true);
    if (lin_inh_entry.tint.has_value() || circ_inh_entry.tint.has_value()) {
      std::cerr << "FAIL: Inherited mode must leave GaugeEntry::tint unset\n";
      return 1;
    }
    const auto lin_inh = rasterize_qt_gauge(lin_inh_entry, kLinW, kLinH);
    const auto circ_inh = rasterize_qt_gauge(circ_inh_entry, kCircS, kCircS);
    const auto inh_l = sc::sample_rgb(lin_inh, kLinW, kLinH, 40, kLinY);
    const auto inh_c = sc::sample_rgb(circ_inh, kCircS, kCircS, kCircRightX, kCircMid);
    if (!(inh_l[0] > 220u && inh_l[1] > 180u && inh_l[2] < 60u && inh_c[0] > 220u && inh_c[1] > 180u &&
          inh_c[2] < 60u)) {
      std::cerr << "FAIL: Inherited mode did not render inherited warm gold color\n";
      return 1;
    }
  }

  // 4. Verify custom thermal -20..120 bounds across P0 (-20°C), P50 (50°C vs 50% text delta), and P100 (120°C).
  {
    sc::GaugeParams p_pct50{};
    p_pct50.step = sc::GaugeStep::P50;
    p_pct50.range = sc::GaugeRange::Percent;
    p_pct50.tint = sc::GaugeTint::Inherited;
    sc::GaugeParams p_th50 = p_pct50;
    p_th50.range = sc::GaugeRange::Thermal;

    const auto circ_pct50 = rasterize_qt_gauge(sc::build_entry(p_pct50, true), kCircS, kCircS);
    const auto circ_th50 = rasterize_qt_gauge(sc::build_entry(p_th50, true), kCircS, kCircS);
    if (sc::count_differing_pixels(circ_pct50, circ_th50) == 0u) {
      std::cerr << "FAIL: switching 50% -> 50C at identical tint did not update centered circular value_text\n";
      return 1;
    }

    sc::GaugeParams p_th0 = p_th50;
    p_th0.step = sc::GaugeStep::P0;
    const auto lin_th0 = rasterize_qt_gauge(sc::build_entry(p_th0, false), kLinW, kLinH);
    const auto circ_th0 = rasterize_qt_gauge(sc::build_entry(p_th0, true), kCircS, kCircS);
    if (!(sc::sample_rgb(lin_th0, kLinW, kLinH, 40, kLinY)[0] < 120u &&
          sc::sample_rgb(circ_th0, kCircS, kCircS, kCircRightX, kCircMid)[0] < 120u)) {
      std::cerr << "FAIL: thermal -20C (0%) must remain dim track\n";
      return 1;
    }

    sc::GaugeParams p_th100 = p_th50;
    p_th100.step = sc::GaugeStep::P100;
    const auto lin_th100 = rasterize_qt_gauge(sc::build_entry(p_th100, false), kLinW, kLinH);
    const auto circ_th100 = rasterize_qt_gauge(sc::build_entry(p_th100, true), kCircS, kCircS);
    const auto th100_l = sc::sample_rgb(lin_th100, kLinW, kLinH, 240, kLinY);
    const auto th100_c = sc::sample_rgb(circ_th100, kCircS, kCircS, kCircLeftX, kCircMid);
    if (!(th100_l[0] > 220u && th100_l[1] > 180u && th100_l[2] < 60u && th100_c[0] > 220u && th100_c[1] > 180u &&
          th100_c[2] < 60u)) {
      std::cerr << "FAIL: thermal 120C (100%) must fill both gauges with inherited gold\n";
      return 1;
    }
  }

  // 5. Finite coordinate / degenerate dimension / invalid-bound guards.
  {
    const float nan_f = std::numeric_limits<float>::quiet_NaN();
    if (nv::gauge::normalize_fraction(nan_f, 0.0f, 100.0f) != 0.0f ||
        nv::gauge::normalize_fraction(50.0f, 100.0f, 0.0f) != 0.0f) {
      std::cerr << "FAIL: normalize_fraction failed finite/order guard\n";
      return 1;
    }
    const nv::gauge::GaugeEntry entry = sc::build_entry(sc::GaugeParams{}, true);
    QImage guard_img(32, 32, QImage::Format_RGBA8888);
    QPainter guard_painter(&guard_img);
    const double nan_d = std::numeric_limits<double>::quiet_NaN();
    const double inf_d = std::numeric_limits<double>::infinity();
    if (nv::gauge_qt::paint_gauge(guard_painter, QRectF(nan_d, 0.0, 32.0, 32.0), entry) ||
        nv::gauge_qt::paint_gauge(guard_painter, QRectF(0.0, inf_d, 32.0, 32.0), entry) ||
        nv::gauge_qt::paint_gauge(guard_painter, QRectF(0.0, 0.0, 0.0, 32.0), entry) ||
        nv::gauge_qt::paint_gauge(guard_painter, QRectF(0.0, 0.0, 32.0, -4.0), entry)) {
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
