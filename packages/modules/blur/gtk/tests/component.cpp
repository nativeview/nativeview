// GTK4 `GtkBlurComponent` & GSK `gtk_snapshot_push_blur` render-node unit tests.
#include <nv/blur/gtk/component.hpp>
#include "../../cxx/tests/scene_helper.hpp"

#include <array>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>

namespace {

int g_failures = 0;

void check_impl(bool cond, const char* expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL gtk/tests/component.cpp:%d: %s\n", line, expr);
    ++g_failures;
  }
}

#define CHECK(expr) check_impl(static_cast<bool>(expr), #expr, __LINE__)

struct NodeScan {
  bool found_blur = false;
  float blur_radius = 0.0f;
  bool found_rounded_clip = false;
  bool found_clip = false;
  bool found_mask = false;
  int color_nodes = 0;
  float last_color_alpha = 0.0f;
};

void scan_render_node(GskRenderNode* node, NodeScan& out) {
  if (node == nullptr) return;
  switch (gsk_render_node_get_node_type(node)) {
    case GSK_BLUR_NODE:
      out.found_blur = true;
      out.blur_radius = gsk_blur_node_get_radius(node);
      scan_render_node(gsk_blur_node_get_child(node), out);
      break;
    case GSK_ROUNDED_CLIP_NODE:
      out.found_rounded_clip = true;
      scan_render_node(gsk_rounded_clip_node_get_child(node), out);
      break;
    case GSK_CLIP_NODE:
      out.found_clip = true;
      scan_render_node(gsk_clip_node_get_child(node), out);
      break;
#if GTK_CHECK_VERSION(4, 14, 0)
    case GSK_MASK_NODE:
      out.found_mask = true;
      scan_render_node(gsk_mask_node_get_source(node), out);
      break;
#endif
    case GSK_CONTAINER_NODE: {
      const guint n = gsk_container_node_get_n_children(node);
      for (guint i = 0; i < n; ++i) {
        scan_render_node(gsk_container_node_get_child(node, i), out);
      }
      break;
    }
    case GSK_COLOR_NODE:
      ++out.color_nodes;
      if (const GdkRGBA* c = gsk_color_node_get_color(node)) {
        out.last_color_alpha = c->alpha;
      }
      break;
    default:
      break;
  }
}

void test_gsk_snapshot_blur_and_clips() {
  using namespace nv::blur_cxx;

  // 1) Circular rounded clip + Thick @ 0.5 (12px blur) + explicit tint.
  {
    BlurSurfaceState st;
    st.row.material = BlurMaterial::Thick;
    st.row.intensity = 0.5f;
    st.row.tint = pack_rgba(30u, 80u, 160u, 128u);
    st.border_radius = 12.0f;
    st.corner_curve = NV_CORNER_CURVE_CIRCULAR;

    GtkSnapshot* snap = gtk_snapshot_new();
    nv::blur_gtk::snapshot_blur_surface(snap, st, 120.0f, 80.0f);
    GskRenderNode* root = gtk_snapshot_free_to_node(snap);
    CHECK(root != nullptr);
    NodeScan scan;
    scan_render_node(root, scan);
    CHECK(scan.found_rounded_clip);
    CHECK(scan.found_blur);
    CHECK(std::fabs(scan.blur_radius - 12.0f) <= 1e-3f);
    CHECK(scan.color_nodes >= 2);  // frosted blur plate + explicit tint
    if (root != nullptr) gsk_render_node_unref(root);
  }

  // 2) Continuous squircle corners emit mask node (GTK 4.14+) or rounded clip + Regular 16px blur.
  {
    BlurSurfaceState st;
    st.row.material = BlurMaterial::Regular;
    st.row.intensity = 1.0f;
    st.border_radius = 16.0f;
    st.corner_curve = NV_CORNER_CURVE_CONTINUOUS;

    GtkSnapshot* snap = gtk_snapshot_new();
    nv::blur_gtk::snapshot_blur_surface(snap, st, 100.0f, 100.0f);
    GskRenderNode* root = gtk_snapshot_free_to_node(snap);
    CHECK(root != nullptr);
    NodeScan scan;
    scan_render_node(root, scan);
#if GTK_CHECK_VERSION(4, 14, 0)
    CHECK(scan.found_mask);
#else
    CHECK(scan.found_rounded_clip);
#endif
    CHECK(scan.found_blur);
    CHECK(std::fabs(scan.blur_radius - 16.0f) <= 1e-3f);
    if (root != nullptr) gsk_render_node_unref(root);
  }

  // 3) Zero intensity + tint fallback: zero GSK_BLUR_NODE, keeps tint color node.
  {
    BlurSurfaceState st;
    st.row.material = BlurMaterial::Regular;
    st.row.intensity = 0.0f;
    st.row.tint = pack_rgba(255u, 255u, 255u, 96u);
    st.border_radius = 0.0f;

    GtkSnapshot* snap = gtk_snapshot_new();
    nv::blur_gtk::snapshot_blur_surface(snap, st, 64.0f, 64.0f);
    GskRenderNode* root = gtk_snapshot_free_to_node(snap);
    CHECK(root != nullptr);
    NodeScan scan;
    scan_render_node(root, scan);
    if (root != nullptr) {
      graphene_rect_t out_bounds{};
      gsk_render_node_get_bounds(root, &out_bounds);
      CHECK(std::fabs(out_bounds.size.width - 64.0f) <= 1e-3f);
      CHECK(std::fabs(out_bounds.size.height - 64.0f) <= 1e-3f);
    }
    CHECK(!scan.found_blur);
    CHECK(scan.color_nodes == 1);
    if (root != nullptr) gsk_render_node_unref(root);
  }

  // 4) Opacity < 1.0 does NOT double-scale GskColorNode alpha (GtkWidget applies opacity once).
  {
    BlurSurfaceState st;
    st.row.material = BlurMaterial::Regular;
    st.row.intensity = 0.0f;
    st.row.tint = pack_rgba(10u, 20u, 30u, 200u);
    st.opacity = 0.5f;

    GtkSnapshot* snap = gtk_snapshot_new();
    nv::blur_gtk::snapshot_blur_surface(snap, st, 64.0f, 64.0f);
    GskRenderNode* root = gtk_snapshot_free_to_node(snap);
    CHECK(root != nullptr);
    NodeScan scan;
    scan_render_node(root, scan);
    CHECK(scan.color_nodes == 1);
    CHECK(std::fabs(scan.last_color_alpha - (200.0f / 255.0f)) <= 1e-2f);
    if (root != nullptr) gsk_render_node_unref(root);
  }

  // 5) Hidden or zero-effect surface emits nothing.
  {
    BlurSurfaceState st;
    st.row.material = BlurMaterial::Regular;
    st.row.intensity = 1.0f;
    st.visible = false;

    GtkSnapshot* snap = gtk_snapshot_new();
    nv::blur_gtk::snapshot_blur_surface(snap, st, 64.0f, 64.0f);
    GskRenderNode* root = gtk_snapshot_free_to_node(snap);
    CHECK(root == nullptr);
  }
}

void test_component_lifecycle() {
  auto comp = nv::blur_gtk::make_blur_component();
  CHECK(comp != nullptr);
  CHECK(comp->table_key() == NV_TABLE_BLUR_SURFACE_KEY);
  CHECK(comp->watches_visual());

  // Widget mount/sync/unmount requires GTK initialization (works with display or headless backend).
  if (!gtk_init_check()) return;

  nv::blur_test::BlurSceneFixture fx;
  const uint32_t nid = fx.add_blur_node({
      .material_raw = NV_BLUR_MATERIAL_ULTRA_THIN,
      .intensity = 1.0f,
      .tint_rgba = nv::blur_cxx::pack_rgba(20u, 30u, 40u, 110u).packed,
      .border_radius = 10.0f,
      .corner_curve = NV_CORNER_CURVE_CIRCULAR,
  });

  const auto reader = fx.open_scene();
  nv::host::SceneTables tables;
  tables.bind(reader);
  const auto tbl = reader.find_table(nv::host::Key64{NV_TABLE_BLUR_SURFACE_KEY});
  CHECK(tbl.has_value());
  if (!tbl) return;

  nv::gtk::GtkNativeSyncContext ctx{};
  GtkWidget* handle = nullptr;
  std::array<nv::host::MountItem<GtkWidget*>, 1> mount_items = {{{nid, nv::host::node_index(nid), 0u, &handle}}};
  comp->mount_batch(ctx, reader, tables, mount_items, {});
  CHECK(handle != nullptr);
  if (handle == nullptr) return;
  g_object_ref_sink(handle);

  GtkWidget* child_box = comp->child_container(handle);
  CHECK(child_box != nullptr && child_box != handle);

  const std::array<nv::host::SyncItem<GtkWidget*>, 1> sync_items = {{{nid, nv::host::node_index(nid), 0u, &handle}}};
  comp->sync_batch(ctx, reader, tables, *tbl, sync_items, {});

  // Remounting the same node_id must remove the weak pointer from `handle` before replacing the
  // entry so finalizing `handle` never writes through a freed `Entry::widget` slot.
  GtkWidget* handle2 = nullptr;
  std::array<nv::host::MountItem<GtkWidget*>, 1> remount_items = {{{nid, nv::host::node_index(nid), 0u, &handle2}}};
  comp->mount_batch(ctx, reader, tables, remount_items, {});
  CHECK(handle2 != nullptr && handle2 != handle);
  if (handle2 != nullptr) g_object_ref_sink(handle2);
  g_object_unref(handle);  // Finalizes old widget while `comp` is still live.
  handle = nullptr;

  fx.set_blur_node(nid, {
      .material_raw = NV_BLUR_MATERIAL_REGULAR,
      .intensity = 1.0f,
      .tint_rgba = nv::blur_cxx::pack_rgba(20u, 30u, 40u, 110u).packed,
      .border_radius = 10.0f,
      .corner_curve = NV_CORNER_CURVE_CIRCULAR,
      .opacity = 0.5f,
  });
  const auto reader2 = fx.open_scene(2u);
  nv::host::SceneTables tables2;
  tables2.bind(reader2);
  const auto tbl2 = reader2.find_table(nv::host::Key64{NV_TABLE_BLUR_SURFACE_KEY});
  CHECK(tbl2.has_value());
  if (tbl2 && handle2 != nullptr) {
    const std::array<nv::host::SyncItem<GtkWidget*>, 1> sync2 = {{{nid, nv::host::node_index(nid), 0u, &handle2}}};
    comp->sync_batch(ctx, reader2, tables2, *tbl2, sync2, {});
    // GTK4 quantizes widget opacity to 8-bit (128/255 ≈ 0.50196).
    CHECK(std::fabs(gtk_widget_get_opacity(handle2) - 0.5) <= 0.01);
  }

  std::array<nv::host::UnmountItem<GtkWidget*>, 1> unmount_items = {{{nid, nv::host::node_index(nid), 0u, handle2}}};
  comp->unmount_batch(ctx, unmount_items);
  if (handle2 != nullptr) g_object_unref(handle2);
  comp->clear();
}

}  // namespace

int main() {
  test_gsk_snapshot_blur_and_clips();
  test_component_lifecycle();
  if (g_failures != 0) {
    std::fprintf(stderr, "nv_blur_gtk_test FAILED (%d failures)\n", g_failures);
    return EXIT_FAILURE;
  }
  std::printf("nv_blur_gtk_test PASSED\n");
  return EXIT_SUCCESS;
}
