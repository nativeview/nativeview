/* Compiles the generated WebView C ABI header once inside SwiftPM. */
#include "../../../../../../core/host-cxx/include/nve/generated/nve_abi.generated.h"
#include "../../../../cxx/include/nve/webview/WebviewHybridAbi.generated.h"

uint32_t nve_mod_webview_swift_abi_service_id(void) { return NVE_MOD_WEB_VIEW_SERVICE_ID; }
