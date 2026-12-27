// Verifies `nv::hybrid::SyncClient` over `nv::host::RuntimeRouterTransport` backed by the shared
// `libnv_runtime` and dynamically loaded `libnativeview_sync`, exercising CRDT convergence,
// EXT-5 `SyncValue` tagged union, EXT-4 RAII `SyncRoomHandle`, and EXT-3 push events (fan-out,
// RAII unsubscribe, and burst stress).

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/sync/SyncHybridSpec.generated.hpp>

#include <atomic>
#include <cstdint>
#include <cstdlib>
#include <filesystem>
#include <iostream>
#include <memory>
#include <mutex>
#include <string>
#include <vector>

#if defined(_WIN32)
#include <windows.h>
#else
#include <dlfcn.h>
#endif

namespace {

void require(bool cond, const char* msg) {
  if (!cond) {
    std::cerr << "FAIL: " << msg << "\n";
    std::abort();
  }
}

std::filesystem::path find_repo_root() {
  std::error_code ec;
  auto cur = std::filesystem::current_path(ec);
  while (!cur.empty() && cur.has_parent_path()) {
    if (std::filesystem::is_regular_file(cur / "Cargo.lock", ec)) return cur;
    auto parent = cur.parent_path();
    if (parent == cur) break;
    cur = parent;
  }
  auto src = std::filesystem::path(__FILE__).parent_path();
  for (int i = 0; i < 6 && !src.empty(); ++i) {
    if (std::filesystem::is_regular_file(src / "Cargo.lock", ec)) return src;
    src = src.parent_path();
  }
  return {};
}

std::string dylib_name(const char* stem) {
#if defined(_WIN32)
  return std::string(stem) + ".dll";
#elif defined(__APPLE__)
  return std::string("lib") + stem + ".dylib";
#else
  return std::string("lib") + stem + ".so";
#endif
}

std::string resolve_lib(const char* env_var, const char* alt_env, const char* stem) {
  if (const char* v = std::getenv(env_var); v != nullptr && v[0] != '\0') return std::string(v);
  if (alt_env != nullptr) {
    if (const char* v = std::getenv(alt_env); v != nullptr && v[0] != '\0') return std::string(v);
  }
  const auto root = find_repo_root();
  if (root.empty()) return {};
  const auto candidate = root / "target" / "debug" / dylib_name(stem);
  std::error_code ec;
  if (std::filesystem::is_regular_file(candidate, ec)) return candidate.string();
  return {};
}

}  // namespace

int main() {
  using namespace nv::hybrid;
  using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
  using UnregisterFn = void (*)();

  const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", nullptr, "nv_runtime");
  const std::string mod_path = resolve_lib("NV_SYNC_LIB", "NV_SYNC_DYLIB", "nativeview_sync");
  if (rt_path.empty() || mod_path.empty()) {
    std::cout << "SKIP: run `cargo xtask module build sync` to execute live C++ SyncClient test\n";
    return 0;
  }

#if defined(_WIN32)
  HMODULE rt_lib = LoadLibraryA(rt_path.c_str());
  require(rt_lib != nullptr, "LoadLibrary(nv_runtime)");
  HMODULE mod_lib = LoadLibraryA(mod_path.c_str());
  require(mod_lib != nullptr, "LoadLibrary(nativeview_sync)");
  auto get_api = reinterpret_cast<GetIfaceFn>(GetProcAddress(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn =
      reinterpret_cast<UnregisterFn>(GetProcAddress(mod_lib, "nv_mod_sync_unregister_runtime"));
#else
  void* rt_lib = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  require(rt_lib != nullptr, "dlopen(libnv_runtime)");
  void* mod_lib = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  require(mod_lib != nullptr, "dlopen(libnativeview_sync)");
  auto get_api = reinterpret_cast<GetIfaceFn>(dlsym(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn =
      reinterpret_cast<UnregisterFn>(dlsym(mod_lib, "nv_mod_sync_unregister_runtime"));
#endif
  require(get_api != nullptr, "nv_runtime_get_interface");
  const NvRuntimeApi* api = get_api(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "runtime api");

  NvRuntimeConfig cfg{};
  cfg.surface_id = 1;
  cfg.width = 390;
  cfg.height = 844;
  cfg.scale_factor = 2;
  NvRuntimeHandle runtime_handle = api->create(&cfg);
  require(runtime_handle != nullptr, "runtime create");

  {
    auto router = std::make_shared<nv::host::RuntimeRouterTransport>(api, runtime_handle);
    SyncClient client(router);

    // 1. Push event fan-out & RAII unsubscribe.
    std::atomic<int> sub1_count{0};
    std::atomic<int> sub2_count{0};
    auto sub1_res = client.on_doc_changed([&](const SyncDocChangedEvent&) {
      sub1_count.fetch_add(1, std::memory_order_relaxed);
    });
    require(sub1_res.has_value(), "subscribe sub1");
    auto sub1 = std::move(sub1_res.value());

    {
      auto sub2_res = client.on_doc_changed([&](const SyncDocChangedEvent&) {
        sub2_count.fetch_add(1, std::memory_order_relaxed);
      });
      require(sub2_res.has_value(), "subscribe sub2");
      auto sub2 = std::move(sub2_res.value());

      auto alice_res = client.create_room("design-review");
      auto bob_res = client.create_room("design-review");
      require(alice_res.has_value() && bob_res.has_value(), "create rooms");
      SyncRoomHandle alice = std::move(alice_res.value());
      SyncRoomHandle bob = std::move(bob_res.value());
      require(client.live_room_count().value() == 2u, "2 live rooms");

      // 2. EXT-5 SyncValue tagged union: all 7 variants.
      const std::vector<std::pair<std::string, SyncValue>> variants = {
          {"v.null", SyncValue{SyncValue::Null{}}},
          {"v.bool", SyncValue{SyncValue::Bool{true}}},
          {"v.u32", SyncValue{SyncValue::Uint32{42u}}},
          {"v.u64", SyncValue{SyncValue::Uint64{9000000000ull}}},
          {"v.i64", SyncValue{SyncValue::Int64{-12345ll}}},
          {"v.text", SyncValue{SyncValue::Text{"Launch Plan"}}},
          {"v.bytes", SyncValue{SyncValue::Bytes{{0xde, 0xad, 0xbe, 0xef}}}},
      };
      for (size_t i = 0; i < variants.size(); ++i) {
        auto op = client.set_lww(alice, variants[i].first, variants[i].second, 1000u + i);
        require(op.has_value() && op.value().peerId == client.peer_id(alice).value(), "set_lww ok");
        auto got = client.get_lww(alice, variants[i].first);
        require(got.has_value() && got.value().has_value(), "get_lww present");
        require(*got.value() == variants[i].second, "SyncValue exact round-trip");
      }
      require(sub1_count.load() == static_cast<int>(variants.size()), "sub1 fan-out count");
      require(sub2_count.load() == static_cast<int>(variants.size()), "sub2 fan-out count");

      // Drop sub2 here and verify RAII unsubscribe stops delivery to sub2 while sub1 continues.
      sub2 = {};
      auto extra = client.set_lww(alice, "v.after", SyncValue{SyncValue::Bool{false}}, 2000u);
      require(extra.has_value(), "set_lww after sub2 unsubscribe");
      require(sub1_count.load() == static_cast<int>(variants.size()) + 1, "sub1 still active");
      require(sub2_count.load() == static_cast<int>(variants.size()), "sub2 stopped after unsubscribe");

      // 3. RGA list + PN-Counter + snapshot convergence.
      auto i1 = client.list_push(alice, "tasks", SyncValue{SyncValue::Text{"Ship SDK"}});
      auto i2 = client.list_push(alice, "tasks", SyncValue{SyncValue::Text{"Write docs"}});
      require(i1.has_value() && i2.has_value(), "list_push");
      require(client.list_delete(alice, "tasks", i1.value()).has_value(), "list_delete");
      auto list = client.list_read(alice, "tasks");
      require(list.has_value() && list.value().size() == 1u, "list_read 1 visible");
      require(list.value()[0].value == SyncValue{SyncValue::Text{"Write docs"}}, "list item text");

      require(client.counter_increment(alice, "likes", 10u).has_value(), "counter_increment");
      require(client.counter_decrement(alice, "likes", 3u).has_value(), "counter_decrement");
      require(client.counter_value(alice, "likes").value() == 7, "counter_value == 7");

      auto snap = client.export_snapshot(alice);
      require(snap.has_value() && !snap.value().empty(), "export_snapshot");
      require(client.ingest_sync_frame(bob, snap.value(), 2500u).has_value(), "ingest_sync_frame");
      auto bob_title = client.get_lww(bob, "v.text");
      require(bob_title.has_value() && bob_title.value().has_value() &&
                  *bob_title.value() == SyncValue{SyncValue::Text{"Launch Plan"}},
              "bob converged on LWW text");
      require(client.counter_value(bob, "likes").value() == 7, "bob converged on counter");

      // 3b. Collaborative text: edits, marks, range diffs, anchors, undo/redo, convergence.
      auto rev1 = client.text_edit(
          alice, "notes.body",
          {SyncTextOp{SyncTextOp::Insert{0u, "hello world"}}}, false, 2600u);
      require(rev1.has_value(), "text_edit insert");
      require(client.text_read(alice, "notes.body").value() == "hello world", "text_read");
      auto anchor = client.text_anchor(alice, "notes.body", 6u, SyncAnchorBias::After);
      require(anchor.has_value(), "text_anchor");
      auto rev2 = client.text_edit(
          alice, "notes.body",
          {SyncTextOp{SyncTextOp::Insert{0u, "say "}},
           SyncTextOp{SyncTextOp::Mark{4u, 9u, 1u, SyncMarkExpand::After, SyncValue{SyncValue::Bool{true}}}}},
          false, 2610u);
      require(rev2.has_value(), "text_edit prefix+mark");
      require(client.text_read(alice, "notes.body").value() == "say hello world", "text_read prefix");
      auto resolved = client.text_resolve_anchor(alice, "notes.body", anchor.value());
      require(resolved.has_value() && resolved.value().has_value() &&
                  resolved.value()->offset == 10u && !resolved.value()->gone,
              "anchor survived prefix insert");
      auto marks = client.text_marks(alice, "notes.body", 0u, 15u);
      require(marks.has_value() && marks.value().size() == 1u &&
                  marks.value()[0].expand == SyncMarkExpand::After,
              "text_marks");
      auto tdelta = client.text_changes_since(alice, "notes.body", rev1.value());
      require(tdelta.has_value() && tdelta.value().changes.size() >= 2u, "text_changes_since");
      require(client.text_can_undo(alice).value(), "text_can_undo");
      require(client.text_undo(alice, 2620u).value(), "text_undo");
      require(client.text_read(alice, "notes.body").value() == "hello world", "after undo");
      require(client.text_can_redo(alice).value(), "text_can_redo");
      require(client.text_redo(alice, 2630u).value(), "text_redo");
      require(client.text_read(alice, "notes.body").value() == "say hello world", "after redo");
      auto tsnap = client.export_snapshot(alice);
      require(tsnap.has_value() && client.ingest_sync_frame(bob, tsnap.value(), 2640u).has_value(),
              "sync text snapshot");
      require(client.text_read(bob, "notes.body").value() == "say hello world",
              "bob converged on collaborative text");

      // 4. Presence push event + 40-event stress burst.
      std::atomic<int> presence_count{0};
      auto sub_p = client.on_presence_changed([&](const SyncPresenceChangedEvent& ev) {
        if (ev.peers.size() == 1u && ev.peers[0].peerId != 0u) {
          presence_count.fetch_add(1, std::memory_order_relaxed);
        }
      });
      require(sub_p.has_value(), "subscribe presence");
      std::atomic<int> outbound_count{0};
      auto sub_o = client.on_outbound_ready([&](const SyncOutboundReadyEvent& ev) {
        if (ev.isPresence) outbound_count.fetch_add(1, std::memory_order_relaxed);
      });
      require(sub_o.has_value(), "subscribe outbound");

      std::vector<uint8_t> meta{'a', 'l', 'i', 'c', 'e'};
      require(client.set_presence_meta(alice, meta).has_value(), "set_presence_meta");
      for (int k = 0; k < 40; ++k) {
        require(client.set_cursor(alice, 10.0f + k, 20.0f + k).has_value(), "set_cursor");
      }
      require(outbound_count.load() >= 40, "stress burst delivered 40+ presence outbound events");

      auto pframe = client.poll_presence_frame(alice, 3000u);
      require(pframe.has_value() && pframe.value().has_value(), "poll_presence_frame");
      auto applied = client.ingest_presence_frame(bob, *pframe.value(), 3010u);
      require(applied.has_value() && applied.value() == 1u, "ingest_presence_frame");
      require(presence_count.load() == 1, "presence_changed delivered");
      auto peers = client.peers(bob);
      require(peers.has_value() && peers.value().size() == 1u && peers.value()[0].meta == meta,
              "bob sees alice presence");

      // 5. Explicit close + double-close + use-after-close; bob closes via RAII on scope exit.
      require(alice.close().has_value(), "alice close");
      auto dbl = alice.close();
      require(!dbl.has_value() && dbl.error().code() == NV_MOD_NULL_HANDLE, "double close rejected");
      auto uaf = client.status(alice);
      require(!uaf.has_value() && uaf.error().code() == NV_MOD_NULL_HANDLE, "use-after-close rejected");
    }

    // Bob's destructor auto-closed the second room handle.
    require(client.live_room_count().value() == 0u, "RAII auto-closed bob room");

    // 6. Malformed wire rejected.
    const uint8_t bad_tag[] = {0xFFu};
    WireReader bad_r(bad_tag);
    (void)SyncValue::decode_wire(bad_r);
    require(!bad_r.ok(), "invalid SyncValue tag rejected");

    router->shutdown();
  }

  if (unregister_fn != nullptr) unregister_fn();
  api->destroy(runtime_handle);
  std::cout << "SYNC_CPP_CLIENT_OK\n";
  return 0;
}
