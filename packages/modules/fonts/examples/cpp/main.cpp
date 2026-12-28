#include <nv/fonts/FontsHybridSpec.generated.hpp>
#include <future>
#include <string>

void registerBrandFont(const std::string& path) {
  std::promise<uint32_t> done;
  // #region register
  nv::hybrid::FontsClient fonts;
  auto call = fonts.register_file("Brand Sans", path, [&](auto res) {
    done.set_value(res.has_value() ? res->handle : 0u);
  });
  // #endregion register
  (void)done.get_future().get();
}
