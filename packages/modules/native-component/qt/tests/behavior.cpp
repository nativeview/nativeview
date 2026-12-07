// Live Qt 6 host verification of `nv::native_component_qt` (Widgets + Quick when enabled):
// real `QApplication` (`QT_QPA_PLATFORM=offscreen`), `QWidget*` & `QQuickItem*` factories,
// child container mounting, `QLabel` / `QQuickPaintedItem` placeholders, custom event dispatch
// back to `ScriptedApp`, rename remounting, late registration, and unmount release.
#include <nv/native_component/qt/core.hpp>
#include <nv/native_component/testing/host_suite.hpp>
#include <nv/native_component/testing/rating_card_codec.hpp>
#include <nv/qt/widget.hpp>

#if defined(NV_QT_HAS_QUICK)
#include <nv/qt/quick_item.hpp>
#include <QQuickWindow>
#endif

#include <QApplication>
#include <QCoreApplication>
#include <QEventLoop>
#include <QLabel>
#include <QWidget>

#include <cstdio>
#include <memory>
#include <string>
#include <string_view>

namespace {

namespace nc = nv::native_component;
namespace nct = nv::native_component::testing;

void spin_qt(int rounds = 6) {
  for (int i = 0; i < rounds; ++i) {
    QCoreApplication::sendPostedEvents(nullptr, QEvent::DeferredDelete);
    QCoreApplication::processEvents(QEventLoop::AllEvents);
  }
}

struct QtWidgetOps {
  bool with_container = false;

  QWidget* create_view(QWidget*, QWidget*& out_container) const {
    auto* root = new QWidget();
    if (with_container) {
      out_container = new QWidget(root);
    }
    return root;
  }
};

struct QtWidgetDriver {
  using Handle = QWidget*;
  using Parent = QWidget*;

  nv::qt::NvQtWidget widget;

  QtWidgetDriver() {
    NV_NC_CHECK(widget.host().register_component(nv::native_component_qt::make_widget_native_component()));
  }

  nc::Registry<QWidget*, QWidget*>& registry() { return nv::native_component_qt::widget_registry(); }

  std::shared_ptr<nct::SpyFactory<QWidget*, QWidget*, QtWidgetOps>> make_factory(bool with_child_container) {
    return std::make_shared<nct::SpyFactory<QWidget*, QWidget*, QtWidgetOps>>(QtWidgetOps{with_child_container});
  }

  bool attach(nv::host::testing::ScriptedApp&) {
    return widget.host().attach_interface(&nv::host::testing::ScriptedApp::get_interface);
  }

  void flush() {
    (void)widget.host().session().dispatch(nv::host::testing::ScriptedApp::flush_event(widget.host().surface_id()));
    (void)widget.host().pump();
    spin_qt();
  }

  QWidget* view_of(uint32_t node_id) const { return widget.nativeWidgetForNodeId(node_id); }

  bool supports_child_container() const noexcept { return true; }

  bool child_is_in_container(uint32_t child_id, QWidget* container) const {
    QWidget* child = widget.nativeWidgetForNodeId(child_id);
    return child != nullptr && container != nullptr && child->parentWidget() == container;
  }

  bool is_placeholder(uint32_t node_id, std::string_view expected_label) const {
    auto* lbl = qobject_cast<QLabel*>(widget.nativeWidgetForNodeId(node_id));
    if (lbl == nullptr) return false;
    return lbl->text().toStdString() == expected_label;
  }
};

#if defined(NV_QT_HAS_QUICK)
struct QtQuickOps {
  QQuickItem* create_view(QQuickItem*, QQuickItem*&) const { return new QQuickItem(); }
};

struct QtQuickDriver {
  using Handle = QQuickItem*;
  using Parent = QQuickItem*;

  QQuickWindow window;
  nv::qt::NvQtQuickItem* item = new nv::qt::NvQtQuickItem(window.contentItem());

  QtQuickDriver() {
    window.resize(320, 240);
    item->setSize(QSizeF(320, 240));
    window.show();
    spin_qt();
    NV_NC_CHECK(item->registerNativeViewComponent(nv::native_component_qt::make_quick_native_component()));
  }

  ~QtQuickDriver() {
    window.hide();
    spin_qt();
  }

  nc::Registry<QQuickItem*, QQuickItem*>& registry() { return nv::native_component_qt::quick_registry(); }

  std::shared_ptr<nct::SpyFactory<QQuickItem*, QQuickItem*, QtQuickOps>> make_factory(bool) {
    return std::make_shared<nct::SpyFactory<QQuickItem*, QQuickItem*, QtQuickOps>>();
  }

  bool attach(nv::host::testing::ScriptedApp&) {
    const bool ok = item->host().attach_interface(&nv::host::testing::ScriptedApp::get_interface);
    spin_qt();
    return ok;
  }

  void flush() {
    (void)item->host().session().dispatch(nv::host::testing::ScriptedApp::flush_event(item->host().surface_id()));
    (void)item->host().pump();
    spin_qt();
  }

  QQuickItem* view_of(uint32_t) const { return nullptr; }

  bool supports_child_container() const noexcept { return false; }

  bool child_is_in_container(uint32_t, QQuickItem*) const { return false; }

  bool is_placeholder(uint32_t node_id, std::string_view) const {
    // Quick mounts placeholder `QQuickPaintedItem` as a direct child of `NvQtQuickItem` at the node's rect.
    const QRectF r = item->nodeRect(node_id);
    if (r.isEmpty()) return false;
    for (QQuickItem* child : item->childItems()) {
      if (child != nullptr && child->size() == r.size() && child->position() == r.topLeft()) return true;
    }
    return false;
  }
};
#endif

class RatingCardQtWidgetFactory final : public nc::Factory<QWidget*, QWidget*> {
 public:
  QWidget* create(QWidget*, std::span<const uint8_t> props, nc::Emit emit_fn) override {
    last_emit = std::move(emit_fn);
    auto* root = new QWidget();
    const auto decoded = nct::decode_rating_card_props(props);
    last_label = new QLabel(QString::fromStdString(nct::format_rating_card_summary(decoded)), root);
    last_container = new QWidget(root);
    last_view = root;
    return root;
  }

  void update(QWidget* view, std::span<const uint8_t> props) override {
    if (view == last_view && last_label != nullptr) {
      const auto decoded = nct::decode_rating_card_props(props);
      last_label->setText(QString::fromStdString(nct::format_rating_card_summary(decoded)));
    }
  }

  QWidget* child_container(QWidget* view) const noexcept override {
    return view == last_view ? last_container : nullptr;
  }

  nc::Emit last_emit;
  QWidget* last_view = nullptr;
  QLabel* last_label = nullptr;
  QWidget* last_container = nullptr;
};

void test_rating_card_dogfood_factory() {
  QtWidgetDriver driver;
  auto factory = std::make_shared<RatingCardQtWidgetFactory>();
  driver.registry().add(std::string(nct::kRatingCardComponent), factory);

  constexpr uint32_t kCard = 20u;
  constexpr uint32_t kChild = 21u;
  const auto p1 = nc::encode_props_words(nct::encode_rating_card_props(
      nct::RatingCardProps{"Release Readiness", 3, 5, true, "detailed", 0xFF0B9EF5u, 1.0}));
  const auto p2 = nc::encode_props_words(nct::encode_rating_card_props(
      nct::RatingCardProps{"Audio Engine Latency", 4, 5, false, "compact", 0xFF81B910u, 0.55}));

  nv::host::testing::ScriptedApp app;
  auto& w = app.w;
  w.create(1u);
  w.create(kCard);
  w.create(kChild);
  nct::size_box(w, 1u, 320.0f, 200.0f);
  nct::size_box(w, kCard, 280.0f, 120.0f);
  nct::size_box(w, kChild, 80.0f, 20.0f);
  w.define_resource(10u, nc::kPropsKind, p1);
  nct::set_component_row(w, kCard, nct::kRatingCardComponent, 10u);
  const uint32_t root_kids[] = {kCard};
  const uint32_t card_kids[] = {kChild};
  w.set_children(1u, root_kids);
  w.set_children(kCard, card_kids);

  NV_NC_CHECK(driver.attach(app));
  NV_NC_CHECK(factory->last_label != nullptr);
  NV_NC_CHECK(factory->last_label->text().toStdString() ==
              "Release Readiness [3/5] detailed interactive accent=ff0b9ef5 opacity=1.00");
  NV_NC_CHECK(driver.child_is_in_container(kChild, factory->last_container));

  w.define_resource(11u, nc::kPropsKind, p2);
  nct::set_component_row(w, kCard, nct::kRatingCardComponent, 11u);
  driver.flush();
  NV_NC_CHECK(factory->last_label->text().toStdString() ==
              "Audio Engine Latency [4/5] compact readonly accent=ff81b910 opacity=0.55");

  const size_t before = app.events.size();
  const auto ev_bytes = nct::encode_rate_event(5, 4, "qt_widgets");
  (void)factory->last_emit("onRate", ev_bytes);
  (void)factory->last_emit("onReset", {});
  NV_NC_CHECK(app.events.size() == before + 2u);
  NV_NC_CHECK(app.events[before].ev.node == kCard && app.events[before].custom_name() == "onRate");
  const auto decoded = nct::decode_rate_event(app.events[before].custom_data());
  NV_NC_CHECK(decoded.has_value() && decoded->rating == 5 && decoded->previous_rating == 4 &&
              decoded->source == "qt_widgets");
  NV_NC_CHECK(app.events[before + 1u].ev.node == kCard && app.events[before + 1u].custom_name() == "onReset" &&
              app.events[before + 1u].custom_data().empty());
}

#if defined(NV_QT_HAS_QUICK)
class RatingCardQtQuickFactory final : public nc::Factory<QQuickItem*, QQuickItem*> {
 public:
  QQuickItem* create(QQuickItem*, std::span<const uint8_t> props, nc::Emit emit_fn) override {
    last_emit = std::move(emit_fn);
    auto* item = new QQuickItem();
    const auto decoded = nct::decode_rating_card_props(props);
    last_summary = nct::format_rating_card_summary(decoded);
    item->setObjectName(QString::fromStdString(last_summary));
    last_view = item;
    return item;
  }

  void update(QQuickItem* view, std::span<const uint8_t> props) override {
    if (view == last_view && last_view != nullptr) {
      const auto decoded = nct::decode_rating_card_props(props);
      last_summary = nct::format_rating_card_summary(decoded);
      last_view->setObjectName(QString::fromStdString(last_summary));
    }
  }

  nc::Emit last_emit;
  QQuickItem* last_view = nullptr;
  std::string last_summary;
};

void test_rating_card_dogfood_quick_factory() {
  QtQuickDriver driver;
  auto factory = std::make_shared<RatingCardQtQuickFactory>();
  driver.registry().add(std::string(nct::kRatingCardComponent), factory);

  constexpr uint32_t kCard = 20u;
  const auto p1 = nc::encode_props_words(nct::encode_rating_card_props(
      nct::RatingCardProps{"Release Readiness", 3, 5, true, "detailed", 0xFF0B9EF5u, 1.0}));
  const auto p2 = nc::encode_props_words(nct::encode_rating_card_props(
      nct::RatingCardProps{"Audio Engine Latency", 4, 5, false, "compact", 0xFF81B910u, 0.55}));

  nv::host::testing::ScriptedApp app;
  auto& w = app.w;
  w.create(1u);
  w.create(kCard);
  nct::size_box(w, 1u, 320.0f, 200.0f);
  nct::size_box(w, kCard, 280.0f, 120.0f);
  w.define_resource(10u, nc::kPropsKind, p1);
  nct::set_component_row(w, kCard, nct::kRatingCardComponent, 10u);
  const uint32_t root_kids[] = {kCard};
  w.set_children(1u, root_kids);

  NV_NC_CHECK(driver.attach(app));
  NV_NC_CHECK(factory->last_view != nullptr);
  NV_NC_CHECK(factory->last_view->objectName().toStdString() ==
              "Release Readiness [3/5] detailed interactive accent=ff0b9ef5 opacity=1.00");

  w.define_resource(11u, nc::kPropsKind, p2);
  nct::set_component_row(w, kCard, nct::kRatingCardComponent, 11u);
  driver.flush();
  NV_NC_CHECK(factory->last_view->objectName().toStdString() ==
              "Audio Engine Latency [4/5] compact readonly accent=ff81b910 opacity=0.55");

  const size_t before = app.events.size();
  const auto ev_bytes = nct::encode_rate_event(5, 4, "qt_quick");
  (void)factory->last_emit("onRate", ev_bytes);
  (void)factory->last_emit("onReset", {});
  NV_NC_CHECK(app.events.size() == before + 2u);
  NV_NC_CHECK(app.events[before].ev.node == kCard && app.events[before].custom_name() == "onRate");
  const auto decoded = nct::decode_rate_event(app.events[before].custom_data());
  NV_NC_CHECK(decoded.has_value() && decoded->rating == 5 && decoded->previous_rating == 4 &&
              decoded->source == "qt_quick");
  NV_NC_CHECK(app.events[before + 1u].ev.node == kCard && app.events[before + 1u].custom_name() == "onReset" &&
              app.events[before + 1u].custom_data().empty());
}
#endif

}  // namespace

int main(int argc, char** argv) {
  qputenv("QT_QPA_PLATFORM", "offscreen");
  qputenv("QT_QUICK_BACKEND", "software");
  QApplication app(argc, argv);
  {
    QtWidgetDriver widgets;
    nct::run_host_suite(widgets, "qt_widgets");
  }
  spin_qt();
  test_rating_card_dogfood_factory();
  spin_qt();
#if defined(NV_QT_HAS_QUICK)
  {
    QtQuickDriver quick;
    nct::run_host_suite(quick, "qt_quick");
  }
  spin_qt();
  test_rating_card_dogfood_quick_factory();
  spin_qt();
#endif
  std::puts("qt_native_component_test: ok");
  return 0;
}
