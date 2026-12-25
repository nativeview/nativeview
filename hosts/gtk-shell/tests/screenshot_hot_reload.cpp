// GTK4 headless `--screenshot` PNG capture + loopback `--ws` 2-tier hot-reload test.
#include "helpers.hpp"

#include <nv/gtk/offscreen_capture.hpp>
#include <nv/gtk/window_manager.hpp>
#include <nv/host/demo_counter_app.hpp>
#include <nv/host/shell_session.hpp>
#include <nv/host/testing/loopback_ws_server.hpp>
#include <nv/host/testing/scratch_dir.hpp>

#include <cairo.h>

#include <atomic>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <filesystem>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <thread>
#include <variant>

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
using nv::host::ClientHelloMsg;
using nv::host::HotPatchMsg;
using nv::host::ReloadAckMsg;
using nv::host::demo::CounterApp;
using nv::host::testing::LoopbackWsServer;

void test_offscreen_png_capture_2x() {
  ScriptedApp app;
  app.w.create(1u);
  app.w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, nv::host::rgba(255, 255, 255));
  app.w.create(2u);
  app.w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(100.0f));
  app.w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(60.0f));
  app.w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, nv::host::rgba(255, 0, 0));
  const uint32_t kids[] = {2u};
  app.w.set_children(1u, kids);

  NvGtkHost host({1u, 200.0f, 120.0f, 2.0f});
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(gtk_widget_get_root(host.host_widget()) == nullptr);  // zero visible mapped window

  ScratchDir dir("nv-gtk-offscreen-cap");
  const std::string png_path = dir.file("out.png");
  std::string err;
  NV_CHECK(capture_host_to_png(host, 200, 120, 2.0f, png_path, &err));
  int req_w = 0, req_h = 0;
  gtk_widget_get_size_request(host.host_widget(), &req_w, &req_h);
  NV_CHECK(req_w == -1 && req_h == -1);

  uint32_t ihdr_w = 0u, ihdr_h = 0u;
  NV_CHECK(nv::host::testing::read_png_ihdr(png_path, ihdr_w, ihdr_h));
  NV_CHECK(ihdr_w == 400u && ihdr_h == 240u);

  cairo_surface_t* loaded = cairo_image_surface_create_from_png(png_path.c_str());
  NV_CHECK(loaded != nullptr && cairo_surface_status(loaded) == CAIRO_STATUS_SUCCESS);
  NV_CHECK(cairo_image_surface_get_width(loaded) == 400 && cairo_image_surface_get_height(loaded) == 240);
  const unsigned char* data = cairo_image_surface_get_data(loaded);
  const int stride = cairo_image_surface_get_stride(loaded);
  const uint32_t px_red = *reinterpret_cast<const uint32_t*>(data + 60 * stride + 100 * 4);
  const uint8_t r = static_cast<uint8_t>((px_red >> 16u) & 0xFFu);
  const uint8_t g = static_cast<uint8_t>((px_red >> 8u) & 0xFFu);
  const uint8_t b = static_cast<uint8_t>(px_red & 0xFFu);
  NV_CHECK(r > 240u && g < 15u && b < 15u);
  cairo_surface_destroy(loaded);
}

void test_loopback_ws_hot_reload() {
  LoopbackWsServer server;
  NV_CHECK(server.valid());

  ScratchDir dir("nv-gtk-ws-reload");
  const std::string app_path =
      dir.file("app" + std::filesystem::path(NV_TEST_COUNTER_MODULE).extension().string());
  std::filesystem::copy_file(NV_TEST_COUNTER_MODULE, app_path, std::filesystem::copy_options::overwrite_existing);

  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  std::optional<nv::host::AppModule> shared_mod = nv::host::AppModule::load(api, app_path);
  NV_CHECK(shared_mod.has_value() && shared_mod->valid());

  NvGtkWindowManager wm;
  NvGtkHost* host = wm.open_headless_controller(1u);
  NV_CHECK(host != nullptr);
  NV_CHECK(host->attach_shared_module(shared_mod->handle(), "main"));
  NV_CHECK(host->simulate_press(CounterApp::kIncrement));
  NV_CHECK(label_text(host->widget_for_node_id(CounterApp::kCount)) == "Count: 1");

  std::atomic<bool> server_ok{false};
  std::thread srv([&]() {
    if (!server.accept_and_handshake()) return;
    LoopbackWsServer::ClientFrame hello_f;
    if (!server.recv_frame(hello_f) || hello_f.opcode != 0x2u) return;
    HotPatchMsg hello_msg;
    if (!nv::host::decode_hot_patch(hello_f.payload, hello_msg)) return;
    const auto* hello = std::get_if<ClientHelloMsg>(&hello_msg);
    if (hello == nullptr || hello->client_kind != "gtk") return;

    const auto edits = nv::host::encode_source_edits(1u, {});
    if (!edits || !server.send_binary(*edits)) return;
    LoopbackWsServer::ClientFrame ack1_f;
    if (!server.recv_frame(ack1_f) || ack1_f.opcode != 0x2u) return;
    HotPatchMsg ack1_msg;
    if (!nv::host::decode_hot_patch(ack1_f.payload, ack1_msg)) return;
    const auto* ack1 = std::get_if<ReloadAckMsg>(&ack1_msg);
    // An app that does not apply them has to be built.
    if (ack1 == nullptr || ack1->generation != 1u || ack1->ok != ack1->applied) return;

    std::filesystem::copy_file(NV_TEST_COUNTER_DOUBLE_MODULE, app_path,
                               std::filesystem::copy_options::overwrite_existing);
    if (!server.send_binary(nv::host::encode_dylib_reload(2u, 1u, app_path, 35u, {}))) return;
    LoopbackWsServer::ClientFrame ack2_f;
    if (!server.recv_frame(ack2_f) || ack2_f.opcode != 0x2u) return;
    HotPatchMsg ack2_msg;
    if (!nv::host::decode_hot_patch(ack2_f.payload, ack2_msg)) return;
    const auto* ack2 = std::get_if<ReloadAckMsg>(&ack2_msg);
    if (ack2 == nullptr || ack2->generation != 2u || !ack2->ok || !ack2->applied) return;

    if (!server.send_binary(nv::host::encode_dylib_reload(3u, 2u, NV_TEST_NO_ENTRY_MODULE, 5u, {}))) return;
    LoopbackWsServer::ClientFrame ack3_f;
    if (!server.recv_frame(ack3_f) || ack3_f.opcode != 0x2u) return;
    HotPatchMsg ack3_msg;
    if (!nv::host::decode_hot_patch(ack3_f.payload, ack3_msg)) return;
    const auto* ack3 = std::get_if<ReloadAckMsg>(&ack3_msg);
    if (ack3 == nullptr || ack3->generation != 3u || ack3->ok || ack3->applied) return;

    server_ok.store(true, std::memory_order_release);
  });

  auto alive = std::make_shared<std::atomic<bool>>(true);
  std::unique_ptr<nv::host::HotReloadClient> hr;
  struct IdleCtx {
    std::unique_ptr<nv::host::HotReloadClient>* hr;
    std::shared_ptr<std::atomic<bool>> alive;
  };
  auto cbs = nv::host::make_shell_hot_reload_callbacks(
      shared_mod,
      [&hr, alive]() {
        GSource* src = g_idle_source_new();
        g_source_set_callback(
            src,
            [](gpointer p) -> gboolean {
              auto* c = static_cast<IdleCtx*>(p);
              if (c->alive->load(std::memory_order_acquire) && c->hr != nullptr && *c->hr != nullptr) {
                (void)(*c->hr)->drain_on_main_thread();
              }
              return G_SOURCE_REMOVE;
            },
            new IdleCtx{&hr, alive}, [](gpointer p) { delete static_cast<IdleCtx*>(p); });
        g_source_attach(src, nullptr);
        g_source_unref(src);
      },
      [&wm]() { return wm.active_surface_ids(); },
      [&wm](uint32_t sid) { return wm.host_for_surface(sid); },
      [](uint32_t) {});
  hr = std::make_unique<nv::host::HotReloadClient>(server.url(), "gtk", std::move(cbs));

  const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(5);
  while (!server_ok.load(std::memory_order_acquire) && std::chrono::steady_clock::now() < deadline) {
    g_main_context_iteration(nullptr, FALSE);
    std::this_thread::sleep_for(std::chrono::milliseconds(5));
  }
  srv.join();
  NV_CHECK(server_ok.load(std::memory_order_acquire));
  NV_CHECK(label_text(host->widget_for_node_id(CounterApp::kCount)) == "Count: 1");
  NV_CHECK(host->simulate_press(CounterApp::kIncrement));
  NV_CHECK(label_text(host->widget_for_node_id(CounterApp::kCount)) == "Count: 3");  // +2 from DOUBLE module!

  alive->store(false, std::memory_order_release);
  hr.reset();
  wm.close_all();
  shared_mod.reset();
}

}  // namespace

int main() {
  gtk_init();
  test_offscreen_png_capture_2x();
  test_loopback_ws_hot_reload();
  std::cout << "nv_gtk_screenshot_hot_reload_test: ok\n";
  return 0;
}
