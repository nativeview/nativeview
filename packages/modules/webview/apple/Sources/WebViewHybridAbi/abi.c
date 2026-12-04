/* Compiles the generated WebView C ABI header once inside SwiftPM. */
#include "../../../../../../core/host-cxx/include/nv/generated/nv_abi.generated.h"
#include "../../../../cxx/include/nv/webview/WebviewHybridAbi.generated.h"

uint32_t nv_mod_webview_swift_abi_service_id(void) { return NV_MOD_WEB_VIEW_SERVICE_ID; }
