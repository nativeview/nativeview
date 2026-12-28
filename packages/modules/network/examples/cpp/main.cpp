#include <nv/network/NetworkHybridSpec.generated.hpp>
#include <future>
#include <iostream>
#include <string>

int main() {
  // #region check
  nv::hybrid::NetworkClient network;
  auto route = network.status();
  const bool download = route.has_value() && route->online && !route->metered && !route->constrained && !route->expensive;
  // #endregion check
  std::cout << download << "\n";
  return 0;
}
