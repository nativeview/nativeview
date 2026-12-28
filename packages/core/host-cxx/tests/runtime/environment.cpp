// Unit tests for `nv/host/environment.hpp` (`encode_host_environment` byte layout, the
// `NV_HOST_ENVIRONMENT_MAX_TABLES` cap, `push_host_environment` routing) and
// `ComponentRegistry::table_keys` (the realized-table set the C++ hosts report).
#include <cmath>
#include <cstdlib>
#include <cstdint>
#include <cstring>
#include <limits>
#include <memory>
#include <span>
#include <vector>

#include "../check.h"
#include "nv/host/component_registry.hpp"
#include "nv/host/environment.hpp"
#include "nv/host/private_api.h"
#include "nv/host/win32_display_corners.hpp"

namespace {

using namespace nv::host;

uint64_t read_le(const std::vector<uint8_t>& bytes, size_t at, size_t width) {
  uint64_t v = 0u;
  for (size_t i = 0; i < width; ++i) v |= static_cast<uint64_t>(bytes[at + i]) << (8u * i);
  return v;
}

void test_encode_layout() {
  const std::vector<uint64_t> keys = {0x0102030405060708ULL, 0xF0E0D0C0B0A09080ULL, 0u};
  std::vector<uint8_t> out = {0xAAu, 0xBBu};  // stale bytes are replaced, not appended to
  encode_host_environment(NV_HOST_TOOLKIT_GTK, keys, out);
  CHECK(NV_HOST_ENVIRONMENT_HEADER_BYTES == 8u);
  CHECK(out.size() == NV_HOST_ENVIRONMENT_HEADER_BYTES + 3u * 8u);
  CHECK(read_le(out, 0u, 4u) == NV_HOST_TOOLKIT_GTK);
  CHECK(read_le(out, 4u, 4u) == 3u);
  // Little-endian, byte for byte.
  const uint8_t first[8] = {0x08u, 0x07u, 0x06u, 0x05u, 0x04u, 0x03u, 0x02u, 0x01u};
  for (size_t i = 0; i < 8u; ++i) CHECK(out[NV_HOST_ENVIRONMENT_HEADER_BYTES + i] == first[i]);
  CHECK(read_le(out, 16u, 8u) == 0xF0E0D0C0B0A09080ULL);
  CHECK(read_le(out, 24u, 8u) == 0u);

  // No tables: header only, count 0.
  encode_host_environment(NV_HOST_TOOLKIT_WINUI_FABRIC, {}, out);
  CHECK(out.size() == NV_HOST_ENVIRONMENT_HEADER_BYTES);
  CHECK(read_le(out, 0u, 4u) == NV_HOST_TOOLKIT_WINUI_FABRIC);
  CHECK(read_le(out, 4u, 4u) == 0u);
}

void test_encode_caps_at_max_tables() {
  CHECK(NV_HOST_ENVIRONMENT_MAX_TABLES == 128u);
  for (const size_t n : {size_t{127}, size_t{128}, size_t{129}, size_t{300}}) {
    std::vector<uint64_t> keys(n);
    for (size_t i = 0; i < n; ++i) keys[i] = 1000u + i;
    std::vector<uint8_t> out;
    encode_host_environment(NV_HOST_TOOLKIT_QT, keys, out);
    const size_t kept = n < NV_HOST_ENVIRONMENT_MAX_TABLES ? n : NV_HOST_ENVIRONMENT_MAX_TABLES;
    CHECK(read_le(out, 4u, 4u) == kept);
    CHECK(out.size() == NV_HOST_ENVIRONMENT_HEADER_BYTES + kept * 8u);
    // The first `kept` keys survive in order; the rest are dropped.
    CHECK(read_le(out, NV_HOST_ENVIRONMENT_HEADER_BYTES + (kept - 1u) * 8u, 8u) == 1000u + kept - 1u);
  }
}

struct RecordingSession {
  mutable std::vector<uint32_t> calls;
  mutable std::vector<uint8_t> payload;
  int push_host_event(uint32_t service, uint32_t event, std::span<const uint8_t> bytes) const {
    calls = {service, event};
    payload.assign(bytes.begin(), bytes.end());
    return 7;
  }
};

void test_push_routes_window_event() {
  const RecordingSession session;
  const std::vector<uint64_t> keys = {42u};
  CHECK(push_host_environment(session, NV_HOST_TOOLKIT_WIN32, keys) == 7);
  CHECK((session.calls == std::vector<uint32_t>{NV_SERVICE_WINDOW, NV_EVENT_WINDOW_HOST_ENVIRONMENT}));
  std::vector<uint8_t> expected;
  encode_host_environment(NV_HOST_TOOLKIT_WIN32, keys, expected);
  CHECK(session.payload == expected);
}

struct Ctx {};

struct KeyedPaint final : PaintComponent<Ctx> {
  explicit KeyedPaint(uint64_t k) : key(k) {}
  uint64_t key;
  uint64_t table_key() const noexcept override { return key; }
  void prepare_batch(const SceneReader&, const SceneTables&, const TableReader&, std::span<const uint32_t>,
                     std::span<const uint32_t>, std::span<const uint32_t>, ResourceBinder&, ResourceLookup,
                     PaintInvalidator, bool) override {}
  bool paint(Ctx&, uint32_t, const NvLayoutRect&) override { return false; }
};

struct KeyedNative final : NativeViewComponent<uint32_t, Ctx> {
  explicit KeyedNative(uint64_t k) : key(k) {}
  uint64_t key;
  uint64_t table_key() const noexcept override { return key; }
  void mount_batch(Ctx&, const SceneReader&, const SceneTables&, std::span<MountItem<uint32_t>>,
                   ResourceLookup) override {}
  void sync_batch(Ctx&, const SceneReader&, const SceneTables&, const TableReader&,
                  std::span<const SyncItem<uint32_t>>, std::span<const uint32_t>) override {}
  void unmount_batch(Ctx&, std::span<UnmountItem<uint32_t>>) override {}
};

void test_registry_table_keys() {
  ComponentRegistry<Ctx, uint32_t, Ctx> reg;
  CHECK(reg.table_keys().empty());

  CHECK(reg.register_paint(std::make_unique<KeyedPaint>(10u)));
  CHECK(reg.register_native(std::make_unique<KeyedNative>(30u)));
  CHECK(reg.register_paint(std::make_unique<KeyedPaint>(20u)));
  // A table realized by both a paint and a native plugin is reported once.
  CHECK(reg.register_native(std::make_unique<KeyedNative>(10u)));
  // Re-registering a key replaces the plugin without duplicating its table.
  CHECK(reg.register_paint(std::make_unique<KeyedPaint>(20u)));
  CHECK((reg.table_keys() == std::vector<uint64_t>{10u, 20u, 30u}));

  // Split registries (Qt: paint on the host, natives per toolkit impl) chain into one set.
  ComponentRegistry<Ctx, uint32_t, Ctx> natives;
  CHECK(natives.register_native(std::make_unique<KeyedNative>(30u)));
  CHECK(natives.register_native(std::make_unique<KeyedNative>(40u)));
  CHECK((natives.table_keys(reg.table_keys()) == std::vector<uint64_t>{10u, 20u, 30u, 40u}));

  // The keys feed the encoder unchanged.
  std::vector<uint8_t> out;
  const std::vector<uint64_t> keys = natives.table_keys(reg.table_keys());
  encode_host_environment(NV_HOST_TOOLKIT_QT, keys, out);
  CHECK(read_le(out, 4u, 4u) == 4u);
  CHECK(read_le(out, NV_HOST_ENVIRONMENT_HEADER_BYTES + 3u * 8u, 8u) == 40u);
}

void test_private_apis_allowed() {
#if !defined(_WIN32)
  const char* prev = std::getenv(NV_ALLOW_PRIVATE_APIS_ENV);
  const bool had_prev = prev != nullptr;
  const std::string saved = had_prev ? std::string(prev) : std::string();
  ::unsetenv(NV_ALLOW_PRIVATE_APIS_ENV);
  CHECK(nv_private_apis_allowed() == (NV_ALLOW_PRIVATE_APIS != 0));
  ::setenv(NV_ALLOW_PRIVATE_APIS_ENV, "", 1);
  CHECK(nv_private_apis_allowed() == (NV_ALLOW_PRIVATE_APIS != 0));
  for (const char* truthy : {"1", "true", "TRUE", "yes", "on"}) {
    ::setenv(NV_ALLOW_PRIVATE_APIS_ENV, truthy, 1);
    CHECK(nv_private_apis_allowed() == (NV_ALLOW_PRIVATE_APIS != 0));
  }
  for (const char* falsy : {"0", "false", "FALSE", "no", "No", "off", "OFF"}) {
    ::setenv(NV_ALLOW_PRIVATE_APIS_ENV, falsy, 1);
    CHECK(!nv_private_apis_allowed());
  }
  if (had_prev) ::setenv(NV_ALLOW_PRIVATE_APIS_ENV, saved.c_str(), 1);
  else ::unsetenv(NV_ALLOW_PRIVATE_APIS_ENV);
#else
  CHECK(nv_private_apis_allowed() == (NV_ALLOW_PRIVATE_APIS != 0));
#endif
}

static bool corners_eq(NvDisplayCornerRadii a, NvDisplayCornerRadii b) {
  return std::memcmp(&a, &b, sizeof(NvDisplayCornerRadii)) == 0;
}

void test_mask_display_corners_for_surface() {
  const NvDisplayCornerRadii win{55.0f, 55.0f, 55.0f, 55.0f, 1u};

  // Full window keeps all four corners and continuous=1.
  CHECK(corners_eq(mask_display_corners_for_surface(win, 393.0f, 852.0f, 0.0f, 0.0f, 393.0f, 852.0f), win));

  // Titlebar-inset surface keeps only bottom corners.
  const NvDisplayCornerRadii mac{16.0f, 16.0f, 16.0f, 16.0f, 1u};
  CHECK(corners_eq(mask_display_corners_for_surface(mac, 800.0f, 600.0f, 0.0f, 28.0f, 800.0f, 572.0f),
                   NvDisplayCornerRadii{0.0f, 0.0f, 16.0f, 16.0f, 1u}));

  // Split View left half keeps TL/BL; right half keeps TR/BR.
  CHECK(corners_eq(mask_display_corners_for_surface(win, 1000.0f, 800.0f, 0.0f, 0.0f, 495.0f, 800.0f),
                   NvDisplayCornerRadii{55.0f, 0.0f, 0.0f, 55.0f, 1u}));
  CHECK(corners_eq(mask_display_corners_for_surface(win, 1000.0f, 800.0f, 505.0f, 0.0f, 495.0f, 800.0f),
                   NvDisplayCornerRadii{0.0f, 55.0f, 55.0f, 0.0f, 1u}));

  // 1.0 pt tolerance inclusive vs > 1.0 pt exclusive (all masked -> continuous forced to 0).
  CHECK(corners_eq(mask_display_corners_for_surface(win, 400.0f, 800.0f, 1.0f, 1.0f, 398.0f, 798.0f), win));
  CHECK(corners_eq(mask_display_corners_for_surface(win, 400.0f, 800.0f, 1.5f, 1.5f, 397.0f, 797.0f),
                   NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));

  // Non-finite/negative radii sanitize to +0.0; non-positive/NaN dimensions yield zeros.
  const float nan = std::numeric_limits<float>::quiet_NaN();
  const float inf = std::numeric_limits<float>::infinity();
  const NvDisplayCornerRadii dirty{nan, -4.0f, inf, -0.0f, 9u};
  CHECK(corners_eq(mask_display_corners_for_surface(dirty, 400.0f, 800.0f, 0.0f, 0.0f, 400.0f, 800.0f),
                   NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));
  CHECK(corners_eq(mask_display_corners_for_surface(win, 0.0f, 800.0f, 0.0f, 0.0f, 400.0f, 800.0f),
                   NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));
  CHECK(corners_eq(mask_display_corners_for_surface(win, 400.0f, 800.0f, 0.0f, nan, 400.0f, 800.0f),
                   NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));

  // Off-screen / dragged-past-bottom surfaces and finite-sum overflows mask non-flush corners to 0.
  CHECK(corners_eq(mask_display_corners_for_surface(win, 393.0f, 852.0f, 0.0f, 400.0f, 393.0f, 852.0f),
                   NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));
  CHECK(corners_eq(mask_display_corners_for_surface(win, 393.0f, 852.0f, -200.0f, 0.0f, 393.0f, 852.0f),
                   NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));
  const float max_f = std::numeric_limits<float>::max();
  CHECK(corners_eq(mask_display_corners_for_surface(win, 393.0f, 852.0f, max_f, 0.0f, max_f, 852.0f),
                   NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));
}

struct CornerRecordingSession {
  mutable int push_count = 0;
  mutable uint32_t last_service = 0u;
  mutable uint32_t last_event = 0u;
  mutable std::vector<uint8_t> last_payload;
  int status_to_return = 0;
  int push_host_event(uint32_t service, uint32_t event, std::span<const uint8_t> bytes) const noexcept {
    ++push_count;
    last_service = service;
    last_event = event;
    last_payload.assign(bytes.begin(), bytes.end());
    return status_to_return;
  }
};

void test_push_display_corners_encode_and_dedup() {
  CornerRecordingSession session;
  NvDisplayCornerRadii last{};

  // Pushing all-zeros when `last` is already zeros is a no-op.
  CHECK(!push_display_corners(session, NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}, &last));
  CHECK(session.push_count == 0);

  // Pushing non-zero emits exact 20-byte LE payload and updates `last`.
  const NvDisplayCornerRadii iphone{55.0f, 55.0f, 0.0f, 0.0f, 3u};
  CHECK(push_display_corners(session, iphone, &last));
  CHECK(session.push_count == 1);
  CHECK(session.last_service == NV_SERVICE_WINDOW);
  CHECK(session.last_event == NV_EVENT_WINDOW_DISPLAY_CORNERS);
  CHECK(session.last_payload.size() == NV_WINDOW_DISPLAY_CORNERS_BYTES);
  float tl = 0.0f, tr = 0.0f, br = 0.0f, bl = 0.0f;
  uint32_t cont = 0u;
  std::memcpy(&tl, session.last_payload.data() + 0u, 4u);
  std::memcpy(&tr, session.last_payload.data() + 4u, 4u);
  std::memcpy(&br, session.last_payload.data() + 8u, 4u);
  std::memcpy(&bl, session.last_payload.data() + 12u, 4u);
  std::memcpy(&cont, session.last_payload.data() + 16u, 4u);
  CHECK(tl == 55.0f && tr == 55.0f && br == 0.0f && bl == 0.0f && cont == 1u);

  // Identical payload (even with different non-zero `continuous` / `-0.0f`) is deduplicated.
  CHECK(!push_display_corners(session, NvDisplayCornerRadii{55.0f, 55.0f, -0.0f, -5.0f, 1u}, &last));
  CHECK(session.push_count == 1);

  // Failed push does not advance `last`.
  session.status_to_return = 1;
  CHECK(!push_display_corners(session, NvDisplayCornerRadii{16.0f, 16.0f, 16.0f, 16.0f, 1u}, &last));
  CHECK(session.push_count == 2);
  CHECK(last.top_left == 55.0f);

  // Succeeding later pushes and updates `last`; nullptr bypasses dedup.
  session.status_to_return = 0;
  CHECK(push_display_corners(session, NvDisplayCornerRadii{16.0f, 16.0f, 16.0f, 16.0f, 1u}, &last));
  CHECK(session.push_count == 3);
  CHECK(last.top_left == 16.0f);
  CHECK(push_display_corners(session, NvDisplayCornerRadii{16.0f, 16.0f, 16.0f, 16.0f, 1u}, nullptr));
  CHECK(session.push_count == 4);
}

void test_infer_apple_display_corners() {
  // Portrait and landscape both resolve identically.
  CHECK(corners_eq(infer_apple_display_corners(402.0f, 874.0f, 3.0f, 62.0f, false), NvDisplayCornerRadii{62.0f, 62.0f, 62.0f, 62.0f, 1u}));
  CHECK(corners_eq(infer_apple_display_corners(956.0f, 440.0f, 3.0f, 0.0f, false), NvDisplayCornerRadii{62.0f, 62.0f, 62.0f, 62.0f, 1u}));
  CHECK(corners_eq(infer_apple_display_corners(420.0f, 912.0f, 3.0f, 62.0f, false), NvDisplayCornerRadii{62.0f, 62.0f, 62.0f, 62.0f, 1u}));
  CHECK(corners_eq(infer_apple_display_corners(393.0f, 852.0f, 3.0f, 59.0f, false), NvDisplayCornerRadii{55.0f, 55.0f, 55.0f, 55.0f, 1u}));
  CHECK(corners_eq(infer_apple_display_corners(430.0f, 932.0f, 3.0f, 59.0f, false), NvDisplayCornerRadii{55.0f, 55.0f, 55.0f, 55.0f, 1u}));
  CHECK(corners_eq(infer_apple_display_corners(428.0f, 926.0f, 3.0f, 47.0f, false), NvDisplayCornerRadii{53.33f, 53.33f, 53.33f, 53.33f, 1u}));
  CHECK(corners_eq(infer_apple_display_corners(390.0f, 844.0f, 3.0f, 47.0f, false), NvDisplayCornerRadii{47.33f, 47.33f, 47.33f, 47.33f, 1u}));
  CHECK(corners_eq(infer_apple_display_corners(375.0f, 812.0f, 3.0f, 50.0f, false), NvDisplayCornerRadii{44.0f, 44.0f, 44.0f, 44.0f, 1u}));
  CHECK(corners_eq(infer_apple_display_corners(812.0f, 375.0f, 3.0f, 50.0f, false), NvDisplayCornerRadii{44.0f, 44.0f, 44.0f, 44.0f, 1u}));
  CHECK(corners_eq(infer_apple_display_corners(375.0f, 812.0f, 3.0f, 44.0f, false), NvDisplayCornerRadii{39.0f, 39.0f, 39.0f, 39.0f, 1u}));
  CHECK(corners_eq(infer_apple_display_corners(414.0f, 896.0f, 3.0f, 44.0f, false), NvDisplayCornerRadii{39.0f, 39.0f, 39.0f, 39.0f, 1u}));
  CHECK(corners_eq(infer_apple_display_corners(414.0f, 896.0f, 2.0f, 48.0f, false), NvDisplayCornerRadii{41.5f, 41.5f, 41.5f, 41.5f, 1u}));
  CHECK(corners_eq(infer_apple_display_corners(375.0f, 667.0f, 2.0f, 20.0f, false), NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));
  // iPhone Duo cover (portrait & landscape) and inner display.
  CHECK(corners_eq(infer_apple_display_corners(466.0f, 678.0f, 3.0f, 0.0f, false), NvDisplayCornerRadii{8.0f, 56.0f, 56.0f, 8.0f, 1u}));
  CHECK(corners_eq(infer_apple_display_corners(678.0f, 466.0f, 3.0f, 0.0f, false), NvDisplayCornerRadii{56.0f, 56.0f, 8.0f, 8.0f, 1u}));
  CHECK(corners_eq(infer_apple_display_corners(669.0f, 951.0f, 3.0f, 0.0f, false), NvDisplayCornerRadii{50.0f, 50.0f, 50.0f, 50.0f, 1u}));

  // Modern edge-to-edge iPads vs classic home-button iPads (including 1st/2nd-gen 12.9" iPad Pro).
  CHECK(corners_eq(infer_apple_display_corners(834.0f, 1194.0f, 2.0f, 24.0f, true), NvDisplayCornerRadii{18.0f, 18.0f, 18.0f, 18.0f, 1u}));
  CHECK(corners_eq(infer_apple_display_corners(820.0f, 1180.0f, 2.0f, 0.0f, true, 20.0f), NvDisplayCornerRadii{18.0f, 18.0f, 18.0f, 18.0f, 1u}));
  CHECK(corners_eq(infer_apple_display_corners(1024.0f, 1366.0f, 2.0f, 20.0f, true, 0.0f), NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));
  CHECK(corners_eq(infer_apple_display_corners(1024.0f, 1366.0f, 2.0f, 20.0f, true, 20.0f), NvDisplayCornerRadii{18.0f, 18.0f, 18.0f, 18.0f, 1u}));
  CHECK(corners_eq(infer_apple_display_corners(1024.0f, 1366.0f, 2.0f, 24.0f, true, 0.0f), NvDisplayCornerRadii{18.0f, 18.0f, 18.0f, 18.0f, 1u}));
  CHECK(corners_eq(infer_apple_display_corners(768.0f, 1024.0f, 2.0f, 20.0f, true), NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));
  CHECK(corners_eq(infer_apple_display_corners(834.0f, 1194.0f, 2.0f, 0.0f, true), NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));

  // Apple Watch cases backed by NV_APPLE_WATCH_CORNER_TABLE.
  CHECK(corners_eq(infer_apple_watch_display_corners(136.0f, 170.0f), NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));
  CHECK(corners_eq(infer_apple_watch_display_corners(156.0f, 195.0f), NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));
  CHECK(corners_eq(infer_apple_watch_display_corners(162.0f, 197.0f), NvDisplayCornerRadii{34.0f, 34.0f, 34.0f, 34.0f, 1u}));
  CHECK(corners_eq(infer_apple_watch_display_corners(176.0f, 215.0f), NvDisplayCornerRadii{40.0f, 40.0f, 40.0f, 40.0f, 1u}));
  CHECK(corners_eq(infer_apple_watch_display_corners(184.0f, 224.0f), NvDisplayCornerRadii{38.0f, 38.0f, 38.0f, 38.0f, 1u}));
  CHECK(corners_eq(infer_apple_watch_display_corners(187.0f, 223.0f), NvDisplayCornerRadii{45.0f, 45.0f, 45.0f, 45.0f, 1u}));
  CHECK(corners_eq(infer_apple_watch_display_corners(198.0f, 242.0f), NvDisplayCornerRadii{43.0f, 43.0f, 43.0f, 43.0f, 1u}));
  CHECK(corners_eq(infer_apple_watch_display_corners(208.0f, 248.0f), NvDisplayCornerRadii{49.0f, 49.0f, 49.0f, 49.0f, 1u}));
  CHECK(corners_eq(infer_apple_watch_display_corners(205.0f, 251.0f), NvDisplayCornerRadii{46.0f, 46.0f, 46.0f, 46.0f, 1u}));
}

void test_resolve_win32_and_macos_corner_radii() {
  // Windows 11 DWMWA_WINDOW_CORNER_PREFERENCE rules.
  CHECK(resolve_win32_corner_radius(0u, true, true, false, false) == 8.0f);
  CHECK(resolve_win32_corner_radius(0u, true, false, false, false) == 0.0f);
  CHECK(resolve_win32_corner_radius(1u, true, true, false, false) == 0.0f);
  CHECK(resolve_win32_corner_radius(2u, true, false, false, false) == 8.0f);
  CHECK(resolve_win32_corner_radius(3u, true, false, false, false) == 4.0f);
  CHECK(resolve_win32_corner_radius(4u, true, true, false, false) == 0.0f);
  CHECK(resolve_win32_corner_radius(2u, false, true, false, false) == 0.0f);
  CHECK(resolve_win32_corner_radius(2u, true, true, true, false) == 0.0f);
  CHECK(resolve_win32_corner_radius(2u, true, true, false, true) == 0.0f);

  // macOS window rules (borderless vs titled vs HUD vs fullscreen vs Tahoe).
  CHECK(corners_eq(infer_macos_window_display_corners(true, false, true, 16.0f, 26), NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));
  CHECK(corners_eq(infer_macos_window_display_corners(false, true, false, 0.0f, 26), NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));
  CHECK(corners_eq(infer_macos_window_display_corners(false, true, false, 12.0f, 15), NvDisplayCornerRadii{12.0f, 12.0f, 12.0f, 12.0f, 1u}));
  CHECK(corners_eq(infer_macos_window_display_corners(false, false, true, 0.0f, 26), NvDisplayCornerRadii{16.0f, 16.0f, 16.0f, 16.0f, 1u}));
  CHECK(corners_eq(infer_macos_window_display_corners(false, false, true, 0.0f, 15), NvDisplayCornerRadii{10.0f, 10.0f, 10.0f, 10.0f, 1u}));
  CHECK(corners_eq(infer_macos_window_display_corners(false, false, true, 0.0f, 10), NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));
}

}  // namespace

int main() {
  test_encode_layout();
  test_encode_caps_at_max_tables();
  test_push_routes_window_event();
  test_registry_table_keys();
  test_private_apis_allowed();
  test_mask_display_corners_for_surface();
  test_push_display_corners_encode_and_dedup();
  test_infer_apple_display_corners();
  test_resolve_win32_and_macos_corner_radii();
  return g_failures == 0 ? 0 : 1;
}
