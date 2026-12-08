#include <nv/share/linux/core.h>

#include <assert.h>
#include <stdlib.h>
#include <string.h>

int main(void) {
  unsetenv("DISPLAY");
  unsetenv("WAYLAND_DISPLAY");

  NvShareLinuxHost* host = nv_share_linux_create();
  assert(host != NULL);

  uint8_t can = 1u;
  assert(nv_share_linux_can_share(host, &can) == NV_SHARE_LINUX_OK);
  assert(can == 0u);

  NvShareLinuxPayload empty_payload;
  memset(&empty_payload, 0, sizeof(empty_payload));
  NvShareLinuxResult res;
  assert(nv_share_linux_share(host, &empty_payload, &res) == NV_SHARE_LINUX_INVALID_ARG);

  const char* bad_url = "javascript:alert(1)";
  NvShareLinuxPayload bad_payload;
  memset(&bad_payload, 0, sizeof(bad_payload));
  bad_payload.url = (const uint8_t*)bad_url;
  bad_payload.url_len = strlen(bad_url);
  assert(nv_share_linux_share(host, &bad_payload, &res) == NV_SHARE_LINUX_INVALID_ARG);

  const char* ok_url = "https://nativeview.org";
  NvShareLinuxPayload ok_payload;
  memset(&ok_payload, 0, sizeof(ok_payload));
  ok_payload.url = (const uint8_t*)ok_url;
  ok_payload.url_len = strlen(ok_url);
  assert(nv_share_linux_share(host, &ok_payload, &res) == NV_SHARE_LINUX_UNSUPPORTED);

  nv_share_linux_destroy(host);
  return 0;
}
