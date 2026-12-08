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

static int send_http_get(uint16_t port, const char* path, char* resp, size_t resp_cap) {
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
  char req[512];
  int req_len = snprintf(
      req, sizeof(req),
      "GET %s HTTP/1.1\r\nHost: 127.0.0.1:%u\r\nConnection: close\r\n\r\n",
      path, (unsigned)port);
  if (req_len <= 0 || send(fd, req, (size_t)req_len, 0) != req_len) {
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

  /* 1. Live TCP loopback roundtrip with port substitution, concurrent rejection, and /favicon.ico skip. */
  DoneBox box1;
  done_box_init(&box1);
  const char* auth_url =
      "https://idp.example.com/authorize?redirect_uri=http%3A%2F%2F127.0.0.1%3A0%2Fcallback&state=ok";
  const char* scheme = "http";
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

  /* Concurrent second authenticate must be rejected with INVALID_ARG. */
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

  /* Browser favicon probe must return 404 and keep listener alive. */
  char resp[1024];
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
  if (box1.status != NV_WEB_AUTH_LINUX_OK ||
      box1.outcome != NV_WEB_AUTH_LINUX_OUTCOME_COMPLETED ||
      strstr(box1.callback_url, "/callback?code=live123&state=ok") == NULL) {
    fprintf(stderr, "unexpected completion: status=%d outcome=%u url=%s\n",
            box1.status, (unsigned)box1.outcome, box1.callback_url);
    return 1;
  }
  done_box_destroy(&box1);

  /* 2. Cancel via self-pipe wake must resolve immediately with CANCELLED. */
  DoneBox box2;
  done_box_init(&box2);
  rc = nv_web_auth_linux_authenticate(
      host, (const uint8_t*)auth_url, strlen(auth_url),
      (const uint8_t*)scheme, strlen(scheme), 0u, on_done_cb, &box2);
  if (rc != NV_WEB_AUTH_LINUX_OK) {
    fprintf(stderr, "authenticate 2 failed: %d\n", rc);
    return 1;
  }
  nv_web_auth_linux_cancel(host);
  wait_done(&box2);
  if (box2.status != NV_WEB_AUTH_LINUX_OK ||
      box2.outcome != NV_WEB_AUTH_LINUX_OUTCOME_CANCELLED ||
      box2.callback_url[0] != '\0') {
    fprintf(stderr, "expected CANCELLED, got status=%d outcome=%u url=%s\n",
            box2.status, (unsigned)box2.outcome, box2.callback_url);
    return 1;
  }
  done_box_destroy(&box2);

  /* 3. Destroy while session is active must wake/join cleanly without UAF or leak. */
  DoneBox box3;
  done_box_init(&box3);
  rc = nv_web_auth_linux_authenticate(
      host, (const uint8_t*)auth_url, strlen(auth_url),
      (const uint8_t*)scheme, strlen(scheme), 0u, on_done_cb, &box3);
  if (rc != NV_WEB_AUTH_LINUX_OK) {
    fprintf(stderr, "authenticate 3 failed: %d\n", rc);
    return 1;
  }
  nv_web_auth_linux_destroy(host);
  done_box_destroy(&box3);

  printf("linux_loopback: ALL PASS\n");
  return 0;
}
