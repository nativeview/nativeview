// Unit tests for `nv/host/environment.hpp` (`encode_host_environment` byte layout, the
// `NV_HOST_ENVIRONMENT_MAX_TABLES` cap, `push_host_environment` routing) and
// `ComponentRegistry::table_keys` (the realized-table set the C++ hosts report).
#include <cstdlib>
#include <cstdint>
#include <memory>
#include <span>
#include <vector>

#include "../check.h"
#include "nv/host/component_registry.hpp"
#include "nv/host/environment.hpp"
#include "nv/host/private_api.h"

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

}  // namespace

int main() {
  test_encode_layout();
  test_encode_caps_at_max_tables();
  test_push_routes_window_event();
  test_registry_table_keys();
  test_private_apis_allowed();
  return g_failures == 0 ? 0 : 1;
}
