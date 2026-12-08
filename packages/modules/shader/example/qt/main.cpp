// Standalone Qt 6 Widgets showcase for `nativeview-shader` (`nv::shader_qt::QtShaderPaintComponent`).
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
#include <QCloseEvent>
#include <QHBoxLayout>
#include <QImage>
#include <QLabel>
#include <QMainWindow>
#include <QMetaObject>
#include <QPainter>
#include <QPointer>
#include <QPushButton>
#include <QShowEvent>
#include <QStatusBar>
#include <QTimer>
#include <QVBoxLayout>
#include <QWidget>
#include <QtGlobal>

#include <nv/shader/qt/paint_component.hpp>
#include "../scenes.hpp"

namespace {

namespace sc = nv::shader_cxx::showcase;

class ShaderStageWidget final : public QWidget {
 public:
  explicit ShaderStageWidget(QWidget* parent = nullptr) : QWidget(parent) {
    setMinimumSize(static_cast<int>(sc::kStageWidth), static_cast<int>(sc::kStageHeight));
    anim_timer_.setInterval(33);
    QObject::connect(&anim_timer_, &QTimer::timeout, this, [this]() { update(); });
    sync_state(true);
  }

  ~ShaderStageWidget() override { stop_animation(); }

  const sc::SceneParams& params() const noexcept { return params_; }
  nv::shader_qt::QtShaderPaintComponent& component() noexcept { return component_; }

  void set_params(const sc::SceneParams& next) {
    params_ = next;
    sync_state(false);
    if (params_.animate && isVisible()) {
      if (!anim_timer_.isActive()) anim_timer_.start();
    } else {
      anim_timer_.stop();
    }
    update();
  }

  void trim_cache() {
    component_.on_memory_pressure(NV_MEMORY_PRESSURE_BACKGROUND);
    notify_status();
    update();
  }

  void stop_animation() { anim_timer_.stop(); }

  void set_on_status_changed(std::function<void(const std::string&)> cb) {
    on_status_changed_ = std::move(cb);
    last_status_text_.clear();
    notify_status();
  }

 protected:
  void showEvent(QShowEvent* event) override {
    QWidget::showEvent(event);
    if (params_.animate && !anim_timer_.isActive()) {
      anim_timer_.start();
    }
  }

  void hideEvent(QHideEvent* event) override {
    stop_animation();
    QWidget::hideEvent(event);
  }

  void closeEvent(QCloseEvent* event) override {
    stop_animation();
    QWidget::closeEvent(event);
  }

  void paintEvent(QPaintEvent*) override {
    QPainter painter(this);
    painter.fillRect(rect(), QColor(11, 17, 32));

    constexpr float kPad = 16.0f;
    const float w = std::max(1.0f, static_cast<float>(width()) - kPad * 2.0f);
    const float h = std::max(1.0f, static_cast<float>(height()) - kPad * 2.0f);
    nv::qt::QtPaintContext ctx{&painter};
    (void)component_.paint(ctx, session_.node_id(), NvLayoutRect{kPad, kPad, w, h});
    schedule_notify_status();
  }

 private:
  void sync_state(bool full) {
    (void)session_.sync(component_, params_, full);
    notify_status();
  }

  void notify_status() {
    if (!on_status_changed_) return;
    const std::string text =
        sc::format_status(params_, component_.cached_surface_count(), component_.cached_surface_bytes());
    if (text == last_status_text_) return;
    last_status_text_ = text;
    on_status_changed_(last_status_text_);
  }

  void schedule_notify_status() {
    if (!on_status_changed_) return;
    const std::string text =
        sc::format_status(params_, component_.cached_surface_count(), component_.cached_surface_bytes());
    if (text == last_status_text_ || status_update_queued_) return;
    status_update_queued_ = true;
    QMetaObject::invokeMethod(
        this,
        [this]() {
          status_update_queued_ = false;
          notify_status();
        },
        Qt::QueuedConnection);
  }

  nv::shader_qt::QtShaderPaintComponent component_;
  sc::ShaderShowcaseSession session_;
  sc::SceneParams params_{};
  QTimer anim_timer_;
  std::function<void(const std::string&)> on_status_changed_;
  std::string last_status_text_;
  bool status_update_queued_ = false;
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

QImage render_shader_qt(nv::shader_qt::QtShaderPaintComponent& comp, sc::ShaderShowcaseSession& session,
                        const sc::SceneParams& params, int width, int height, bool full = false) {
  if (width <= 0 || height <= 0 || !session.sync(comp, params, full)) return {};
  QImage img(width, height, QImage::Format_RGBA8888_Premultiplied);
  img.fill(Qt::transparent);
  bool painted = false;
  {
    QPainter p(&img);
    nv::qt::QtPaintContext ctx{&p};
    painted = comp.paint(ctx, session.node_id(),
                         NvLayoutRect{0.0f, 0.0f, static_cast<float>(width), static_cast<float>(height)});
  }
  if (!painted) return {};
  return img;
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

  constexpr int kW = 96;
  constexpr int kH = 64;

  nv::shader_qt::QtShaderPaintComponent comp;
  sc::ShaderShowcaseSession session;

  // 1. Verify all 5 built-in presets paint distinct non-empty pixel buffers.
  std::array<std::vector<uint8_t>, 5> preset_buffers{};
  for (size_t i = 0u; i < sc::kAllPresets.size(); ++i) {
    sc::SceneParams p{};
    p.preset = sc::kAllPresets[i];
    p.clip_to_bounds = false;
    const QImage img = render_shader_qt(comp, session, p, kW, kH, i == 0u);
    if (img.isNull()) {
      std::cerr << "FAIL: paint returned false for preset " << sc::preset_label(p.preset) << "\n";
      return 1;
    }
    preset_buffers[i] = image_to_tight_rgba(img);
    if (sc::count_non_zero_bytes(preset_buffers[i]) == 0u) {
      std::cerr << "FAIL: blank pixels for preset " << sc::preset_label(p.preset) << "\n";
      return 1;
    }
  }
  for (size_t i = 0u; i < preset_buffers.size(); ++i) {
    for (size_t j = i + 1u; j < preset_buffers.size(); ++j) {
      if (!verify_distinct("preset pair", preset_buffers[i], preset_buffers[j])) return 1;
    }
  }

  // 2. Verify palette and iTime mutations visibly change rendered pixels.
  sc::SceneParams base{};
  base.preset = nv::shader_cxx::ShaderPreset::MeshGradient;
  base.clip_to_bounds = false;
  base.time_s = 0.0f;
  const auto oceanic_px = image_to_tight_rgba(render_shader_qt(comp, session, base, kW, kH));

  sc::SceneParams sunset = base;
  sunset.palette = sc::ShaderPalette::Sunset;
  const auto sunset_px = image_to_tight_rgba(render_shader_qt(comp, session, sunset, kW, kH));

  sc::SceneParams emerald = base;
  emerald.palette = sc::ShaderPalette::Emerald;
  const auto emerald_px = image_to_tight_rgba(render_shader_qt(comp, session, emerald, kW, kH));

  if (!verify_distinct("Oceanic vs Sunset", oceanic_px, sunset_px) ||
      !verify_distinct("Oceanic vs Emerald", oceanic_px, emerald_px) ||
      !verify_distinct("Sunset vs Emerald", sunset_px, emerald_px)) {
    return 1;
  }

  sc::SceneParams later = base;
  later.time_s = 1.25f;
  const auto later_px = image_to_tight_rgba(render_shader_qt(comp, session, later, kW, kH));
  if (!verify_distinct("iTime 0.0s vs 1.25s", oceanic_px, later_px)) return 1;

  // 3. Verify rounded (Circular) and G2 Continuous clipping masks corners while unclipped fills corners.
  sc::SceneParams unclipped = base;
  unclipped.clip_to_bounds = false;
  const QImage unclipped_img = render_shader_qt(comp, session, unclipped, kW, kH);
  if (unclipped_img.isNull() || unclipped_img.width() != kW || unclipped_img.height() != kH ||
      unclipped_img.pixelColor(0, 0).alpha() != 255) {
    std::cerr << "FAIL: unclipped corner should be opaque\n";
    return 1;
  }

  sc::SceneParams circular = base;
  circular.clip_to_bounds = true;
  circular.corner_curve = NV_CORNER_CURVE_CIRCULAR;
  circular.border_radius = 20.0f;
  const QImage circ_img = render_shader_qt(comp, session, circular, kW, kH);
  if (circ_img.isNull() || circ_img.width() != kW || circ_img.height() != kH ||
      circ_img.pixelColor(0, 0).alpha() != 0 || circ_img.pixelColor(kW / 2, kH / 2).alpha() != 255) {
    std::cerr << "FAIL: circular clip did not mask corner cleanly\n";
    return 1;
  }

  sc::SceneParams continuous = circular;
  continuous.corner_curve = NV_CORNER_CURVE_CONTINUOUS;
  const QImage cont_img = render_shader_qt(comp, session, continuous, kW, kH);
  if (cont_img.isNull() || cont_img.width() != kW || cont_img.height() != kH ||
      cont_img.pixelColor(0, 0).alpha() != 0 || cont_img.pixelColor(kW / 2, kH / 2).alpha() != 255) {
    std::cerr << "FAIL: continuous clip did not mask corner cleanly\n";
    return 1;
  }
  if (!verify_distinct("Circular vs Continuous corner clip", image_to_tight_rgba(circ_img),
                       image_to_tight_rgba(cont_img))) {
    return 1;
  }

  // 4. Verify cache eviction on memory pressure and clear().
  if (comp.cached_surface_count() == 0u) {
    std::cerr << "FAIL: expected cached surfaces before memory pressure\n";
    return 1;
  }
  comp.on_memory_pressure(NV_MEMORY_PRESSURE_BACKGROUND);
  if (comp.cached_surface_count() != 0u || comp.cached_surface_bytes() != 0u) {
    std::cerr << "FAIL: on_memory_pressure(BACKGROUND) did not evict cached surfaces\n";
    return 1;
  }
  comp.clear();
  {
    QImage empty_img(kW, kH, QImage::Format_RGBA8888_Premultiplied);
    QPainter p(&empty_img);
    nv::qt::QtPaintContext ctx{&p};
    if (comp.paint(ctx, session.node_id(), NvLayoutRect{0.0f, 0.0f, static_cast<float>(kW), static_cast<float>(kH)})) {
      std::cerr << "FAIL: paint should return false after clear()\n";
      return 1;
    }
  }

  // 5. Verify live QWidget::paintEvent path offscreen via QWidget::render across two distinct presets.
  ShaderStageWidget stage;
  stage.resize(static_cast<int>(sc::kStageWidth), static_cast<int>(sc::kStageHeight));
  auto render_stage = [&](nv::shader_cxx::ShaderPreset preset) -> std::vector<uint8_t> {
    sc::SceneParams p = stage.params();
    p.preset = preset;
    stage.set_params(p);
    QImage widget_img(stage.size(), QImage::Format_RGBA8888_Premultiplied);
    widget_img.fill(Qt::transparent);
    stage.render(&widget_img);
    return image_to_tight_rgba(widget_img);
  };
  const std::vector<uint8_t> stage_a = render_stage(sc::kAllPresets[0]);
  const std::vector<uint8_t> stage_b = render_stage(sc::kAllPresets[1]);
  if (sc::count_non_zero_bytes(stage_a) == 0u || sc::count_non_zero_bytes(stage_b) == 0u) {
    std::cerr << "FAIL: ShaderStageWidget::render produced blank output\n";
    return 1;
  }
  if (!verify_distinct("ShaderStageWidget::render preset A vs B", stage_a, stage_b)) return 1;

  std::cout << "PASS: shader_qt_self_test (5 presets, 3 palettes, iTime, circular/continuous clip, cache eviction)\n";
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
  window.setWindowTitle("NV Shader Qt 6 Showcase");
  window.resize(780, 480);

  auto* central = new QWidget(&window);
  auto* root = new QVBoxLayout(central);

  auto* stage = new ShaderStageWidget(central);
  auto* status_label = new QLabel(central);
  window.statusBar()->addPermanentWidget(status_label, 1);

  QPointer<QLabel> safe_status(status_label);
  stage->set_on_status_changed([safe_status](const std::string& text) {
    if (safe_status) {
      safe_status->setText(QString::fromStdString(text));
    }
  });

  // Preset selector row.
  auto* preset_row = new QHBoxLayout();
  preset_row->addWidget(new QLabel("Preset:", central));
  auto* preset_group = new QButtonGroup(central);
  preset_group->setExclusive(true);
  for (nv::shader_cxx::ShaderPreset preset : sc::kAllPresets) {
    auto* btn = new QPushButton(sc::preset_label(preset), central);
    btn->setCheckable(true);
    btn->setChecked(preset == stage->params().preset);
    preset_group->addButton(btn, static_cast<int>(preset));
    preset_row->addWidget(btn);
    QObject::connect(btn, &QPushButton::clicked, &window, [stage, preset]() {
      sc::SceneParams next = stage->params();
      next.preset = preset;
      stage->set_params(next);
    });
  }
  preset_row->addStretch(1);
  root->addLayout(preset_row);

  // Palette + time + clip + cache controls row.
  auto* ctrl_row = new QHBoxLayout();
  ctrl_row->addWidget(new QLabel("Palette:", central));
  auto* palette_group = new QButtonGroup(central);
  palette_group->setExclusive(true);
  for (sc::ShaderPalette palette : sc::kAllPalettes) {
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

  auto* step_btn = new QPushButton("iTime +0.25s", central);
  QObject::connect(step_btn, &QPushButton::clicked, &window, [stage]() {
    sc::SceneParams next = stage->params();
    next.time_s += 0.25f;
    stage->set_params(next);
  });
  ctrl_row->addWidget(step_btn);

  auto* reset_btn = new QPushButton("Reset iTime", central);
  QObject::connect(reset_btn, &QPushButton::clicked, &window, [stage]() {
    sc::SceneParams next = stage->params();
    next.time_s = 0.0f;
    stage->set_params(next);
  });
  ctrl_row->addWidget(reset_btn);

  auto* anim_btn = new QPushButton("Animate", central);
  anim_btn->setCheckable(true);
  QObject::connect(anim_btn, &QPushButton::toggled, &window, [stage](bool checked) {
    sc::SceneParams next = stage->params();
    next.animate = checked;
    stage->set_params(next);
  });
  ctrl_row->addWidget(anim_btn);

  auto* clip_btn = new QPushButton("Clip to Bounds", central);
  clip_btn->setCheckable(true);
  clip_btn->setChecked(stage->params().clip_to_bounds);
  QObject::connect(clip_btn, &QPushButton::toggled, &window, [stage](bool checked) {
    sc::SceneParams next = stage->params();
    next.clip_to_bounds = checked;
    stage->set_params(next);
  });
  ctrl_row->addWidget(clip_btn);

  auto* curve_btn = new QPushButton("Curve: Continuous", central);
  QObject::connect(curve_btn, &QPushButton::clicked, &window, [stage, curve_btn]() {
    sc::SceneParams next = stage->params();
    next.corner_curve = next.corner_curve == NV_CORNER_CURVE_CONTINUOUS ? NV_CORNER_CURVE_CIRCULAR
                                                                        : NV_CORNER_CURVE_CONTINUOUS;
    curve_btn->setText(QString("Curve: %1").arg(sc::corner_curve_label(next.corner_curve)));
    stage->set_params(next);
  });
  ctrl_row->addWidget(curve_btn);

  auto* trim_btn = new QPushButton("Trim Cache", central);
  QObject::connect(trim_btn, &QPushButton::clicked, &window, [stage]() { stage->trim_cache(); });
  ctrl_row->addWidget(trim_btn);
  ctrl_row->addStretch(1);
  root->addLayout(ctrl_row);

  root->addWidget(stage, 1);
  window.setCentralWidget(central);
  QObject::connect(&app, &QApplication::aboutToQuit, &window, [stage]() { stage->stop_animation(); });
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
