// Standalone Qt 6 Widgets showcase for `packages/modules/native-component/qt`.
//
// Mounts a registered `RatingCard` QWidget factory decoding `NvBinValue` props and emitting
// `onRate`/`onReset` custom events back to the scene runtime alongside an unregistered
// `LegacyUnregisteredBanner` node showing the shared placeholder. Run `--self-test` under
// `QT_QPA_PLATFORM=offscreen` for automated headless verification.

#include <nv/host/testing/scripted_app.hpp>
#include <nv/native_component/qt/core.hpp>
#include <nv/native_component/testing/rating_card_codec.hpp>
#include <nv/qt/widget.hpp>

#include <QApplication>
#include <QCoreApplication>
#include <QEventLoop>
#include <QFrame>
#include <QHBoxLayout>
#include <QLabel>
#include <QPointer>
#include <QPushButton>
#include <QString>
#include <QVBoxLayout>
#include <QWidget>

#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <memory>
#include <string>
#include <string_view>
#include <vector>

namespace {

namespace nc = nv::native_component;
namespace nct = nv::native_component::testing;

constexpr uint32_t kRatingNodeId = 2u;
constexpr uint32_t kPlaceholderNodeId = 3u;
constexpr uint32_t kPropsResourceId = 10u;

void spin_qt(int rounds = 6) {
  for (int i = 0; i < rounds; ++i) {
    QCoreApplication::sendPostedEvents(nullptr, QEvent::DeferredDelete);
    QCoreApplication::processEvents(QEventLoop::AllEvents);
  }
}

class RatingCardWidget final : public QFrame {
 public:
  RatingCardWidget(QWidget* parent, nc::Emit emit_fn)
      : QFrame(parent), emit_(std::move(emit_fn)) {
    setFrameShape(QFrame::StyledPanel);
    auto* root = new QVBoxLayout(this);
    root->setContentsMargins(12, 10, 12, 10);
    root->setSpacing(6);

    title_label_ = new QLabel(this);
    title_label_->setObjectName(QStringLiteral("rating-title"));
    root->addWidget(title_label_);

    summary_label_ = new QLabel(this);
    summary_label_->setObjectName(QStringLiteral("rating-summary"));
    root->addWidget(summary_label_);

    auto* row = new QHBoxLayout();
    row->setSpacing(4);
    for (int i = 1; i <= 5; ++i) {
      auto* btn = new QPushButton(QStringLiteral("*%1").arg(i), this);
      btn->setObjectName(QStringLiteral("star-%1").arg(i));
      connections_.push_back(QObject::connect(btn, &QPushButton::clicked, this, [this, i]() {
        if (!props_.interactive || !emit_) return;
        const auto emit = emit_;
        const auto payload = nct::encode_rate_event(i, props_.rating, "qt-star-" + std::to_string(i));
        (void)emit("onRate", payload);
      }));
      star_buttons_.push_back(btn);
      row->addWidget(btn);
    }

    reset_button_ = new QPushButton(QStringLiteral("Reset"), this);
    reset_button_->setObjectName(QStringLiteral("rating-reset"));
    connections_.push_back(QObject::connect(reset_button_, &QPushButton::clicked, this, [this]() {
      if (!props_.interactive || !emit_) return;
      const auto emit = emit_;
      (void)emit("onReset", {});
    }));
    row->addWidget(reset_button_);
    root->addLayout(row);
  }

  void clear_emit() noexcept {
    emit_ = {};
    for (const auto& conn : connections_) {
      QObject::disconnect(conn);
    }
    connections_.clear();
    for (auto* btn : star_buttons_) {
      if (btn != nullptr) btn->setEnabled(false);
    }
    if (reset_button_ != nullptr) reset_button_->setEnabled(false);
  }

  void apply_props(std::span<const uint8_t> raw_bytes) {
    props_ = nct::decode_rating_card_props(raw_bytes);
    title_label_->setText(QString::fromStdString(props_.title));
    summary_label_->setText(QString::fromStdString(nct::format_rating_card_summary(props_)));

    const int max_r = std::clamp(props_.max_rating, 1, 5);
    for (int i = 0; i < 5; ++i) {
      auto* btn = star_buttons_[static_cast<size_t>(i)];
      btn->setVisible(i < max_r);
      btn->setEnabled(props_.interactive);
      btn->setText(i < props_.rating ? QStringLiteral("[%1]").arg(i + 1) : QStringLiteral(" %1 ").arg(i + 1));
    }
    reset_button_->setEnabled(props_.interactive);
  }

  const nct::RatingCardProps& props() const noexcept { return props_; }
  QPushButton* star_button(int one_based) const {
    return star_buttons_.at(static_cast<size_t>(one_based - 1));
  }
  QPushButton* reset_button() const noexcept { return reset_button_; }
  QString title_text() const { return title_label_->text(); }
  QString summary_text() const { return summary_label_->text(); }

 private:
  nc::Emit emit_;
  nct::RatingCardProps props_;
  QLabel* title_label_ = nullptr;
  QLabel* summary_label_ = nullptr;
  std::vector<QPushButton*> star_buttons_;
  std::vector<QMetaObject::Connection> connections_;
  QPushButton* reset_button_ = nullptr;
};

class RatingCardFactory final : public nv::native_component_qt::WidgetFactory {
 public:
  QWidget* create(QWidget* parent, std::span<const uint8_t> props, nc::Emit emit_fn) override {
    ++create_count;
    auto* card = new RatingCardWidget(parent, std::move(emit_fn));
    card->apply_props(props);
    return card;
  }

  void update(QWidget* view, std::span<const uint8_t> props) override {
    ++update_count;
    if (auto* card = dynamic_cast<RatingCardWidget*>(view)) {
      card->apply_props(props);
    }
  }

  void release(QWidget* view) noexcept override {
    if (auto* card = dynamic_cast<RatingCardWidget*>(view)) {
      card->clear_emit();
    }
    ++release_count;
  }

  int create_count = 0;
  int update_count = 0;
  int release_count = 0;
};

struct ShowcaseState {
  nct::RatingCardProps props{};
  std::string secondary_component = "LegacyUnregisteredBanner";
  uint32_t next_res_id = kPropsResourceId;
  int rate_events = 0;
  int reset_events = 0;
  nct::RatingCardRateEvent last_rate{};
};

void push_rating_props(nv::host::Nv02Writer& w, ShowcaseState& st) {
  const uint32_t res_id = st.next_res_id++;
  const auto raw_props = nct::encode_rating_card_props(st.props);
  w.define_resource(res_id, nc::kPropsKind, nc::encode_props_words(raw_props));
  (void)w.set(kRatingNodeId, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, res_id);
}

void init_scene(nv::host::Nv02Writer& w, ShowcaseState& st) {
  w.create(1u);
  w.create(kRatingNodeId);
  w.create(kPlaceholderNodeId);

  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(640.0f));
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(340.0f));
  w.set(kRatingNodeId, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(608.0f));
  w.set(kRatingNodeId, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(150.0f));
  w.set(kPlaceholderNodeId, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(608.0f));
  w.set(kPlaceholderNodeId, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(96.0f));

  (void)w.set_str(kRatingNodeId, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_COMPONENT,
                  nct::kRatingCardComponent);
  push_rating_props(w, st);

  (void)w.set_str(kPlaceholderNodeId, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_COMPONENT,
                  st.secondary_component);
  (void)w.set(kPlaceholderNodeId, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, 0u);

  const uint32_t kids[] = {kRatingNodeId, kPlaceholderNodeId};
  w.set_children(1u, kids);
}

void wire_events(nv::host::testing::ScriptedApp& app, ShowcaseState& state) {
  app.on_event = [&](nv::host::testing::ScriptedApp& a, const nv::host::testing::RecordedEvent& rec) {
    if (rec.ev.table != NV_TABLE_CUSTOM || rec.ev.node != kRatingNodeId) return;
    const std::string_view name = rec.custom_name();
    if (name == "onRate") {
      if (const auto ev = nct::decode_rate_event(rec.custom_data())) {
        state.rate_events += 1;
        state.last_rate = *ev;
        state.props.rating = ev->rating;
        push_rating_props(a.w, state);
      }
    } else if (name == "onReset") {
      state.reset_events += 1;
      state.props.rating = 0;
      push_rating_props(a.w, state);
    }
  };
}

int run_self_test() {
  ShowcaseState state{};
  auto factory = std::make_shared<RatingCardFactory>();
  nv::native_component_qt::widget_registry().add(std::string(nct::kRatingCardComponent), factory);

  nv::host::testing::ScriptedApp app;
  init_scene(app.w, state);
  wire_events(app, state);

  {
    nv::qt::NvQtWidget widget;
    if (!widget.host().register_component(nv::native_component_qt::make_widget_native_component())) {
      std::fprintf(stderr, "register_component failed\n");
      return 1;
    }
    if (!widget.host().attach_interface(&nv::host::testing::ScriptedApp::get_interface)) {
      std::fprintf(stderr, "attach_interface failed\n");
      return 1;
    }
    widget.resize(640, 340);
    widget.show();

    auto flush = [&]() {
      (void)widget.host().session().dispatch(nv::host::testing::ScriptedApp::flush_event(widget.host().surface_id()));
      (void)widget.host().pump();
      spin_qt();
    };
    flush();

    auto* card = dynamic_cast<RatingCardWidget*>(widget.nativeWidgetForNodeId(kRatingNodeId));
    if (card == nullptr || factory->create_count != 1) {
      std::fprintf(stderr, "expected RatingCardWidget mounted once (create=%d)\n", factory->create_count);
      return 2;
    }
    if (card->title_text() != QStringLiteral("RatingCard") || card->props().rating != 3) {
      std::fprintf(stderr, "initial props mismatch: title=%s rating=%d\n",
                   card->title_text().toUtf8().constData(), card->props().rating);
      return 3;
    }

    auto* placeholder = qobject_cast<QLabel*>(widget.nativeWidgetForNodeId(kPlaceholderNodeId));
    const std::string expected_placeholder = nc::placeholder_label("LegacyUnregisteredBanner");
    if (placeholder == nullptr || placeholder->text().toStdString() != expected_placeholder) {
      std::fprintf(stderr, "placeholder label mismatch\n");
      return 4;
    }

    // Click star 5 -> emits onRate -> updates scene props in-place without recreating view.
    card->star_button(5)->click();
    flush();
    if (state.rate_events != 1 || state.last_rate.rating != 5 || state.last_rate.previous_rating != 3 ||
        state.last_rate.source != "qt-star-5") {
      std::fprintf(stderr, "onRate payload mismatch (events=%d rating=%d prev=%d src=%s)\n",
                   state.rate_events, state.last_rate.rating, state.last_rate.previous_rating,
                   state.last_rate.source.c_str());
      return 5;
    }
    if (factory->create_count != 1 || factory->update_count < 1 || card->props().rating != 5) {
      std::fprintf(stderr, "expected in-place prop update (create=%d update=%d rating=%d)\n",
                   factory->create_count, factory->update_count, card->props().rating);
      return 6;
    }

    // Click Reset -> emits onReset -> rating becomes 0.
    card->reset_button()->click();
    flush();
    if (state.reset_events != 1 || card->props().rating != 0) {
      std::fprintf(stderr, "onReset failed (events=%d rating=%d)\n", state.reset_events, card->props().rating);
      return 7;
    }

    // Toggle interactive=false and verify buttons disable in-place.
    state.props.interactive = false;
    state.props.variant = "compact";
    push_rating_props(app.w, state);
    flush();
    if (card->star_button(1)->isEnabled() || card->reset_button()->isEnabled() || factory->create_count != 1) {
      std::fprintf(stderr, "interactive=false did not disable buttons in-place\n");
      return 8;
    }

    // Re-enable interactive, then unmount RatingCard while host stays alive so Qt schedules
    // deleteLater(). Verify release() cleared emit_ and disconnected buttons before DeferredDelete.
    state.props.interactive = true;
    push_rating_props(app.w, state);
    flush();
    QPointer<RatingCardWidget> pending_delete_card(card);
    const uint32_t remaining_kids[] = {kPlaceholderNodeId};
    app.w.set_children(1u, remaining_kids);
    app.w.remove(kRatingNodeId);
    (void)widget.host().session().dispatch(nv::host::testing::ScriptedApp::flush_event(widget.host().surface_id()));
    (void)widget.host().pump();

    if (factory->release_count != 1) {
      std::fprintf(stderr, "expected release_count == 1 on unmount, got %d\n", factory->release_count);
      return 9;
    }
    if (pending_delete_card.isNull()) {
      std::fprintf(stderr, "expected RatingCardWidget alive pending deleteLater()\n");
      return 10;
    }
    if (pending_delete_card->star_button(5)->isEnabled() || pending_delete_card->reset_button()->isEnabled()) {
      std::fprintf(stderr, "release() did not disable buttons pending deleteLater()\n");
      return 11;
    }
    const int rate_before = state.rate_events;
    const int reset_before = state.reset_events;
    pending_delete_card->star_button(5)->setEnabled(true);
    pending_delete_card->star_button(5)->click();
    pending_delete_card->reset_button()->setEnabled(true);
    pending_delete_card->reset_button()->click();
    if (state.rate_events != rate_before || state.reset_events != reset_before) {
      std::fprintf(stderr, "post-release button click fired stale emit before deleteLater()\n");
      return 12;
    }
    spin_qt();
    if (!pending_delete_card.isNull()) {
      std::fprintf(stderr, "expected RatingCardWidget deleted after DeferredDelete flush\n");
      return 13;
    }
  }
  spin_qt();

  if (factory->release_count != 1) {
    std::fprintf(stderr, "expected release_count == 1 after teardown, got %d\n", factory->release_count);
    return 14;
  }

  std::printf("native_component_qt_showcase --self-test: PASS (create=%d update=%d release=%d rate=%d reset=%d)\n",
              factory->create_count, factory->update_count, factory->release_count, state.rate_events,
              state.reset_events);
  return 0;
}

}  // namespace

int main(int argc, char** argv) {
  bool self_test = false;
  for (int i = 1; i < argc; ++i) {
    if (std::strcmp(argv[i], "--self-test") == 0) {
      self_test = true;
    }
  }

  QApplication app(argc, argv);
  if (self_test) {
    return run_self_test();
  }

  ShowcaseState state{};
  auto factory = std::make_shared<RatingCardFactory>();
  nv::native_component_qt::widget_registry().add(std::string(nct::kRatingCardComponent), factory);

  nv::host::testing::ScriptedApp scripted;
  init_scene(scripted.w, state);
  wire_events(scripted, state);

  nv::qt::NvQtWidget widget;
  widget.setWindowTitle(QStringLiteral("NativeView Native Component — Qt 6 Showcase"));
  widget.resize(640, 340);
  if (!widget.host().register_component(nv::native_component_qt::make_widget_native_component())) {
    std::fprintf(stderr, "register_component failed\n");
    return 1;
  }
  if (!widget.host().attach_interface(&nv::host::testing::ScriptedApp::get_interface)) {
    std::fprintf(stderr, "attach_interface failed\n");
    return 1;
  }
  widget.show();
  (void)widget.host().session().dispatch(nv::host::testing::ScriptedApp::flush_event(widget.host().surface_id()));
  (void)widget.host().pump();
  return app.exec();
}
