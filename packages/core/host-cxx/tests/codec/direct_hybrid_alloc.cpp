// Zero-copy & zero-allocation guard for `nv::host::BorrowedBytesSink` and `nv::host::invoke_borrow`
// (audit finding #23-C++). Proves 0 heap allocations and 0 byte copies (exact pointer identity
// into the native buffer) on synchronous Direct-FFI replies.
#define NV_HOST_TEST_DEFINE_GLOBAL_ALLOC_HOOKS 1

#include <nv/host/direct_hybrid.hpp>
#include <nv/host/testing/alloc_counter.hpp>
#include <nv/host/wire_codec.hpp>

#include <cstdint>
#include <cstdio>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace {

int g_failures = 0;
void check(bool cond, const char* expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL direct_hybrid_alloc.cpp:%d: %s\n", line, expr);
    ++g_failures;
  }
}
#define CHECK(expr) check((expr), #expr, __LINE__)

using namespace nv::host;
using nv::host::testing::AllocScope;

void test_invoke_borrow_zero_alloc_and_zero_copy() {
  for (const size_t payload_len : {size_t{0u}, size_t{64u}, size_t{1024u}, size_t{65536u}}) {
    WireWriter w;
    w.put_u32(0xCAFEBABEu);
    std::string body(payload_len, 'z');
    w.put_str(body);
    CHECK(w.ok());
    const auto wire = w.bytes();

    uint32_t decoded_tag = 0u;
    size_t decoded_len = 0u;
    const uint8_t* seen_ptr = nullptr;
    {
      AllocScope scope;
      const int32_t st = invoke_borrow(
          [&](NvBytesSink cb, void* ctx) { return invoke_bytes_sink(cb, ctx, wire); },
          [&](std::span<const uint8_t> view) {
            seen_ptr = view.data();
            WireReader r(view);
            decoded_tag = r.read_u32();
            const std::string_view sv = r.read_str();
            decoded_len = sv.size();
            if (!r.require_end()) throw DirectError(NV_MOD_CODEC, "wire decode failed");
          });
      CHECK(st == NV_MOD_OK);
      CHECK(scope.allocs() == 0u);
      CHECK(scope.bytes() == 0u);
    }
    CHECK(decoded_tag == 0xCAFEBABEu);
    CHECK(decoded_len == payload_len);
    CHECK(seen_ptr == wire.data());  // exact pointer identity: 0 bytes copied
  }
}

void test_string_single_alloc_vs_collector_double_alloc() {
  const std::string source(4096u, 'a');
  // Borrowed path: strictly 1 allocation (the returned std::string itself).
  std::string borrowed_out;
  uint64_t borrowed_allocs = 0u;
  uint64_t borrowed_bytes = 0u;
  {
    AllocScope scope;
    const int32_t st = invoke_borrow(
        [&](NvBytesSink cb, void* ctx) { return invoke_str_sink(cb, ctx, source); },
        [&](std::span<const uint8_t> view) {
          if (!view.empty() && !nv_utf8_valid(view.data(), view.size())) {
            throw DirectError(NV_MOD_CODEC, "invalid UTF-8");
          }
          borrowed_out.assign(reinterpret_cast<const char*>(view.data()), view.size());
        });
    CHECK(st == NV_MOD_OK);
    borrowed_allocs = scope.allocs();
    borrowed_bytes = scope.bytes();
  }
  CHECK(borrowed_out == source);
  CHECK(borrowed_allocs == 1u);

  // Owning BytesSinkCollector path allocates the intermediate std::vector AND the std::string.
  std::string collected_out;
  uint64_t collected_allocs = 0u;
  uint64_t collected_bytes = 0u;
  {
    AllocScope scope;
    BytesSinkCollector sink;
    const int32_t st = invoke_str_sink(&BytesSinkCollector::callback, &sink, source);
    CHECK(st == NV_MOD_OK && sink.called() && !sink.violated());
    collected_out = sink.take_string();
    collected_allocs = scope.allocs();
    collected_bytes = scope.bytes();
  }
  CHECK(collected_out == source);
  CHECK(collected_allocs == 2u);
  CHECK(collected_bytes >= borrowed_bytes + source.size());
}

void test_borrowed_sink_protocol_matrix() {
  // 1. Empty slice `(nullptr, 0)` passes empty span with 0 allocs.
  {
    AllocScope scope;
    bool visited = false;
    size_t len = 99u;
    const int32_t st = invoke_borrow(
        [](NvBytesSink cb, void* ctx) {
          cb(ctx, nullptr, 0u);
          return NV_MOD_OK;
        },
        [&](std::span<const uint8_t> view) {
          visited = true;
          len = view.size();
        });
    CHECK(st == NV_MOD_OK && visited && len == 0u);
    CHECK(scope.allocs() == 0u);
  }

  // 2. NV_MOD_OK_NONE without sink call succeeds; with sink call returns NV_MOD_CODEC.
  {
    bool visited = false;
    const int32_t ok_none = invoke_borrow(
        [](NvBytesSink, void*) { return NV_MOD_OK_NONE; },
        [&](std::span<const uint8_t>) { visited = true; });
    CHECK(ok_none == NV_MOD_OK_NONE && !visited);

    const int32_t bad_none = invoke_borrow(
        [](NvBytesSink cb, void* ctx) {
          cb(ctx, nullptr, 0u);
          return NV_MOD_OK_NONE;
        },
        [&](std::span<const uint8_t>) { visited = true; });
    CHECK(bad_none == NV_MOD_CODEC && visited);
  }

  // 3. NV_MOD_OK without sink call returns NV_MOD_CODEC.
  {
    const int32_t st = invoke_borrow(
        [](NvBytesSink, void*) { return NV_MOD_OK; },
        [](std::span<const uint8_t>) {});
    CHECK(st == NV_MOD_CODEC);
  }

  // 4. Corrupt `(nullptr, len > 0)` rejected before invoking visitor.
  {
    bool visited = false;
    const int32_t st = invoke_borrow(
        [](NvBytesSink cb, void* ctx) {
          cb(ctx, nullptr, 16u);
          return NV_MOD_OK;
        },
        [&](std::span<const uint8_t>) { visited = true; });
    CHECK(st == NV_MOD_CODEC && !visited);
  }

  // 5. Re-entrant callback rejected; visitor runs once.
  {
    int calls = 0;
    NvBytesSink saved_cb = nullptr;
    void* saved_ctx = nullptr;
    const uint8_t byte = 7u;
    const int32_t st = invoke_borrow(
        [&](NvBytesSink cb, void* ctx) {
          saved_cb = cb;
          saved_ctx = ctx;
          cb(ctx, &byte, 1u);
          return NV_MOD_OK;
        },
        [&](std::span<const uint8_t>) {
          ++calls;
          saved_cb(saved_ctx, &byte, 1u);  // re-entrant violation
        });
    CHECK(st == NV_MOD_CODEC && calls == 1);
  }

  // 6. Negative error status propagates verbatim.
  {
    const int32_t st = invoke_borrow(
        [](NvBytesSink, void*) { return NV_MOD_PERMISSION_DENIED; },
        [](std::span<const uint8_t>) {});
    CHECK(st == NV_MOD_PERMISSION_DENIED);
  }

  // 7. Exception thrown by visitor is safely transported across C boundary and rethrown.
  {
    bool caught = false;
    try {
      (void)invoke_borrow(
          [](NvBytesSink cb, void* ctx) {
            const uint8_t b = 1u;
            cb(ctx, &b, 1u);
            return NV_MOD_OK;
          },
          [](std::span<const uint8_t>) { throw DirectError(NV_MOD_INVALID_ARG, "bad payload"); });
    } catch (const DirectError& e) {
      caught = (e.code() == NV_MOD_INVALID_ARG);
    }
    CHECK(caught);
  }
}

void test_byte_view_and_wire_put_bytes_zero_alloc() {
  const std::string owned(256u, 'k');
  const std::string_view sv(owned);
  const std::vector<uint8_t> vec(256u, static_cast<uint8_t>('k'));
  const char* cstr = owned.c_str();

  WireWriter writer;
  writer.reserve(2048u);

  const uint8_t* seen_ptr = nullptr;
  {
    AllocScope scope;
    for (int i = 0; i < 64; ++i) {
      writer.clear();
      const ByteView v_lit("account:alice");
      const ByteView v_cstr(cstr);
      const ByteView v_sv(sv);
      const ByteView v_str(owned);
      const ByteView v_vec(vec);
      seen_ptr = v_str.data();
      writer.put_bytes(v_lit);
      writer.put_bytes(v_cstr);
      writer.put_bytes(v_sv);
      writer.put_bytes(v_str);
      writer.put_bytes(v_vec);
    }
    CHECK(scope.allocs() == 0u);
    CHECK(scope.bytes() == 0u);
  }
  CHECK(writer.ok());
  CHECK(seen_ptr == reinterpret_cast<const uint8_t*>(owned.data()));
}

}  // namespace

int main() {
  test_invoke_borrow_zero_alloc_and_zero_copy();
  test_string_single_alloc_vs_collector_double_alloc();
  test_borrowed_sink_protocol_matrix();
  test_byte_view_and_wire_put_bytes_zero_alloc();
  if (g_failures != 0) {
    std::fprintf(stderr, "direct_hybrid_alloc tests: %d failure(s)\n", g_failures);
    return 1;
  }
  return 0;
}
