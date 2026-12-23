#include <nv/filesystem/FilesystemHybridSpec.generated.hpp>
#include <nv/filesystem/helpers.hpp>
#include <nv/host/testing/runtime_loader.hpp>

#include <cassert>
#include <cstdint>
#include <cstring>
#include <filesystem>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <unordered_map>
#include <vector>

namespace {

using nv::host::DirectError;
using nv::host::Expected;
using nv::host::ServiceRegistry;
using nv::host::ServiceTransport;
using nv::host::Unexpected;
using nv::host::WireReader;
using nv::host::WireWriter;
using nv::hybrid::AccessMode;
using nv::hybrid::FileFilter;
using nv::hybrid::FilePickerOptions;
using nv::hybrid::FilesystemCapabilities;
using nv::hybrid::FilesystemClient;
using nv::hybrid::FilesystemHostRegistration;
using nv::hybrid::FilesystemProvider;
using nv::hybrid::GrantState;
using nv::hybrid::SaveFileOptions;
using nv::hybrid::StandardPathKind;

class StubFilesystemProvider final : public FilesystemProvider {
 public:
  FilesystemCapabilities capabilities(NvSurfaceToken) override {
    return FilesystemCapabilities{true, true, true, true, true, true, true, true};
  }

  std::string standardPath(NvSurfaceToken, StandardPathKind kind) override {
    switch (kind) {
      case StandardPathKind::Data: return "/mem/data";
      case StandardPathKind::Cache: return "/mem/cache";
      case StandardPathKind::Config: return "/mem/config";
      case StandardPathKind::Temp: return "/mem/tmp";
      case StandardPathKind::Documents: return "/mem/documents";
      case StandardPathKind::Downloads:
        throw DirectError(NV_MOD_UNSUPPORTED, "downloads unavailable");
    }
    throw DirectError(NV_MOD_INVALID_ARG, "invalid kind");
  }

  void pickFiles(NvSurfaceToken, uint64_t request_id, const FilePickerOptions& opts,
                 std::function<void(int32_t, std::vector<std::string>)> on_done) override {
    if (hold_pending) {
      pending_pick_id = request_id;
      pending_pick_cb = std::move(on_done);
      return;
    }
    if (opts.pickDirectories) {
      on_done(NV_MOD_OK, {opts.initialDir.value_or("/mem/workspace")});
      return;
    }
    on_done(NV_MOD_OK, {"/mem/documents/a.txt", "/mem/documents/b.md"});
  }

  void saveFile(NvSurfaceToken, uint64_t, const SaveFileOptions& opts,
                std::function<void(int32_t, std::optional<std::string>)> on_done) override {
    if (dismiss_save) {
      on_done(NV_MOD_OK_NONE, std::nullopt);
      return;
    }
    const std::string dir = opts.initialDir.value_or("/mem/documents");
    const std::string name = opts.defaultName.value_or("export.txt");
    on_done(NV_MOD_OK, dir + "/" + name);
  }

  void readFile(NvSurfaceToken, uint64_t, std::string_view uri,
                std::function<void(int32_t, std::vector<uint8_t>)> on_done) override {
    const auto it = files.find(std::string(uri));
    if (it == files.end()) {
      on_done(NV_MOD_NOT_FOUND, {});
      return;
    }
    on_done(NV_MOD_OK, it->second);
  }

  void writeFile(NvSurfaceToken, uint64_t, std::string_view uri, std::span<const uint8_t> data,
                 std::function<void(int32_t)> on_done) override {
    files[std::string(uri)] = std::vector<uint8_t>(data.begin(), data.end());
    on_done(NV_MOD_OK);
  }

  void deleteFile(NvSurfaceToken, uint64_t, std::string_view uri,
                  std::function<void(int32_t)> on_done) override {
    const size_t erased = files.erase(std::string(uri));
    on_done(erased > 0u ? NV_MOD_OK : NV_MOD_NOT_FOUND);
  }

  void persistGrant(NvSurfaceToken, uint64_t, std::string_view uri, AccessMode,
                    std::function<void(int32_t, std::string)> on_done) override {
    const std::string token = "cpp-grant-" + std::string(uri);
    grants[token] = std::string(uri);
    on_done(NV_MOD_OK, token);
  }

  void resolveGrant(NvSurfaceToken, uint64_t, std::string_view token,
                    std::function<void(int32_t, std::string)> on_done) override {
    const auto it = grants.find(std::string(token));
    if (it == grants.end()) {
      on_done(NV_MOD_NOT_FOUND, {});
      return;
    }
    on_done(NV_MOD_OK, it->second);
  }

  void checkGrant(NvSurfaceToken, uint64_t, std::string_view uri, AccessMode,
                  std::function<void(int32_t, GrantState)> on_done) override {
    for (const auto& [_, u] : grants) {
      if (u == uri) {
        on_done(NV_MOD_OK, GrantState::Granted);
        return;
      }
    }
    on_done(NV_MOD_OK, GrantState::Prompt);
  }

  void requestGrant(NvSurfaceToken, uint64_t, std::string_view uri, AccessMode,
                    std::function<void(int32_t, GrantState)> on_done) override {
    grants["req-" + std::string(uri)] = std::string(uri);
    on_done(NV_MOD_OK, GrantState::Granted);
  }

  void releaseGrant(NvSurfaceToken, uint64_t, std::string_view token,
                    std::function<void(int32_t)> on_done) override {
    const size_t erased = grants.erase(std::string(token));
    on_done(erased > 0u ? NV_MOD_OK : NV_MOD_NOT_FOUND);
  }

  void cancel(NvSurfaceToken, uint64_t request_id) override {
    cancelled_ids.push_back(request_id);
    if (pending_pick_cb && pending_pick_id == request_id) {
      auto cb = std::move(pending_pick_cb);
      pending_pick_id = 0u;
      cb(NV_MOD_CANCELLED, {});
    }
  }

  bool hold_pending = false;
  bool dismiss_save = false;
  uint64_t pending_pick_id = 0u;
  std::function<void(int32_t, std::vector<std::string>)> pending_pick_cb;
  std::vector<uint64_t> cancelled_ids;
  std::unordered_map<std::string, std::vector<uint8_t>> files;
  std::unordered_map<std::string, std::string> grants;
};

class MockFilesystemTransport final : public ServiceTransport {
 public:
  Expected<std::vector<uint8_t>, DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    assert(service_id == FilesystemClient::kServiceId);
    if (method_id == NV_MOD_FILESYSTEM_METHOD_STANDARD_PATH) {
      WireReader r(request);
      const uint8_t raw = r.read_u8();
      if (!r.ok() || !r.require_end()) return Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "bad kind"));
      if (raw == static_cast<uint8_t>(StandardPathKind::Downloads)) {
        return Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "unsupported"));
      }
      const std::string s = "/mock/documents";
      return std::vector<uint8_t>(s.begin(), s.end());
    }
    return Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "unknown sync method"));
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(Expected<std::vector<uint8_t>, DirectError>)> on_done) override {
    assert(service_id == FilesystemClient::kServiceId);
    if (method_id == NV_MOD_FILESYSTEM_METHOD_PICK_FILES) {
      WireReader r(request);
      const auto opts = FilePickerOptions::decode_wire(r);
      if (!r.ok() || !r.require_end()) {
        on_done(Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "bad opts")));
        return {};
      }
      WireWriter w;
      w.put_u32(1u);
      w.put_str(opts.initialDir.value_or("/mock") + "/picked.txt");
      const auto b = w.bytes();
      on_done(std::vector<uint8_t>(b.begin(), b.end()));
      return nv::host::AsyncCallHandle([this]() { cancelled = true; });
    }
    if (method_id == NV_MOD_FILESYSTEM_METHOD_SAVE_FILE) {
      WireReader r(request);
      const auto opts = SaveFileOptions::decode_wire(r);
      if (!r.ok() || !r.require_end()) {
        on_done(Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "bad opts")));
        return {};
      }
      if (!opts.defaultName.has_value()) {
        // OptRawStr None tag = 0
        on_done(std::vector<uint8_t>{0u});
        return {};
      }
      const std::string path = "/mock/" + *opts.defaultName;
      std::vector<uint8_t> out;
      out.push_back(1u);
      out.insert(out.end(), path.begin(), path.end());
      on_done(std::move(out));
      return {};
    }
    on_done(Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "unknown async method")));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t, std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }

  bool cancelled = false;
};

void test_in_process_and_cancel() {
  auto provider = std::make_shared<StubFilesystemProvider>();
  FilesystemClient::register_provider(provider);

  FilesystemClient client;
  const auto caps = client.capabilities();
  assert(caps && caps->supportsFileIo && caps->supportsPersistableGrants);
  assert(client.standard_path(StandardPathKind::Documents).value() == "/mem/documents");
  auto dl = client.standard_path(StandardPathKind::Downloads);
  assert(!dl && dl.error().code() == NV_MOD_UNSUPPORTED);

  FilePickerOptions opts{};
  opts.title = "Open";
  opts.filters = {FileFilter{"Text", {"txt", "md"}}};
  opts.allowMultiple = true;

  bool picked = false;
  (void)client.pick_files(opts, [&](auto res) {
    assert(res && res->size() == 2u && (*res)[0] == "/mem/documents/a.txt");
    picked = true;
  });
  assert(picked);

  SaveFileOptions save{};
  save.initialDir = "/mem/documents";
  save.defaultName = "report.txt";
  bool saved = false;
  (void)client.save_file(save, [&](auto res) {
    assert(res && res->has_value() && **res == "/mem/documents/report.txt");
    saved = true;
  });
  assert(saved);

  provider->dismiss_save = true;
  bool dismissed = false;
  (void)client.save_file(save, [&](auto res) {
    assert(res && !res->has_value());
    dismissed = true;
  });
  assert(dismissed);

  provider->hold_pending = true;
  int32_t cancel_code = 0;
  auto h = client.pick_files(opts, [&](auto res) {
    assert(!res);
    cancel_code = res.error().code();
  });
  h.cancel();
  assert(cancel_code == NV_MOD_CANCELLED);
  assert(provider->cancelled_ids.size() == 1u);

  // Exercise v2 file I/O + grants over FilesystemClient.
  const std::vector<uint8_t> payload = {1u, 2u, 3u, 255u};
  bool wrote = false;
  (void)client.write_file("/mem/v2.bin", payload, [&](auto res) {
    assert(res.has_value());
    wrote = true;
  });
  assert(wrote);
  bool read_ok = false;
  (void)client.read_file("/mem/v2.bin", [&](auto res) {
    assert(res && *res == payload);
    read_ok = true;
  });
  assert(read_ok);
  std::string grant_tok;
  (void)client.persist_grant("/mem/v2.bin", AccessMode::ReadWrite, [&](auto res) {
    assert(res.has_value());
    grant_tok = *res;
  });
  assert(!grant_tok.empty());
  bool resolved_ok = false;
  (void)client.resolve_grant(grant_tok, [&](auto res) {
    assert(res && *res == "/mem/v2.bin");
    resolved_ok = true;
  });
  assert(resolved_ok);
  bool checked_ok = false;
  (void)client.check_grant("/mem/v2.bin", AccessMode::ReadWrite, [&](auto res) {
    assert(res && *res == GrantState::Granted);
    checked_ok = true;
  });
  assert(checked_ok);
  bool released_ok = false;
  (void)client.release_grant(grant_tok, [&](auto res) {
    assert(res.has_value());
    released_ok = true;
  });
  assert(released_ok);
  bool deleted_ok = false;
  (void)client.delete_file("/mem/v2.bin", [&](auto res) {
    assert(res.has_value());
    deleted_ok = true;
  });
  assert(deleted_ok);

  ServiceRegistry::unregister_provider(FilesystemClient::kServiceId);
}

void test_mock_transport() {
  auto tx = std::make_shared<MockFilesystemTransport>();
  FilesystemClient client(tx);

  assert(client.standard_path(StandardPathKind::Documents).value() == "/mock/documents");
  assert(client.standard_path(StandardPathKind::Downloads).error().code() == NV_MOD_UNSUPPORTED);

  FilePickerOptions opts{};
  opts.initialDir = "/mock/docs";
  bool ok = false;
  auto h = client.pick_files(opts, [&](auto res) {
    assert(res && res->size() == 1u && (*res)[0] == "/mock/docs/picked.txt");
    ok = true;
  });
  h.cancel();
  assert(ok && tx->cancelled);

  SaveFileOptions none_opts{};
  bool got_none = false;
  (void)client.save_file(none_opts, [&](auto res) {
    assert(res && !res->has_value());
    got_none = true;
  });
  assert(got_none);
}

void test_live_runtime_router() {
  auto rt = nv::host::testing::DynamicRuntime::open_from_env();
  assert(rt.has_value());
  auto session = rt->create_session();
  assert(session.has_value());

  StubFilesystemProvider provider;
  FilesystemHostRegistration reg(provider);
  assert(reg.register_with(rt->api()->register_host_ops, rt->api()->unregister_host_ops) >= 0);

  struct SyncWireReply {
    int32_t status = NV_MOD_INTERNAL_ERROR;
    std::vector<uint8_t> bytes;
  };
  NvHostCallbacks hcb{};
  hcb.host_ctx = const_cast<NvModFilesystemHostOps*>(reg.ops());
  hcb.invoke = [](void* ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                  NvBufferSlice req, uint8_t* out_buf, size_t out_cap, size_t* out_len) -> int32_t {
    if (service_id != FilesystemClient::kServiceId) return NV_HOST_UNSUPPORTED;
    SyncWireReply reply{};
    auto on_done = [](void* done_ctx, uint64_t, int32_t st, const uint8_t* ptr, size_t len) noexcept {
      auto* r = static_cast<SyncWireReply*>(done_ctx);
      r->status = st;
      if (ptr != nullptr && len > 0u) r->bytes.assign(ptr, ptr + len);
    };
    const int32_t rc = FilesystemHostRegistration::wire_to_direct_filesystem(
        ctx, {0u, 0u}, request_id, method_id, req.ptr, req.len, on_done, &reply);
    if (rc < 0) return rc;
    if (reply.status < 0) return reply.status;
    if (out_len != nullptr) *out_len = reply.bytes.size();
    if (reply.bytes.size() > out_cap) return NV_HOST_BUFFER_TOO_SMALL;
    if (!reply.bytes.empty() && out_buf != nullptr) {
      std::memcpy(out_buf, reply.bytes.data(), reply.bytes.size());
    }
    return NV_HOST_OK;
  };
  assert(session->set_host_callbacks(&hcb) == NV_RUNTIME_OK);

  auto tx = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  FilesystemClient client(tx);

  assert(client.standard_path(StandardPathKind::Cache).value() == "/mem/cache");
  FilePickerOptions opts{};
  opts.pickDirectories = true;
  opts.initialDir = "/mem/project";
  bool picked = false;
  (void)client.pick_files(opts, [&](auto res) {
    assert(res && res->size() == 1u && (*res)[0] == "/mem/project");
    picked = true;
  });
  assert(picked);

  SaveFileOptions save{};
  save.initialDir = "/mem/out";
  save.defaultName = "saved.json";
  bool saved = false;
  (void)client.save_file(save, [&](auto res) {
    assert(res && res->has_value() && **res == "/mem/out/saved.json");
    saved = true;
  });
  assert(saved);

  tx->shutdown();
  (void)session->clear_host_callbacks();
  reg.unregister();
}

void test_local_io_helpers() {
  const auto root = std::filesystem::temp_directory_path() / "nv_fs_cxx_reg_test";
  std::error_code ec;
  std::filesystem::remove_all(root, ec);
  std::filesystem::create_directories(root);

  const auto file_path = root / "hello world.txt";
  const std::string file_str = nv::filesystem_cxx::path_to_utf8(file_path);
  const std::vector<uint8_t> payload = {'h', 'i', '!', '\0', 0xFF};

  int32_t st = NV_MOD_INTERNAL_ERROR;
  nv::filesystem_cxx::dispatch_local_write_file(file_str, payload, [&](int32_t s) { st = s; });
  assert(st == NV_MOD_OK);

  // Finding 6: RFC 8089 case-insensitive FILE:// + localhost + percent-decoding.
  std::string encoded = file_str;
  const size_t sp = encoded.find(' ');
  if (sp != std::string::npos) encoded.replace(sp, 1u, "%20");
  std::vector<uint8_t> got;
  nv::filesystem_cxx::dispatch_local_read_file(
      "FILE://LOCALHOST" + encoded, [&](int32_t s, std::vector<uint8_t> b) {
        st = s;
        got = std::move(b);
      });
  assert(st == NV_MOD_OK && got == payload);

  // Reject non-local host, localhost prefix boundary, %00, %ZZ, %2, invalid UTF-8.
  for (const std::string_view bad : {
           std::string_view("file://evil.com/etc/passwd"),
           std::string_view("file://localhostfoo/etc/passwd"),
           std::string_view("file:///tmp/a%00b"),
           std::string_view("file:///tmp/a%ZZb"),
           std::string_view("file:///tmp/a%2"),
           std::string_view("file:///tmp/%FF"),
           std::string_view("file://localhost"),
       }) {
    nv::filesystem_cxx::dispatch_local_read_file(bad, [&](int32_t s, std::vector<uint8_t>) { st = s; });
    assert(st == NV_MOD_INVALID_ARG);
  }
  nv::filesystem_cxx::dispatch_local_read_file(
      "https://example.com/a", [&](int32_t s, std::vector<uint8_t>) { st = s; });
  assert(st == NV_MOD_UNSUPPORTED);

  // Finding 3 & 4: read/write/delete on directory return NV_MOD_IO_ERROR (no OOM, no dir wipe).
  const std::string dir_str = nv::filesystem_cxx::path_to_utf8(root);
  nv::filesystem_cxx::dispatch_local_read_file(dir_str, [&](int32_t s, std::vector<uint8_t>) { st = s; });
  assert(st == NV_MOD_IO_ERROR);
  nv::filesystem_cxx::dispatch_local_write_file(dir_str, payload, [&](int32_t s) { st = s; });
  assert(st == NV_MOD_IO_ERROR);
  nv::filesystem_cxx::dispatch_local_delete_file(dir_str, [&](int32_t s) { st = s; });
  assert(st == NV_MOD_IO_ERROR);
  assert(std::filesystem::exists(file_path));

  // Finding 10: missing parent returns NV_MOD_NOT_FOUND.
  nv::filesystem_cxx::dispatch_local_write_file(
      dir_str + "/no_such_parent/file.bin", payload, [&](int32_t s) { st = s; });
  assert(st == NV_MOD_NOT_FOUND);

  std::filesystem::remove_all(root, ec);
}

}  // namespace

int main() {
  test_in_process_and_cancel();
  test_mock_transport();
  test_local_io_helpers();
  test_live_runtime_router();
  std::cout << "filesystem C++ FilesystemClient tests passed\n";
  return 0;
}
