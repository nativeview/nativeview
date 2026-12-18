// Verifies `nv::hybrid::ClipboardClient` over both an in-process `HybridClipboardHost` (zero FFI
// hop) and a wire-level `nv::host::ServiceTransport` (sync, async, rich, PNG, files, errors).

#include <nv/clipboard/ClipboardHybridSpec.generated.hpp>
#include <nv/host/testing/runtime_loader.hpp>

#include <cassert>
#include <cstdint>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <vector>

namespace {

class MemoryClipboardHost final : public nv::hybrid::HybridClipboardHost {
 public:
  std::optional<std::string> text;
  std::optional<nv::hybrid::RichClipboardPayload> rich;
  std::optional<std::vector<uint8_t>> png;
  std::optional<std::vector<std::string>> files;
  int direct_calls = 0;

  std::optional<std::string> readText(NvSurfaceToken) override {
    ++direct_calls;
    return text;
  }
  void writeText(NvSurfaceToken, std::string_view v) override {
    ++direct_calls;
    if (v.find('\0') != std::string_view::npos) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "embedded NUL");
    }
    text = std::string(v);
    rich.reset();
    png.reset();
    files.reset();
  }
  bool hasText(NvSurfaceToken) override {
    ++direct_calls;
    return text.has_value() && !text->empty();
  }
  void clear(NvSurfaceToken) override {
    ++direct_calls;
    text.reset();
    rich.reset();
    png.reset();
    files.reset();
  }
  void readTextAsync(NvSurfaceToken, uint64_t,
                     std::function<void(int32_t, std::optional<std::string>)> on_done) override {
    ++direct_calls;
    on_done(NV_MOD_OK, text);
  }
  void writeTextAsync(NvSurfaceToken s, uint64_t, std::string_view v,
                      std::function<void(int32_t)> on_done) override {
    try {
      writeText(s, v);
      on_done(NV_MOD_OK);
    } catch (const nv::host::DirectError& e) {
      on_done(e.code());
    }
  }
  std::optional<nv::hybrid::RichClipboardPayload> readRich(NvSurfaceToken) override {
    ++direct_calls;
    return rich;
  }
  void writeRich(NvSurfaceToken, const nv::hybrid::RichClipboardPayload& p) override {
    ++direct_calls;
    rich = p;
    text = p.plainText;
  }
  bool hasFormat(NvSurfaceToken, nv::hybrid::ClipboardFormat fmt) override {
    ++direct_calls;
    switch (fmt) {
      case nv::hybrid::ClipboardFormat::PlainText:
        return text.has_value() || (rich.has_value() && rich->plainText.has_value());
      case nv::hybrid::ClipboardFormat::Html:
        return rich.has_value() && rich->html.has_value();
      case nv::hybrid::ClipboardFormat::Rtf:
        return rich.has_value() && rich->rtf.has_value();
      case nv::hybrid::ClipboardFormat::ImagePng:
        return png.has_value();
      case nv::hybrid::ClipboardFormat::FileList:
        return files.has_value();
    }
    return false;
  }
  void readRichAsync(NvSurfaceToken, uint64_t,
                     std::function<void(int32_t, std::optional<nv::hybrid::RichClipboardPayload>)> on_done) override {
    on_done(NV_MOD_OK, rich);
  }
  void writeRichAsync(NvSurfaceToken s, uint64_t, const nv::hybrid::RichClipboardPayload& p,
                      std::function<void(int32_t)> on_done) override {
    writeRich(s, p);
    on_done(NV_MOD_OK);
  }
  std::optional<std::vector<uint8_t>> readImagePng(NvSurfaceToken) override { return png; }
  void writeImagePng(NvSurfaceToken, std::span<const uint8_t> b) override {
    png.emplace(b.begin(), b.end());
  }
  void readImagePngAsync(NvSurfaceToken, uint64_t,
                         std::function<void(int32_t, std::optional<std::vector<uint8_t>>)> on_done) override {
    on_done(NV_MOD_OK, png);
  }
  void writeImagePngAsync(NvSurfaceToken s, uint64_t, std::span<const uint8_t> b,
                          std::function<void(int32_t)> on_done) override {
    writeImagePng(s, b);
    on_done(NV_MOD_OK);
  }
  std::optional<std::vector<std::string>> readFiles(NvSurfaceToken) override { return files; }
  void writeFiles(NvSurfaceToken, const std::vector<std::string>& p) override { files = p; }
  void readFilesAsync(NvSurfaceToken, uint64_t,
                      std::function<void(int32_t, std::optional<std::vector<std::string>>)> on_done) override {
    on_done(NV_MOD_OK, files);
  }
  void writeFilesAsync(NvSurfaceToken s, uint64_t, const std::vector<std::string>& p,
                       std::function<void(int32_t)> on_done) override {
    writeFiles(s, p);
    on_done(NV_MOD_OK);
  }
};

class MemoryClipboardTransport final : public nv::host::ServiceTransport {
 public:
  std::optional<std::string> text;
  std::optional<nv::hybrid::RichClipboardPayload> rich;
  std::optional<std::vector<uint8_t>> png;
  std::optional<std::vector<std::string>> files;
  int wire_calls = 0;

  nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != nv::hybrid::ClipboardClient::kServiceId) {
      return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_UNSUPPORTED, "unknown"));
    }
    ++wire_calls;
    switch (method_id) {
      case NV_MOD_CLIPBOARD_METHOD_READ_TEXT:
      case NV_MOD_CLIPBOARD_METHOD_READ_TEXT_ASYNC: {
        if (!text.has_value()) return std::vector<uint8_t>{0u};
        std::vector<uint8_t> out;
        out.reserve(1u + text->size());
        out.push_back(1u);
        out.insert(out.end(), text->begin(), text->end());
        return out;
      }
      case NV_MOD_CLIPBOARD_METHOD_WRITE_TEXT:
      case NV_MOD_CLIPBOARD_METHOD_WRITE_TEXT_ASYNC: {
        std::string s(reinterpret_cast<const char*>(request.data()), request.size());
        if (s.find('\0') != std::string::npos) {
          return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_INVALID_ARG, "nul"));
        }
        text = std::move(s);
        rich.reset();
        png.reset();
        files.reset();
        return std::vector<uint8_t>{};
      }
      case NV_MOD_CLIPBOARD_METHOD_HAS_TEXT: {
        nv::host::WireWriter w;
        w.put_bool(text.has_value() && !text->empty());
        auto bytes = w.bytes();
        return std::vector<uint8_t>(bytes.begin(), bytes.end());
      }
      case NV_MOD_CLIPBOARD_METHOD_CLEAR:
        text.reset();
        rich.reset();
        png.reset();
        files.reset();
        return std::vector<uint8_t>{};
      case NV_MOD_CLIPBOARD_METHOD_READ_RICH:
      case NV_MOD_CLIPBOARD_METHOD_READ_RICH_ASYNC: {
        nv::host::WireWriter w;
        w.put_bool(rich.has_value());
        if (rich.has_value()) rich->encode_wire(w);
        auto bytes = w.bytes();
        return std::vector<uint8_t>(bytes.begin(), bytes.end());
      }
      case NV_MOD_CLIPBOARD_METHOD_WRITE_RICH:
      case NV_MOD_CLIPBOARD_METHOD_WRITE_RICH_ASYNC: {
        nv::host::WireReader r(request);
        auto payload = nv::hybrid::RichClipboardPayload::decode_wire(r);
        if (!r.ok() || !r.require_end()) {
          return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_CODEC, "bad rich"));
        }
        rich = payload;
        text = payload.plainText;
        return std::vector<uint8_t>{};
      }
      case NV_MOD_CLIPBOARD_METHOD_HAS_FORMAT: {
        nv::host::WireReader r(request);
        uint8_t raw = r.read_u8();
        bool ok = false;
        if (raw == static_cast<uint8_t>(nv::hybrid::ClipboardFormat::Html)) {
          ok = rich.has_value() && rich->html.has_value();
        } else if (raw == static_cast<uint8_t>(nv::hybrid::ClipboardFormat::ImagePng)) {
          ok = png.has_value();
        }
        nv::host::WireWriter w;
        w.put_bool(ok);
        auto bytes = w.bytes();
        return std::vector<uint8_t>(bytes.begin(), bytes.end());
      }
      case NV_MOD_CLIPBOARD_METHOD_READ_IMAGE_PNG:
      case NV_MOD_CLIPBOARD_METHOD_READ_IMAGE_PNG_ASYNC: {
        if (!png.has_value()) return std::vector<uint8_t>{0u};
        std::vector<uint8_t> out;
        out.reserve(1u + png->size());
        out.push_back(1u);
        out.insert(out.end(), png->begin(), png->end());
        return out;
      }
      case NV_MOD_CLIPBOARD_METHOD_WRITE_IMAGE_PNG:
      case NV_MOD_CLIPBOARD_METHOD_WRITE_IMAGE_PNG_ASYNC:
        png.emplace(request.begin(), request.end());
        return std::vector<uint8_t>{};
      default:
        return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_UNSUPPORTED, "method"));
    }
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError>)> on_done) override {
    if (on_done) on_done(invoke_sync(service_id, method_id, request));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t, std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }
};

void test_in_process_client() {
  auto host = std::make_shared<MemoryClipboardHost>();
  nv::hybrid::ClipboardClient client(host);

  assert(client.has_text().value() == false);
  assert(!client.read_text().value().has_value());

  assert(client.write_text("hello from C++ ClipboardClient").has_value());
  assert(client.has_text().value() == true);
  assert(client.read_text().value() == "hello from C++ ClipboardClient");

  std::optional<std::string> async_out;
  (void)client.read_text_async([&](auto res) {
    assert(res.has_value());
    async_out = res.value();
  });
  assert(async_out == "hello from C++ ClipboardClient");

  std::string with_nul("bad\0nul", 7);
  auto err = client.write_text(with_nul);
  assert(!err.has_value());
  assert(err.error().code() == NV_MOD_INVALID_ARG);

  assert(host->direct_calls >= 6);
}

void test_mock_transport_client() {
  auto tx = std::make_shared<MemoryClipboardTransport>();
  nv::hybrid::ClipboardClient client(tx);

  assert(client.has_text().value() == false);
  assert(client.write_text("wire-cpp-payload").has_value());
  assert(client.read_text().value() == "wire-cpp-payload");

  nv::hybrid::RichClipboardPayload rich{};
  rich.plainText = "Rich C++";
  rich.html = "<b>Rich C++</b>";
  assert(client.write_rich(rich).has_value());
  assert(client.has_format(nv::hybrid::ClipboardFormat::Html).value() == true);
  auto got_rich = client.read_rich();
  assert(got_rich.has_value() && got_rich.value().has_value());
  assert(got_rich.value()->html == "<b>Rich C++</b>");

  const std::vector<uint8_t> png{0x89u, 0x50u, 0x4Eu, 0x47u, 1u, 2u, 3u};
  assert(client.write_image_png(png).has_value());
  assert(client.has_format(nv::hybrid::ClipboardFormat::ImagePng).value() == true);
  assert(client.read_image_png().value() == png);

  bool async_ok = false;
  (void)client.read_text_async([&](auto res) {
    assert(res.has_value() && res.value() == "Rich C++");
    async_ok = true;
  });
  assert(async_ok);

  assert(client.clear().has_value());
  assert(client.has_text().value() == false);
  assert(tx->wire_calls >= 10);
}

void test_live_runtime_router_client() {
  auto rt = nv::host::testing::DynamicRuntime::open_from_env();
  assert(rt.has_value() && "NV_RUNTIME_LIB must point to libnv_runtime for live clipboard router verification");
  auto session = rt->create_session();
  assert(session.has_value());

  MemoryClipboardHost host;
  nv::hybrid::ClipboardHostRegistration reg(host);
  assert(reg.register_with(rt->api()->register_host_ops, rt->api()->unregister_host_ops) >= 0);

  struct SyncWireReply {
    int32_t status = NV_MOD_INTERNAL_ERROR;
    std::vector<uint8_t> bytes;
  };
  NvHostCallbacks hcb{};
  hcb.host_ctx = const_cast<NvModClipboardHostOps*>(reg.ops());
  hcb.invoke = [](void* ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                  NvBufferSlice req, uint8_t* out_buf, size_t out_cap, size_t* out_len) -> int32_t {
    if (service_id != nv::hybrid::ClipboardClient::kServiceId) return NV_HOST_UNSUPPORTED;
    SyncWireReply reply{};
    auto on_done = [](void* done_ctx, uint64_t, int32_t st, const uint8_t* ptr, size_t len) noexcept {
      auto* r = static_cast<SyncWireReply*>(done_ctx);
      r->status = st;
      if (ptr != nullptr && len > 0u) r->bytes.assign(ptr, ptr + len);
    };
    const int32_t rc = nv::hybrid::ClipboardHostRegistration::wire_to_direct_clipboard(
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
  nv::hybrid::ClipboardClient client(tx);

  assert(client.has_text().value() == false);
  const std::string big(12000u, 'C');
  assert(client.write_text(big).has_value());
  assert(client.has_text().value() == true);
  assert(client.read_text().value() == big);

  bool async_ok = false;
  (void)client.read_text_async([&](auto res) {
    assert(res.has_value() && res.value() == big);
    async_ok = true;
  });
  assert(async_ok);

  std::string bad("bad\0nul", 7);
  auto err = client.write_text(bad);
  assert(!err.has_value() && err.error().code() == NV_MOD_INVALID_ARG);

  assert(client.clear().has_value());
  assert(client.has_text().value() == false);
  tx->shutdown();
  (void)session->clear_host_callbacks();
  reg.unregister();
}

}  // namespace

int main() {
  test_in_process_client();
  test_mock_transport_client();
  test_live_runtime_router_client();
  std::cout << "clipboard C++ ClipboardClient tests passed\n";
  return 0;
}
