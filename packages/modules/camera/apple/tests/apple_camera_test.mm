#import <AppKit/AppKit.h>
#import "NveAppleCamera.h"

#include <nve/camera/nve_camera_tables.generated.h>
#include <nve/host/table_word.h>

#include <array>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <optional>
#include <string_view>
#include <vector>

#define NVE_CHECK(expr)                                                           \
  do {                                                                            \
    if (!(expr)) {                                                                \
      std::fprintf(stderr, "NVE_CHECK failed at %s:%d: %s\n", __FILE__, __LINE__, \
                   #expr);                                                        \
      std::abort();                                                               \
    }                                                                             \
  } while (false)

@interface MockVisionCameraBridge : NSObject <NveVisionCameraAppleBridge>
@property (nonatomic) NSUInteger createCount;
@property (nonatomic) NSUInteger updateCount;
@property (nonatomic) NSUInteger commandCount;
@property (nonatomic) NSUInteger unmountCount;
@property (nonatomic) nve::apple::CameraPreviewFacing lastFacing;
@property (nonatomic) nve::apple::TorchMode lastTorch;
@property (nonatomic) float lastZoom;
@property (nonatomic) uint32_t lastEventMask;
@property (nonatomic) nve::apple::CameraPreviewCommandKind lastCommandKind;
@property (nonatomic, copy, nullable) NSString *lastDeviceId;
@property (nonatomic, copy, nullable) NSString *lastRecordingPath;
@end

@implementation MockVisionCameraBridge
- (NvePlatformView *)createVisionCameraViewForNodeId:(uint32_t)nodeId frame:(CGRect)frame {
  (void)nodeId;
  ++self.createCount;
  return [[NSView alloc] initWithFrame:frame];
}
- (void)updateVisionCameraView:(NvePlatformView *)view
                         props:(const nve::apple::CameraPreviewProps &)props {
  (void)view;
  ++self.updateCount;
  self.lastFacing = props.facing;
  self.lastTorch = props.torch;
  self.lastZoom = props.zoom;
  self.lastEventMask = props.event_mask;
  self.lastDeviceId = props.device_id ? nve::apple::nsstring_from_utf8_or_empty(*props.device_id) : nil;
}
- (BOOL)dispatchVisionCameraCommand:(NvePlatformView *)view
                            command:(const nve::apple::CameraPreviewCommand &)cmd {
  (void)view;
  ++self.commandCount;
  self.lastCommandKind = cmd.kind;
  if (cmd.kind == nve::apple::CameraPreviewCommandKind::SwitchFacing) {
    self.lastFacing = cmd.facing;
  } else if (cmd.kind == nve::apple::CameraPreviewCommandKind::StartRecording) {
    self.lastRecordingPath = nve::apple::nsstring_from_utf8_or_empty(cmd.output_path);
  }
  return YES;
}
- (void)unmountVisionCameraView:(NvePlatformView *)view {
  (void)view;
  ++self.unmountCount;
}
@end

namespace {

std::vector<uint8_t> bytes_f32(float v) {
  std::vector<uint8_t> out(sizeof(float));
  std::memcpy(out.data(), &v, sizeof(v));
  return out;
}

std::vector<uint8_t> bytes_f32_pair(float a, float b) {
  std::vector<uint8_t> out(2u * sizeof(float));
  std::memcpy(out.data(), &a, sizeof(a));
  std::memcpy(out.data() + sizeof(float), &b, sizeof(b));
  return out;
}

void write_field_bits(uint32_t *words, size_t count, NveFieldSpec f, uint32_t val) {
  NVE_CHECK(f.word < count);
  const uint32_t mask = f.bits >= 32u ? ~uint32_t{0} : ((uint32_t{1} << f.bits) - 1u) << f.shift;
  words[f.word] = (words[f.word] & ~mask) | ((val << f.shift) & mask);
}

struct SyntheticCameraScene {
  std::array<NveNodeRow, 3> rows{};
  std::array<NveLayoutRect, 3> rects{};
  std::array<uint32_t, 5> table_words{};
  std::array<uint32_t, 1> owners{2u};
  std::array<uint32_t, 1> dir{0u};
  std::array<uint32_t, NVE_ROW_INDEX_PAGE_LEN> page{};
  NveTableView table_view{};
  std::string text_slab;
  NveSceneView raw{};

  nve::host::SceneReader open(std::string_view device_id,
                              uint32_t facing,
                              uint32_t torch,
                              uint32_t stab,
                              bool hdr,
                              bool fp,
                              bool audio,
                              bool active,
                              uint16_t fps,
                              float zoom,
                              uint32_t event_mask) {
    rows = {};
    rows[1].flags = NVE_NODE_ROW_FLAG_LIVE;
    rows[2].flags = NVE_NODE_ROW_FLAG_LIVE;
    rows[2].parent = 1u;

    text_slab.assign(device_id);
    std::memcpy(table_words.data(), NVE_TABLE_CAMERA_PREVIEW_DEFAULTS, sizeof(table_words));
    table_words[NVE_TABLE_CAMERA_PREVIEW_EVENTS_WORD] = event_mask;
    table_words[NVE_TABLE_CAMERA_PREVIEW_DEVICE_ID.word] = 0u;
    table_words[NVE_TABLE_CAMERA_PREVIEW_DEVICE_ID.word + 1u] =
        static_cast<uint32_t>(text_slab.size());
    write_field_bits(table_words.data(), table_words.size(), NVE_TABLE_CAMERA_PREVIEW_FACING, facing);
    write_field_bits(table_words.data(), table_words.size(), NVE_TABLE_CAMERA_PREVIEW_TORCH, torch);
    write_field_bits(table_words.data(), table_words.size(), NVE_TABLE_CAMERA_PREVIEW_STABILIZATION, stab);
    write_field_bits(table_words.data(), table_words.size(), NVE_TABLE_CAMERA_PREVIEW_HDR, hdr ? 1u : 0u);
    write_field_bits(table_words.data(), table_words.size(),
                     NVE_TABLE_CAMERA_PREVIEW_ENABLE_FRAME_PROCESSOR, fp ? 1u : 0u);
    write_field_bits(table_words.data(), table_words.size(), NVE_TABLE_CAMERA_PREVIEW_AUDIO, audio ? 1u : 0u);
    write_field_bits(table_words.data(), table_words.size(), NVE_TABLE_CAMERA_PREVIEW_ACTIVE, active ? 1u : 0u);
    write_field_bits(table_words.data(), table_words.size(), NVE_TABLE_CAMERA_PREVIEW_FPS, fps);
    uint32_t zoom_bits = 0u;
    std::memcpy(&zoom_bits, &zoom, sizeof(zoom_bits));
    write_field_bits(table_words.data(), table_words.size(), NVE_TABLE_CAMERA_PREVIEW_ZOOM, zoom_bits);

    page.fill(0u);
    page[2u] = 1u;  // row 0 + 1

    table_view = {};
    table_view.key_lo = static_cast<uint32_t>(NVE_TABLE_CAMERA_PREVIEW_KEY & 0xFFFFFFFFu);
    table_view.key_hi = static_cast<uint32_t>((NVE_TABLE_CAMERA_PREVIEW_KEY >> 32u) & 0xFFFFFFFFu);
    table_view.slot = 0u;
    table_view.words = NVE_TABLE_CAMERA_PREVIEW_WORDS;
    table_view.row_count = 1u;
    table_view.row_index_dir_len = 1u;
    table_view.row_index_page_count = 1u;
    table_view.rows = table_words.data();
    table_view.owners = owners.data();
    table_view.row_index_dir = dir.data();
    table_view.row_index_pages = page.data();

    raw = {};
    raw.schema_hash = NVE_RUNTIME_SCHEMA_HASH;
    raw.frame_id = 1u;
    raw.scene_epoch = 1u;
    raw.node_capacity = static_cast<uint32_t>(rows.size());
    raw.text_slab_len = static_cast<uint32_t>(text_slab.size());
    raw.table_count = 1u;
    raw.rows = rows.data();
    raw.rects = rects.data();
    raw.text_slab = text_slab.empty() ? nullptr : reinterpret_cast<const uint8_t *>(text_slab.data());
    raw.tables = &table_view;

    nve::host::SceneError err = nve::host::SceneError::NullView;
    auto reader =
        nve::host::SceneReader::open(&raw, nve::host::Key64{NVE_RUNTIME_SCHEMA_HASH}, &err);
    NVE_CHECK(reader.has_value() && err == nve::host::SceneError::None);
    return *reader;
  }
};

}  // namespace

int main() {
  @autoreleasepool {
    using nve::apple::CameraCodecError;

    // 1. NVCF 40-byte wire layout + validation edge cases.
    nve::apple::CameraFrameDescriptor fd{};
    fd.width = 1920u;
    fd.height = 1080u;
    fd.stride_bytes = 7680u;
    fd.pixel_format = nve::apple::CameraPixelFormat::Bgra8888;
    fd.rotation_deg = 90u;
    fd.timestamp_ns = 0x1122334455667788ULL;
    fd.native_handle_id = 0xCAFEBABE12345678ULL;
    std::array<uint8_t, nve::apple::kCameraFrameDescriptorSize> wire{};
    NVE_CHECK(nve::apple::encode_camera_frame_descriptor(fd, wire) == CameraCodecError::Ok);
    NVE_CHECK(wire[0] == 'N' && wire[1] == 'V' && wire[2] == 'C' && wire[3] == 'F');
    NVE_CHECK(wire[4] == 1u && wire[5] == 1u && wire[6] == 90u && wire[7] == 0u);
    nve::apple::CameraFrameDescriptor parsedFd{};
    NVE_CHECK(nve::apple::decode_camera_frame_descriptor(wire, parsedFd) == CameraCodecError::Ok);
    NVE_CHECK(parsedFd.width == 1920u && parsedFd.height == 1080u && parsedFd.stride_bytes == 7680u);
    NVE_CHECK(parsedFd.pixel_format == nve::apple::CameraPixelFormat::Bgra8888);
    NVE_CHECK(parsedFd.rotation_deg == 90u && parsedFd.timestamp_ns == fd.timestamp_ns);
    NVE_CHECK(parsedFd.native_handle_id == fd.native_handle_id);

    auto badMagic = wire;
    badMagic[0] = 'X';
    NVE_CHECK(nve::apple::decode_camera_frame_descriptor(badMagic, parsedFd) == CameraCodecError::InvalidMagic);
    auto badReserved = wire;
    badReserved[20] = 1u;
    NVE_CHECK(nve::apple::decode_camera_frame_descriptor(badReserved, parsedFd) == CameraCodecError::InvalidEnum);
    auto badRot = wire;
    badRot[6] = 45u;
    NVE_CHECK(nve::apple::decode_camera_frame_descriptor(badRot, parsedFd) == CameraCodecError::InvalidEnum);
    NVE_CHECK(nve::apple::decode_camera_frame_descriptor(std::span<const uint8_t>(wire.data(), 39u), parsedFd) ==
              CameraCodecError::Truncated);

    // 2. BoundTable prop extraction + invalid field validation.
    SyntheticCameraScene synth;
    {
      const auto scene = synth.open("", 0u, 0u, 0u, false, false, false, true, 30u, 1.0f, 0u);
      nve::host::BoundTable bt;
      bt.bind(scene, NVE_TABLE_CAMERA_PREVIEW_DESC);
      nve::apple::CameraPreviewProps props{};
      NVE_CHECK(nve::apple::extract_camera_preview_props(bt.at(2u), scene, props) == CameraCodecError::InvalidEnum);
    }
    {
      const auto scene = synth.open("", 1u, 0u, 0u, false, false, false, true, 241u, 1.0f, 0u);
      nve::host::BoundTable bt;
      bt.bind(scene, NVE_TABLE_CAMERA_PREVIEW_DESC);
      nve::apple::CameraPreviewProps props{};
      NVE_CHECK(nve::apple::extract_camera_preview_props(bt.at(2u), scene, props) == CameraCodecError::InvalidEnum);
    }
    {
      const auto scene = synth.open("", 1u, 0u, 0u, false, false, false, true, 30u, 0.0f, 0u);
      nve::host::BoundTable bt;
      bt.bind(scene, NVE_TABLE_CAMERA_PREVIEW_DESC);
      nve::apple::CameraPreviewProps props{};
      NVE_CHECK(nve::apple::extract_camera_preview_props(bt.at(2u), scene, props) == CameraCodecError::TypeMismatch);
    }

    // 3. Compact LE command decoding & validation.
    {
      nve::apple::CameraPreviewCommand cmd{};
      const uint8_t badFacing[1] = {0u};
      NVE_CHECK(nve::apple::decode_camera_preview_command(1u, badFacing, cmd) == CameraCodecError::InvalidEnum);
      const uint8_t badTorch[1] = {3u};
      NVE_CHECK(nve::apple::decode_camera_preview_command(2u, badTorch, cmd) == CameraCodecError::InvalidEnum);
      NVE_CHECK(nve::apple::decode_camera_preview_command(3u, bytes_f32(-1.0f), cmd) ==
                CameraCodecError::TypeMismatch);
      NVE_CHECK(nve::apple::decode_camera_preview_command(4u, bytes_f32_pair(1.5f, 0.5f), cmd) ==
                CameraCodecError::TypeMismatch);
      const uint8_t badPhoto[2] = {101u, 0u};
      NVE_CHECK(nve::apple::decode_camera_preview_command(5u, badPhoto, cmd) == CameraCodecError::InvalidEnum);
      const uint8_t badUtf8[2] = {0xFFu, 0xFEu};
      NVE_CHECK(nve::apple::decode_camera_preview_command(6u, badUtf8, cmd) == CameraCodecError::TypeMismatch);
      const uint8_t extra[1] = {1u};
      NVE_CHECK(nve::apple::decode_camera_preview_command(7u, extra, cmd) == CameraCodecError::TrailingBytes);
      NVE_CHECK(nve::apple::decode_camera_preview_command(99u, {}, cmd) == CameraCodecError::UnknownCommandOpcode);
    }

    // 4. TablePlugin fallback container when bridge == nil, then pluggable VisionCamera bridge.
    nve::apple::set_vision_camera_apple_bridge(nil);
    auto plugin = nve::apple::make_camera_table_plugin();
    NVE_CHECK(plugin->table_key() == NVE_TABLE_CAMERA_PREVIEW_KEY);

    const auto scene = synth.open("cam-back-0", 2u, 1u, 1u, false, false, true, true, 30u, 1.75f,
                                  NVE_CAMERA_PREVIEW_EVENT_SET_READY | NVE_CAMERA_PREVIEW_EVENT_SET_FRAME);
    plugin->bind(scene);
    NVE_CHECK(plugin->matches(2u));
    NVE_CHECK(!plugin->matches(1u));
    NVE_CHECK(plugin->subtag(2u) == 0u);

    nve::apple::TablePluginContext ctx{&scene, nullptr, nullptr, nil, nil, 2u, 2u};
    NSView *fallbackView = plugin->create_view(ctx);
    NVE_CHECK(fallbackView != nil);
    plugin->update_view(fallbackView, ctx);
    const uint8_t switchExt[1] = {3u};
    NVE_CHECK(!plugin->handle_command(fallbackView, 1u, switchExt, ctx));
    plugin->destroy_view(fallbackView, 2u);

    MockVisionCameraBridge *mockBridge = [[MockVisionCameraBridge alloc] init];
    nve::apple::set_vision_camera_apple_bridge(mockBridge);
    NVE_CHECK(nve::apple::get_vision_camera_apple_bridge() == mockBridge);
    NVE_CHECK(plugin->subtag(2u) != 0u);

    NSView *liveView = plugin->create_view(ctx);
    NVE_CHECK(liveView != nil);
    plugin->update_view(liveView, ctx);
    NVE_CHECK(mockBridge.createCount == 1u && mockBridge.updateCount == 1u);
    NVE_CHECK(mockBridge.lastFacing == nve::apple::CameraPreviewFacing::Front);
    NVE_CHECK(mockBridge.lastTorch == nve::apple::TorchMode::On);
    NVE_CHECK(std::fabs(mockBridge.lastZoom - 1.75f) < 1e-4f);
    NVE_CHECK([mockBridge.lastDeviceId isEqualToString:@"cam-back-0"]);
    NVE_CHECK(mockBridge.lastEventMask ==
              (NVE_CAMERA_PREVIEW_EVENT_SET_READY | NVE_CAMERA_PREVIEW_EVENT_SET_FRAME));

    const uint8_t setTorch[1] = {1u};
    const uint8_t capture[2] = {85u, 2u};
    const std::string_view recPath = "/tmp/vc.mp4";
    NVE_CHECK(plugin->handle_command(liveView, 1u, switchExt, ctx));
    NVE_CHECK(plugin->handle_command(liveView, 2u, setTorch, ctx));
    NVE_CHECK(plugin->handle_command(liveView, 3u, bytes_f32(3.25f), ctx));
    NVE_CHECK(!plugin->handle_command(liveView, 3u, bytes_f32(-2.0f), ctx));
    NVE_CHECK(plugin->handle_command(liveView, 4u, bytes_f32_pair(0.25f, 0.75f), ctx));
    NVE_CHECK(plugin->handle_command(liveView, 5u, capture, ctx));
    NVE_CHECK(plugin->handle_command(
        liveView, 6u,
        std::span<const uint8_t>(reinterpret_cast<const uint8_t *>(recPath.data()), recPath.size()),
        ctx));
    NVE_CHECK(plugin->handle_command(liveView, 7u, {}, ctx));
    NVE_CHECK(mockBridge.commandCount == 7u);
    NVE_CHECK(mockBridge.lastFacing == nve::apple::CameraPreviewFacing::External);
    NVE_CHECK([mockBridge.lastRecordingPath isEqualToString:@"/tmp/vc.mp4"]);

    plugin->destroy_view(liveView, 2u);
    NVE_CHECK(mockBridge.unmountCount == 1u);

    nve::apple::set_vision_camera_apple_bridge(nil);
    NVE_CHECK(plugin->subtag(2u) == 0u);

    std::puts("nve_apple_camera_test: ALL PASSED");
  }
  return 0;
}
