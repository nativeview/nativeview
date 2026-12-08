// Standalone Qt 6 Widgets showcase for `nativeview-text-input` (`nv::text_input_qt` on `NvQtWidget`).
#include <nv/host/testing/scripted_app.hpp>
#include <nv/host/testing/showcase_pixels.hpp>
#include <nv/host/testing/showcase_qt.hpp>
#include <nv/qt/widget.hpp>
#include <nv/text_input/qt/component.hpp>
#include <nv/text_input/qt/spans.hpp>
#include "../scenes.hpp"

#include <QApplication>
#include <QCheckBox>
#include <QCoreApplication>
#include <QEventLoop>
#include <QHBoxLayout>
#include <QImage>
#include <QKeyEvent>
#include <QLabel>
#include <QLineEdit>
#include <QPlainTextEdit>
#include <QPushButton>
#include <QTextBlock>
#include <QTextDocument>
#include <QVBoxLayout>
#include <QWidget>

#include <array>
#include <cstring>
#include <iostream>
#include <string>

namespace {

namespace sc = nv::text_input::showcase;
using nv::host::testing::RecordedEvent;
using nv::host::testing::ScriptedApp;

void spin_events(int rounds = 6) {
  for (int i = 0; i < rounds; ++i) {
    QCoreApplication::sendPostedEvents(nullptr, QEvent::DeferredDelete);
    QCoreApplication::processEvents(QEventLoop::AllEvents);
  }
}

void flush_host(nv::qt::QtHost& host) {
  (void)host.session().dispatch(ScriptedApp::flush_event(host.surface_id()));
  (void)host.pump();
}

bool has_span_tint_pixel(const QImage& img) {
  for (int y = 0; y < img.height(); ++y) {
    for (int x = 0; x < img.width(); ++x) {
      const QColor c = img.pixelColor(x, y);
      // Matches `nv.text_input` dark slate badge (30, 41, 59) or crimson/cyan span ink.
      const bool dark_badge = c.red() < 60 && c.green() < 75 && c.blue() < 95 &&
                              (c.blue() > c.red() + 10);
      const bool crimson_ink = c.red() > 170 && c.green() < 90 && c.blue() < 110;
      if (dark_badge || crimson_ink) return true;
    }
  }
  return false;
}

int run_self_test(int& argc, char** argv) {
  if (!sc::run_portable_core_self_test()) return 1;

  QApplication app(argc, argv);

  sc::ShowcaseState st;
  ScriptedApp scripted;
  sc::write_showcase_scene(scripted.w, st, /*create_nodes=*/true, 460.0f);

  scripted.on_event = [&](ScriptedApp& self, const RecordedEvent& rec) {
    if (rec.ev.table != NV_TABLE_TEXT_INPUT_KEY || rec.ev.node != sc::kInputNodeId) return;
    if (rec.ev.event == NV_TEXT_INPUT_EVENT_CHANGE) {
      ++st.change_count;
      st.value = rec.text;
      sc::write_showcase_scene(self.w, st, /*create_nodes=*/false, 460.0f);
    } else if (rec.ev.event == NV_TEXT_INPUT_EVENT_SUBMIT) {
      ++st.submit_count;
      st.last_submitted = rec.text;
    }
  };

  nv::qt::NvQtWidget nv_widget(nv::qt::QtHostConfig{.width = 480.0f, .height = 180.0f});
  if (!nv_widget.host().register_component(nv::text_input_qt::make_widget_text_input_component())) {
    std::cerr << "FAIL: register_component(make_widget_text_input_component) returned false\n";
    return 1;
  }
  if (!nv_widget.host().attach_interface(&ScriptedApp::get_interface)) {
    std::cerr << "FAIL: attach_interface failed: " << nv_widget.host().last_error() << "\n";
    return 1;
  }
  nv_widget.show();
  spin_events();

  // 1. Plain Text preset mounts QLineEdit, fires Change on user edit and Submit on Return.
  auto* line = dynamic_cast<QLineEdit*>(nv_widget.nativeWidgetForNodeId(sc::kInputNodeId));
  if (line == nullptr || line->text().toStdString() != "Ada Lovelace" ||
      line->echoMode() != QLineEdit::Normal) {
    std::cerr << "FAIL: Plain Text preset did not mount expected QLineEdit\n";
    return 1;
  }
  const uint32_t changes_before = st.change_count;
  line->selectAll();
  QKeyEvent type_ev(QEvent::KeyPress, Qt::Key_G, Qt::NoModifier, QStringLiteral("Grace Hopper"));
  QCoreApplication::sendEvent(line, &type_ev);
  spin_events();
  if (st.change_count != changes_before + 1u || st.value != "Grace Hopper") {
    std::cerr << "FAIL: QLineEdit user edit did not round-trip NV_TEXT_INPUT_EVENT_CHANGE "
              << "(changes=" << st.change_count << ", value='" << st.value << "')\n";
    return 1;
  }
  QKeyEvent ret_key(QEvent::KeyPress, Qt::Key_Return, Qt::NoModifier);
  QCoreApplication::sendEvent(line, &ret_key);
  spin_events();
  if (st.submit_count != 1u || st.last_submitted != "Grace Hopper") {
    std::cerr << "FAIL: Return key on QLineEdit did not emit NV_TEXT_INPUT_EVENT_SUBMIT\n";
    return 1;
  }

  // 2. Email preset sets Qt::ImhEmailCharactersOnly input method hint.
  st.apply_preset(sc::FieldPreset::Email);
  sc::write_showcase_scene(scripted.w, st, false, 460.0f);
  flush_host(nv_widget.host());
  spin_events();
  line = dynamic_cast<QLineEdit*>(nv_widget.nativeWidgetForNodeId(sc::kInputNodeId));
  if (line == nullptr || line->text().toStdString() != "ada@nativeview.dev" ||
      !(line->inputMethodHints() & Qt::ImhEmailCharactersOnly)) {
    std::cerr << "FAIL: Email preset missing expected QLineEdit text or ImhEmailCharactersOnly\n";
    return 1;
  }

  // 3. Password preset (secure=true, multiline=true) stays single-line QLineEdit with EchoMode::Password
  //    and suppresses styled spans even when spans with matching keywords are enabled.
  st.apply_preset(sc::FieldPreset::Password);
  st.value = sc::preset_spec(sc::FieldPreset::StyledSpans).initial_value;
  st.enable_spans = true;
  sc::write_showcase_scene(scripted.w, st, false, 460.0f);
  flush_host(nv_widget.host());
  spin_events();
  line = dynamic_cast<QLineEdit*>(nv_widget.nativeWidgetForNodeId(sc::kInputNodeId));
  if (line == nullptr || line->echoMode() != QLineEdit::Password) {
    std::cerr << "FAIL: Password preset did not keep single-line Password QLineEdit\n";
    return 1;
  }
  const QImage password_grab = line->grab().toImage().convertToFormat(QImage::Format_RGBA8888);
  if (password_grab.isNull() || has_span_tint_pixel(password_grab)) {
    std::cerr << "FAIL: Password QLineEdit grab did not suppress styled span pixels\n";
    return 1;
  }

  // 4. Multiline preset switches natively from QLineEdit to QPlainTextEdit with clean undo stack
  //    and applies styled spans across multiple blocks when enabled.
  st.apply_preset(sc::FieldPreset::Multiline);
  st.value = "deploy \xF0\x9F\x9A\x80\n@urgent old_api";
  st.enable_spans = true;
  sc::write_showcase_scene(scripted.w, st, false, 460.0f);
  flush_host(nv_widget.host());
  spin_events();
  auto* plain = dynamic_cast<QPlainTextEdit*>(nv_widget.nativeWidgetForNodeId(sc::kInputNodeId));
  if (plain == nullptr || plain->document()->isUndoAvailable()) {
    std::cerr << "FAIL: Multiline preset did not mount clean QPlainTextEdit\n";
    return 1;
  }
  const auto b0_fmts = plain->document()->findBlockByNumber(0).layout()->formats();
  const auto b1_fmts = plain->document()->findBlockByNumber(1).layout()->formats();
  if (b0_fmts.size() != 1 || b1_fmts.size() != 2) {
    std::cerr << "FAIL: Multiline QSyntaxHighlighter expected 1 + 2 block formats, got "
              << b0_fmts.size() << " + " << b1_fmts.size() << "\n";
    return 1;
  }

  // 5. Styled Spans single-line QLineEdit renders colored span pixels on QWidget::grab() that
  //    diverge cleanly from plain text on the same value, and read-only + controlled clear sync
  //    cleanly without spurious Change events.
  st.apply_preset(sc::FieldPreset::StyledSpans);
  sc::write_showcase_scene(scripted.w, st, false, 460.0f);
  flush_host(nv_widget.host());
  spin_events();
  line = dynamic_cast<QLineEdit*>(nv_widget.nativeWidgetForNodeId(sc::kInputNodeId));
  if (line == nullptr) {
    std::cerr << "FAIL: Styled Spans preset did not restore QLineEdit\n";
    return 1;
  }
  const QImage styled_grab = line->grab().toImage().convertToFormat(QImage::Format_RGBA8888);
  if (styled_grab.isNull() || !has_span_tint_pixel(styled_grab)) {
    std::cerr << "FAIL: Styled Spans QLineEdit grab did not paint visible span pixels\n";
    return 1;
  }

  st.enable_spans = false;
  sc::write_showcase_scene(scripted.w, st, false, 460.0f);
  flush_host(nv_widget.host());
  spin_events();
  const QImage plain_grab = line->grab().toImage().convertToFormat(QImage::Format_RGBA8888);
  if (plain_grab.isNull() || has_span_tint_pixel(plain_grab)) {
    std::cerr << "FAIL: Plain QLineEdit grab unexpectedly painted span tint pixels\n";
    return 1;
  }
  const std::vector<uint8_t> styled_px = nv::host::testing::qimage_to_tight_rgba(styled_grab);
  const std::vector<uint8_t> plain_px = nv::host::testing::qimage_to_tight_rgba(plain_grab);
  if (!nv::host::testing::verify_distinct("Styled Spans vs Plain QLineEdit", styled_px, plain_px, 64u)) {
    return 1;
  }

  const uint32_t changes_pre_reset = st.change_count;
  st.read_only = true;
  st.clear_value();
  sc::write_showcase_scene(scripted.w, st, false, 460.0f);
  flush_host(nv_widget.host());
  spin_events();
  if (!line->isReadOnly() || !line->text().isEmpty() || st.change_count != changes_pre_reset) {
    std::cerr << "FAIL: Read-only controlled clear failed or emitted spurious Change event\n";
    return 1;
  }

  nv_widget.hide();
  std::cout << "PASS: text-input Qt 6 Widgets self-test (5 presets, QLineEdit/QPlainTextEdit, "
               "styled-span pixels, password suppression, controlled Change/Submit)\n";
  return 0;
}

int run_interactive(int& argc, char** argv) {
  QApplication app(argc, argv);

  sc::ShowcaseState st;
  ScriptedApp scripted;
  sc::write_showcase_scene(scripted.w, st, /*create_nodes=*/true, 560.0f);

  QWidget window;
  window.setWindowTitle(QStringLiteral("NativeView TextInput Showcase — Qt 6 Widgets"));
  window.resize(700, 420);

  auto* root = new QVBoxLayout(&window);
  root->setContentsMargins(16, 16, 16, 16);
  root->setSpacing(12);

  auto* title = new QLabel(QStringLiteral("<b>NativeView TextInput — Qt 6 Widgets Showcase</b>"));
  root->addWidget(title);

  auto* preset_row = new QHBoxLayout();
  std::array<QPushButton*, 5> preset_btns{};
  for (size_t i = 0u; i < sc::kAllPresets.size(); ++i) {
    const auto p = sc::kAllPresets[i];
    auto* btn = new QPushButton(QString::fromUtf8(sc::preset_spec(p).label));
    btn->setCheckable(true);
    btn->setChecked(i == 0u);
    preset_row->addWidget(btn);
    preset_btns[i] = btn;
  }
  root->addLayout(preset_row);

  auto* toggle_row = new QHBoxLayout();
  auto* chk_secure = new QCheckBox(QStringLiteral("Secure"));
  auto* chk_multiline = new QCheckBox(QStringLiteral("Multiline"));
  auto* chk_readonly = new QCheckBox(QStringLiteral("Read Only"));
  auto* chk_spans = new QCheckBox(QStringLiteral("Styled Spans"));
  auto* btn_reset = new QPushButton(QStringLiteral("Reset (value_gen++)"));
  auto* btn_clear = new QPushButton(QStringLiteral("Clear"));
  toggle_row->addWidget(chk_secure);
  toggle_row->addWidget(chk_multiline);
  toggle_row->addWidget(chk_readonly);
  toggle_row->addWidget(chk_spans);
  toggle_row->addStretch(1);
  toggle_row->addWidget(btn_reset);
  toggle_row->addWidget(btn_clear);
  root->addLayout(toggle_row);

  auto* nv_widget = new nv::qt::NvQtWidget(nv::qt::QtHostConfig{.width = 580.0f, .height = 160.0f}, &window);
  nv_widget->setMinimumSize(580, 160);
  (void)nv_widget->host().register_component(nv::text_input_qt::make_widget_text_input_component());
  root->addWidget(nv_widget);

  auto* status_lbl = new QLabel();
  status_lbl->setWordWrap(true);
  root->addWidget(status_lbl);
  root->addStretch(1);

  bool updating_ui = false;
  auto refresh_chrome = [&]() {
    updating_ui = true;
    for (size_t i = 0u; i < sc::kAllPresets.size(); ++i) {
      preset_btns[i]->setChecked(st.preset == sc::kAllPresets[i]);
    }
    chk_secure->setChecked(st.secure);
    chk_multiline->setChecked(st.multiline);
    chk_readonly->setChecked(st.read_only);
    chk_spans->setChecked(st.enable_spans);
    status_lbl->setText(QStringLiteral("Mode: %1 | Changes: %2 | Submits: %3 | value_gen: %4 | Last submit: \"%5\"")
                            .arg(QString::fromUtf8(sc::effective_mode_label(st.secure, st.input_kind, st.multiline)))
                            .arg(st.change_count)
                            .arg(st.submit_count)
                            .arg(st.value_gen)
                            .arg(QString::fromStdString(st.last_submitted)));
    updating_ui = false;
  };

  auto push_scene = [&]() {
    sc::write_showcase_scene(scripted.w, st, /*create_nodes=*/false, 560.0f);
    flush_host(nv_widget->host());
    refresh_chrome();
  };

  scripted.on_event = [&](ScriptedApp& self, const RecordedEvent& rec) {
    if (rec.ev.table != NV_TABLE_TEXT_INPUT_KEY || rec.ev.node != sc::kInputNodeId) return;
    if (rec.ev.event == NV_TEXT_INPUT_EVENT_CHANGE) {
      ++st.change_count;
      st.value = rec.text;
      sc::write_showcase_scene(self.w, st, false, 560.0f);
    } else if (rec.ev.event == NV_TEXT_INPUT_EVENT_SUBMIT) {
      ++st.submit_count;
      st.last_submitted = rec.text;
    }
    refresh_chrome();
  };

  (void)nv_widget->host().attach_interface(&ScriptedApp::get_interface);
  refresh_chrome();

  for (size_t i = 0u; i < sc::kAllPresets.size(); ++i) {
    QObject::connect(preset_btns[i], &QPushButton::clicked, &window, [&, p = sc::kAllPresets[i]]() {
      st.apply_preset(p);
      push_scene();
    });
  }
  QObject::connect(chk_secure, &QCheckBox::toggled, &window, [&](bool on) {
    if (updating_ui) return;
    st.secure = on;
    st.input_kind = on ? NV_INPUT_KIND_PASSWORD : NV_INPUT_KIND_TEXT;
    push_scene();
  });
  QObject::connect(chk_multiline, &QCheckBox::toggled, &window, [&](bool on) {
    if (updating_ui) return;
    st.multiline = on;
    push_scene();
  });
  QObject::connect(chk_readonly, &QCheckBox::toggled, &window, [&](bool on) {
    if (updating_ui) return;
    st.read_only = on;
    push_scene();
  });
  QObject::connect(chk_spans, &QCheckBox::toggled, &window, [&](bool on) {
    if (updating_ui) return;
    st.enable_spans = on;
    push_scene();
  });
  QObject::connect(btn_reset, &QPushButton::clicked, &window, [&]() {
    st.reset_value();
    push_scene();
  });
  QObject::connect(btn_clear, &QPushButton::clicked, &window, [&]() {
    st.clear_value();
    push_scene();
  });

  window.show();
  return app.exec();
}

}  // namespace

int main(int argc, char** argv) {
  for (int i = 1; i < argc; ++i) {
    if (std::strcmp(argv[i], "--self-test") == 0) return run_self_test(argc, argv);
  }
  return run_interactive(argc, argv);
}
