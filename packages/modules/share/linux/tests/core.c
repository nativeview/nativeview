#include <nv/share/linux/core.h>

#include <assert.h>
#include <stdlib.h>
#include <string.h>

typedef struct TestCbResult {
  int called;
  int32_t status;
  uint8_t outcome;
} TestCbResult;

static void on_done(
    void* ctx,
    int32_t status,
    uint8_t outcome,
    const uint8_t* activity_type,
    size_t activity_type_len) {
  (void)activity_type;
  (void)activity_type_len;
  TestCbResult* out = (TestCbResult*)ctx;
  out->called += 1;
  out->status = status;
  out->outcome = outcome;
}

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
  TestCbResult res = {0, 0, 0u};
  nv_share_linux_share(host, &empty_payload, on_done, &res);
  assert(res.called == 1 && res.status == NV_SHARE_LINUX_INVALID_ARG);

  const char* bad_urls[] = {"javascript:alert(1)", "https:///", "http://?q=1", "https://#frag"};
  for (size_t i = 0u; i < sizeof(bad_urls) / sizeof(bad_urls[0]); ++i) {
    NvShareLinuxPayload bad_payload;
    memset(&bad_payload, 0, sizeof(bad_payload));
    bad_payload.url = (const uint8_t*)bad_urls[i];
    bad_payload.url_len = strlen(bad_urls[i]);
    res.called = 0;
    nv_share_linux_share(host, &bad_payload, on_done, &res);
    assert(res.called == 1 && res.status == NV_SHARE_LINUX_INVALID_ARG);
  }

  const char* ok_url = "https://nativeview.org";
  NvShareLinuxPayload ok_payload;
  memset(&ok_payload, 0, sizeof(ok_payload));
  ok_payload.url = (const uint8_t*)ok_url;
  ok_payload.url_len = strlen(ok_url);
  res.called = 0;
  nv_share_linux_share(host, &ok_payload, on_done, &res);
  assert(res.called == 1 && res.status == NV_SHARE_LINUX_UNSUPPORTED);

  /* Verify `file://` decoding and CLI option-injection defense (`-`-prefixed paths). */
  char* dec1 = nv_share_linux_decode_file_uri("FILE:///tmp/hello%20world.txt");
  assert(dec1 != NULL && strcmp(dec1, "/tmp/hello world.txt") == 0);
  free(dec1);

  char* dec_nul = nv_share_linux_decode_file_uri("file:///tmp/bad%00name.txt");
  assert(dec_nul == NULL);

  char* safe_flag = nv_share_linux_safe_cli_path("--help");
  assert(safe_flag != NULL && strcmp(safe_flag, "./--help") == 0);
  free(safe_flag);

  char* safe_dash = nv_share_linux_safe_cli_path("-foo.txt");
  assert(safe_dash != NULL && strcmp(safe_dash, "./-foo.txt") == 0);
  free(safe_dash);

  nv_share_linux_destroy(host);
  return 0;
}
