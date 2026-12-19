#include <nv/camera/CameraHybridSpec.generated.hpp>

#include <cassert>
#include <iostream>
#include <memory>
#include <vector>

namespace {

class DemoCameraTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t, uint32_t method_id, std::span<const uint8_t>) override {
    if (method_id == NV_MOD_CAMERA_METHOD_CAPABILITIES) {
      nv::hybrid::CameraCapabilities caps{};
      caps.hasCamera = true;
      caps.supportsPhoto = true;
      caps.maxConcurrentSessions = 1u;
      nv::hybrid::WireWriter w;
      caps.encode_wire(w);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_CAMERA_METHOD_LIST_DEVICES) {
      nv::hybrid::CameraDeviceInfo dev{};
      dev.id = "back-wide";
      dev.name = "Back Wide";
      dev.position = nv::hybrid::CameraPosition::Back;
      dev.lensKind = nv::hybrid::CameraLensKind::Wide;
      nv::hybrid::WireWriter w;
      w.put_u32(1u);
      dev.encode_wire(w);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_CAMERA_METHOD_CLOSE_SESSION) return std::vector<uint8_t>{};
    return nv::host::Unexpected<nv::hybrid::DirectError>(
        nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unsupported"));
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError>)> on_done) override {
    if (method_id == NV_MOD_CAMERA_METHOD_OPEN_SESSION) {
      nv::hybrid::WireWriter w;
      w.put_u32(1u);
      if (on_done) on_done(std::vector<uint8_t>(w.bytes().begin(), w.bytes().end()));
      return {};
    }
    if (method_id == NV_MOD_CAMERA_METHOD_TAKE_PHOTO) {
      nv::hybrid::CapturedPhoto photo{};
      photo.filePath = "/tmp/demo.jpg";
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
      uint32_t, std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }
};

}  // namespace

int main() {
  nv::host::ServiceRegistry::set_default_transport(std::make_shared<DemoCameraTransport>());

  // #region quickstart
  nv::hybrid::CameraClient camera;

  auto caps = camera.capabilities();
  auto devices = camera.list_devices();

  nv::hybrid::CameraSessionConfig cfg{};
  if (devices && !devices->empty()) cfg.deviceId = (*devices)[0].id;
  cfg.enablePhoto = true;
  cfg.active = true;

  uint32_t sid = 0u;
  (void)camera.open_session(cfg, [&](auto res) {
    if (res) sid = *res;
  });
  nv::hybrid::CapturedPhoto photo{};
  (void)camera.take_photo(sid, nv::hybrid::PhotoCaptureOptions{}, [&](auto res) {
    if (res) photo = *res;
  });
  auto closed = camera.close_session(sid);
  // #endregion quickstart

  assert(caps.has_value() && caps->hasCamera && devices.has_value() && !devices->empty());
  assert(sid != 0u);
  assert(closed.has_value());
  assert(photo.width == 1920u && photo.height == 1080u);
  std::cout << "C++ CameraClient example passed: " << (*devices)[0].name
            << " " << photo.width << "x" << photo.height << "\n";
  return 0;
}
