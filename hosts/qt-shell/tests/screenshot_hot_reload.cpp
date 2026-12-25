// Qt 6 headless `--screenshot` PNG capture (QWidget + Qt Quick) + loopback `--ws` 2-tier hot-reload test.
#include "helpers.hpp"

#include <nv/host/demo_counter_app.hpp>
#include <nv/host/shell_session.hpp>
#include <nv/host/testing/loopback_ws_server.hpp>
#include <nv/host/testing/scratch_dir.hpp>
#include <nv/qt/offscreen_capture.hpp>
#include <nv/qt/window_manager.hpp>

#ifdef NV_QT_HAS_QUICK
#include <nv/qt/quick_offscreen_capture.hpp>
#include <QQuickRenderControl>
#include <QQuickRenderTarget>
#include <QQuickWindow>
#include <QSGRendererInterface>
#endif

#include <QApplication>
#include <QImage>
#include <QMetaObject>

#include <atomic>
#include <chrono>
#include <cstdint>
#include <filesystem>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <thread>
#include <variant>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
using nv::host::ClientHelloMsg;
using nv::host::HotPatchMsg;
using nv::host::ReloadAckMsg;
using nv::host::demo::CounterApp;
using nv::host::testing::LoopbackWsServer;
using nv::host::testing::ScratchDir;

void build_sentinel_scene(ScriptedApp& app) {
  app.w.create(1u);
  app.w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, nv::host::rgba(255, 255, 255));
  app.w.create(2u);
  app.w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(100.0f));
  app.w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(60.0f));
  app.w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, nv::host::rgba(255, 0, 0));
  const uint32_t kids[] = {2u};
  app.w.set_children(1u, kids);
}

void test_widget_offscreen_png_2x() {
  ScriptedApp app;
  build_sentinel_scene(app);

  NvQtWidget widget({1u, 200.0f, 120.0f, 2.0f});
  NV_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(!widget.isVisible());

  ScratchDir dir("nv-qt-offscreen-cap");
  const std::string png_path = dir.file("widget.png");
  std::string err;
  NV_CHECK(render_widget_to_png(widget, 200, 120, 2.0f, png_path, &err));
  NV_CHECK(!widget.isVisible());

  uint32_t ihdr_w = 0u, ihdr_h = 0u;
  NV_CHECK(nv::host::testing::read_png_ihdr(png_path, ihdr_w, ihdr_h));
  NV_CHECK(ihdr_w == 400u && ihdr_h == 240u);

  QImage img(QString::fromStdString(png_path));
  NV_CHECK(!img.isNull() && img.width() == 400 && img.height() == 240);
  NV_CHECK(same_rgb(img.pixelColor(100, 60), 255, 0, 0));
  NV_CHECK(same_rgb(img.pixelColor(350, 200), 255, 255, 255));
}

#ifdef NV_QT_HAS_QUICK
void test_quick_offscreen_png_2x() {
  ScriptedApp app;
  build_sentinel_scene(app);

  QQuickRenderControl control;
  QQuickWindow win(&control);
  auto* item = new NvQtQuickItem(win.contentItem());
  NV_CHECK(item->host().attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(!win.isVisible());

  ScratchDir dir("nv-qt-quick-offscreen-cap");
  const std::string png_path = dir.file("quick.png");
  std::string err;
  NV_CHECK(render_quick_item_to_png(*item, win, control, 200, 120, 2.0f, png_path, &err));
  NV_CHECK(!win.isVisible());
  NV_CHECK(win.renderTarget().isNull());

  uint32_t ihdr_w = 0u, ihdr_h = 0u;
  NV_CHECK(nv::host::testing::read_png_ihdr(png_path, ihdr_w, ihdr_h));
  NV_CHECK(ihdr_w == 400u && ihdr_h == 240u);

  QImage img(QString::fromStdString(png_path));
  NV_CHECK(!img.isNull() && img.width() == 400 && img.height() == 240);
  NV_CHECK(same_rgb(img.pixelColor(100, 60), 255, 0, 0));
}
#endif

void test_loopback_ws_hot_reload(QApplication& qapp) {
  LoopbackWsServer server;
  NV_CHECK(server.valid());

  ScratchDir dir("nv-qt-ws-reload");
  const std::string app_path =
      dir.file("app" + std::filesystem::path(NV_TEST_COUNTER_MODULE).extension().string());
  std::filesystem::copy_file(NV_TEST_COUNTER_MODULE, app_path, std::filesystem::copy_options::overwrite_existing);

  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  std::optional<nv::host::AppModule> shared_mod = nv::host::AppModule::load(api, app_path);
  NV_CHECK(shared_mod.has_value() && shared_mod->valid());

  NvQtWindowManager wm;
  NvQtWidget* w = wm.openHeadlessController(1u);
  NV_CHECK(w != nullptr);
  NV_CHECK(w->host().attach_shared_module(shared_mod->handle(), "main"));
  NV_CHECK(w->host().simulate_press(CounterApp::kIncrement));
  NV_CHECK(w->accessibilityInfoForNodeId(CounterApp::kCount)->label == "Count: 1");

  std::atomic<bool> server_ok{false};
  std::thread srv([&]() {
    if (!server.accept_and_handshake()) return;
    LoopbackWsServer::ClientFrame hello_f;
    if (!server.recv_frame(hello_f) || hello_f.opcode != 0x2u) return;
    HotPatchMsg hello_msg;
    if (!nv::host::decode_hot_patch(hello_f.payload, hello_msg)) return;
    const auto* hello = std::get_if<ClientHelloMsg>(&hello_msg);
    if (hello == nullptr || hello->client_kind != "qt") return;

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
    if (!server.send_binary(nv::host::encode_dylib_reload(2u, 1u, app_path, 25u, {}))) return;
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
  auto cbs = nv::host::make_shell_hot_reload_callbacks(
      shared_mod,
      [&qapp, alive, &hr]() {
        QMetaObject::invokeMethod(
            &qapp,
            [alive, &hr]() {
              if (alive->load(std::memory_order_acquire) && hr != nullptr) (void)hr->drain_on_main_thread();
            },
            Qt::QueuedConnection);
      },
      [&wm]() { return wm.activeSurfaceIds(); },
      [&wm](uint32_t sid) { return wm.hostForSurface(sid); },
      [](uint32_t) {});
  hr = std::make_unique<nv::host::HotReloadClient>(server.url(), "qt", std::move(cbs));

  const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(5);
  while (!server_ok.load(std::memory_order_acquire) && std::chrono::steady_clock::now() < deadline) {
    QCoreApplication::processEvents();
    std::this_thread::sleep_for(std::chrono::milliseconds(5));
  }
  srv.join();
  NV_CHECK(server_ok.load(std::memory_order_acquire));
  NV_CHECK(w->accessibilityInfoForNodeId(CounterApp::kCount)->label == "Count: 1");
  NV_CHECK(w->host().simulate_press(CounterApp::kIncrement));
  NV_CHECK(w->accessibilityInfoForNodeId(CounterApp::kCount)->label == "Count: 3");  // +2 from DOUBLE module!

  alive->store(false, std::memory_order_release);
  hr.reset();
  wm.closeAllWindows();
  shared_mod.reset();
}

}  // namespace

int main(int argc, char** argv) {
#ifdef NV_QT_HAS_QUICK
  QQuickWindow::setGraphicsApi(QSGRendererInterface::Software);
#endif
  QApplication app(argc, argv);
  test_widget_offscreen_png_2x();
#ifdef NV_QT_HAS_QUICK
  test_quick_offscreen_png_2x();
#endif
  test_loopback_ws_hot_reload(app);
  std::cout << "nv_qt_screenshot_hot_reload_test: ok\n";
  return 0;
}
