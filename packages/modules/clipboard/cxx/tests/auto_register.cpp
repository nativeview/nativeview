#include <nv/clipboard/ClipboardHybridSpec.generated.hpp>

#include <cassert>
#include <cstdio>
#include <string>

int main() {
  // Fresh C++ app linking only `nv::clipboard` (zero manual registration).
  nv::host::ServiceRegistry::restore_defaults();
  nv::hybrid::ClipboardClient clip{};
  const auto saved = clip.read_text();
  assert(saved.has_value());

  const std::string probe = "nv-cxx-autoregister-clipboard-ok";
  assert(clip.write_text(probe).has_value());
  const auto has = clip.has_text();
  assert(has.has_value() && *has);
  const auto got = clip.read_text();
  assert(got.has_value() && got->has_value() && **got == probe);

  if (saved->has_value()) {
    (void)clip.write_text(**saved);
  } else {
    (void)clip.clear();
  }

  // Unconfigured error parity: NV_MOD_UNSUPPORTED (-2) with actionable target hint.
  nv::host::ServiceRegistry::clear();
  nv::hybrid::ClipboardClient unconfigured{};
  const auto err_res = unconfigured.has_text();
  assert(!err_res.has_value());
  assert(err_res.error().code() == NV_MOD_UNSUPPORTED);
  assert(std::string(err_res.error().what()).find("nv::clipboard") != std::string::npos);

  nv::host::ServiceRegistry::restore_defaults();
  std::printf("C++ ClipboardClient() auto-register test passed\n");
  return 0;
}
