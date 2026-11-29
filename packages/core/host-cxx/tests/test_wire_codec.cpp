#include <cassert>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <string>
#include <vector>

#include <nve/host/direct_hybrid.hpp>
#include <nve/host/wire_codec.hpp>

using namespace nve::host;

int main() {
  // WireWriter / WireReader round-trip including canonical floats & UTF-8
  WireWriter w;
  w.put_bool(false);
  w.put_bool(true);
  w.put_u8(0x7Fu);
  w.put_u16(0xBEEFu);
  w.put_u32(0xDEADBEEFu);
  w.put_i32(-42);
  w.put_u64(0x0102030405060708ULL);
  w.put_i64(-123456789012345LL);
  w.put_f32(-0.0f);
  w.put_f64(std::nan("1"));
  w.put_str("hello 🌍");
  const std::vector<uint8_t> raw = {1, 2, 3, 4};
  w.put_bytes(raw);
  assert(w.ok());

  WireReader r(w.bytes());
  assert(r.read_bool() == false);
  assert(r.read_bool() == true);
  assert(r.read_u8() == 0x7Fu);
  assert(r.read_u16() == 0xBEEFu);
  assert(r.read_u32() == 0xDEADBEEFu);
  assert(r.read_i32() == -42);
  assert(r.read_u64() == 0x0102030405060708ULL);
  assert(r.read_i64() == -123456789012345LL);
  const float f32 = r.read_f32();
  assert(std::bit_cast<uint32_t>(f32) == 0u);  // -0.0 canonicalized to +0.0
  const double f64 = r.read_f64();
  assert(std::bit_cast<uint64_t>(f64) == 0x7FF8000000000000ULL);
  assert(r.read_str() == "hello 🌍");
  const auto got_raw = r.read_bytes();
  assert(got_raw.size() == 4 && got_raw[3] == 4);
  assert(r.require_end());

  // Strict bool & trailing bytes rejection
  const uint8_t bad_bool[1] = {2};
  WireReader rb(bad_bool);
  (void)rb.read_bool();
  assert(!rb.ok() && rb.error() == WireError::BadBool);

  const uint8_t trailing[2] = {1, 0};
  WireReader rt(trailing);
  assert(rt.read_bool());
  assert(!rt.require_end() && rt.error() == WireError::TrailingBytes);

  // BytesSinkCollector Delta 2.1 enforcement
  BytesSinkCollector ok_sink;
  assert(invoke_str_sink(&BytesSinkCollector::callback, &ok_sink, "abc") == NVE_MOD_OK);
  assert(ok_sink.called() && !ok_sink.violated());
  assert(ok_sink.take_string() == "abc");

  // Duplicate call triggers violation
  BytesSinkCollector::callback(&ok_sink, nullptr, 0);
  assert(ok_sink.violated());

  // Corrupt (nullptr, >0) triggers violation
  BytesSinkCollector bad_sink;
  BytesSinkCollector::callback(&bad_sink, nullptr, 8);
  assert(bad_sink.violated());

  // SurfaceToken canonicalization
  const auto nul = canonicalize_surface_token(NveSurfaceToken{0u, 99u});
  assert(nul.surface_id == 0u && nul.reload_gen == 0u);
  const auto live = canonicalize_surface_token(NveSurfaceToken{5u, 2u});
  assert(live.surface_id == 5u && live.reload_gen == 2u);

  // WireOptionAsyncRegistry: explicit request_id round-trip (Some / None / negative err /
  // unknown positive status -> NVE_MOD_CODEC / corrupt slice -> NVE_MOD_CODEC / cancel).
  struct Capture {
    int calls = 0;
    uint64_t req_id = 0;
    int32_t status = 0;
    std::vector<uint8_t> payload;
  };
  auto capture_done = [](void* ctx, uint64_t req_id, int32_t status, const uint8_t* ptr, size_t len) noexcept {
    auto* cap = static_cast<Capture*>(ctx);
    cap->calls += 1;
    cap->req_id = req_id;
    cap->status = status;
    cap->payload.assign(len ? ptr : nullptr, len ? ptr + len : nullptr);
  };

  auto& reg = WireOptionAsyncRegistry::global();
  // 1. Ok(Some("hi")) preserves exact request_id and prefixes 0x01.
  {
    Capture cap{};
    const uint64_t id = 0x1122334455667788ULL;
    reg.insert(id, capture_done, &cap);
    const uint8_t hi[2] = {'h', 'i'};
    WireOptionAsyncRegistry::trampoline(nullptr, id, NVE_MOD_OK, hi, 2u);
    assert(cap.calls == 1 && cap.req_id == id && cap.status == NVE_MOD_OK);
    assert(cap.payload.size() == 3u && cap.payload[0] == 1u && cap.payload[1] == 'h' && cap.payload[2] == 'i');
  }
  // 2. OkNone -> [0x00] with exact request_id.
  {
    Capture cap{};
    const uint64_t id = 0x2233445566778899ULL;
    reg.insert(id, capture_done, &cap);
    WireOptionAsyncRegistry::trampoline(nullptr, id, NVE_MOD_OK_NONE, nullptr, 0u);
    assert(cap.calls == 1 && cap.req_id == id && cap.status == NVE_MOD_OK);
    assert(cap.payload.size() == 1u && cap.payload[0] == 0u);
  }
  // 3. Unknown positive status (+42) must map to NVE_MOD_CODEC (never NVE_MOD_OK).
  {
    Capture cap{};
    const uint64_t id = 0x33445566778899AAULL;
    reg.insert(id, capture_done, &cap);
    const uint8_t bogus[2] = {0xAAu, 0xBBu};
    WireOptionAsyncRegistry::trampoline(nullptr, id, 42, bogus, 2u);
    assert(cap.calls == 1 && cap.req_id == id && cap.status == NVE_MOD_CODEC);
    assert(cap.payload.empty());
  }
  // 4. Corrupt (nullptr, len > 0) with NVE_MOD_OK maps to NVE_MOD_CODEC.
  {
    Capture cap{};
    const uint64_t id = 0x445566778899AABBULL;
    reg.insert(id, capture_done, &cap);
    WireOptionAsyncRegistry::trampoline(nullptr, id, NVE_MOD_OK, nullptr, 8u);
    assert(cap.calls == 1 && cap.req_id == id && cap.status == NVE_MOD_CODEC);
    assert(cap.payload.empty());
  }
  // 5. Negative error forwarded verbatim; cancel suppresses late delivery.
  {
    Capture cap{};
    const uint64_t id = 0x5566778899AABBCCULL;
    reg.insert(id, capture_done, &cap);
    WireOptionAsyncRegistry::trampoline(nullptr, id, NVE_MOD_PERMISSION_DENIED, nullptr, 0u);
    assert(cap.calls == 1 && cap.req_id == id && cap.status == NVE_MOD_PERMISSION_DENIED);
  }
  {
    Capture cap{};
    const uint64_t id = 0x66778899AABBCCDDULL;
    reg.insert(id, capture_done, &cap);
    reg.cancel(id);
    WireOptionAsyncRegistry::trampoline(nullptr, id, NVE_MOD_OK, nullptr, 0u);
    assert(cap.calls == 0);
  }
  // Verify NveDirectWireBridgeFn carries explicit uint64_t request_id parameter.
  NveDirectWireBridgeFn bridge_sig_check =
      +[](const void*, NveSurfaceToken, uint64_t req_id, uint32_t, const uint8_t*, size_t,
          NveAsyncBytesDone done, void* ctx) -> int32_t {
        invoke_async_done(done, ctx, req_id, NVE_MOD_OK, {});
        return NVE_MOD_OK;
      };
  {
    Capture cap{};
    const uint64_t id = 0xCAFEBABE12345678ULL;
    assert(bridge_sig_check(nullptr, NveSurfaceToken{0u, 0u}, id, 1u, nullptr, 0u, capture_done, &cap) == NVE_MOD_OK);
    assert(cap.calls == 1 && cap.req_id == id && cap.status == NVE_MOD_OK);
  }

  return 0;
}
