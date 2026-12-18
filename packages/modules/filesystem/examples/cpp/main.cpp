#include <nv/filesystem/FilesystemHybridSpec.generated.hpp>

#include <cassert>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <vector>

namespace {

using nv::hybrid::FilePickerOptions;
using nv::hybrid::FilesystemClient;
using nv::hybrid::FilesystemProvider;
using nv::hybrid::SaveFileOptions;
using nv::hybrid::StandardPathKind;

class DemoFilesystemProvider final : public FilesystemProvider {
 public:
  std::string standardPath(NvSurfaceToken, StandardPathKind) override { return "/mem/documents"; }
  void pickFiles(NvSurfaceToken, uint64_t, const FilePickerOptions&,
                 std::function<void(int32_t, std::vector<std::string>)> on_done) override {
    on_done(NV_MOD_OK, {"/mem/documents/notes.txt"});
  }
  void saveFile(NvSurfaceToken, uint64_t, const SaveFileOptions& opts,
                std::function<void(int32_t, std::optional<std::string>)> on_done) override {
    on_done(NV_MOD_OK, "/mem/documents/" + opts.defaultName.value_or("export.txt"));
  }
};

std::string run_quickstart() {
  // #region quickstart
  FilesystemClient fs;
  auto docs = fs.standard_path(StandardPathKind::Documents);
  // #endregion quickstart
  assert(docs.has_value());
  return *docs;
}

}  // namespace

int main() {
  auto provider = std::make_shared<DemoFilesystemProvider>();
  nv::host::ServiceRegistry::register_provider(FilesystemClient::kServiceId, provider);
  const auto docs = run_quickstart();
  assert(docs == "/mem/documents");
  nv::host::ServiceRegistry::unregister_provider(FilesystemClient::kServiceId);
  std::cout << "C++ FilesystemClient example passed: " << docs << "\n";
  return 0;
}
