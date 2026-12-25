// Portable Windows host loopback `--ws` 2-tier hot-reload test (+ Win32 WIC PNG offscreen check).
#include <nv/host/shell_session.hpp>
#include <nv/host/testing/loopback_ws_server.hpp>
#include <nv/host/testing/scratch_dir.hpp>
#include <nv/host/testing/scripted_app.hpp>

#include <nv/host/demo_counter_app.hpp>
#include <nv/windows/host.hpp>
#include <nv/windows/window_manager.hpp>
#if defined(_WIN32)
#include <nv/windows/host_window.hpp>
#endif

#include <atomic>
#include <chrono>
#include <cstdint>
#include <cstdlib>
#include <filesystem>
#include <iostream>
#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <thread>
#include <variant>

#define NV_CHECK(expr)                                                                         \
  do {                                                                                          \
    if (!(expr)) {                                                                              \
      std::cerr << "NV_CHECK failed at " << __FILE__ << ":" << __LINE__ << ": " #expr << "\n"; \
      std::abort();                                                                             \
    }                                                                                           \
  } while (0)

namespace {

using namespace nv::win;
using nv::host::ClientHelloMsg;
using nv::host::HotPatchMsg;
using nv::host::ReloadAckMsg;
using nv::host::demo::CounterApp;
using nv::host::testing::LoopbackWsServer;
using nv::host::testing::ScratchDir;

const WinNodeVisual& node(const NvWinHost& h, uint32_t id) {
  const WinNodeVisual* n = h.visual_tree().find(id);
  NV_CHECK(n != nullptr);
  return *n;
}

void test_loopback_ws_hot_reload() {
  LoopbackWsServer server;
  NV_CHECK(server.valid());

  ScratchDir dir("nv-win-ws-reload");
  const std::string app_path =
      dir.file("app" + std::filesystem::path(NV_TEST_COUNTER_MODULE).extension().string());
  std::filesystem::copy_file(NV_TEST_COUNTER_MODULE, app_path, std::filesystem::copy_options::overwrite_existing);

  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  std::optional<nv::host::AppModule> shared_mod = nv::host::AppModule::load(api, app_path);
  NV_CHECK(shared_mod.has_value() && shared_mod->valid());

  NvWinWindowManager wm;
  NvWinHost* host = wm.open_headless_controller(1u);
  NV_CHECK(host != nullptr);
  NV_CHECK(host->attach_shared_module(shared_mod->handle(), "main"));
  NV_CHECK(host->simulate_press(CounterApp::kIncrement));
  NV_CHECK(node(*host, CounterApp::kCount).text == "Count: 1");

  std::atomic<bool> wake_flag{false};
  std::atomic<bool> server_ok{false};
  std::thread srv([&]() {
    if (!server.accept_and_handshake()) return;
    LoopbackWsServer::ClientFrame hello_f;
    if (!server.recv_frame(hello_f) || hello_f.opcode != 0x2u) return;
    HotPatchMsg hello_msg;
    if (!nv::host::decode_hot_patch(hello_f.payload, hello_msg)) return;
    const auto* hello = std::get_if<ClientHelloMsg>(&hello_msg);
    if (hello == nullptr || hello->client_kind != "windows") return;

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
    if (!server.send_binary(nv::host::encode_dylib_reload(2u, 1u, app_path, 30u, {}))) return;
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

  auto cbs = nv::host::make_shell_hot_reload_callbacks(
      shared_mod,
      [&wake_flag]() { wake_flag.store(true, std::memory_order_release); },
      [&wm]() { return wm.active_surface_ids(); },
      [&wm](uint32_t sid) { return wm.host_for_surface(sid); },
      [](uint32_t) {});
  nv::host::HotReloadClient hr(server.url(), "windows", std::move(cbs));

  const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(5);
  while (!server_ok.load(std::memory_order_acquire) && std::chrono::steady_clock::now() < deadline) {
    if (wake_flag.exchange(false, std::memory_order_acq_rel)) {
      (void)hr.drain_on_main_thread();
    } else {
      std::this_thread::sleep_for(std::chrono::milliseconds(5));
    }
  }
  srv.join();
  NV_CHECK(server_ok.load(std::memory_order_acquire));
  NV_CHECK(node(*host, CounterApp::kCount).text == "Count: 1");
  NV_CHECK(host->simulate_press(CounterApp::kIncrement));
  NV_CHECK(node(*host, CounterApp::kCount).text == "Count: 3");

  hr.stop();
  wm.close_all();
  shared_mod.reset();
}

#if defined(_WIN32)
void test_offscreen_png_wic() {
  std::string err;
  WinHostConfig cfg;
  cfg.width = 200.0f;
  cfg.height = 120.0f;
  cfg.scale_factor = 2.0f;
  auto host = NvWinHost::create(cfg, &err);
  NV_CHECK(host != nullptr);
  NV_CHECK(host->attach_interface(&CounterApp::get_interface));
  const ScratchDir scratch("nv_win_png");
  const std::string out_png = scratch.file("counter.png");
  NV_CHECK(render_visual_tree_to_png(host->visual_tree(), host->text_measurer(), 400u, 240u, 2.0f, out_png, &err));
  uint32_t w = 0u, h = 0u;
  NV_CHECK(nv::host::testing::read_png_ihdr(out_png, w, h) && w == 400u && h == 240u);
}
#endif

}  // namespace

int main() {
  test_loopback_ws_hot_reload();
#if defined(_WIN32)
  test_offscreen_png_wic();
#endif
  std::cout << "nv_windows_hot_reload_test: ok\n";
  return 0;
}
