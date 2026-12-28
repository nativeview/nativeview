// Exercise the generated C++ client on a headless, in-memory transport.
#include <nv/websocket/WebsocketHybridSpec.generated.hpp>

#include <cassert>
#include <cstdlib>
#include <memory>

namespace {
class Peer final : public nv::host::ServiceTransport {
 public:
  using Reply = nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError>;
  Reply invoke_sync(uint32_t service, uint32_t method, std::span<const uint8_t> bytes) override {
    using namespace nv::hybrid;
    assert(service == WebSocketClient::kServiceId);
    WireReader in(bytes);
    WireWriter out;
    switch (method) {
      case NV_MOD_WEB_SOCKET_METHOD_CONNECT: {
        const auto options = SocketOptions::decode_wire(in);
        assert(options.url == "wss://example.test/");
        assert(options.authorization == "Bearer sample");
        assert(options.origin == "https://example.test");
        assert(options.retry && options.retry->attempts == 5);
        out.put_u64(42);
        break;
      }
      case NV_MOD_WEB_SOCKET_METHOD_SEND_BINARY: {
        assert(in.read_u64() == 42);
        const auto message = SocketBinary::decode_wire(in);
        assert((message.data == std::vector<uint8_t>{0, 1, 255}));
        break;
      }
      case NV_MOD_WEB_SOCKET_METHOD_SEND_TEXT:
        assert(in.read_u64() == 42 && in.read_str() == "hello");
        break;
      case NV_MOD_WEB_SOCKET_METHOD_CLOSE:
        assert(in.read_u64() == 42 && in.read_u16() == 4001 && in.read_str() == "done");
        break;
      default:
        assert(false);
    }
    assert(in.ok() && in.require_end());
    ++calls;
    return std::vector<uint8_t>(out.bytes().begin(), out.bytes().end());
  }
  nv::host::AsyncCallHandle invoke_async(uint32_t, uint32_t, std::span<const uint8_t>,
                                        std::function<void(Reply)>) override { std::abort(); }
  nv::host::EventSubscription subscribe_events(
      uint32_t, std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override { return {}; }
  size_t calls = 0;
};
}  // namespace

int main() {
  using namespace nv::hybrid;
  auto peer = std::make_shared<Peer>();
  WebSocketClient client(peer);
  // #region connect
  SocketOptions options{};
  options.url = "wss://example.test/";
  // #endregion connect
  options.authorization = "Bearer sample";
  options.origin = "https://example.test";
  // #region retry
  options.retry = SocketRetry{250, 4000, 5};
  // #endregion retry
  auto socket = client.connect(options);
  assert(socket && *socket == 42);
  assert(client.send_text(*socket, "hello"));
  assert(client.send_binary(*socket, SocketBinary{{0, 1, 255}}));
  assert(client.close(*socket, 4001, "done"));
  assert(peer->calls == 4);
}
