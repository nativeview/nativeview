#include <cassert>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <string>
#include <vector>

#include <nv/host/direct_hybrid.hpp>
#include <nv/host/wire_codec.hpp>

using namespace nv::host;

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
  assert(invoke_str_sink(&BytesSinkCollector::callback, &ok_sink, "abc") == NV_MOD_OK);
  assert(ok_sink.called() && !ok_sink.violated());
  assert(ok_sink.take_string() == "abc");

  // Duplicate call triggers violation
  BytesSinkCollector::callback(&ok_sink, nullptr, 0);
  assert(ok_sink.violated());

  // Corrupt (nullptr, >0) triggers violation
  BytesSinkCollector bad_sink;
  BytesSinkCollector::callback(&bad_sink, nullptr, 8);
  assert(bad_sink.violated());

  // BorrowedBytesSink / invoke_borrow zero-copy & Delta 2.1 enforcement under ASan/UBSan
  {
    const std::string_view src = "borrowed-direct-ffi-payload";
    const uint8_t* seen_ptr = nullptr;
    size_t seen_len = 0u;
    const int32_t st = invoke_borrow(
        [&](NvBytesSink cb, void* ctx) { return invoke_str_sink(cb, ctx, src); },
        [&](std::span<const uint8_t> view) {
          seen_ptr = view.data();
          seen_len = view.size();
        });
    assert(st == NV_MOD_OK);
    assert(seen_ptr == reinterpret_cast<const uint8_t*>(src.data()) && seen_len == src.size());

    // Duplicate & re-entrant calls rejected
    int visit_count = 0;
    const int32_t dup_st = invoke_borrow(
        [&](NvBytesSink cb, void* ctx) {
          (void)invoke_str_sink(cb, ctx, src);
          (void)invoke_str_sink(cb, ctx, src);
          return NV_MOD_OK;
        },
        [&](std::span<const uint8_t>) { ++visit_count; });
    assert(dup_st == NV_MOD_CODEC && visit_count == 1);

    // Exception thrown inside visitor is caught inside noexcept callback and rethrown after C call
    bool caught_direct = false;
    try {
      (void)invoke_borrow(
          [&](NvBytesSink cb, void* ctx) { return invoke_str_sink(cb, ctx, src); },
          [](std::span<const uint8_t>) { throw DirectError(NV_MOD_CODEC, "visitor boom"); });
    } catch (const DirectError& e) {
      caught_direct = (e.code() == NV_MOD_CODEC);
    }
    assert(caught_direct);
  }

  // SurfaceToken canonicalization
  const auto nul = canonicalize_surface_token(NvSurfaceToken{0u, 99u});
  assert(nul.surface_id == 0u && nul.reload_gen == 0u);
  const auto live = canonicalize_surface_token(NvSurfaceToken{5u, 2u});
  assert(live.surface_id == 5u && live.reload_gen == 2u);

  // WireOptionAsyncRegistry: explicit request_id round-trip (Some / None / negative err /
  // unknown positive status -> NV_MOD_CODEC / corrupt slice -> NV_MOD_CODEC / cancel).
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
    WireOptionAsyncRegistry::trampoline(nullptr, id, NV_MOD_OK, hi, 2u);
    assert(cap.calls == 1 && cap.req_id == id && cap.status == NV_MOD_OK);
    assert(cap.payload.size() == 3u && cap.payload[0] == 1u && cap.payload[1] == 'h' && cap.payload[2] == 'i');
  }
  // 2. OkNone -> [0x00] with exact request_id.
  {
    Capture cap{};
    const uint64_t id = 0x2233445566778899ULL;
    reg.insert(id, capture_done, &cap);
    WireOptionAsyncRegistry::trampoline(nullptr, id, NV_MOD_OK_NONE, nullptr, 0u);
    assert(cap.calls == 1 && cap.req_id == id && cap.status == NV_MOD_OK);
    assert(cap.payload.size() == 1u && cap.payload[0] == 0u);
  }
  // 3. Unknown positive status (+42) must map to NV_MOD_CODEC (never NV_MOD_OK).
  {
    Capture cap{};
    const uint64_t id = 0x33445566778899AAULL;
    reg.insert(id, capture_done, &cap);
    const uint8_t bogus[2] = {0xAAu, 0xBBu};
    WireOptionAsyncRegistry::trampoline(nullptr, id, 42, bogus, 2u);
    assert(cap.calls == 1 && cap.req_id == id && cap.status == NV_MOD_CODEC);
    assert(cap.payload.empty());
  }
  // 4. Corrupt (nullptr, len > 0) with NV_MOD_OK maps to NV_MOD_CODEC.
  {
    Capture cap{};
    const uint64_t id = 0x445566778899AABBULL;
    reg.insert(id, capture_done, &cap);
    WireOptionAsyncRegistry::trampoline(nullptr, id, NV_MOD_OK, nullptr, 8u);
    assert(cap.calls == 1 && cap.req_id == id && cap.status == NV_MOD_CODEC);
    assert(cap.payload.empty());
  }
  // 5. Negative error forwarded verbatim; cancel suppresses late delivery.
  {
    Capture cap{};
    const uint64_t id = 0x5566778899AABBCCULL;
    reg.insert(id, capture_done, &cap);
    WireOptionAsyncRegistry::trampoline(nullptr, id, NV_MOD_PERMISSION_DENIED, nullptr, 0u);
    assert(cap.calls == 1 && cap.req_id == id && cap.status == NV_MOD_PERMISSION_DENIED);
  }
  {
    Capture cap{};
    const uint64_t id = 0x66778899AABBCCDDULL;
    reg.insert(id, capture_done, &cap);
    reg.cancel(id);
    WireOptionAsyncRegistry::trampoline(nullptr, id, NV_MOD_OK, nullptr, 0u);
    assert(cap.calls == 0);
  }
  // Verify NvDirectWireBridgeFn carries explicit uint64_t request_id parameter.
  NvDirectWireBridgeFn bridge_sig_check =
      +[](const void*, NvSurfaceToken, uint64_t req_id, uint32_t, const uint8_t*, size_t,
          NvAsyncBytesDone done, void* ctx) -> int32_t {
        invoke_async_done(done, ctx, req_id, NV_MOD_OK, {});
        return NV_MOD_OK;
      };
  {
    Capture cap{};
    const uint64_t id = 0xCAFEBABE12345678ULL;
    assert(bridge_sig_check(nullptr, NvSurfaceToken{0u, 0u}, id, 1u, nullptr, 0u, capture_done, &cap) == NV_MOD_OK);
    assert(cap.calls == 1 && cap.req_id == id && cap.status == NV_MOD_OK);
  }

  // WireWriter::patch_u32 + 16 MiB cap + WireReader depth guard (64)
  WireWriter pw;
  pw.put_u32(0u);
  pw.put_u32(0x12345678u);
  assert(pw.patch_u32(0u, 42u));
  WireReader pr(pw.bytes());
  assert(pr.read_u32() == 42u && pr.read_u32() == 0x12345678u && pr.require_end());

  WireReader dr(pw.bytes());
  for (uint32_t d = 0u; d < kWireDefaultMaxDepth; ++d) assert(dr.enter_depth());
  assert(!dr.enter_depth() && dr.error() == WireError::DepthExceeded);

  // Oversized > 16 MiB read_bytes rejected without OOB
  WireWriter big_hdr;
  big_hdr.put_u32(static_cast<uint32_t>(kWireDefaultMaxBytes + 1u));
  WireReader br(big_hdr.bytes());
  (void)br.read_bytes();
  assert(!br.ok() && br.error() == WireError::LenOverflow);

  // Batch header + BatchReplyWriter + BatchReplyTable + WrongBatch + adversarial trailer
  WireWriter bh;
  write_batch_header(bh, 2u, 0xCAFEBABE11223344ULL);
  bh.put_u16(1u);
  bh.put_u16(2u);
  uint32_t parsed_ops = 0u;
  WireReader br_hdr({});
  assert(read_batch_header(bh.bytes(), 0xCAFEBABE11223344ULL, parsed_ops, br_hdr) == NV_MOD_OK);
  assert(parsed_ops == 2u && br_hdr.read_u16() == 1u && br_hdr.read_u16() == 2u && br_hdr.require_end());
  assert(read_batch_header(bh.bytes(), 0xCAFEBABE11223345ULL, parsed_ops, br_hdr) == NV_MOD_SCHEMA_MISMATCH);

  BatchReplyWriter brw;
  assert(brw.write_reply(1u, [](WireWriter& ww) { ww.put_u32(77u); }));
  assert(brw.write_reply(2u, [](WireWriter& ww) { ww.put_str("ok"); }));
  assert(brw.finish());
  const uint32_t gen1 = next_batch_gen();
  const uint32_t gen2 = next_batch_gen();
  assert(gen1 != 0u && gen2 != 0u && gen1 != gen2);
  auto dec_u32 = [](WireReader& rr) -> uint32_t { return rr.read_u32(); };
  auto dec_str = [](WireReader& rr) -> std::string { return std::string(rr.read_str()); };
  const auto tbl = BatchReplyTable::parse(brw.bytes(), gen1, 2u);
  assert(tbl.read(BatchReplyToken<uint32_t>{0u, gen1, 1u, dec_u32}) == 77u);
  assert(tbl.read(BatchReplyToken<std::string>{1u, gen1, 2u, dec_str}) == "ok");
  bool caught_wrong = false;
  try {
    (void)tbl.read(BatchReplyToken<uint32_t>{0u, gen2, 1u, dec_u32});
  } catch (const BatchError& e) {
    caught_wrong = e.is_wrong_batch();
  }
  assert(caught_wrong);

  bool caught_mismatch = false;
  try {
    (void)BatchReplyTable::parse(brw.bytes(), gen1, 1u);
  } catch (const BatchError& e) {
    caught_mismatch = (e.code() == NV_MOD_CODEC);
  }
  assert(caught_mismatch);

  // ByteView: zero-copy byte/string conversions, embedded NUL, UTF-8/emoji, opt raw bytes.
  static_assert(std::is_trivially_copyable_v<ByteView>);
  static_assert(sizeof(ByteView) == 2u * sizeof(void*));
  {
    const std::string owned = "hello 🌍 café";
    const std::string_view with_nul("a\0b", 3u);
    const std::array<uint8_t, 3> arr = {9u, 8u, 7u};
    const std::vector<uint8_t> vec = {4u, 5u};
    const char* cstr = "literal";

    const ByteView v_lit("literal");
    const ByteView v_cstr(cstr);
    const ByteView v_empty("");
    const ByteView v_sv(with_nul);
    const ByteView v_str(owned);
    const ByteView v_arr(arr);
    const ByteView v_vec(vec);

    assert(v_lit.size() == 7u && v_cstr.size() == 7u);
    assert(v_lit.data() == reinterpret_cast<const uint8_t*>(v_lit.as_span().data()));
    assert(v_cstr.data() == reinterpret_cast<const uint8_t*>(cstr));
    assert(v_empty.empty() && v_empty.size() == 0u);
    assert(v_sv.size() == 3u && v_sv[0] == 'a' && v_sv[1] == 0u && v_sv[2] == 'b');
    assert(v_str.data() == reinterpret_cast<const uint8_t*>(owned.data()) && v_str.size() == owned.size());
    assert(v_arr.data() == arr.data() && v_arr.size() == 3u);
    assert(v_vec.data() == vec.data() && v_vec.size() == 2u);
    // Fixed-extent spans convert too; a mutable `char` buffer (maybe unterminated) must not.
    std::array<uint8_t, 3> mut_arr = {1u, 2u, 3u};
    assert(ByteView(std::span<const uint8_t, 3>(arr)).data() == arr.data());
    assert(ByteView(std::span<uint8_t, 3>(mut_arr)).size() == 3u);
    static_assert(std::is_convertible_v<const char (&)[4], ByteView>);
    static_assert(!std::is_convertible_v<char (&)[4], ByteView>);
    static_assert(!std::is_convertible_v<std::nullptr_t, ByteView>);
    const std::span<const uint8_t> sp = v_str;
    assert(sp.data() == v_str.data() && sp.size() == v_str.size());

    WireWriter bw;
    bw.put_bytes("");
    bw.put_bytes("account:alice");
    bw.put_bytes(with_nul);
    bw.put_bytes(owned);
    bw.put_bytes(arr);
    bw.put_bytes(vec);
    assert(bw.ok());

    WireReader br2(bw.bytes());
    assert(br2.read_bytes().empty());
    const auto b_alice = br2.read_bytes();
    assert(std::string_view(reinterpret_cast<const char*>(b_alice.data()), b_alice.size()) == "account:alice");
    const auto b_nul = br2.read_bytes();
    assert(b_nul.size() == 3u && b_nul[0] == 'a' && b_nul[1] == 0u && b_nul[2] == 'b');
    const auto b_owned = br2.read_bytes();
    assert(std::string_view(reinterpret_cast<const char*>(b_owned.data()), b_owned.size()) == owned);
    const auto b_arr = br2.read_bytes();
    assert(b_arr.size() == 3u && b_arr[0] == 9u && b_arr[2] == 7u);
    const auto b_vec = br2.read_bytes();
    assert(b_vec.size() == 2u && b_vec[0] == 4u && b_vec[1] == 5u);
    assert(br2.require_end());

    const auto opt_none = encode_opt_raw_bytes(std::nullopt);
    assert(opt_none.size() == 1u && opt_none[0] == 0u);
    const auto opt_str = encode_opt_raw_bytes(ByteView("hi"));
    assert(opt_str.size() == 3u && opt_str[0] == 1u && opt_str[1] == 'h' && opt_str[2] == 'i');
    WireWriter opt_w;
    encode_opt_raw_bytes_into(std::optional<ByteView>(ByteView(with_nul)), opt_w);
    assert(opt_w.bytes().size() == 4u && opt_w.bytes()[0] == 1u && opt_w.bytes()[2] == 0u);
  }

  return 0;
}
