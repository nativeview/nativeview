#import "NveAppleCamera.h"

#import <objc/runtime.h>

#include <nve/camera/nve_camera_tables.generated.h>

#include <algorithm>
#include <atomic>
#include <bit>
#include <cmath>
#include <cstring>
#include <mutex>

namespace nve::apple {

namespace {

static_assert(std::endian::native == std::endian::little, "NVCF requires little-endian layout");

struct CameraFrameWireLayout {
  uint8_t magic[4];
  uint8_t version;
  uint8_t pixel_format;
  uint16_t rotation_deg;
  uint32_t width;
  uint32_t height;
  uint32_t stride_bytes;
  uint32_t reserved;
  uint64_t timestamp_ns;
  uint64_t native_handle_id;
};

static_assert(sizeof(CameraFrameWireLayout) == kCameraFrameDescriptorSize &&
              offsetof(CameraFrameWireLayout, magic) == 0u &&
              offsetof(CameraFrameWireLayout, version) == 4u &&
              offsetof(CameraFrameWireLayout, pixel_format) == 5u &&
              offsetof(CameraFrameWireLayout, rotation_deg) == 6u &&
              offsetof(CameraFrameWireLayout, width) == 8u &&
              offsetof(CameraFrameWireLayout, height) == 12u &&
              offsetof(CameraFrameWireLayout, stride_bytes) == 16u &&
              offsetof(CameraFrameWireLayout, reserved) == 20u &&
              offsetof(CameraFrameWireLayout, timestamp_ns) == 24u &&
              offsetof(CameraFrameWireLayout, native_handle_id) == 32u);

inline bool valid_zoom(float z) noexcept { return std::isfinite(z) && z > 0.0f; }
inline bool valid_unit(float v) noexcept { return std::isfinite(v) && v >= 0.0f && v <= 1.0f; }

bool is_valid_utf8(std::span<const uint8_t> bytes) noexcept {
  size_t i = 0u;
  while (i < bytes.size()) {
    const uint8_t b0 = bytes[i];
    if (b0 < 0x80u) {
      ++i;
    } else if ((b0 & 0xE0u) == 0xC0u) {
      if (i + 1u >= bytes.size()) return false;
      const uint8_t b1 = bytes[i + 1u];
      if ((b1 & 0xC0u) != 0x80u) return false;
      const uint32_t cp = ((b0 & 0x1Fu) << 6u) | (b1 & 0x3Fu);
      if (cp < 0x80u) return false;
      i += 2u;
    } else if ((b0 & 0xF0u) == 0xE0u) {
      if (i + 2u >= bytes.size()) return false;
      const uint8_t b1 = bytes[i + 1u];
      const uint8_t b2 = bytes[i + 2u];
      if ((b1 & 0xC0u) != 0x80u || (b2 & 0xC0u) != 0x80u) return false;
      const uint32_t cp = ((b0 & 0x0Fu) << 12u) | ((b1 & 0x3Fu) << 6u) | (b2 & 0x3Fu);
      if (cp < 0x800u || (cp >= 0xD800u && cp <= 0xDFFFu)) return false;
      i += 3u;
    } else if ((b0 & 0xF8u) == 0xF0u) {
      if (i + 3u >= bytes.size()) return false;
      const uint8_t b1 = bytes[i + 1u];
      const uint8_t b2 = bytes[i + 2u];
      const uint8_t b3 = bytes[i + 3u];
      if ((b1 & 0xC0u) != 0x80u || (b2 & 0xC0u) != 0x80u || (b3 & 0xC0u) != 0x80u) return false;
      const uint32_t cp =
          ((b0 & 0x07u) << 18u) | ((b1 & 0x3Fu) << 12u) | ((b2 & 0x3Fu) << 6u) | (b3 & 0x3Fu);
      if (cp < 0x10000u || cp > 0x10FFFFu) return false;
      i += 4u;
    } else {
      return false;
    }
  }
  return true;
}

CameraCodecError validate_frame_desc(const CameraFrameDescriptor &d) noexcept {
  if (d.width == 0u || d.height == 0u) return CameraCodecError::TypeMismatch;
  if (d.rotation_deg != 0u && d.rotation_deg != 90u && d.rotation_deg != 180u && d.rotation_deg != 270u) {
    return CameraCodecError::InvalidEnum;
  }
  const uint64_t bpp =
      (d.pixel_format == CameraPixelFormat::Rgba8888 || d.pixel_format == CameraPixelFormat::Bgra8888) ? 4ull : 1ull;
  const uint64_t min_stride = static_cast<uint64_t>(d.width) * bpp;
  return (min_stride <= UINT32_MAX && d.stride_bytes >= min_stride) ? CameraCodecError::Ok
                                                                    : CameraCodecError::TypeMismatch;
}

std::mutex &vision_bridge_mutex() {
  static std::mutex m;
  return m;
}

id<NveVisionCameraAppleBridge> __strong &vision_bridge_slot() {
  static id<NveVisionCameraAppleBridge> __strong slot = nil;
  return slot;
}

std::atomic<uint32_t> &vision_bridge_generation() {
  static std::atomic<uint32_t> gen{0u};
  return gen;
}

char kVisionBridgeAssocKey = 0;

}  // namespace

CameraCodecError extract_camera_preview_props(const nve::host::RowRef &row,
                                              const nve::host::SceneReader &scene,
                                              CameraPreviewProps &out) noexcept {
  out = CameraPreviewProps{};
  const std::string_view dev = row.str(NVE_TABLE_CAMERA_PREVIEW_DEVICE_ID, scene);
  out.device_id = dev.empty() ? std::nullopt : std::optional<std::string_view>(dev);

  const uint32_t facing = row.bits(NVE_TABLE_CAMERA_PREVIEW_FACING);
  if (facing < NVE_CAMERA_FACING_BACK || facing > NVE_CAMERA_FACING_EXTERNAL) {
    return CameraCodecError::InvalidEnum;
  }
  out.facing = static_cast<CameraPreviewFacing>(facing);

  const uint32_t torch = row.bits(NVE_TABLE_CAMERA_PREVIEW_TORCH);
  if (torch > NVE_CAMERA_TORCH_AUTO) return CameraCodecError::InvalidEnum;
  out.torch = static_cast<TorchMode>(torch);

  const uint32_t stab = row.bits(NVE_TABLE_CAMERA_PREVIEW_STABILIZATION);
  if (stab > NVE_CAMERA_STABILIZATION_CINEMATIC) return CameraCodecError::InvalidEnum;
  out.stabilization = static_cast<StabilizationMode>(stab);

  const uint32_t fps = row.bits(NVE_TABLE_CAMERA_PREVIEW_FPS);
  if (fps < 1u || fps > kMaxCameraFps) return CameraCodecError::InvalidEnum;
  out.fps = static_cast<uint16_t>(fps);

  out.zoom = row.f32(NVE_TABLE_CAMERA_PREVIEW_ZOOM);
  if (!valid_zoom(out.zoom)) return CameraCodecError::TypeMismatch;

  out.hdr = row.boolean(NVE_TABLE_CAMERA_PREVIEW_HDR);
  out.enable_frame_processor = row.boolean(NVE_TABLE_CAMERA_PREVIEW_ENABLE_FRAME_PROCESSOR);
  out.audio_enabled = row.boolean(NVE_TABLE_CAMERA_PREVIEW_AUDIO);
  out.active = row.boolean(NVE_TABLE_CAMERA_PREVIEW_ACTIVE);
  out.event_mask = row.events(NVE_TABLE_CAMERA_PREVIEW_EVENTS_WORD);
  return CameraCodecError::Ok;
}

CameraCodecError decode_camera_preview_command(uint32_t op,
                                               std::span<const uint8_t> payload,
                                               CameraPreviewCommand &out) noexcept {
  out = CameraPreviewCommand{};
  switch (op) {
    case 1u: {
      if (payload.size() < 1u) return CameraCodecError::Truncated;
      if (payload.size() > 1u) return CameraCodecError::TrailingBytes;
      const uint8_t raw = payload[0];
      if (raw < NVE_CAMERA_FACING_BACK || raw > NVE_CAMERA_FACING_EXTERNAL) {
        return CameraCodecError::InvalidEnum;
      }
      out.kind = CameraPreviewCommandKind::SwitchFacing;
      out.facing = static_cast<CameraPreviewFacing>(raw);
      return CameraCodecError::Ok;
    }
    case 2u: {
      if (payload.size() < 1u) return CameraCodecError::Truncated;
      if (payload.size() > 1u) return CameraCodecError::TrailingBytes;
      const uint8_t raw = payload[0];
      if (raw > NVE_CAMERA_TORCH_AUTO) return CameraCodecError::InvalidEnum;
      out.kind = CameraPreviewCommandKind::SetTorch;
      out.torch = static_cast<TorchMode>(raw);
      return CameraCodecError::Ok;
    }
    case 3u: {
      if (payload.size() < sizeof(float)) return CameraCodecError::Truncated;
      if (payload.size() > sizeof(float)) return CameraCodecError::TrailingBytes;
      float zoom = 0.0f;
      std::memcpy(&zoom, payload.data(), sizeof(zoom));
      if (!valid_zoom(zoom)) return CameraCodecError::TypeMismatch;
      out.kind = CameraPreviewCommandKind::SetZoom;
      out.zoom = zoom;
      return CameraCodecError::Ok;
    }
    case 4u: {
      if (payload.size() < 2u * sizeof(float)) return CameraCodecError::Truncated;
      if (payload.size() > 2u * sizeof(float)) return CameraCodecError::TrailingBytes;
      float x = 0.0f;
      float y = 0.0f;
      std::memcpy(&x, payload.data(), sizeof(x));
      std::memcpy(&y, payload.data() + sizeof(float), sizeof(y));
      if (!valid_unit(x) || !valid_unit(y)) return CameraCodecError::TypeMismatch;
      out.kind = CameraPreviewCommandKind::FocusPoint;
      out.focus_x = x;
      out.focus_y = y;
      return CameraCodecError::Ok;
    }
    case 5u: {
      if (payload.size() < 2u) return CameraCodecError::Truncated;
      if (payload.size() > 2u) return CameraCodecError::TrailingBytes;
      const uint8_t quality = payload[0];
      const uint8_t flash = payload[1];
      if (quality > 100u || flash > 2u) return CameraCodecError::InvalidEnum;
      out.kind = CameraPreviewCommandKind::CapturePhoto;
      out.quality = quality;
      out.flash = flash;
      return CameraCodecError::Ok;
    }
    case 6u: {
      if (!is_valid_utf8(payload)) return CameraCodecError::TypeMismatch;
      out.kind = CameraPreviewCommandKind::StartRecording;
      out.output_path =
          std::string_view(reinterpret_cast<const char *>(payload.data()), payload.size());
      return CameraCodecError::Ok;
    }
    case 7u: {
      if (!payload.empty()) return CameraCodecError::TrailingBytes;
      out.kind = CameraPreviewCommandKind::StopRecording;
      return CameraCodecError::Ok;
    }
    default:
      return CameraCodecError::UnknownCommandOpcode;
  }
}

CameraCodecError encode_camera_frame_descriptor(
    const CameraFrameDescriptor &desc,
    std::array<uint8_t, kCameraFrameDescriptorSize> &out) noexcept {
  if (const CameraCodecError e = validate_frame_desc(desc); e != CameraCodecError::Ok) return e;
  const CameraFrameWireLayout wire{
      .magic = {'N', 'V', 'C', 'F'},
      .version = kCameraFrameVersion,
      .pixel_format = static_cast<uint8_t>(desc.pixel_format),
      .rotation_deg = desc.rotation_deg,
      .width = desc.width,
      .height = desc.height,
      .stride_bytes = desc.stride_bytes,
      .reserved = 0u,
      .timestamp_ns = desc.timestamp_ns,
      .native_handle_id = desc.native_handle_id,
  };
  std::memcpy(out.data(), &wire, sizeof(wire));
  return CameraCodecError::Ok;
}

CameraCodecError decode_camera_frame_descriptor(std::span<const uint8_t> bytes,
                                                CameraFrameDescriptor &out) noexcept {
  if (bytes.size() < kCameraFrameDescriptorSize) return CameraCodecError::Truncated;
  if (bytes.size() > kCameraFrameDescriptorSize) return CameraCodecError::TrailingBytes;
  CameraFrameWireLayout wire{};
  std::memcpy(&wire, bytes.data(), sizeof(wire));
  if (std::memcmp(wire.magic, kCameraFrameMagic.data(), 4u) != 0) return CameraCodecError::InvalidMagic;
  if (wire.version != kCameraFrameVersion) return CameraCodecError::UnsupportedVersion;
  if (wire.pixel_format > 3u || wire.reserved != 0u) return CameraCodecError::InvalidEnum;
  const CameraFrameDescriptor parsed{
      .width = wire.width,
      .height = wire.height,
      .stride_bytes = wire.stride_bytes,
      .pixel_format = static_cast<CameraPixelFormat>(wire.pixel_format),
      .rotation_deg = wire.rotation_deg,
      .timestamp_ns = wire.timestamp_ns,
      .native_handle_id = wire.native_handle_id,
  };
  if (const CameraCodecError e = validate_frame_desc(parsed); e != CameraCodecError::Ok) return e;
  out = parsed;
  return CameraCodecError::Ok;
}

void set_vision_camera_apple_bridge(id<NveVisionCameraAppleBridge> _Nullable bridge) {
  std::lock_guard<std::mutex> lock(vision_bridge_mutex());
  vision_bridge_slot() = bridge;
  vision_bridge_generation().fetch_add(1u, std::memory_order_release);
}

id<NveVisionCameraAppleBridge> _Nullable get_vision_camera_apple_bridge() {
  std::lock_guard<std::mutex> lock(vision_bridge_mutex());
  return vision_bridge_slot();
}

namespace {

class CameraApplePlugin final : public TablePlugin {
 public:
  uint64_t table_key() const noexcept override { return NVE_TABLE_CAMERA_PREVIEW_KEY; }

  void bind(const nve::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NVE_TABLE_CAMERA_PREVIEW_DESC);
  }

  bool matches(uint32_t node_index) const noexcept override { return table_.has(node_index); }

  uint16_t subtag(uint32_t node_index) const noexcept override {
    (void)node_index;
    id<NveVisionCameraAppleBridge> b = get_vision_camera_apple_bridge();
    if (b == nil) return 0u;
    const uint32_t gen = vision_bridge_generation().load(std::memory_order_acquire);
    return static_cast<uint16_t>(1u + (gen % 0xFFFEu));
  }

  NvePlatformView *_Nullable create_view(const TablePluginContext &ctx) override {
    id<NveVisionCameraAppleBridge> b = get_vision_camera_apple_bridge();
    if (b != nil) {
      NvePlatformView *v = [b createVisionCameraViewForNodeId:ctx.node_id frame:CGRectZero];
      if (v != nil) {
        objc_setAssociatedObject(v, &kVisionBridgeAssocKey, b, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        return v;
      }
    }
    return [[NvePlatformView alloc] initWithFrame:CGRectZero];
  }

  void update_view(NvePlatformView *_Nonnull view, const TablePluginContext &ctx) override {
    id<NveVisionCameraAppleBridge> b = objc_getAssociatedObject(view, &kVisionBridgeAssocKey);
    if (b == nil) return;
    CameraPreviewProps props{};
    if (extract_camera_preview_props(table_.at(ctx.node_index), *ctx.scene, props) !=
        CameraCodecError::Ok) {
      return;
    }
    [b updateVisionCameraView:view props:props];
  }

  bool handle_command(NvePlatformView *_Nonnull view,
                      uint32_t op,
                      std::span<const uint8_t> payload,
                      const TablePluginContext &ctx) override {
    (void)ctx;
    id<NveVisionCameraAppleBridge> b = objc_getAssociatedObject(view, &kVisionBridgeAssocKey);
    if (b == nil) return false;
    CameraPreviewCommand cmd{};
    if (decode_camera_preview_command(op, payload, cmd) != CameraCodecError::Ok) return false;
    return [b dispatchVisionCameraCommand:view command:cmd] ? true : false;
  }

  void destroy_view(NvePlatformView *_Nonnull view, uint32_t node_id) override {
    (void)node_id;
    id<NveVisionCameraAppleBridge> b = objc_getAssociatedObject(view, &kVisionBridgeAssocKey);
    if (b != nil) {
      [b unmountVisionCameraView:view];
      objc_setAssociatedObject(view, &kVisionBridgeAssocKey, nil, OBJC_ASSOCIATION_ASSIGN);
    }
  }

 private:
  nve::host::BoundTable table_;
};

}  // namespace

std::shared_ptr<TablePlugin> make_camera_table_plugin() {
  return std::make_shared<CameraApplePlugin>();
}

}  // namespace nve::apple
