// Standalone Qt 6 Widgets showcase for `nativeview-date-text` (`nv::date_text_qt`).
#include <algorithm>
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

#include <nv/date_text/qt/paint_component.hpp>
#include "../scenes.hpp"

namespace {

namespace sc = nv::date_text::showcase;

class StageWidget final : public QWidget {
 public:
  explicit StageWidget(QWidget* parent = nullptr) : QWidget(parent) {
    setMinimumSize(static_cast<int>(sc::kCanvasWidth), static_cast<int>(sc::kCanvasHeight));
  }

  const sc::DateTextParams& params() const noexcept { return params_; }

  void set_params(const sc::DateTextParams& next) {
    params_ = next;
    if (on_params_changed_) {
      on_params_changed_(params_);
    }
    update();
  }

  void set_on_params_changed(std::function<void(const sc::DateTextParams&)> cb) {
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

    const int64_t now_epoch_s = params_.anchor_epoch_s();

    // Primary framed DateText card.
    const QRectF primary_card(panel.left() + 14.0, panel.top() + 14.0, std::max(120.0, panel.width() - 28.0), 116.0);
    painter.setPen(QPen(QColor(51, 65, 85), 1.0));
    painter.setBrush(QColor(sc::kCardBgRgb[0], sc::kCardBgRgb[1], sc::kCardBgRgb[2]));
    painter.drawRoundedRect(primary_card, 8.0, 8.0);

    const QRectF primary_rect(primary_card.left() + 14.0, primary_card.top() + 10.0,
                              std::min(static_cast<qreal>(sc::kStageWidth), std::max(40.0, primary_card.width() - 28.0)),
                              static_cast<qreal>(sc::kStageHeight));
    const nv::date_text::DateTextEntry primary_entry = sc::build_entry(params_, params_.mode, true);
    (void)nv::date_text_qt::paint_date_text(painter, primary_rect, primary_entry, now_epoch_s);

    QFont meta_font;
    meta_font.setPixelSize(11);
    painter.setFont(meta_font);
    painter.setPen(QColor(148, 163, 184));
    painter.drawText(QRectF(primary_card.left() + 14.0, primary_rect.bottom() + 6.0, primary_card.width() - 28.0, 22.0),
                     Qt::AlignLeft | Qt::AlignVCenter | Qt::TextSingleLine,
                     QString::fromStdString(sc::format_stage_metadata(params_)));

    // 6-mode live comparison strip.
    const qreal strip_top = primary_card.bottom() + 14.0;
    const qreal strip_left = panel.left() + 14.0;
    const qreal strip_w = std::max(120.0, panel.width() - 28.0);
    const qreal gap = 8.0;
    const qreal card_w = std::max(48.0, (strip_w - gap * 5.0) / 6.0);
    const qreal card_h = std::max(58.0, panel.bottom() - 14.0 - strip_top);

    QFont title_font;
    title_font.setPixelSize(11);
    title_font.setWeight(QFont::DemiBold);

    for (size_t i = 0u; i < sc::kAllModes.size(); ++i) {
      const nv::date_text::DateTextMode item = sc::kAllModes[i];
      const QRectF card(strip_left + static_cast<qreal>(i) * (card_w + gap), strip_top, card_w, card_h);
      const bool selected = item == params_.mode;
      painter.setPen(QPen(selected ? QColor(56, 189, 248) : QColor(51, 65, 85), selected ? 1.5 : 1.0));
      painter.setBrush(QColor(sc::kCardBgRgb[0], sc::kCardBgRgb[1], sc::kCardBgRgb[2]));
      painter.drawRoundedRect(card, 8.0, 8.0);

      painter.setFont(title_font);
      painter.setPen(selected ? QColor(56, 189, 248) : QColor(148, 163, 184));
      painter.drawText(QRectF(card.left() + 8.0, card.top() + 8.0, card.width() - 16.0, 18.0),
                       Qt::AlignLeft | Qt::AlignVCenter | Qt::TextSingleLine, sc::mode_label(item));

      const QRectF val_rect(card.left() + 8.0, card.top() + 28.0, std::max(16.0, card.width() - 16.0),
                            std::max(18.0, card.height() - 36.0));
      const nv::date_text::DateTextEntry item_entry = sc::build_entry(params_, item, false);
      (void)nv::date_text_qt::paint_date_text(painter, val_rect, item_entry, now_epoch_s);
    }
  }

 private:
  sc::DateTextParams params_{};
  std::function<void(const sc::DateTextParams&)> on_params_changed_;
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

std::vector<uint8_t> rasterize_qt_date_text(const nv::date_text::DateTextEntry& entry, int64_t now_epoch_s, int width,
                                            int height) {
  if (width <= 0 || height <= 0) return {};
  QImage img(width, height, QImage::Format_RGBA8888);
  img.fill(QColor(sc::kPanelBgRgb[0], sc::kPanelBgRgb[1], sc::kPanelBgRgb[2]));
  {
    QPainter painter(&img);
    const bool ok = nv::date_text_qt::paint_date_text(
        painter, QRectF(0.0, 0.0, static_cast<qreal>(width), static_cast<qreal>(height)), entry, now_epoch_s);
    if (!ok) return {};
  }
  return image_to_tight_rgba(img);
}

int run_self_test_impl(int& argc, char** argv) {
  if (qEnvironmentVariableIsEmpty("QT_QPA_PLATFORM")) {
    qputenv("QT_QPA_PLATFORM", "offscreen");
  }
  QApplication app(argc, argv);

  // 1-5. Shared formatting + pixel assertions across all 6 modes, 5 presets, 3 UTC epochs (incl. pre-1970), nudges.
  if (!sc::run_shared_pixel_self_test(rasterize_qt_date_text)) return 1;

  // 6. Qt paint_date_text finite coordinate, degenerate dimension, float-range, and right/bottom overflow guards.
  {
    const nv::date_text::DateTextEntry entry = sc::build_entry(sc::DateTextParams{}, nv::date_text::DateTextMode::Timer, true);
    QImage guard_img(32, 32, QImage::Format_RGBA8888);
    QPainter guard_painter(&guard_img);
    const double nan_d = std::numeric_limits<double>::quiet_NaN();
    const double inf_d = std::numeric_limits<double>::infinity();
    const double max_f = static_cast<double>(std::numeric_limits<float>::max());
    const double huge_d = max_f * 2.0;
    const double three_quarter_max_f = max_f * 0.75;
    if (nv::date_text_qt::paint_date_text(guard_painter, QRectF(nan_d, 0.0, 32.0, 32.0), entry, sc::kReferenceEpochS) ||
        nv::date_text_qt::paint_date_text(guard_painter, QRectF(0.0, nan_d, 32.0, 32.0), entry, sc::kReferenceEpochS) ||
        nv::date_text_qt::paint_date_text(guard_painter, QRectF(inf_d, 0.0, 32.0, 32.0), entry, sc::kReferenceEpochS) ||
        nv::date_text_qt::paint_date_text(guard_painter, QRectF(0.0, -inf_d, 32.0, 32.0), entry, sc::kReferenceEpochS) ||
        nv::date_text_qt::paint_date_text(guard_painter, QRectF(0.0, 0.0, nan_d, 32.0), entry, sc::kReferenceEpochS) ||
        nv::date_text_qt::paint_date_text(guard_painter, QRectF(0.0, 0.0, 32.0, inf_d), entry, sc::kReferenceEpochS) ||
        nv::date_text_qt::paint_date_text(guard_painter, QRectF(0.0, 0.0, 0.0, 32.0), entry, sc::kReferenceEpochS) ||
        nv::date_text_qt::paint_date_text(guard_painter, QRectF(0.0, 0.0, 32.0, -4.0), entry, sc::kReferenceEpochS) ||
        nv::date_text_qt::paint_date_text(guard_painter, QRectF(huge_d, 0.0, 32.0, 32.0), entry, sc::kReferenceEpochS) ||
        nv::date_text_qt::paint_date_text(guard_painter, QRectF(-huge_d, 0.0, 32.0, 32.0), entry, sc::kReferenceEpochS) ||
        nv::date_text_qt::paint_date_text(guard_painter, QRectF(0.0, huge_d, 32.0, 32.0), entry, sc::kReferenceEpochS) ||
        nv::date_text_qt::paint_date_text(guard_painter, QRectF(0.0, -huge_d, 32.0, 32.0), entry, sc::kReferenceEpochS) ||
        nv::date_text_qt::paint_date_text(guard_painter, QRectF(0.0, 0.0, huge_d, 32.0), entry, sc::kReferenceEpochS) ||
        nv::date_text_qt::paint_date_text(guard_painter, QRectF(0.0, 0.0, 32.0, huge_d), entry, sc::kReferenceEpochS) ||
        nv::date_text_qt::paint_date_text(guard_painter, QRectF(three_quarter_max_f, 0.0, three_quarter_max_f, 32.0),
                                          entry, sc::kReferenceEpochS) ||
        nv::date_text_qt::paint_date_text(guard_painter, QRectF(0.0, three_quarter_max_f, 32.0, three_quarter_max_f),
                                          entry, sc::kReferenceEpochS)) {
      std::cerr << "FAIL: paint_date_text accepted invalid or overflowing bounds\n";
      return 1;
    }
  }

  // 7. Live StageWidget::render offscreen across state changes + safe QPointer destruction.
  QPointer<StageWidget> watched_stage;
  {
    auto stage = std::make_unique<StageWidget>();
    watched_stage = stage.get();
    stage->resize(static_cast<int>(sc::kCanvasWidth), static_cast<int>(sc::kCanvasHeight));
    auto render_stage = [&]() -> std::vector<uint8_t> {
      QImage img(stage->size(), QImage::Format_RGBA8888);
      img.fill(Qt::transparent);
      stage->render(&img);
      return image_to_tight_rgba(img);
    };
    const auto frame_a = render_stage();
    sc::DateTextParams next = stage->params();
    next.mode = nv::date_text::DateTextMode::Date;
    next.preset = sc::TimestampPreset::RecentPast;
    next.epoch = sc::EpochPreset::Pre1970;
    next.nudge_s = sc::kNudgeStepS;
    stage->set_params(next);
    const auto frame_b = render_stage();
    if (!sc::verify_distinct("StageWidget::render state update", frame_a, frame_b)) {
      return 1;
    }
  }
  if (!watched_stage.isNull()) {
    std::cerr << "FAIL: StageWidget QPointer did not clear on destruction\n";
    return 1;
  }

  std::cout << "PASS: date_text_qt_self_test (6 modes, 5 presets, 3 UTC epochs incl. pre-1970, nudges, bounds, widget)\n";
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
  window.setWindowTitle("NV DateText Qt 6 Showcase");
  window.resize(840, 440);

  auto* central = new QWidget(&window);
  auto* root = new QVBoxLayout(central);

  auto* desc_label = new QLabel(sc::mode_description(sc::DateTextParams{}.mode), central);
  root->addWidget(desc_label);

  auto* stage = new StageWidget(central);
  auto* status_label = new QLabel(central);
  window.statusBar()->addPermanentWidget(status_label, 1);

  QPointer<QLabel> safe_desc(desc_label);
  QPointer<QLabel> safe_status(status_label);
  QPointer<StageWidget> safe_stage(stage);

  stage->set_on_params_changed([safe_desc, safe_status](const sc::DateTextParams& p) {
    if (safe_desc) safe_desc->setText(sc::mode_description(p.mode));
    if (safe_status) safe_status->setText(QString::fromStdString(sc::format_status(p)));
  });

  // Row 1: All 6 DateTextMode buttons.
  auto* mode_row = new QHBoxLayout();
  mode_row->addWidget(new QLabel("Mode:", central));
  auto* mode_group = new QButtonGroup(central);
  mode_group->setExclusive(true);
  for (const nv::date_text::DateTextMode mode : sc::kAllModes) {
    auto* btn = new QPushButton(sc::mode_label(mode), central);
    btn->setCheckable(true);
    btn->setChecked(mode == stage->params().mode);
    mode_group->addButton(btn, static_cast<int>(mode));
    mode_row->addWidget(btn);
    QObject::connect(btn, &QPushButton::clicked, &window, [safe_stage, mode]() {
      if (!safe_stage) return;
      sc::DateTextParams next = safe_stage->params();
      next.mode = mode;
      safe_stage->set_params(next);
    });
  }
  mode_row->addStretch(1);
  root->addLayout(mode_row);

  // Row 2: All 5 timestamp presets.
  auto* preset_row = new QHBoxLayout();
  preset_row->addWidget(new QLabel("Preset:", central));
  auto* preset_group = new QButtonGroup(central);
  preset_group->setExclusive(true);
  for (const sc::TimestampPreset preset : sc::kAllPresets) {
    auto* btn = new QPushButton(sc::preset_label(preset), central);
    btn->setCheckable(true);
    btn->setChecked(preset == stage->params().preset);
    preset_group->addButton(btn, static_cast<int>(preset));
    preset_row->addWidget(btn);
    QObject::connect(btn, &QPushButton::clicked, &window, [safe_stage, preset]() {
      if (!safe_stage) return;
      sc::DateTextParams next = safe_stage->params();
      next.preset = preset;
      next.nudge_s = 0;
      safe_stage->set_params(next);
    });
  }
  preset_row->addStretch(1);
  root->addLayout(preset_row);

  // Row 3: 3 UTC reference epochs + target nudge controls (-60s / +60s / Reset).
  auto* epoch_row = new QHBoxLayout();
  epoch_row->addWidget(new QLabel("UTC Epoch:", central));
  auto* epoch_group = new QButtonGroup(central);
  epoch_group->setExclusive(true);
  for (const sc::EpochPreset epoch : sc::kAllEpochs) {
    auto* btn = new QPushButton(sc::epoch_label(epoch), central);
    btn->setCheckable(true);
    btn->setChecked(epoch == stage->params().epoch);
    epoch_group->addButton(btn, static_cast<int>(epoch));
    epoch_row->addWidget(btn);
    QObject::connect(btn, &QPushButton::clicked, &window, [safe_stage, epoch]() {
      if (!safe_stage) return;
      sc::DateTextParams next = safe_stage->params();
      next.epoch = epoch;
      next.nudge_s = 0;
      safe_stage->set_params(next);
    });
  }

  epoch_row->addStretch(1);
  auto* minus_btn = new QPushButton("-60s", central);
  auto* plus_btn = new QPushButton("+60s", central);
  auto* reset_btn = new QPushButton("Reset", central);
  QObject::connect(minus_btn, &QPushButton::clicked, &window, [safe_stage]() {
    if (!safe_stage) return;
    sc::DateTextParams next = safe_stage->params();
    next.nudge_s = sc::saturating_sub(next.nudge_s, sc::kNudgeStepS);
    safe_stage->set_params(next);
  });
  QObject::connect(plus_btn, &QPushButton::clicked, &window, [safe_stage]() {
    if (!safe_stage) return;
    sc::DateTextParams next = safe_stage->params();
    next.nudge_s = sc::saturating_add(next.nudge_s, sc::kNudgeStepS);
    safe_stage->set_params(next);
  });
  QObject::connect(reset_btn, &QPushButton::clicked, &window, [safe_stage]() {
    if (!safe_stage) return;
    sc::DateTextParams next = safe_stage->params();
    next.nudge_s = 0;
    safe_stage->set_params(next);
  });
  epoch_row->addWidget(minus_btn);
  epoch_row->addWidget(plus_btn);
  epoch_row->addWidget(reset_btn);
  root->addLayout(epoch_row);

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
