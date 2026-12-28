#include <nv/share/ShareHybridSpec.generated.hpp>
#include <nv/share/host_helpers.hpp>

#include <cassert>
#include <fstream>
#include <string>
#include <vector>

namespace {

void test_payload_validation() {
  nv::hybrid::SharePayload empty{};
  bool threw = false;
  try {
    (void)nv::share_detail::validate_payload_or_throw(empty);
  } catch (const nv::host::DirectError& err) {
    threw = (err.code() == NV_MOD_INVALID_ARG);
  }
  assert(threw);

  nv::hybrid::SharePayload bad_scheme{};
  bad_scheme.url = "javascript:alert(1)";
  threw = false;
  try {
    (void)nv::share_detail::validate_payload_or_throw(bad_scheme);
  } catch (const nv::host::DirectError& err) {
    threw = (err.code() == NV_MOD_INVALID_ARG);
  }
  assert(threw);

  nv::hybrid::SharePayload valid{};
  valid.title = "Release Notes";
  valid.text = "Version 1.0 is ready.";
  valid.url = "https://nativeview.org/releases";
  valid.subject = "Release 1.0";
  auto pack = nv::share_detail::validate_payload_or_throw(valid);
  assert(pack.count == 0u);
  nv::hybrid::SharePayload memory{};
  memory.attachment = nv::hybrid::ShareFile{"sample.bin", "application/octet-stream", {0, 255, 42}};
  {
    auto staged = nv::share_detail::validate_payload_or_throw(memory);
    assert(staged.count == 1u);
#if defined(__APPLE__) || defined(__linux__)
    const std::string path = staged.staged->path;
    std::ifstream in(path, std::ios::binary);
    assert(in.get() == 0 && in.get() == 255 && in.get() == 42 && in.get() == EOF);
  }
  memory.attachment->data.clear();
  {
    auto empty_file = nv::share_detail::validate_payload_or_throw(memory);
    assert(std::ifstream(empty_file.staged->path, std::ios::binary).get() == EOF);
#endif
  }
  memory.attachment->data.clear();

  // Embedded NUL bytes in MIME must be rejected (guards against `strchr(..., '\0')`).
  for (std::string bad_mime : {std::string("text/plain\0", 11), std::string("\0/\0", 3), std::string("text/p\0lain", 11)}) {
    nv::hybrid::SharePayload nul_mime{};
    nul_mime.attachment = nv::hybrid::ShareFile{"ok.txt", bad_mime, {1}};
    threw = false;
    try {
      (void)nv::share_detail::validate_payload_or_throw(nul_mime);
    } catch (const nv::host::DirectError& err) {
      threw = (err.code() == NV_MOD_INVALID_ARG);
    }
    assert(threw);
  }

  // Full payload validation runs before staging (invalid URL + valid attachment throws InvalidArg).
  nv::hybrid::SharePayload bad_with_att = memory;
  bad_with_att.url = "javascript:alert(1)";
  threw = false;
  try {
    (void)nv::share_detail::validate_payload_or_throw(bad_with_att);
  } catch (const nv::host::DirectError& err) {
    threw = (err.code() == NV_MOD_INVALID_ARG);
  }
  assert(threw);

  // Device-name parity with `is_windows_device_name` (COM0/LPT0 and superscripts ¹²³).
  for (const char* bad_name : {"COM0", "LPT0.txt", "COM\xC2\xB9.pdf", "LPT\xC2\xB2 .bin", "COM\xC2\xB3"}) {
    nv::hybrid::SharePayload dev{};
    dev.attachment = nv::hybrid::ShareFile{bad_name, "application/octet-stream", {1}};
    threw = false;
    try {
      (void)nv::share_detail::validate_payload_or_throw(dev);
    } catch (const nv::host::DirectError& err) {
      threw = (err.code() == NV_MOD_INVALID_ARG);
    }
    assert(threw);
  }
}

void test_cancel_tracker() {
  nv::host::CancelTracker tracker;
  tracker.cancel(42u);
  assert(tracker.register_or_suppress(42u) == nullptr);

  auto flag = tracker.register_or_suppress(7u);
  assert(flag != nullptr);
  assert(!tracker.finish_and_check_suppressed(7u, flag));

  auto flag2 = tracker.register_or_suppress(8u);
  assert(flag2 != nullptr);
  tracker.cancel(8u);
  assert(tracker.finish_and_check_suppressed(8u, flag2));
}

}  // namespace

int main() {
  test_payload_validation();
  test_cancel_tracker();
  return 0;
}
