// Shared payloads and single-source policy validation probes for the Qt 6 and GTK4
// `nativeview-clipboard` standalone showcases.
#pragma once

#include <cstdint>
#include <iostream>
#include <string>
#include <vector>

#include <nv/clipboard/ClipboardHybridSpec.generated.hpp>
#include <nv/clipboard/nv_clipboard_policy.generated.h>

namespace nv::clipboard::showcase {

inline constexpr NvSurfaceToken kSurface{1u, 1u};

template <typename Fn>
inline bool expect_status(Fn&& fn, int32_t expected_status, const char* label) {
  try {
    fn();
    std::cerr << "FAIL: probe '" << label << "' unexpectedly succeeded\n";
    return false;
  } catch (const nv::host::DirectError& err) {
    if (err.code() != expected_status) {
      std::cerr << "FAIL: probe '" << label << "' returned status=" << err.code()
                << " (expected " << expected_status << ")\n";
      return false;
    }
    return true;
  }
}

inline std::vector<uint8_t> make_valid_1x1_png() {
  // Minimal valid 1x1 RGBA PNG starting with the generated single-source 8-byte signature.
  std::vector<uint8_t> png(NV_CLIPBOARD_PNG_SIGNATURE,
                           NV_CLIPBOARD_PNG_SIGNATURE + NV_CLIPBOARD_PNG_SIGNATURE_COUNT);
  static constexpr uint8_t kChunks[] = {
      0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
      0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
      0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89,
      0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54,
      0x78, 0x9C, 0x63, 0x50, 0x4D, 0x7E, 0xFD, 0x1F,
      0x00, 0x04, 0x97, 0x02, 0x73, 0x56, 0xDD, 0xAF, 0x7C,
      0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44,
      0xAE, 0x42, 0x60, 0x82,
  };
  png.insert(png.end(), kChunks, kChunks + sizeof(kChunks));
  return png;
}

inline std::vector<uint8_t> make_invalid_png() {
  return {'N', 'O', 'T', '_', 'P', 'N', 'G', '!'};
}

inline nv::hybrid::RichClipboardPayload make_sample_rich_payload() {
  nv::hybrid::RichClipboardPayload payload{};
  payload.plainText = "NativeView Clipboard Rich Text";
  payload.html = "<strong>NativeView</strong> <em>Clipboard</em>";
  return payload;
}

inline std::vector<std::string> make_sample_files() {
  return {"/tmp/nv_clipboard_demo_a.txt", "/tmp/nv_clipboard_demo_b.png"};
}

inline std::string make_nul_text() {
  std::string s("hello");
  s.push_back('\0');
  s.append("world");
  return s;
}

inline std::vector<std::string> make_over_cap_files() {
  std::vector<std::string> out;
  out.reserve(NV_CLIPBOARD_MAX_FILE_LIST_COUNT + 1u);
  for (size_t i = 0; i < NV_CLIPBOARD_MAX_FILE_LIST_COUNT + 1u; ++i) {
    out.push_back("/tmp/f" + std::to_string(i));
  }
  return out;
}

}  // namespace nv::clipboard::showcase
