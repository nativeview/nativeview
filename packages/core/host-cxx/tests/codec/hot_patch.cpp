// Parity & round-trip tests for the generated single-source `nv_hot_patch.generated.hpp`:
// - Decodes every Rust-encoded golden vector (`hot_patch_vectors.generated.hpp`) covering all 7
//   variants (TemplatePatch, DylibReload, DevStatus, ReloadAck, ClientHello, DebugRequest,
//   DebugResponse), validates every field, and verifies byte-for-byte re-encoding identity.
// - Tests strict truncation, trailing bytes, invalid magic, unsupported version, unknown variant,
//   invalid bool, invalid UTF-8, OOM/limit rejection, UTF-8 sanitization, and zero-spill stack
//   encoding via `WireWriter`.
#define NV_HOST_TEST_DEFINE_GLOBAL_ALLOC_HOOKS 1

#include <array>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <optional>
#include <span>
#include <string>
#include <variant>
#include <vector>

#include "../check.h"
#include "../hot_patch_vectors.generated.hpp"
#include "nv/generated/nv_hot_patch.generated.hpp"
#include "nv/host/testing/alloc_counter.hpp"

namespace {

using namespace nv::host;

void test_rust_golden_vectors_byte_for_byte_parity() {
  uint8_t seen_tag_mask = 0u;
  for (const auto& vec : hot_patch_vectors::kVectors) {
    CHECK(vec.bytes.size() >= 18u);
    CHECK(std::memcmp(vec.bytes.data(), kHotPatchWireMagic.data(), 16u) == 0);
    CHECK(vec.bytes[16] == kHotPatchVersion);
    CHECK(vec.bytes[17] == vec.tag);

    HotPatchMsg decoded;
    HotPatchDecodeError err = HotPatchDecodeError::Truncated;
    CHECK(decode_hot_patch(vec.bytes, decoded, &err) && err == HotPatchDecodeError::None);
    seen_tag_mask = static_cast<uint8_t>(seen_tag_mask | (1u << vec.tag));

    // Re-encode through the unified `encode_hot_patch` and assert exact byte-for-byte parity.
    const auto reencoded = encode_hot_patch(decoded);
    CHECK(reencoded.has_value());
    CHECK(reencoded->size() == vec.bytes.size());
    if (reencoded->size() == vec.bytes.size()) {
      CHECK(std::memcmp(reencoded->data(), vec.bytes.data(), vec.bytes.size()) == 0);
    }

    // Re-encode via stack-first `encode_hot_patch_into(decoded, WireWriter)` as well.
    WireWriter w;
    CHECK(encode_hot_patch_into(decoded, w) && w.ok());
    const auto span = w.bytes();
    CHECK(span.size() == vec.bytes.size());
    if (span.size() == vec.bytes.size()) {
      CHECK(std::memcmp(span.data(), vec.bytes.data(), vec.bytes.size()) == 0);
    }

    // Every single prefix cut must fail with Truncated; appending 1 byte must fail with TrailingBytes.
    for (size_t cut = 0u; cut < vec.bytes.size(); ++cut) {
      HotPatchMsg tmp;
      HotPatchDecodeError ce = HotPatchDecodeError::None;
      CHECK(!decode_hot_patch(vec.bytes.subspan(0u, cut), tmp, &ce));
      CHECK(ce == HotPatchDecodeError::Truncated);
    }
    std::vector<uint8_t> extended(vec.bytes.begin(), vec.bytes.end());
    extended.push_back(0xAAu);
    HotPatchMsg tmp;
    HotPatchDecodeError te = HotPatchDecodeError::None;
    CHECK(!decode_hot_patch(extended, tmp, &te) && te == HotPatchDecodeError::TrailingBytes);
  }

  // All 7 variant tags (1..=7) must be covered by the golden Rust vector suite.
  CHECK(seen_tag_mask == 0xFEu);
}

void test_all_seven_variant_fields_and_helpers() {
  // 1. TemplatePatch
  {
    const TemplatePatchMsg tp{
        .generation = 42u,
        .template_key = 0x5EED000000000002ULL,
        .node_path = {0u, 2u, 1u},
        .target_test_id = std::string("studio-panel"),
        .row_patch_words = {1u, 0x11223344u, 0x55667788u, 1u, 0u, 0xFFFFFFFFu, 0x3F800000u},
        .text_updates = {{0u, "AETHER"}, {3u, "\xE6\x9D\xB1\xE4\xBA\xAC\xE3\x83\x86\xE3\x82\xB9\xE3\x83\x88"}},
        .text_replacements = {{"Old", "New"}},
    };
    const auto bin = encode_template_patch(tp);
    CHECK(bin.has_value());
    CHECK(bin->size() == sizeof(hot_patch_vectors::kBytes_template_patch_full));
    CHECK(std::memcmp(bin->data(), hot_patch_vectors::kBytes_template_patch_full, bin->size()) == 0);
    HotPatchMsg decoded;
    CHECK(decode_hot_patch(*bin, decoded));
    const auto* got = std::get_if<TemplatePatchMsg>(&decoded);
    CHECK(got != nullptr && *got == tp);
  }

  // 2. DylibReload
  {
    const auto bin = encode_dylib_reload(99u, "target/debug/libapp.dylib", 287u);
    CHECK(bin.size() == sizeof(hot_patch_vectors::kBytes_dylib_reload));
    CHECK(std::memcmp(bin.data(), hot_patch_vectors::kBytes_dylib_reload, bin.size()) == 0);
    HotPatchMsg decoded;
    CHECK(decode_hot_patch(bin, decoded));
    const auto* got = std::get_if<DylibReloadMsg>(&decoded);
    CHECK(got != nullptr && got->generation == 99u &&
          got->dylib_path == "target/debug/libapp.dylib" && got->build_ms == 287u);
  }

  // 3. DevStatus
  {
    const auto bin = encode_dev_status("watching 4 crates", 8u);
    CHECK(bin.size() == sizeof(hot_patch_vectors::kBytes_dev_status));
    CHECK(std::memcmp(bin.data(), hot_patch_vectors::kBytes_dev_status, bin.size()) == 0);
    HotPatchMsg decoded;
    CHECK(decode_hot_patch(bin, decoded));
    const auto* got = std::get_if<DevStatusMsg>(&decoded);
    CHECK(got != nullptr && got->message == "watching 4 crates" && got->latency_ms == 8u);
  }

  // 4. ReloadAck (including non-UTF-8 sanitization)
  {
    const auto bin = encode_reload_ack(99u, true, true, 14u, {});
    CHECK(bin.size() == sizeof(hot_patch_vectors::kBytes_reload_ack_ok));
    CHECK(std::memcmp(bin.data(), hot_patch_vectors::kBytes_reload_ack_ok, bin.size()) == 0);

    const std::string bad_detail = std::string("err:") + static_cast<char>(0xFF) + static_cast<char>(0xFE);
    const auto sanitized = encode_reload_ack(7u, false, false, 1u, bad_detail);
    HotPatchMsg decoded;
    CHECK(decode_hot_patch(sanitized, decoded));
    const auto* got = std::get_if<ReloadAckMsg>(&decoded);
    CHECK(got != nullptr && got->generation == 7u && !got->ok && !got->applied && got->detail == "err:??");
  }

  // 5. ClientHello
  {
    const auto bin = encode_client_hello("macos", "a1b2c3d4e5f60718", 99u);
    CHECK(bin.size() == sizeof(hot_patch_vectors::kBytes_client_hello));
    CHECK(std::memcmp(bin.data(), hot_patch_vectors::kBytes_client_hello, bin.size()) == 0);
    HotPatchMsg decoded;
    CHECK(decode_hot_patch(bin, decoded));
    const auto* got = std::get_if<ClientHelloMsg>(&decoded);
    CHECK(got != nullptr && got->client_kind == "macos" && got->bundle_hash == "a1b2c3d4e5f60718" &&
          got->reloaded_generation == 99u);
  }

  // 6. DebugRequest (tag 6)
  {
    const std::array<uint8_t, 6> payload = {0x4Eu, 0x56u, 0x01u, 0x02u, 0xFEu, 0xFFu};
    const auto bin = encode_debug_request(7u, payload);
    CHECK(bin.has_value());
    CHECK(bin->size() == sizeof(hot_patch_vectors::kBytes_debug_request_payload));
    CHECK(std::memcmp(bin->data(), hot_patch_vectors::kBytes_debug_request_payload, bin->size()) == 0);
    HotPatchMsg decoded;
    CHECK(decode_hot_patch(*bin, decoded));
    const auto* got = std::get_if<DebugRequestMsg>(&decoded);
    CHECK(got != nullptr && got->req_id == 7u && got->payload.size() == 6u &&
          std::memcmp(got->payload.data(), payload.data(), payload.size()) == 0);
  }

  // 7. DebugResponse (tag 7)
  {
    const std::array<uint8_t, 5> payload = {9u, 8u, 7u, 0u, 255u};
    const auto bin = encode_debug_response(7u, payload);
    CHECK(bin.has_value());
    CHECK(bin->size() == sizeof(hot_patch_vectors::kBytes_debug_response_payload));
    CHECK(std::memcmp(bin->data(), hot_patch_vectors::kBytes_debug_response_payload, bin->size()) == 0);
    HotPatchMsg decoded;
    CHECK(decode_hot_patch(*bin, decoded));
    const auto* got = std::get_if<DebugResponseMsg>(&decoded);
    CHECK(got != nullptr && got->req_id == 7u && got->payload.size() == 5u &&
          std::memcmp(got->payload.data(), payload.data(), payload.size()) == 0);
  }
}

void test_error_classes_and_encode_bounds() {
  HotPatchMsg out;
  HotPatchDecodeError err = HotPatchDecodeError::None;

  const uint8_t bad_magic[] = "WRONG_MAGIC_1234\x02\x01";
  CHECK(!decode_hot_patch(std::span<const uint8_t>(bad_magic, 18u), out, &err) &&
        err == HotPatchDecodeError::InvalidMagic);

  std::vector<uint8_t> bad_ver(kHotPatchWireMagic.begin(), kHotPatchWireMagic.end());
  bad_ver.push_back(1u);
  bad_ver.push_back(1u);
  CHECK(!decode_hot_patch(bad_ver, out, &err) && err == HotPatchDecodeError::UnsupportedVersion);

  std::vector<uint8_t> bad_var(kHotPatchWireMagic.begin(), kHotPatchWireMagic.end());
  bad_var.push_back(kHotPatchVersion);
  bad_var.push_back(0xFFu);
  CHECK(!decode_hot_patch(bad_var, out, &err) && err == HotPatchDecodeError::UnknownVariant);

  std::vector<uint8_t> bad_bool(kHotPatchWireMagic.begin(), kHotPatchWireMagic.end());
  bad_bool.push_back(kHotPatchVersion);
  bad_bool.push_back(static_cast<uint8_t>(HotPatchKind::TemplatePatch));
  bad_bool.insert(bad_bool.end(), 20u, 0u);  // gen + key + node_path len=0
  bad_bool.push_back(7u);
  CHECK(!decode_hot_patch(bad_bool, out, &err) && err == HotPatchDecodeError::InvalidBool);

  std::vector<uint8_t> bad_utf8(kHotPatchWireMagic.begin(), kHotPatchWireMagic.end());
  bad_utf8.push_back(kHotPatchVersion);
  bad_utf8.push_back(static_cast<uint8_t>(HotPatchKind::DevStatus));
  bad_utf8.insert(bad_utf8.end(), {2u, 0u, 0u, 0u, 0xFFu, 0xFEu});
  bad_utf8.insert(bad_utf8.end(), 8u, 0u);
  CHECK(!decode_hot_patch(bad_utf8, out, &err) && err == HotPatchDecodeError::InvalidUtf8);

  std::vector<uint8_t> bad_oom(kHotPatchWireMagic.begin(), kHotPatchWireMagic.end());
  bad_oom.push_back(kHotPatchVersion);
  bad_oom.push_back(static_cast<uint8_t>(HotPatchKind::TemplatePatch));
  bad_oom.insert(bad_oom.end(), 16u, 0u);
  bad_oom.insert(bad_oom.end(), 4u, 0xFFu);
  CHECK(!decode_hot_patch(bad_oom, out, &err) && err == HotPatchDecodeError::LimitExceeded);

  // Oversized DebugRequest payload length must fail with LimitExceeded before reading payload bytes.
  std::vector<uint8_t> bad_dbg_oom(kHotPatchWireMagic.begin(), kHotPatchWireMagic.end());
  bad_dbg_oom.push_back(kHotPatchVersion);
  bad_dbg_oom.push_back(static_cast<uint8_t>(HotPatchKind::DebugRequest));
  bad_dbg_oom.insert(bad_dbg_oom.end(), 8u, 0u);  // req_id
  const uint32_t over = kHotPatchMaxBytes + 1u;
  bad_dbg_oom.push_back(static_cast<uint8_t>(over & 0xFFu));
  bad_dbg_oom.push_back(static_cast<uint8_t>((over >> 8u) & 0xFFu));
  bad_dbg_oom.push_back(static_cast<uint8_t>((over >> 16u) & 0xFFu));
  bad_dbg_oom.push_back(static_cast<uint8_t>((over >> 24u) & 0xFFu));
  CHECK(!decode_hot_patch(bad_dbg_oom, out, &err) && err == HotPatchDecodeError::LimitExceeded);

  // Strict encoder rejects oversized vectors and invalid UTF-8 strings.
  TemplatePatchMsg bad_tp;
  bad_tp.target_test_id = std::string("\xFF\xFE");
  CHECK(!encode_template_patch(bad_tp).has_value());

  TemplatePatchMsg too_many;
  too_many.node_path.resize(static_cast<size_t>(kHotPatchMaxItems) + 1u, 0u);
  CHECK(!encode_template_patch(too_many).has_value());

  // A count within the limit but beyond the remaining input is truncation, not a limit error.
  std::vector<uint8_t> short_vec(bad_oom.begin(), bad_oom.end() - 4);
  short_vec.insert(short_vec.end(), {0x00u, 0x00u, 0x01u, 0x00u});  // 65536 u16s, 0 bytes left
  {
    nv::host::testing::AllocScope scope;
    CHECK(!decode_hot_patch(short_vec, out, &err) && err == HotPatchDecodeError::Truncated);
    CHECK(scope.allocs() == 0u);
  }

  // Strict encoding rejects invalid UTF-8 in every string-carrying variant and oversized payloads.
  CHECK(!encode_hot_patch(DylibReloadMsg{1u, "\xFF", 2u}).has_value());
  CHECK(!encode_hot_patch(DevStatusMsg{"\xFF", 2u}).has_value());
  CHECK(!encode_hot_patch(ReloadAckMsg{1u, true, true, 2u, "\xFF"}).has_value());
  CHECK(!encode_hot_patch(ClientHelloMsg{"web", "\xFF", 2u}).has_value());
  const std::vector<uint8_t> oversized(static_cast<size_t>(kHotPatchMaxBytes) + 1u, 0u);
  CHECK(!encode_debug_request(1u, oversized).has_value());
  CHECK(!encode_debug_response(1u, oversized).has_value());
  CHECK(!encode_hot_patch(DebugRequestMsg{1u, oversized}).has_value());
}

void test_failed_encode_leaves_the_writer_untouched() {
  TemplatePatchMsg late;  // only the last field is unencodable
  late.node_path = {1u, 2u};
  late.text_replacements = {{"ok", "\xFF"}};
  TemplatePatchMsg many;
  many.row_patch_words.resize(static_cast<size_t>(kHotPatchMaxItems) + 1u, 0u);
  TemplatePatchMsg update;
  update.text_updates = {{0u, "\xC3"}};
  for (const TemplatePatchMsg& bad : {late, many, update}) {
    const HotPatchMsg msg = bad;
    WireWriter w;
    w.put_u8(0xABu);
    nv::host::testing::AllocScope scope;
    CHECK(!encode_hot_patch_into(msg, w));
    CHECK(w.ok() && w.size() == 1u && w.bytes()[0] == 0xABu);
    CHECK(scope.allocs() == 0u);
  }
}

void test_sanitized_strings_spill_once_and_cap_on_a_character() {
  // Invalid bytes beyond the inline buffer: one reservation, no growth while copying.
  std::string noisy(4096u, 'x');
  noisy[7] = static_cast<char>(0xFF);
  {
    nv::host::testing::AllocScope scope;
    const std::vector<uint8_t> frame = encode_dev_status(noisy, 1u);
    CHECK(scope.allocs() <= 2u);  // the reservation, then at most one growth for `latency_ms`
    HotPatchMsg out;
    CHECK(decode_hot_patch(frame, out));
    noisy[7] = '?';
    CHECK(std::get<DevStatusMsg>(out).message == noisy);
  }
  // A two-byte character across the cap is dropped whole.
  std::string capped(static_cast<size_t>(kHotPatchMaxBytes) - 1u, 'a');
  capped += "\xC3\xA9";
  HotPatchMsg out;
  CHECK(decode_hot_patch(encode_dev_status(capped, 1u), out));
  CHECK(std::get<DevStatusMsg>(out).message.size() == static_cast<size_t>(kHotPatchMaxBytes) - 1u);
}

void test_peek_reads_only_valid_headers() {
  const std::vector<uint8_t> frame = *encode_debug_request(1u, std::array<uint8_t, 2>{1u, 2u});
  CHECK(peek_hot_patch_kind(frame) == HotPatchKind::DebugRequest);
  const std::span<const uint8_t> bytes(frame);
  CHECK(peek_hot_patch_kind(bytes.first(18u)) == HotPatchKind::DebugRequest);
  CHECK(!peek_hot_patch_kind(bytes.first(17u)).has_value());
  CHECK(!peek_hot_patch_kind({}).has_value());
  for (const size_t at : {size_t{0u}, size_t{16u}, size_t{17u}}) {
    std::vector<uint8_t> bad = frame;
    bad[at] = 0xFFu;
    CHECK(!peek_hot_patch_kind(bad).has_value());
  }
}

void test_zero_alloc_stack_encode() {
  // Frames <= WireWriter::kInlineCap (256 B) encode with 0 heap allocations when reusing WireWriter.
  const HotPatchMsg msgs[] = {
      TemplatePatchMsg{.generation = 1u, .node_path = {0u, 2u}, .target_test_id = "panel",
                       .row_patch_words = {1u, 2u}, .text_updates = {{0u, "a"}},
                       .text_replacements = {{"b", "c"}}},
      ClientHelloMsg{"macos", "a1b2c3d4e5f60718", 99u},
      ReloadAckMsg{99u, true, true, 14u, ""},
      DevStatusMsg{"watching 4 crates", 8u},
      DylibReloadMsg{99u, "target/debug/libapp.dylib", 287u},
      DebugRequestMsg{7u, {0x4Eu, 0x56u, 0x01u, 0x02u, 0xFEu, 0xFFu}},
      DebugResponseMsg{7u, {9u, 8u, 7u, 0u, 255u}},
  };
  WireWriter w;
  for (const auto& msg : msgs) {
    w.clear();
    nv::host::testing::AllocScope scope;
    CHECK(encode_hot_patch_into(msg, w) && w.ok());
    CHECK(w.size() <= WireWriter::kInlineCap);
    CHECK(scope.allocs() == 0u);
    CHECK(scope.bytes() == 0u);
  }
}

}  // namespace

int main() {
  test_rust_golden_vectors_byte_for_byte_parity();
  test_all_seven_variant_fields_and_helpers();
  test_error_classes_and_encode_bounds();
  test_failed_encode_leaves_the_writer_untouched();
  test_sanitized_strings_spill_once_and_cap_on_a_character();
  test_peek_reads_only_valid_headers();
  test_zero_alloc_stack_encode();
  if (g_failures != 0) {
    std::fprintf(stderr, "nv_host_hot_patch_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("nv_host_hot_patch_test: ok\n");
  return 0;
}
