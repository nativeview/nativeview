#include <nv/camera/CameraHybridSpec.generated.hpp>

#include <cassert>
#include <future>
#include <iostream>
#include <memory>
#include <vector>

namespace {

class StubCameraTransport final : public nv::host::ServiceTransport {
 public:
  std::vector<uint32_t> closed_sessions;
  std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> listener;

  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != NV_MOD_CAMERA_SERVICE_ID) {
      return nv::host::Unexpected<nv::hybrid::DirectError>(
          nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    if (method_id == NV_MOD_CAMERA_METHOD_CAPABILITIES) {
      nv::hybrid::CameraCapabilities caps{};
      caps.hasCamera = true;
      caps.supportsPhoto = true;
      caps.supportsVideoRecording = true;
      caps.maxConcurrentSessions = 1u;
      nv::hybrid::WireWriter w;
      caps.encode_wire(w);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_CAMERA_METHOD_LIST_DEVICES) {
      nv::hybrid::CameraDeviceInfo dev{};
      dev.id = "cpp-back";
      dev.name = "C++ Stub Wide";
      dev.position = nv::hybrid::CameraPosition::Back;
      dev.lensKind = nv::hybrid::CameraLensKind::Wide;
      dev.minZoom = 1.0f;
      dev.maxZoom = 8.0f;
      dev.neutralZoom = 1.0f;
      nv::hybrid::WireWriter w;
      w.put_u32(1u);
      dev.encode_wire(w);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_CAMERA_METHOD_CLOSE_SESSION) {
      nv::hybrid::WireReader r(request);
      const uint32_t sid = r.read_u32();
      assert(r.ok() && r.require_end());
      closed_sessions.push_back(sid);
      return std::vector<uint8_t>{};
    }
    return nv::host::Unexpected<nv::hybrid::DirectError>(
        nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown method"));
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError>)> on_done) override {
    if (service_id != NV_MOD_CAMERA_SERVICE_ID) {
      if (on_done) {
        on_done(nv::host::Unexpected<nv::hybrid::DirectError>(
            nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown service")));
      }
      return {};
    }
    if (method_id == NV_MOD_CAMERA_METHOD_OPEN_SESSION) {
      nv::hybrid::WireReader r(request);
      const auto cfg = nv::hybrid::CameraSessionConfig::decode_wire(r);
      assert(r.ok() && r.require_end());
      if (cfg.deviceId == "missing") {
        if (on_done) {
          on_done(nv::host::Unexpected<nv::hybrid::DirectError>(
              nv::hybrid::DirectError(NV_MOD_NOT_FOUND, "missing device")));
        }
        return {};
      }
      if (listener) {
        listener(NV_MOD_CAMERA_EVENT_DEVICE_LIST_CHANGED, 0u, {});
        nv::hybrid::CameraSessionStateChangedEvent ev{};
        ev.sessionId = 9u;
        ev.state = nv::hybrid::CameraSessionState::Active;
        nv::hybrid::WireWriter ew;
        ev.encode_wire(ew);
        listener(NV_MOD_CAMERA_EVENT_SESSION_STATE_CHANGED, 0u, ew.bytes());
      }
      nv::hybrid::WireWriter w;
      w.put_u32(9u);
      if (on_done) on_done(std::vector<uint8_t>(w.bytes().begin(), w.bytes().end()));
      return {};
    }
    if (method_id == NV_MOD_CAMERA_METHOD_TAKE_PHOTO) {
      nv::hybrid::WireReader r(request);
      const uint32_t sid = r.read_u32();
      (void)nv::hybrid::PhotoCaptureOptions::decode_wire(r);
      assert(r.ok() && r.require_end());
      assert(sid == 9u);
      nv::hybrid::CapturedPhoto photo{};
      photo.filePath = "/tmp/cpp_cam.jpg";
      photo.width = 1920u;
      photo.height = 1080u;
      nv::hybrid::WireWriter w;
      photo.encode_wire(w);
      if (on_done) on_done(std::vector<uint8_t>(w.bytes().begin(), w.bytes().end()));
      return {};
    }
    if (on_done) on_done(invoke_sync(service_id, method_id, request));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t, std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> cb) override {
    listener = std::move(cb);
    return nv::host::EventSubscription([this]() { listener = nullptr; });
  }
};

}  // namespace

int main() {
  auto tx = std::make_shared<StubCameraTransport>();
  nv::hybrid::CameraClient client(tx);

  auto caps = client.capabilities();
  assert(caps.has_value() && caps->hasCamera && caps->supportsPhoto);

  auto devs = client.list_devices();
  assert(devs.has_value() && devs->size() == 1u && (*devs)[0].id == "cpp-back");

  nv::hybrid::CameraSessionState seen_state = nv::hybrid::CameraSessionState::Idle;
  auto sub = client.on_session_state_changed([&](const nv::hybrid::CameraSessionStateChangedEvent& ev) {
    seen_state = ev.state;
  });

  nv::hybrid::CameraSessionConfig cfg{};
  cfg.deviceId = "cpp-back";
  cfg.position = nv::hybrid::CameraPosition::Back;
  cfg.lensKind = nv::hybrid::CameraLensKind::Wide;
  cfg.enablePhoto = true;
  cfg.active = true;

  uint32_t sid = 0u;
  (void)client.open_session(cfg, [&](auto res) {
    assert(res.has_value());
    sid = *res;
  });
  assert(sid == 9u);
  assert(seen_state == nv::hybrid::CameraSessionState::Active);

  nv::hybrid::CapturedPhoto photo{};
  (void)client.take_photo(sid, nv::hybrid::PhotoCaptureOptions{}, [&](auto res) {
    assert(res.has_value());
    photo = *res;
  });
  assert(photo.width == 1920u && photo.height == 1080u && photo.filePath == "/tmp/cpp_cam.jpg");

  nv::hybrid::CameraSessionConfig bad_cfg{};
  bad_cfg.deviceId = "missing";
  int32_t err_code = 0;
  (void)client.open_session(bad_cfg, [&](auto res) {
    assert(!res.has_value());
    err_code = res.error().code();
  });
  assert(err_code == NV_MOD_NOT_FOUND);

  assert(client.close_session(sid).has_value());
  assert(tx->closed_sessions.size() == 1u && tx->closed_sessions[0] == 9u);

  std::cout << "C++ CameraClient test PASSED\n";
  return 0;
}
