/* Live RFC 8252 TCP loopback test for `linux/core.c` under ASan/UBSan + `-Wall -Wextra -Werror`. */
#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif

#include <nv/web_auth/linux/core.h>

#include <arpa/inet.h>
#include <netinet/in.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

typedef struct DoneBox {
  pthread_mutex_t mu;
  pthread_cond_t cv;
  int done;
  int call_count;
  int32_t status;
  uint8_t outcome;
  char callback_url[1024];
} DoneBox;

static void done_box_init(DoneBox* box) {
  memset(box, 0, sizeof(*box));
  pthread_mutex_init(&box->mu, NULL);
  pthread_cond_init(&box->cv, NULL);
}

static void done_box_destroy(DoneBox* box) {
  pthread_cond_destroy(&box->cv);
  pthread_mutex_destroy(&box->mu);
}

static void on_done_cb(void* ctx, int32_t status, uint8_t outcome,
                       const uint8_t* cb_url, size_t cb_len) {
  DoneBox* box = (DoneBox*)ctx;
  pthread_mutex_lock(&box->mu);
  box->call_count += 1;
  box->status = status;
  box->outcome = outcome;
  if (cb_url != NULL && cb_len > 0u) {
    size_t n = cb_len < sizeof(box->callback_url) - 1u ? cb_len : sizeof(box->callback_url) - 1u;
    memcpy(box->callback_url, cb_url, n);
    box->callback_url[n] = '\0';
  }
  box->done = 1;
  pthread_cond_broadcast(&box->cv);
  pthread_mutex_unlock(&box->mu);
}

typedef struct HeapCtx {
  int* freed_counter;
  int32_t* observed_status;
} HeapCtx;

static void on_done_free_heap_ctx(void* ctx, int32_t status, uint8_t outcome,
                                  const uint8_t* cb_url, size_t cb_len) {
  (void)outcome;
  (void)cb_url;
  (void)cb_len;
  HeapCtx* hc = (HeapCtx*)ctx;
  if (hc != NULL) {
    *(hc->observed_status) = status;
    *(hc->freed_counter) += 1;
    free(hc);
  }
}

static void wait_done(DoneBox* box) {
  pthread_mutex_lock(&box->mu);
  while (!box->done) {
    pthread_cond_wait(&box->cv, &box->mu);
  }
  pthread_mutex_unlock(&box->mu);
}

typedef struct TestLauncherCtx {
  char last_launch_url[1024];
  uint16_t last_port;
  int return_rc;
} TestLauncherCtx;

static int32_t capture_launcher(void* ctx, const char* launch_url, uint16_t port) {
  TestLauncherCtx* lc = (TestLauncherCtx*)ctx;
  lc->last_port = port;
  snprintf(lc->last_launch_url, sizeof(lc->last_launch_url), "%s", launch_url);
  return lc->return_rc;
}

static int connect_loopback(uint16_t port) {
  int fd = socket(AF_INET, SOCK_STREAM, 0);
  if (fd < 0) return -1;
  struct sockaddr_in addr;
  memset(&addr, 0, sizeof(addr));
  addr.sin_family = AF_INET;
  addr.sin_addr.s_addr = htonl(0x7F000001u);
  addr.sin_port = htons(port);
  if (connect(fd, (struct sockaddr*)&addr, sizeof(addr)) != 0) {
    close(fd);
    return -1;
  }
  return fd;
}

static int send_raw_http(uint16_t port, const char* raw, size_t raw_len, char* resp, size_t resp_cap) {
  int fd = connect_loopback(port);
  if (fd < 0) return -1;
  if (send(fd, raw, raw_len, 0) != (ssize_t)raw_len) {
    close(fd);
    return -1;
  }
  size_t total = 0u;
  while (total + 1u < resp_cap) {
    ssize_t n = recv(fd, resp + total, resp_cap - 1u - total, 0);
    if (n <= 0) break;
    total += (size_t)n;
  }
  resp[total] = '\0';
  close(fd);
  return 0;
}

static int send_http_get(uint16_t port, const char* path, char* resp, size_t resp_cap) {
  char req[512];
  int req_len = snprintf(
      req, sizeof(req),
      "GET %s HTTP/1.1\r\nHost: 127.0.0.1:%u\r\nConnection: close\r\n\r\n",
      path, (unsigned)port);
  if (req_len <= 0) return -1;
  return send_raw_http(port, req, (size_t)req_len, resp, resp_cap);
}

int main(void) {
  NvWebAuthLinuxHost* host = nv_web_auth_linux_create();
  if (host == NULL) {
    fprintf(stderr, "create failed\n");
    return 1;
  }

  TestLauncherCtx lctx;
  memset(&lctx, 0, sizeof(lctx));
  nv_web_auth_linux_set_launcher(host, capture_launcher, &lctx);
  if (nv_web_auth_linux_can_authenticate(host) != 1u) {
    fprintf(stderr, "can_authenticate should be 1 with launcher\n");
    return 1;
  }

  const char* auth_url =
      "https://idp.example.com/authorize?redirect_uri=http%3A%2F%2F127.0.0.1%3A0%2Fcallback&state=ok";
  const char* scheme = "http";

  /* 0. Non-http custom callback scheme must be rejected with UNSUPPORTED on loopback core. */
  DoneBox box_custom;
  done_box_init(&box_custom);
  int32_t custom_rc = nv_web_auth_linux_authenticate(
      host, (const uint8_t*)auth_url, strlen(auth_url),
      (const uint8_t*)"nvauth", 6u, 0u, on_done_cb, &box_custom);
  if (custom_rc != NV_WEB_AUTH_LINUX_UNSUPPORTED) {
    fprintf(stderr, "expected UNSUPPORTED for custom scheme on Linux loopback, got %d\n",
            custom_rc);
    return 1;
  }
  done_box_destroy(&box_custom);

  /* 1. Live TCP loopback roundtrip with port substitution, concurrent rejection, bad HTTP version,
   * embedded NUL header scan, and /favicon.ico skip. */
  DoneBox box1;
  done_box_init(&box1);
  int32_t rc = nv_web_auth_linux_authenticate(
      host, (const uint8_t*)auth_url, strlen(auth_url),
      (const uint8_t*)scheme, strlen(scheme), 1u, on_done_cb, &box1);
  if (rc != NV_WEB_AUTH_LINUX_OK) {
    fprintf(stderr, "authenticate 1 failed: %d\n", rc);
    return 1;
  }
  if (lctx.last_port == 0u || strstr(lctx.last_launch_url, "%3A0") != NULL) {
    fprintf(stderr, "expected ephemeral port substitution, got port=%u url=%s\n",
            (unsigned)lctx.last_port, lctx.last_launch_url);
    return 1;
  }

  DoneBox box_dup;
  done_box_init(&box_dup);
  int32_t dup_rc = nv_web_auth_linux_authenticate(
      host, (const uint8_t*)auth_url, strlen(auth_url),
      (const uint8_t*)scheme, strlen(scheme), 0u, on_done_cb, &box_dup);
  if (dup_rc != NV_WEB_AUTH_LINUX_INVALID_ARG) {
    fprintf(stderr, "expected INVALID_ARG for concurrent session, got %d\n", dup_rc);
    return 1;
  }
  done_box_destroy(&box_dup);

  char resp[1024];
  /* Invalid HTTP version token must return 400 and keep listener alive. */
  const char bad_ver[] = "GET /callback?code=bad HTTP/9.9\r\nHost: 127.0.0.1\r\n\r\n";
  if (send_raw_http(lctx.last_port, bad_ver, sizeof(bad_ver) - 1u, resp, sizeof(resp)) != 0 ||
      strstr(resp, "400 Bad Request") == NULL) {
    fprintf(stderr, "expected 400 for invalid HTTP version, got: %s\n", resp);
    return 1;
  }

  /* Embedded NUL before `\r\n\r\n` must NOT stall and must return 400. */
  const char nul_req[] = "GET /cb\0bad HTTP/1.1\r\n\r\n";
  if (send_raw_http(lctx.last_port, nul_req, sizeof(nul_req) - 1u, resp, sizeof(resp)) != 0 ||
      strstr(resp, "400 Bad Request") == NULL) {
    fprintf(stderr, "expected 400 for embedded NUL request, got: %s\n", resp);
    return 1;
  }

  /* Browser favicon probe must return 404 and keep listener alive. */
  if (send_http_get(lctx.last_port, "/favicon.ico", resp, sizeof(resp)) != 0 ||
      strstr(resp, "404 Not Found") == NULL) {
    fprintf(stderr, "expected 404 for /favicon.ico, got: %s\n", resp);
    return 1;
  }

  /* Real OAuth callback must return 200 OK HTML and complete with full callback URL. */
  if (send_http_get(lctx.last_port, "/callback?code=live123&state=ok", resp, sizeof(resp)) != 0 ||
      strstr(resp, "200 OK") == NULL ||
      strstr(resp, "Authentication complete") == NULL) {
    fprintf(stderr, "expected 200 OK HTML, got: %s\n", resp);
    return 1;
  }

  wait_done(&box1);
  if (box1.call_count != 1 || box1.status != NV_WEB_AUTH_LINUX_OK ||
      box1.outcome != NV_WEB_AUTH_LINUX_OUTCOME_COMPLETED ||
      strstr(box1.callback_url, "/callback?code=live123&state=ok") == NULL) {
    fprintf(stderr, "unexpected completion: calls=%d status=%d outcome=%u url=%s\n",
            box1.call_count, box1.status, (unsigned)box1.outcome, box1.callback_url);
    return 1;
  }
  done_box_destroy(&box1);

  /* 2. Slow-loris client holding open connection must be interrupted immediately by cancel(). */
  DoneBox box2;
  done_box_init(&box2);
  rc = nv_web_auth_linux_authenticate(
      host, (const uint8_t*)auth_url, strlen(auth_url),
      (const uint8_t*)scheme, strlen(scheme), 0u, on_done_cb, &box2);
  if (rc != NV_WEB_AUTH_LINUX_OK) {
    fprintf(stderr, "authenticate 2 failed: %d\n", rc);
    return 1;
  }
  int slow_fd = connect_loopback(lctx.last_port);
  if (slow_fd < 0) {
    fprintf(stderr, "slow-loris connect failed\n");
    return 1;
  }
  const char partial[] = "GET /slow";
  (void)send(slow_fd, partial, sizeof(partial) - 1u, 0);
  nv_web_auth_linux_cancel(host);
  wait_done(&box2);
  close(slow_fd);
  if (box2.call_count != 1 || box2.status != NV_WEB_AUTH_LINUX_OK ||
      box2.outcome != NV_WEB_AUTH_LINUX_OUTCOME_CANCELLED ||
      box2.callback_url[0] != '\0') {
    fprintf(stderr, "expected CANCELLED on slow-loris cancel, got calls=%d status=%d outcome=%u\n",
            box2.call_count, box2.status, (unsigned)box2.outcome);
    return 1;
  }
  done_box_destroy(&box2);

  /* 3. Destroy while session is active MUST invoke on_done exactly once with STATUS_CANCELLED
   * so heap-allocated caller ctx is freed (ASan/LSan verifies zero leak). */
  int freed_counter = 0;
  int32_t observed_status = 0;
  HeapCtx* heap_ctx = (HeapCtx*)calloc(1u, sizeof(HeapCtx));
  heap_ctx->freed_counter = &freed_counter;
  heap_ctx->observed_status = &observed_status;

  rc = nv_web_auth_linux_authenticate(
      host, (const uint8_t*)auth_url, strlen(auth_url),
      (const uint8_t*)scheme, strlen(scheme), 0u, on_done_free_heap_ctx, heap_ctx);
  if (rc != NV_WEB_AUTH_LINUX_OK) {
    free(heap_ctx);
    fprintf(stderr, "authenticate 3 failed: %d\n", rc);
    return 1;
  }
  nv_web_auth_linux_destroy(host);
  if (freed_counter != 1 || observed_status != NV_WEB_AUTH_LINUX_CANCELLED) {
    fprintf(stderr, "expected destroy to fire on_done once with CANCELLED, got count=%d status=%d\n",
            freed_counter, observed_status);
    return 1;
  }

  printf("linux_loopback: ALL PASS\n");
  return 0;
}
