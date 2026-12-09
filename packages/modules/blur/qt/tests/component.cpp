// Qt 6 `nv_blur_qt` unit tests (Qt Widgets `QGraphicsBlurEffect` + clipped tint + child container,
// and Qt Quick `QQuickPaintedItem` clipped frosted blur).
#include <nv/blur/qt/component.hpp>
#include "../../cxx/tests/scene_helper.hpp"

#include <QApplication>
#include <QGraphicsBlurEffect>
#include <QGraphicsOpacityEffect>
#include <QImage>
#include <QPainter>
#include <QWidget>
#if defined(NV_QT_HAS_QUICK)
#include <QQuickPaintedItem>
#endif

#include <array>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>

namespace {

int g_failures = 0;

void check_impl(bool cond, const char* expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL qt/tests/component.cpp:%d: %s\n", line, expr);
    ++g_failures;
  }
}

#define CHECK(expr) check_impl(static_cast<bool>(expr), #expr, __LINE__)

bool approx(double a, double b, double eps = 1e-3) { return std::fabs(a - b) <= eps; }

QGraphicsBlurEffect* find_blur_effect(QWidget* root) {
  if (root == nullptr) return nullptr;
  for (QWidget* child : root->findChildren<QWidget*>()) {
    if (auto* fx = qobject_cast<QGraphicsBlurEffect*>(child->graphicsEffect())) {
      return fx;
    }
  }
  return nullptr;
}

void test_qt_widgets_blur_component() {
  auto bundle = nv::blur_qt::make_blur_component();
  CHECK(bundle.widget != nullptr);
  if (!bundle.widget) return;
  CHECK(bundle.widget->table_key() == NV_TABLE_BLUR_SURFACE_KEY);
  CHECK(bundle.widget->watches_visual());

  nv::blur_test::BlurSceneFixture fx;
  const uint32_t tint = nv::blur_cxx::pack_rgba(40u, 90u, 200u, 140u).packed;
  const uint32_t nid = fx.add_blur_node({
      .material_raw = NV_BLUR_MATERIAL_REGULAR,
      .intensity = 1.0f,
      .tint_rgba = tint,
      .border_radius = 12.0f,
      .corner_curve = NV_CORNER_CURVE_CONTINUOUS,
  });

  nv::qt::QtWidgetSyncContext ctx{};
  QWidget* handle = nullptr;
  {
    const auto reader = fx.open_scene(1u);
    nv::host::SceneTables tables;
    tables.bind(reader);
    const auto tbl = reader.find_table(nv::host::Key64{NV_TABLE_BLUR_SURFACE_KEY});
    CHECK(tbl.has_value());
    if (!tbl) return;

    std::array<nv::host::MountItem<QWidget*>, 1> mount_items = {{{nid, nv::host::node_index(nid), 0u, &handle}}};
    bundle.widget->mount_batch(ctx, reader, tables, mount_items, {});
    CHECK(handle != nullptr);
    if (handle == nullptr) return;

    QWidget* child_box = bundle.widget->child_container(handle);
    CHECK(child_box != nullptr && child_box != handle);

    const std::array<nv::host::SyncItem<QWidget*>, 1> sync_items = {{{nid, nv::host::node_index(nid), 0u, &handle}}};
    bundle.widget->sync_batch(ctx, reader, tables, *tbl, sync_items, {});

    QGraphicsBlurEffect* blur_fx = find_blur_effect(handle);
    CHECK(blur_fx != nullptr);
    if (blur_fx != nullptr) {
      CHECK(blur_fx->isEnabled());
      CHECK(approx(blur_fx->blurRadius(), 16.0));
    }
    CHECK(approx(handle->property("nvBlurRadius").toDouble(), 16.0));
    CHECK(handle->property("nvBlurHasTint").toBool());

    // Render to offscreen QImage and verify interior tint pixels vs clipped continuous corner.
    handle->resize(64, 64);
    QImage rendered(64, 64, QImage::Format_RGBA8888_Premultiplied);
    rendered.fill(Qt::transparent);
    handle->render(&rendered);
    const int full_alpha = rendered.pixelColor(32, 32).alpha();
    CHECK(full_alpha > 80);
    CHECK(rendered.pixelColor(0, 0).alpha() == 0);
    CHECK(qobject_cast<QGraphicsOpacityEffect*>(handle->graphicsEffect()) == nullptr);
  }

  // Update to Thick @ 0.5 -> 12px blur with opacity 0.5 applied consistently via widget opacity.
  fx.set_blur_node(nid, {
      .material_raw = NV_BLUR_MATERIAL_THICK,
      .intensity = 0.5f,
      .tint_rgba = tint,
      .border_radius = 12.0f,
      .corner_curve = NV_CORNER_CURVE_CIRCULAR,
      .opacity = 0.5f,
  });
  {
    const auto reader = fx.open_scene(2u);
    nv::host::SceneTables tables;
    tables.bind(reader);
    const auto tbl = reader.find_table(nv::host::Key64{NV_TABLE_BLUR_SURFACE_KEY});
    const std::array<nv::host::SyncItem<QWidget*>, 1> sync_items = {{{nid, nv::host::node_index(nid), 0u, &handle}}};
    bundle.widget->sync_batch(ctx, reader, tables, *tbl, sync_items, {});
    QGraphicsBlurEffect* blur_fx = find_blur_effect(handle);
    CHECK(blur_fx != nullptr && blur_fx->isEnabled() && approx(blur_fx->blurRadius(), 12.0));
    auto* opacity_fx = qobject_cast<QGraphicsOpacityEffect*>(handle->graphicsEffect());
    CHECK(opacity_fx != nullptr && approx(opacity_fx->opacity(), 0.5));
  }

  // Opacity 0 disables blur effect and emits zero pixels.
  fx.set_blur_node(nid, {
      .material_raw = NV_BLUR_MATERIAL_THICK,
      .intensity = 1.0f,
      .tint_rgba = tint,
      .border_radius = 12.0f,
      .opacity = 0.0f,
  });
  {
    const auto reader = fx.open_scene(3u);
    nv::host::SceneTables tables;
    tables.bind(reader);
    const auto tbl = reader.find_table(nv::host::Key64{NV_TABLE_BLUR_SURFACE_KEY});
    const std::array<nv::host::SyncItem<QWidget*>, 1> sync_items = {{{nid, nv::host::node_index(nid), 0u, &handle}}};
    bundle.widget->sync_batch(ctx, reader, tables, *tbl, sync_items, {});
    QGraphicsBlurEffect* blur_fx = find_blur_effect(handle);
    CHECK(blur_fx != nullptr && !blur_fx->isEnabled());
    QImage zero_img(64, 64, QImage::Format_RGBA8888_Premultiplied);
    zero_img.fill(Qt::transparent);
    handle->render(&zero_img);
    CHECK(zero_img.pixelColor(32, 32).alpha() == 0);
  }

  // Intensity 0 + opacity 1 disables QGraphicsBlurEffect and clears QGraphicsOpacityEffect cleanly.
  fx.set_blur_node(nid, {
      .material_raw = NV_BLUR_MATERIAL_REGULAR,
      .intensity = 0.0f,
      .tint_rgba = tint,
      .border_radius = 0.0f,
      .opacity = 1.0f,
  });
  {
    const auto reader = fx.open_scene(4u);
    nv::host::SceneTables tables;
    tables.bind(reader);
    const auto tbl = reader.find_table(nv::host::Key64{NV_TABLE_BLUR_SURFACE_KEY});
    const std::array<nv::host::SyncItem<QWidget*>, 1> sync_items = {{{nid, nv::host::node_index(nid), 0u, &handle}}};
    bundle.widget->sync_batch(ctx, reader, tables, *tbl, sync_items, {});
    QGraphicsBlurEffect* blur_fx = find_blur_effect(handle);
    CHECK(blur_fx != nullptr && !blur_fx->isEnabled() && approx(blur_fx->blurRadius(), 0.0));
    CHECK(qobject_cast<QGraphicsOpacityEffect*>(handle->graphicsEffect()) == nullptr);
  }

  std::array<nv::host::UnmountItem<QWidget*>, 1> unmount_items = {{{nid, nv::host::node_index(nid), 0u, handle}}};
  bundle.widget->unmount_batch(ctx, unmount_items);
  delete handle;
  bundle.widget->clear();
}

#if defined(NV_QT_HAS_QUICK)
void test_qt_quick_blur_component() {
  auto quick = nv::blur_qt::make_quick_blur_component();
  CHECK(quick != nullptr);
  if (!quick) return;
  CHECK(quick->table_key() == NV_TABLE_BLUR_SURFACE_KEY);
  CHECK(quick->watches_visual());

  nv::blur_test::BlurSceneFixture fx;
  const uint32_t tint = nv::blur_cxx::pack_rgba(20u, 140u, 220u, 160u).packed;
  const uint32_t nid = fx.add_blur_node({
      .material_raw = NV_BLUR_MATERIAL_CHROME,
      .intensity = 1.0f,
      .tint_rgba = tint,
      .border_radius = 14.0f,
      .corner_curve = NV_CORNER_CURVE_CONTINUOUS,
  });

  const auto reader = fx.open_scene(1u);
  nv::host::SceneTables tables;
  tables.bind(reader);
  const auto tbl = reader.find_table(nv::host::Key64{NV_TABLE_BLUR_SURFACE_KEY});
  CHECK(tbl.has_value());
  if (!tbl) return;

  nv::qt::QtQuickSyncContext ctx{};
  QQuickItem* handle = nullptr;
  std::array<nv::host::MountItem<QQuickItem*>, 1> mount_items = {{{nid, nv::host::node_index(nid), 0u, &handle}}};
  quick->mount_batch(ctx, reader, tables, mount_items, {});
  CHECK(handle != nullptr);
  if (handle == nullptr) return;

  const std::array<nv::host::SyncItem<QQuickItem*>, 1> sync_items = {{{nid, nv::host::node_index(nid), 0u, &handle}}};
  quick->sync_batch(ctx, reader, tables, *tbl, sync_items, {});
  CHECK(approx(handle->property("nvBlurRadius").toDouble(), 20.0));
  CHECK(handle->property("nvBlurHasTint").toBool());

  auto* painted = dynamic_cast<QQuickPaintedItem*>(handle);
  CHECK(painted != nullptr);
  if (painted != nullptr) {
    painted->setSize(QSizeF(64.0, 64.0));
    QImage out(64, 64, QImage::Format_RGBA8888_Premultiplied);
    out.fill(Qt::transparent);
    {
      QPainter p(&out);
      painted->paint(&p);
    }
    CHECK(out.pixelColor(32, 32).alpha() > 100);
    CHECK(out.pixelColor(0, 0).alpha() == 0);
    CHECK(approx(handle->opacity(), 1.0));

    // Sync opacity = 0.5 -> applied on QQuickItem without double-scaling paint().
    fx.set_blur_node(nid, {
        .material_raw = NV_BLUR_MATERIAL_CHROME,
        .intensity = 1.0f,
        .tint_rgba = tint,
        .border_radius = 14.0f,
        .corner_curve = NV_CORNER_CURVE_CONTINUOUS,
        .opacity = 0.5f,
    });
    const auto reader2 = fx.open_scene(2u);
    nv::host::SceneTables tables2;
    tables2.bind(reader2);
    const auto tbl2 = reader2.find_table(nv::host::Key64{NV_TABLE_BLUR_SURFACE_KEY});
    CHECK(tbl2.has_value());
    if (tbl2) {
      quick->sync_batch(ctx, reader2, tables2, *tbl2, sync_items, {});
      CHECK(approx(handle->opacity(), 0.5));
    }

    // Sync opacity = 0 -> skips paint cleanly.
    fx.set_blur_node(nid, {
        .material_raw = NV_BLUR_MATERIAL_CHROME,
        .intensity = 1.0f,
        .tint_rgba = tint,
        .border_radius = 14.0f,
        .opacity = 0.0f,
    });
    const auto reader3 = fx.open_scene(3u);
    nv::host::SceneTables tables3;
    tables3.bind(reader3);
    const auto tbl3 = reader3.find_table(nv::host::Key64{NV_TABLE_BLUR_SURFACE_KEY});
    CHECK(tbl3.has_value());
    if (tbl3) {
      quick->sync_batch(ctx, reader3, tables3, *tbl3, sync_items, {});
      CHECK(approx(handle->opacity(), 0.0));
      QImage zero_out(64, 64, QImage::Format_RGBA8888_Premultiplied);
      zero_out.fill(Qt::transparent);
      {
        QPainter p(&zero_out);
        painted->paint(&p);
      }
      CHECK(zero_out.pixelColor(32, 32).alpha() == 0);
    }
  }

  std::array<nv::host::UnmountItem<QQuickItem*>, 1> unmount_items = {{{nid, nv::host::node_index(nid), 0u, handle}}};
  quick->unmount_batch(ctx, unmount_items);
  delete handle;
  quick->clear();
}
#endif

}  // namespace

int main(int argc, char** argv) {
  QApplication app(argc, argv);
  test_qt_widgets_blur_component();
#if defined(NV_QT_HAS_QUICK)
  test_qt_quick_blur_component();
#endif
  if (g_failures != 0) {
    std::fprintf(stderr, "nv_blur_qt_test FAILED (%d failures)\n", g_failures);
    return EXIT_FAILURE;
  }
  std::printf("nv_blur_qt_test PASSED\n");
  return EXIT_SUCCESS;
}
