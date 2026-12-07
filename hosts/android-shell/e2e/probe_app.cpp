// Live Android Emulator E2E native app (`nv_get_interface`) for `hosts/android-shell`:
// exercises real `libnv_runtime` + `libnv_android_shell.so` JNI with leaf text, mixed text with
// child elements (+ Typography + delta update), pointer/click dispatch, vertical scroll offset,
// modal overlay + Back close-request, and `nv.native_component` (registered factory + child
// container + binary NvBinValue props update + custom event roundtrip + placeholder + unmount).
#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/generated/nv_scene_facts.generated.hpp>
#include <nv/generated/nv_tables.generated.h>
#include <nv/host/bin_codec.hpp>
#include <nv/host/nv02_writer.hpp>
#include <nv/host/owned_events.hpp>
#include <nv/native_component/nv_native_component_tables.generated.h>

#include <array>
#include <cstdint>
#include <cstdio>
#include <string>
#include <string_view>
#include <vector>

namespace {

constexpr uint32_t kRoot = 1u;
constexpr uint32_t kTitle = 2u;
constexpr uint32_t kMixed = 3u;
constexpr uint32_t kMixedBtn = 4u;
constexpr uint32_t kMixedBtnLabel = 5u;
constexpr uint32_t kScroll = 6u;
constexpr uint32_t kScrollItem = 7u;
constexpr uint32_t kOverlay = 8u;
constexpr uint32_t kOverlayText = 9u;
constexpr uint32_t kGauge = 10u;
constexpr uint32_t kGaugeChild = 11u;
constexpr uint32_t kMissing = 12u;
constexpr uint32_t kStatus = 13u;

constexpr uint32_t kOverlayOptOpen = 1u << 0u;
constexpr uint32_t kOverlayOptBackdrop = 1u << 4u;
constexpr uint32_t kOverlayOptLightDismiss = 1u << 6u;
constexpr uint32_t kOverlayOptEscape = 1u << 7u;

// 1-word `publish | no_inline_context` marker (priority 0 -> plain CONTAINER) so `kMixed` keeps
// non-inline element children alongside its own `nv.text` inside real `libnv_runtime`.
constexpr uint32_t kMixedHostDefaults[1] = {0u};
constexpr uint8_t kMixedHostEffects[1] = {0u};
constexpr NvTableDesc kMixedHostDesc = {
    0x7A4B91C2E5D803F1ULL, 0x1122334455667788ULL, "e2e.mixed_host", 14u, 1u,
    static_cast<uint16_t>(2u | (1u << 7u)), 1u, 0u, 0u, 0u, kMixedHostDefaults, kMixedHostEffects,
};

std::vector<uint8_t> encode_value_props(int64_t value) {
  nv::host::BinWriter w(32);
  const auto m = w.begin_map(1);
  w.write_map_key("value1");  // 22 + 6 = 28 bytes (exact 4-byte wire alignment for DefineResources)
  w.write_i64(value);
  w.end(m);
  const auto b = w.bytes();
  return {b.begin(), b.end()};
}

int64_t decode_tick_payload(std::span<const uint8_t> bytes) {
  if (bytes.empty()) return -1;
  nv::host::BinReader r(bytes);
  const auto map = r.begin_map();
  if (!r.ok()) return -1;
  int64_t tick = -1;
  for (uint32_t i = 0; i < map.count && r.ok(); ++i) {
    const std::string_view key = r.read_map_key();
    if (key == "tick") {
      tick = r.read_i64();
    } else {
      r.skip_value();
    }
  }
  r.end(map);
  return r.ok() ? tick : -1;
}

void set_box(nv::host::Nv02Writer& w, uint32_t node, float left, float top, float width, float height) {
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, nv::host::length_points(left));
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, nv::host::length_points(top));
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(width));
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(height));
}

struct ShellE2eApp {
  nv::host::Nv02Writer writer;
  std::vector<uint8_t> frame;
  bool initialized = false;
  bool dirty = true;
  bool overlay_open = false;
  bool scroll_requested = false;
  bool gauge_mounted = true;
  uint32_t press_count = 0u;
  uint32_t gauge_events = 0u;
  uint32_t close_events = 0u;
  int64_t gauge_value = 42;
  uint32_t next_res_id = 1u;

  std::string status_text() const {
    char buf[96];
    std::snprintf(buf, sizeof buf, "press=%u gauge=%u close=%u", press_count, gauge_events, close_events);
    return buf;
  }

  void build_initial() {
    for (uint32_t id = kRoot; id <= kStatus; ++id) writer.create(id);
    writer.set(kRoot, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(390.0f));
    writer.set(kRoot, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(560.0f));
    writer.set_children(kRoot, std::array<uint32_t, 7>{kTitle, kMixed, kScroll, kOverlay, kGauge, kMissing, kStatus});

    // 1. Plain leaf text.
    set_box(writer, kTitle, 10.0f, 10.0f, 360.0f, 28.0f);
    writer.set_str(kTitle, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "Android Shell E2E");
    writer.set_str(kTitle, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_TEST_ID, "e2e-title");

    // 2. Mixed text node WITH non-inline pressable child button.
    set_box(writer, kMixed, 10.0f, 44.0f, 360.0f, 90.0f);
    writer.attach(kMixed, kMixedHostDesc);
    writer.set_str(kMixed, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "Mixed Header");
    writer.set(kMixed, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, nv::host::rgba(16, 96, 200));
    writer.set_f32(kMixed, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 18.0f);
    writer.set(kMixed, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_WEIGHT, 700u);
    writer.set_str(kMixed, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_TEST_ID, "e2e-mixed");
    writer.set_children(kMixed, std::array<uint32_t, 1>{kMixedBtn});

    set_box(writer, kMixedBtn, 10.0f, 36.0f, 140.0f, 44.0f);
    writer.set_events(kMixedBtn, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD, NV_INTERACTION_EVENT_SET_PRESS);
    writer.set_str(kMixedBtn, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_TEST_ID, "e2e-mixed-btn");
    writer.set_children(kMixedBtn, std::array<uint32_t, 1>{kMixedBtnLabel});

    set_box(writer, kMixedBtnLabel, 8.0f, 10.0f, 120.0f, 24.0f);
    writer.set_str(kMixedBtnLabel, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "Tap Mixed");

    // 3. Vertical scroll container with tall child.
    set_box(writer, kScroll, 10.0f, 142.0f, 360.0f, 80.0f);
    writer.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
    writer.set_str(kScroll, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_TEST_ID, "e2e-scroll");
    writer.set_children(kScroll, std::array<uint32_t, 1>{kScrollItem});

    set_box(writer, kScrollItem, 0.0f, 0.0f, 360.0f, 420.0f);
    writer.set_str(kScrollItem, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "Scroll Item");

    // 4. Overlay (starts closed; opens on `open_overlay`, closes on Back `close` event).
    set_box(writer, kOverlay, 40.0f, 120.0f, 280.0f, 140.0f);
    writer.set(kOverlay, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_LAYER, NV_OVERLAY_LAYER_MODAL);
    writer.set(kOverlay, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS, 0u);
    writer.set(kOverlay, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_BACKDROP_COLOR, nv::host::rgba(0, 0, 0, 128));
    writer.set_str(kOverlay, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_TEST_ID, "e2e-overlay");
    writer.set_children(kOverlay, std::array<uint32_t, 1>{kOverlayText});

    set_box(writer, kOverlayText, 12.0f, 12.0f, 240.0f, 30.0f);
    writer.set_str(kOverlayText, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "Modal Overlay");

    // 5. Registered `nv.native_component` node with binary props + NV child.
    const auto props = encode_value_props(gauge_value);
    const uint32_t res_id = next_res_id++;
    writer.define_resource(res_id, nv::host::Key64{NV_TABLE_NATIVE_COMPONENT_PROPS_RESOURCE_KIND}, props);
    set_box(writer, kGauge, 10.0f, 232.0f, 360.0f, 70.0f);
    writer.set_str(kGauge, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_COMPONENT, "E2eGauge");
    writer.set(kGauge, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, res_id);
    writer.set_str(kGauge, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_TEST_ID, "e2e-gauge");
    writer.set_children(kGauge, std::array<uint32_t, 1>{kGaugeChild});

    set_box(writer, kGaugeChild, 8.0f, 8.0f, 180.0f, 24.0f);
    writer.set_str(kGaugeChild, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "Gauge Child");

    // 6. Unregistered `nv.native_component` node -> placeholder.
    set_box(writer, kMissing, 10.0f, 310.0f, 360.0f, 44.0f);
    writer.set_str(kMissing, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_COMPONENT, "MissingWidget");
    writer.set(kMissing, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, 0u);
    writer.set_str(kMissing, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_TEST_ID, "e2e-missing");

    // 7. Live status text.
    set_box(writer, kStatus, 10.0f, 364.0f, 360.0f, 28.0f);
    writer.set_str(kStatus, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, status_text());
    writer.set_str(kStatus, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_TEST_ID, "e2e-status");

    initialized = true;
  }

  static NvAppHandle create(uint32_t) { return new ShellE2eApp(); }
  static void destroy(NvAppHandle h) { delete static_cast<ShellE2eApp*>(h); }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto* app = static_cast<ShellE2eApp*>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    if (!app->initialized) app->build_initial();
    const auto bytes = app->writer.finish(frame_id);
    app->frame.assign(bytes.begin(), bytes.end());
    return NvBufferSlice{app->frame.data(), app->frame.size()};
  }

  static uint32_t dispatch(NvAppHandle h, NvEventBatch batch) {
    auto* app = static_cast<ShellE2eApp*>(h);
    bool close_request = false;
    for (const NvEvent& ev : nv::host::batch_events(batch)) {
      if (ev.table == NV_TABLE_INTERACTION_KEY && ev.event == NV_INTERACTION_EVENT_KEY_DOWN) {
        if (nv::host::is_close_request_key(nv::host::event_key(ev, batch))) {
          close_request = true;
        }
        continue;
      }
      if (ev.table == NV_TABLE_INTERACTION_KEY && ev.event == NV_INTERACTION_EVENT_PRESS &&
          (ev.node & 0x00FFFFFFu) == kMixedBtn) {
        app->press_count++;
        app->writer.set_str(kMixed, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT,
                            "Mixed Updated: " + std::to_string(app->press_count));
        if (app->gauge_mounted) {
          app->gauge_value = 99;
          const auto props = encode_value_props(app->gauge_value);
          const uint32_t res_id = app->next_res_id++;
          app->writer.define_resource(res_id, nv::host::Key64{NV_TABLE_NATIVE_COMPONENT_PROPS_RESOURCE_KIND}, props);
          app->writer.set(kGauge, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, res_id);
        }
        app->writer.set_str(kStatus, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, app->status_text());
        app->dirty = true;
        continue;
      }

      const std::string_view cname = nv::host::event_custom_name(ev, batch);
      if (cname == "onGaugeChange" && (ev.node & 0x00FFFFFFu) == kGauge) {
        if (decode_tick_payload(nv::host::event_custom_data(ev, batch)) == 7) {
          app->gauge_events++;
          app->writer.set_str(kStatus, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, app->status_text());
          app->dirty = true;
        }
      } else if (cname == "open_overlay") {
        app->overlay_open = true;
        app->writer.set(kOverlay, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS,
                        kOverlayOptOpen | kOverlayOptBackdrop | kOverlayOptLightDismiss | kOverlayOptEscape);
        if (!app->scroll_requested) {
          app->scroll_requested = true;
          app->writer.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_Y, 120.0f);
          app->writer.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 1u);
        }
        app->dirty = true;
      } else if (cname == "close" && app->overlay_open) {
        app->overlay_open = false;
        app->close_events++;
        app->writer.set(kOverlay, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS, 0u);
        app->writer.set_str(kStatus, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, app->status_text());
        app->dirty = true;
      } else if (cname == "unmount_gauge" && app->gauge_mounted) {
        app->gauge_mounted = false;
        app->writer.set_children(kRoot, std::array<uint32_t, 6>{kTitle, kMixed, kScroll, kOverlay, kMissing, kStatus});
        app->writer.remove(kGaugeChild);
        app->writer.remove(kGauge);
        app->dirty = true;
      }
    }
    return (app->dirty ? NV_DISPATCH_RESULT_DIRTY : 0u) |
           (close_request ? NV_DISPATCH_RESULT_CLOSE_REQUEST : 0u);
  }
};

}  // namespace

extern "C" __attribute__((visibility("default"))) const void* nv_get_interface(uint32_t id) {
  static const NvSurfaceApi kSurface{&ShellE2eApp::create, &ShellE2eApp::destroy, &ShellE2eApp::render,
                                     &ShellE2eApp::dispatch, nullptr, nullptr};
  return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
}
