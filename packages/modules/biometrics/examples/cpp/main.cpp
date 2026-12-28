#include <nv/biometrics/BiometricsHybridSpec.generated.hpp>
#include <future>
#include <iostream>
#include <string>

int main() {
  std::string optionsJson;
  if (!std::getline(std::cin, optionsJson)) return 1;
  std::promise<std::string> result;
  // #region check
  nv::hybrid::BiometricsClient auth;
  nv::hybrid::PasskeyAssertion options{};
  options.optionsJson = optionsJson;
  options.rpId = "example.com";
  options.userVerification = nv::hybrid::Verification::Required;
  auto call = auth.authenticate_passkey(options, [&](auto response) {
    if (response.has_value()) result.set_value(*response);
    else result.set_value({});
  });
  // #endregion check
  const auto response = result.get_future().get();
  if (response.empty()) return 1;
  std::cout << "Return the assertion to your relying party (" << response.size() << " bytes).\n";
  return 0;
}
