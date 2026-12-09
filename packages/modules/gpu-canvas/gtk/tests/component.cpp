// Live GTK4 component tests for `GtkGpuSurfaceComponent` (`nv.gpu_surface`).
#include <nv/gpu_canvas/frame_store.hpp>
#include <nv/gpu_canvas/gtk/component.hpp>
#include <nv/gpu_canvas/host.hpp>
#include <nv/gpu_canvas/nv_gpu_canvas_tables.generated.h>

#include "../../cxx/tests/test_iosurface_helper.hpp"

#include <nv/gtk/host.hpp>
#include <nv/host/nv02_writer.hpp>

#include <array>
#include <cstdint>
#include <cstdio>
#include <vector>

namespace {

int g_failures = 0;

#define CHECK(cond)                                                              \
  do {                                                                           \
    if (!(cond)) {                                                               \
      std::fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond);       \
      ++g_failures;                                                              \
    }                                                                            \
  } while (false)

using nv::gpu_canvas::FrameStore;
using nv::gpu_canvas::GpuSurfaceDirectHost;
using nv::host::length_points;
using nv::host::Nv02Writer;
using nv::hybrid::CpuFrameDescriptor;
using nv::hybrid::GpuSurfacePixelFormat;

void drain_glib() {
  GMainContext* ctx = g_main_context_default();
  for (int i = 0; i < 20 && g_main_context_pending(ctx); ++i) {
    (void)g_main_context_iteration(ctx, FALSE);
  }
}

}  // namespace

int main() {
  if (!gtk_init_check()) {
    std::printf("gtk_gpu_surface_test: SKIP (no display)\n");
    return 0;
  }

  GpuSurfaceDirectHost direct_host;
  FrameStore* store = direct_host.frame_store();

  nv::gtk::NvGtkHost host;
  CHECK(host.register_component(nv::gpu_canvas::gtk::make_gpu_surface_component(store)));
  CHECK(store->supported_backings() == nv::gpu_canvas::gtk::gtk_supported_backings());

  // Publish 4x2 CpuRgba frame (top-left red, top-right green).
  std::vector<uint8_t> rgba(4u * 2u * 4u, 0u);
  for (uint32_t y = 0u; y < 2u; ++y) {
    for (uint32_t x = 0u; x < 4u; ++x) {
      const size_t i = (y * 4u + x) * 4u;
      rgba[i + 0u] = (x < 2u) ? 240u : 20u;
      rgba[i + 1u] = (x < 2u) ? 20u : 230u;
      rgba[i + 2u] = 15u;
      rgba[i + 3u] = 255u;
    }
  }
  CpuFrameDescriptor cdesc{};
  cdesc.surfaceId = 7u;
  cdesc.width = 4u;
  cdesc.height = 2u;
  cdesc.strideBytes = 16u;
  cdesc.pixelFormat = GpuSurfacePixelFormat::Rgba8;
  cdesc.frameSeq = 1u;
  direct_host.publishCpuFrame(NvSurfaceToken{1u, 1u}, cdesc, rgba);

  Nv02Writer w;
  uint64_t frame_id = 0u;
  w.create(1u);
  CHECK(w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(64.0f)));
  CHECK(w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(64.0f)));
  w.create(2u);
  CHECK(w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(64.0f)));
  CHECK(w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(64.0f)));
  CHECK(w.set(2u, NV_TABLE_GPU_SURFACE_DESC, NV_TABLE_GPU_SURFACE_SURFACE_ID, 7u));
  CHECK(w.set(2u, NV_TABLE_GPU_SURFACE_DESC, NV_TABLE_GPU_SURFACE_FRAME_REV, 1u));
  const std::array<uint32_t, 1> kids = {2u};
  w.set_children(1u, kids);
  CHECK(host.submit_frame(w.finish(++frame_id)));

  GtkWidget* widget = host.widget_for_node_id(2u);
  CHECK(widget != nullptr && GTK_IS_PICTURE(widget));
  if (widget != nullptr && GTK_IS_PICTURE(widget)) {
#if GTK_CHECK_VERSION(4, 8, 0)
    CHECK(gtk_picture_get_content_fit(GTK_PICTURE(widget)) == GTK_CONTENT_FIT_CONTAIN);
#endif
    GdkPaintable* paintable = gtk_picture_get_paintable(GTK_PICTURE(widget));
    CHECK(paintable != nullptr && GDK_IS_TEXTURE(paintable));
    if (paintable != nullptr && GDK_IS_TEXTURE(paintable)) {
      GdkTexture* tex = GDK_TEXTURE(paintable);
      CHECK(gdk_texture_get_width(tex) == 4);
      CHECK(gdk_texture_get_height(tex) == 2);
      std::vector<uint8_t> dl(4u * 2u * 4u, 0u);
      // gdk_texture_download writes BGRA premultiplied on little-endian.
      gdk_texture_download(tex, dl.data(), 16u);
      CHECK(dl[0] == 15u && dl[1] == 20u && dl[2] == 240u && dl[3] == 255u);
      CHECK(dl[8] == 15u && dl[9] == 230u && dl[10] == 20u && dl[11] == 255u);
    }

    // Remove surface -> observer idle callback clears the picture's paintable.
    direct_host.removeSurface(NvSurfaceToken{1u, 1u}, 7u);
    drain_glib();
    CHECK(gtk_picture_get_paintable(GTK_PICTURE(widget)) == nullptr);

    // Optional live IOSurface test when running on Apple (zero OS #ifdefs in gtk/).
    std::vector<uint8_t> bgra(4u * 2u * 4u, 0u);
    for (size_t i = 0u; i < 8u; ++i) {
      bgra[i * 4u + 0u] = 210u;  // B
      bgra[i * 4u + 1u] = 40u;   // G
      bgra[i * 4u + 2u] = 30u;   // R
      bgra[i * 4u + 3u] = 255u;  // A
    }
    if (nv::gpu_canvas::testing::publish_test_iosurface_bgra_if_supported(
            *store, NvSurfaceToken{2u, 1u}, 7u, 4u, 2u, 2u, bgra)) {
      drain_glib();
      GdkPaintable* gpu_p = gtk_picture_get_paintable(GTK_PICTURE(widget));
      CHECK(gpu_p != nullptr && GDK_IS_TEXTURE(gpu_p));
      if (gpu_p != nullptr && GDK_IS_TEXTURE(gpu_p)) {
        std::vector<uint8_t> dl(4u * 2u * 4u, 0u);
        gdk_texture_download(GDK_TEXTURE(gpu_p), dl.data(), 16u);
        CHECK(dl[0] == 210u && dl[1] == 40u && dl[2] == 30u && dl[3] == 255u);
      }
      direct_host.onSurfaceTeardown(NvSurfaceToken{2u, 1u});
      drain_glib();
      CHECK(gtk_picture_get_paintable(GTK_PICTURE(widget)) == nullptr);
    }
  }

  if (g_failures > 0) {
    std::fprintf(stderr, "gtk_gpu_surface_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("gtk_gpu_surface_test: OK\n");
  return 0;
}
