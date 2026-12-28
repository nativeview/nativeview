#if defined(_WIN32)
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <iphlpapi.h>
#include <netioapi.h>
#include <netlistmgr.h>
#include <nv/network/provider.hpp>
#include <wrl/client.h>
#include <thread>

namespace nv::network {
using hybrid::InterfaceType;
using Microsoft::WRL::ComPtr;

static InterfaceType default_link() {
  PMIB_IPFORWARD_TABLE2 routes = nullptr;
  if (GetIpForwardTable2(AF_UNSPEC, &routes) != NO_ERROR) return InterfaceType::Other;
  uint64_t rank = UINT64_MAX;
  auto link = InterfaceType::None;
  for (ULONG i = 0; i < routes->NumEntries; ++i) {
    const auto& route = routes->Table[i];
    if (route.DestinationPrefix.PrefixLength != 0 || !route.ValidLifetime) continue;
    MIB_IPINTERFACE_ROW ip{};
    ip.Family = route.DestinationPrefix.Prefix.si_family;
    ip.InterfaceLuid = route.InterfaceLuid;
    if (GetIpInterfaceEntry(&ip) != NO_ERROR || !ip.Connected) continue;
    const auto cost = uint64_t{route.Metric} + ip.Metric;
    if (cost >= rank) continue;
    rank = cost;
    switch (route.InterfaceLuid.Info.IfType) {
      case IF_TYPE_ETHERNET_CSMACD: link = InterfaceType::Ethernet; break;
      case IF_TYPE_IEEE80211: link = InterfaceType::Wifi; break;
      case IF_TYPE_WWANPP:
      case IF_TYPE_WWANPP2: link = InterfaceType::Cellular; break;
      case IF_TYPE_SOFTWARE_LOOPBACK: link = InterfaceType::Loopback; break;
      default: link = InterfaceType::Other;
    }
  }
  FreeMibTable(routes);
  return link;
}

class WindowsRoutes final : public RouteCache {
 public:
  explicit WindowsRoutes(NvDirectEventSink sink) : RouteCache(sink) {
    if (!wake_) throw hybrid::DirectError(NV_MOD_IO_ERROR, "CreateEvent");
    HANDLE initial = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    NotifyRouteChange2(AF_UNSPEC, route_changed, wake_, FALSE, &route_);
    NotifyIpInterfaceChange(AF_UNSPEC, interface_changed, wake_, FALSE, &interface_);
    worker_ = std::jthread([this, initial](std::stop_token token) mutable {
      const auto hr = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
      if (FAILED(hr)) { if (initial) SetEvent(initial); return; }
      {
        ComPtr<INetworkListManager> manager;
        CoCreateInstance(CLSID_NetworkListManager, nullptr, CLSCTX_ALL, IID_PPV_ARGS(&manager));
        ComPtr<INetworkCostManager> cost;
        if (manager) manager.As(&cost);
        while (!token.stop_requested()) {
          NLM_CONNECTIVITY connectivity = NLM_CONNECTIVITY_DISCONNECTED;
          DWORD flags = 0;
          if (manager) manager->GetConnectivity(&connectivity);
          const bool internet = (connectivity & (NLM_CONNECTIVITY_IPV4_INTERNET | NLM_CONNECTIVITY_IPV6_INTERNET)) != 0;
          if (cost) cost->GetCost(&flags, nullptr);
          const bool metered = (flags & (NLM_CONNECTION_COST_FIXED | NLM_CONNECTION_COST_VARIABLE)) != 0;
          const bool limited = (flags & (NLM_CONNECTION_COST_CONGESTED | NLM_CONNECTION_COST_OVERDATALIMIT |
                                        NLM_CONNECTION_COST_APPROACHINGDATALIMIT)) != 0;
          update({internet, internet ? default_link() : InterfaceType::None, metered, limited,
                  metered || (flags & NLM_CONNECTION_COST_ROAMING) != 0});
          if (initial) { SetEvent(initial); initial = nullptr; }
          // NLM can reclassify connectivity or cost without a route change.
          WaitForSingleObject(wake_, 5000);
        }
      }
      CoUninitialize();
    });
    if (initial) { WaitForSingleObject(initial, INFINITE); CloseHandle(initial); }
  }
  ~WindowsRoutes() override {
    if (route_) CancelMibChangeNotify2(route_);
    if (interface_) CancelMibChangeNotify2(interface_);
    worker_.request_stop();
    SetEvent(wake_);
    worker_.join();
    CloseHandle(wake_);
  }

 private:
  static void WINAPI route_changed(void* wake, PMIB_IPFORWARD_ROW2, MIB_NOTIFICATION_TYPE) { SetEvent(wake); }
  static void WINAPI interface_changed(void* wake, PMIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE) { SetEvent(wake); }
  HANDLE wake_ = CreateEventW(nullptr, FALSE, FALSE, nullptr);
  HANDLE route_ = nullptr;
  HANDLE interface_ = nullptr;
  std::jthread worker_;
};

std::unique_ptr<hybrid::NetworkProvider> make_windows_host(NvDirectEventSink sink) {
  return std::make_unique<WindowsRoutes>(sink);
}
}  // namespace nv::network
#endif
