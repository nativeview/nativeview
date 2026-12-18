#include <nv/clipboard/ClipboardHybridSpec.generated.hpp>

#include <cassert>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <vector>

namespace {

/// Minimal in-process `ClipboardProvider` for standalone execution.
/// In a desktop app, pass the platform host (AppKit/Win32/GTK/Qt) or `nv::host::RuntimeRouterTransport`.
class ExampleClipboardHost final : public nv::hybrid::ClipboardProvider {
 public:
  std::optional<std::string> text;
  std::optional<nv::hybrid::RichClipboardPayload> rich;

  std::optional<std::string> readText(NvSurfaceToken) override { return text; }
  void writeText(NvSurfaceToken, std::string_view v) override {
    text = std::string(v);
    rich.reset();
  }
  bool hasText(NvSurfaceToken) override { return text.has_value() && !text->empty(); }
  void clear(NvSurfaceToken) override {
    text.reset();
    rich.reset();
  }
  void readTextAsync(NvSurfaceToken, uint64_t,
                     std::function<void(int32_t, std::optional<std::string>)> on_done) override {
    on_done(NV_MOD_OK, text);
  }
  void writeTextAsync(NvSurfaceToken s, uint64_t, std::string_view v,
                      std::function<void(int32_t)> on_done) override {
    writeText(s, v);
    on_done(NV_MOD_OK);
  }
  std::optional<nv::hybrid::RichClipboardPayload> readRich(NvSurfaceToken) override { return rich; }
  void writeRich(NvSurfaceToken, const nv::hybrid::RichClipboardPayload& p) override {
    rich = p;
    text = p.plainText;
  }
  bool hasFormat(NvSurfaceToken, nv::hybrid::ClipboardFormat fmt) override {
    return fmt == nv::hybrid::ClipboardFormat::Html && rich.has_value() && rich->html.has_value();
  }
  void readRichAsync(NvSurfaceToken, uint64_t,
                     std::function<void(int32_t, std::optional<nv::hybrid::RichClipboardPayload>)> on_done) override {
    on_done(NV_MOD_OK, rich);
  }
  void writeRichAsync(NvSurfaceToken s, uint64_t, const nv::hybrid::RichClipboardPayload& p,
                      std::function<void(int32_t)> on_done) override {
    writeRich(s, p);
    on_done(NV_MOD_OK);
  }
  std::optional<std::vector<uint8_t>> readImagePng(NvSurfaceToken) override { return std::nullopt; }
  void writeImagePng(NvSurfaceToken, std::span<const uint8_t>) override {}
  void readImagePngAsync(NvSurfaceToken, uint64_t,
                         std::function<void(int32_t, std::optional<std::vector<uint8_t>>)> on_done) override {
    on_done(NV_MOD_OK, std::nullopt);
  }
  void writeImagePngAsync(NvSurfaceToken, uint64_t, std::span<const uint8_t>,
                          std::function<void(int32_t)> on_done) override {
    on_done(NV_MOD_OK);
  }
  std::optional<std::vector<std::string>> readFiles(NvSurfaceToken) override { return std::nullopt; }
  void writeFiles(NvSurfaceToken, const std::vector<std::string>&) override {}
  void readFilesAsync(NvSurfaceToken, uint64_t,
                      std::function<void(int32_t, std::optional<std::vector<std::string>>)> on_done) override {
    on_done(NV_MOD_OK, std::nullopt);
  }
  void writeFilesAsync(NvSurfaceToken, uint64_t, const std::vector<std::string>&,
                       std::function<void(int32_t)> on_done) override {
    on_done(NV_MOD_OK);
  }
};

}  // namespace

int main() {
  nv::host::ServiceRegistry::register_provider(
      nv::hybrid::ClipboardClient::kServiceId, std::make_shared<ExampleClipboardHost>());

  // #region quickstart
  nv::hybrid::ClipboardClient clipboard;

  auto wrote = clipboard.write_text("Hello from C++");
  auto text = clipboard.read_text();

  nv::hybrid::RichClipboardPayload rich{};
  rich.plainText = "Native View";
  rich.html = "<strong>Native View</strong>";
  auto wrote_rich = clipboard.write_rich(rich);
  auto has_html = clipboard.has_format(nv::hybrid::ClipboardFormat::Html);
  // #endregion quickstart

  assert(wrote.has_value());
  assert(text.has_value() && text.value() == "Hello from C++");
  assert(wrote_rich.has_value());
  assert(has_html.value() == true);

  std::optional<std::string> async_text;
  (void)clipboard.read_text_async([&](auto res) {
    assert(res.has_value());
    async_text = res.value();
  });
  assert(async_text == "Native View");

  assert(clipboard.clear().has_value());
  std::cout << "C++ ClipboardClient example passed: " << *async_text << "\n";
  return 0;
}
