#if defined(__linux__) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE
#endif
#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif
#if defined(__APPLE__) && !defined(_DARWIN_C_SOURCE)
#define _DARWIN_C_SOURCE
#endif

#include <nv/share/linux/core.h>
#include <nv/share/validation.h>

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if defined(NV_SHARE_LINUX_HAS_GIO)
#include <gio/gio.h>
#include <gio/gunixfdlist.h>
#endif

#if defined(__unix__) || defined(__APPLE__)
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <pthread.h>
#include <stdatomic.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
#endif

static void nv_share_linux_invoke_done(
    nv_share_linux_done_cb on_done,
    void* ctx,
    int32_t status,
    uint8_t outcome,
    const char* activity) {
  if (on_done == NULL) return;
  if (activity != NULL && activity[0] != '\0') {
    size_t len = nv_share_utf8_truncate_len(
        (const uint8_t*)activity, strlen(activity), (size_t)NV_MAX_SHARE_ACTIVITY_TYPE_BYTES);
    if (len > 0u) {
      on_done(ctx, status, outcome, (const uint8_t*)activity, len);
      return;
    }
  }
  on_done(ctx, status, outcome, NULL, 0u);
}

static char* nv_share_linux_dup_str(const uint8_t* bytes, size_t len) {
  if (bytes == NULL || len == 0u) return NULL;
  char* out = (char*)malloc(len + 1u);
  if (out == NULL) return NULL;
  memcpy(out, bytes, len);
  out[len] = '\0';
  return out;
}

static int nv_hex_val(char c) {
  if (c >= '0' && c <= '9') return c - '0';
  if (c >= 'a' && c <= 'f') return 10 + (c - 'a');
  if (c >= 'A' && c <= 'F') return 10 + (c - 'A');
  return -1;
}

char* nv_share_linux_decode_file_uri(const char* raw) {
  if (raw == NULL || raw[0] == '\0') return NULL;
  size_t raw_len = strlen(raw);
  if (raw_len <= 7u || !nv_share_ascii_eq_ci((const uint8_t*)raw, "file://", 7u)) {
    return nv_share_linux_dup_str((const uint8_t*)raw, raw_len);
  }
#if defined(NV_SHARE_LINUX_HAS_GIO)
  /* Normalize ASCII scheme prefix to lowercase for `g_filename_from_uri`. */
  char* norm = nv_share_linux_dup_str((const uint8_t*)raw, raw_len);
  if (norm != NULL) {
    memcpy(norm, "file://", 7u);
    gchar* decoded = g_filename_from_uri(norm, NULL, NULL);
    free(norm);
    if (decoded != NULL) {
      char* copy = nv_share_linux_dup_str((const uint8_t*)decoded, strlen(decoded));
      g_free(decoded);
      if (copy != NULL) return copy;
    }
  }
#endif
  const char* p = raw + 7u;
  if (strlen(p) >= 10u && nv_share_ascii_eq_ci((const uint8_t*)p, "localhost/", 10u)) {
    p += 9u; /* keep leading '/' */
  }
  size_t plen = strlen(p);
  char* out = (char*)malloc(plen + 1u);
  if (out == NULL) return NULL;
  size_t w = 0u;
  for (size_t i = 0u; i < plen; ++i) {
    if (p[i] == '%' && i + 2u < plen) {
      int hi = nv_hex_val(p[i + 1u]);
      int lo = nv_hex_val(p[i + 2u]);
      if (hi >= 0 && lo >= 0) {
        uint8_t byte = (uint8_t)((hi << 4) | lo);
        if (byte == 0u) {
          free(out);
          return NULL;
        }
        out[w++] = (char)byte;
        i += 2u;
        continue;
      }
    }
    out[w++] = p[i];
  }
  out[w] = '\0';
  if (w == 0u) {
    free(out);
    return NULL;
  }
  return out;
}

char* nv_share_linux_safe_cli_path(const char* raw) {
  char* decoded = nv_share_linux_decode_file_uri(raw);
  if (decoded == NULL) return NULL;
#if defined(__unix__) || defined(__APPLE__)
  char* resolved = realpath(decoded, NULL);
  if (resolved != NULL) {
    free(decoded);
    return resolved;
  }
#endif
  if (decoded[0] == '/') {
    return decoded;
  }
  /* Prefix relative paths (especially `-`-prefixed names like `--help` or `-foo`) with `./`
   * so `xdg-open` and `xdg-email --attach` can never interpret them as CLI flags. */
  size_t len = strlen(decoded);
  char* prefixed = (char*)malloc(len + 3u);
  if (prefixed == NULL) {
    free(decoded);
    return NULL;
  }
  prefixed[0] = '.';
  prefixed[1] = '/';
  memcpy(prefixed + 2u, decoded, len + 1u);
  free(decoded);
  return prefixed;
}

#if defined(__unix__) || defined(__APPLE__)

typedef struct NvShareLinuxState {
  _Atomic int ref_count;
  _Atomic int destroyed;
} NvShareLinuxState;

struct NvShareLinuxHost {
  NvShareLinuxState* state;
};

static NvShareLinuxState* nv_linux_state_create(void) {
  NvShareLinuxState* s = (NvShareLinuxState*)calloc(1u, sizeof(*s));
  if (s != NULL) {
    atomic_init(&s->ref_count, 1);
    atomic_init(&s->destroyed, 0);
  }
  return s;
}

static void nv_linux_state_ref(NvShareLinuxState* s) {
  if (s != NULL) atomic_fetch_add(&s->ref_count, 1);
}

static void nv_linux_state_unref(NvShareLinuxState* s) {
  if (s != NULL && atomic_fetch_sub(&s->ref_count, 1) == 1) {
    free(s);
  }
}

static int nv_share_linux_has_display(void) {
  const char* wayland = getenv("WAYLAND_DISPLAY");
  if (wayland != NULL && wayland[0] != '\0') return 1;
  const char* x11 = getenv("DISPLAY");
  if (x11 != NULL && x11[0] != '\0') return 1;
  return 0;
}

static char* nv_share_linux_find_executable(const char* name) {
  const char* path_env = getenv("PATH");
  if (path_env == NULL || path_env[0] == '\0' || name == NULL || name[0] == '\0') return NULL;
  const size_t name_len = strlen(name);
  const char* cur = path_env;
  while (*cur != '\0') {
    const char* sep = strchr(cur, ':');
    size_t dir_len = sep != NULL ? (size_t)(sep - cur) : strlen(cur);
    if (dir_len > 0u) {
      size_t full_len = dir_len + 1u + name_len;
      char* candidate = (char*)malloc(full_len + 1u);
      if (candidate == NULL) return NULL;
      memcpy(candidate, cur, dir_len);
      candidate[dir_len] = '/';
      memcpy(candidate + dir_len + 1u, name, name_len + 1u);
      struct stat st;
      if (stat(candidate, &st) == 0 && S_ISREG(st.st_mode) && access(candidate, X_OK) == 0) {
        return candidate;
      }
      free(candidate);
    }
    if (sep == NULL) break;
    cur = sep + 1;
  }
  return NULL;
}

static int nv_share_linux_spawn_and_wait(char* const argv[]) {
  pid_t pid = fork();
  if (pid < 0) return -1;
  if (pid == 0) {
    execv(argv[0], argv);
    _exit(127);
  }
  int status = 0;
  while (waitpid(pid, &status, 0) < 0) {
    if (errno != EINTR) return -1;
  }
  return (WIFEXITED(status) && WEXITSTATUS(status) == 0) ? 0 : -1;
}

#include "portal.h"

typedef struct NvLinuxShareJob {
  NvShareLinuxState* state;
  char* text;
  char* url;
  char* subject;
  char* files[NV_MAX_SHARE_FILE_PATHS];
  size_t file_count;
  nv_share_linux_done_cb on_done;
  void* ctx;
} NvLinuxShareJob;

static void nv_linux_job_free(NvLinuxShareJob* job) {
  if (job == NULL) return;
  free(job->text);
  free(job->url);
  free(job->subject);
  for (size_t i = 0u; i < job->file_count; ++i) {
    free(job->files[i]);
  }
  nv_linux_state_unref(job->state);
  free(job);
}

static void* nv_linux_share_worker(void* arg) {
  NvLinuxShareJob* job = (NvLinuxShareJob*)arg;
  if (atomic_load(&job->state->destroyed) != 0) {
    nv_share_linux_invoke_done(
        job->on_done, job->ctx, NV_SHARE_LINUX_CANCELLED, NV_SHARE_LINUX_OUTCOME_DISMISSED, NULL);
    nv_linux_job_free(job);
    return NULL;
  }

  int32_t rc = NV_SHARE_LINUX_UNSUPPORTED;
  uint8_t outcome = NV_SHARE_LINUX_OUTCOME_DISMISSED;
  const char* activity = NULL;

#if defined(NV_SHARE_LINUX_HAS_GIO)
  if (job->file_count == 1u && job->text == NULL && job->url == NULL) {
    char* local_path = nv_share_linux_decode_file_uri(job->files[0]);
    if (local_path != NULL) {
      int fd = open(local_path, O_RDONLY | O_CLOEXEC);
      free(local_path);
      if (fd >= 0) {
        int handled = nv_portal_call_and_wait("OpenFile", NULL, fd, &rc, &outcome);
        (void)close(fd);
        if (handled) {
          activity = "org.freedesktop.portal.OpenURI";
          nv_share_linux_invoke_done(job->on_done, job->ctx, rc, outcome, activity);
          nv_linux_job_free(job);
          return NULL;
        }
      }
    }
  }
  if (job->url != NULL && job->text == NULL && job->file_count == 0u) {
    if (nv_portal_call_and_wait("OpenURI", job->url, -1, &rc, &outcome)) {
      activity = "org.freedesktop.portal.OpenURI";
      nv_share_linux_invoke_done(job->on_done, job->ctx, rc, outcome, activity);
      nv_linux_job_free(job);
      return NULL;
    }
  }
#endif

  const int url_is_mailto =
      (job->url != NULL && strlen(job->url) > 7u &&
       nv_share_ascii_eq_ci((const uint8_t*)job->url, "mailto:", 7u));

  char* body_str = NULL;
  if (job->text != NULL && job->url != NULL && !url_is_mailto) {
    size_t tlen = strlen(job->text);
    size_t ulen = strlen(job->url);
    body_str = (char*)malloc(tlen + 1u + ulen + 1u);
    if (body_str != NULL) {
      memcpy(body_str, job->text, tlen);
      body_str[tlen] = '\n';
      memcpy(body_str + tlen + 1u, job->url, ulen + 1u);
    }
  } else if (job->text != NULL) {
    body_str = nv_share_linux_dup_str((const uint8_t*)job->text, strlen(job->text));
  } else if (job->url != NULL && !url_is_mailto) {
    body_str = nv_share_linux_dup_str((const uint8_t*)job->url, strlen(job->url));
  }

  char* xdg_email = nv_share_linux_find_executable("xdg-email");
  if (xdg_email != NULL) {
    char* argv[8 + (NV_MAX_SHARE_FILE_PATHS * 2u)];
    size_t argc = 0u;
    argv[argc++] = xdg_email;
    if (job->subject != NULL && job->subject[0] != '\0') {
      argv[argc++] = (char*)"--subject";
      argv[argc++] = job->subject;
    }
    if (body_str != NULL && body_str[0] != '\0') {
      argv[argc++] = (char*)"--body";
      argv[argc++] = body_str;
    }
    char* safe_files[NV_MAX_SHARE_FILE_PATHS];
    size_t safe_count = 0u;
    for (size_t i = 0u; i < job->file_count && i < (size_t)NV_MAX_SHARE_FILE_PATHS; ++i) {
      char* safe = nv_share_linux_safe_cli_path(job->files[i]);
      if (safe != NULL) {
        safe_files[safe_count++] = safe;
        argv[argc++] = (char*)"--attach";
        argv[argc++] = safe;
      }
    }
    argv[argc++] = url_is_mailto ? job->url : (char*)"mailto:";
    argv[argc] = NULL;

    int spawn_ok = nv_share_linux_spawn_and_wait(argv);
    for (size_t i = 0u; i < safe_count; ++i) free(safe_files[i]);
    free(xdg_email);
    if (spawn_ok == 0) {
      rc = NV_SHARE_LINUX_OK;
      outcome = NV_SHARE_LINUX_OUTCOME_COMPLETED;
      activity = "xdg-email";
    } else {
      rc = NV_SHARE_LINUX_IO_ERROR;
    }
  } else {
    char* xdg_open = nv_share_linux_find_executable("xdg-open");
    char* safe_target = NULL;
    if (job->url != NULL) {
      safe_target = nv_share_linux_dup_str((const uint8_t*)job->url, strlen(job->url));
    } else if (job->file_count > 0u) {
      safe_target = nv_share_linux_safe_cli_path(job->files[0]);
    }
    if (xdg_open != NULL && safe_target != NULL) {
      char* argv[3];
      argv[0] = xdg_open;
      argv[1] = safe_target;
      argv[2] = NULL;
      int spawn_ok = nv_share_linux_spawn_and_wait(argv);
      if (spawn_ok == 0) {
        rc = NV_SHARE_LINUX_OK;
        outcome = NV_SHARE_LINUX_OUTCOME_COMPLETED;
        activity = "xdg-open";
      } else {
        rc = NV_SHARE_LINUX_IO_ERROR;
      }
    }
    free(safe_target);
    free(xdg_open);
  }

  free(body_str);
  nv_share_linux_invoke_done(job->on_done, job->ctx, rc, outcome, activity);
  nv_linux_job_free(job);
  return NULL;
}

#else

struct NvShareLinuxHost {
  int initialized;
};

#endif

NvShareLinuxHost* nv_share_linux_create(void) {
  NvShareLinuxHost* host = (NvShareLinuxHost*)calloc(1u, sizeof(*host));
  if (host == NULL) return NULL;
#if defined(__unix__) || defined(__APPLE__)
  host->state = nv_linux_state_create();
  if (host->state == NULL) {
    free(host);
    return NULL;
  }
#else
  host->initialized = 1;
#endif
  return host;
}

void nv_share_linux_destroy(NvShareLinuxHost* host) {
  if (host == NULL) return;
#if defined(__unix__) || defined(__APPLE__)
  if (host->state != NULL) {
    atomic_store(&host->state->destroyed, 1);
    nv_linux_state_unref(host->state);
    host->state = NULL;
  }
#endif
  free(host);
}

int32_t nv_share_linux_can_share(NvShareLinuxHost* host, uint8_t* out_can) {
  if (out_can == NULL) return NV_SHARE_LINUX_INVALID_ARG;
  *out_can = 0u;
  if (host == NULL) return NV_SHARE_LINUX_OK;
#if defined(__unix__) || defined(__APPLE__)
  if (host->state == NULL || atomic_load(&host->state->destroyed) != 0) {
    return NV_SHARE_LINUX_OK;
  }
  if (!nv_share_linux_has_display()) {
    return NV_SHARE_LINUX_OK;
  }
#if defined(NV_SHARE_LINUX_HAS_GIO)
  if (nv_share_linux_portal_available()) {
    *out_can = 1u;
    return NV_SHARE_LINUX_OK;
  }
#endif
  char* exe = nv_share_linux_find_executable("xdg-email");
  if (exe == NULL) exe = nv_share_linux_find_executable("xdg-open");
  if (exe != NULL) {
    free(exe);
    *out_can = 1u;
  }
#endif
  return NV_SHARE_LINUX_OK;
}

void nv_share_linux_share(
    NvShareLinuxHost* host,
    const NvShareLinuxPayload* payload,
    nv_share_linux_done_cb on_done,
    void* ctx) {
  if (on_done == NULL) return;
  if (payload == NULL) {
    nv_share_linux_invoke_done(
        on_done, ctx, NV_SHARE_LINUX_INVALID_ARG, NV_SHARE_LINUX_OUTCOME_DISMISSED, NULL);
    return;
  }
  const int has_url_field = (payload->url != NULL) ? 1 : 0;
  if (!nv_share_validate_raw_payload(
          payload->title, payload->title_len,
          payload->text, payload->text_len,
          payload->url, payload->url_len, has_url_field,
          payload->subject, payload->subject_len,
          payload->file_ptrs, payload->file_lens, payload->file_count)) {
    nv_share_linux_invoke_done(
        on_done, ctx, NV_SHARE_LINUX_INVALID_ARG, NV_SHARE_LINUX_OUTCOME_DISMISSED, NULL);
    return;
  }
#if defined(__unix__) || defined(__APPLE__)
  if (host == NULL || host->state == NULL) {
    nv_share_linux_invoke_done(
        on_done, ctx, NV_SHARE_LINUX_UNSUPPORTED, NV_SHARE_LINUX_OUTCOME_DISMISSED, NULL);
    return;
  }
  if (atomic_load(&host->state->destroyed) != 0) {
    nv_share_linux_invoke_done(
        on_done, ctx, NV_SHARE_LINUX_CANCELLED, NV_SHARE_LINUX_OUTCOME_DISMISSED, NULL);
    return;
  }
  if (!nv_share_linux_has_display()) {
    nv_share_linux_invoke_done(
        on_done, ctx, NV_SHARE_LINUX_UNSUPPORTED, NV_SHARE_LINUX_OUTCOME_DISMISSED, NULL);
    return;
  }

  NvLinuxShareJob* job = (NvLinuxShareJob*)calloc(1u, sizeof(*job));
  if (job == NULL) {
    nv_share_linux_invoke_done(
        on_done, ctx, NV_SHARE_LINUX_INTERNAL_ERROR, NV_SHARE_LINUX_OUTCOME_DISMISSED, NULL);
    return;
  }
  job->state = host->state;
  nv_linux_state_ref(job->state);
  job->url = nv_share_linux_dup_str(payload->url, payload->url_len);
  job->text = nv_share_linux_dup_str(payload->text, payload->text_len);
  job->subject = nv_share_linux_dup_str(payload->subject, payload->subject_len);
  if (job->subject == NULL) {
    job->subject = nv_share_linux_dup_str(payload->title, payload->title_len);
  }
  for (size_t i = 0u; i < payload->file_count && i < (size_t)NV_MAX_SHARE_FILE_PATHS; ++i) {
    char* fp = nv_share_linux_dup_str(payload->file_ptrs[i], payload->file_lens[i]);
    if (fp != NULL) job->files[job->file_count++] = fp;
  }
  job->on_done = on_done;
  job->ctx = ctx;

  pthread_t thread;
  pthread_attr_t attr;
  int started = 0;
  if (pthread_attr_init(&attr) == 0) {
    (void)pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED);
    if (pthread_create(&thread, &attr, nv_linux_share_worker, job) == 0) {
      started = 1;
    }
    pthread_attr_destroy(&attr);
  }
  if (!started) {
    nv_linux_job_free(job);
    nv_share_linux_invoke_done(
        on_done, ctx, NV_SHARE_LINUX_INTERNAL_ERROR, NV_SHARE_LINUX_OUTCOME_DISMISSED, NULL);
  }
#else
  (void)host;
  nv_share_linux_invoke_done(
      on_done, ctx, NV_SHARE_LINUX_UNSUPPORTED, NV_SHARE_LINUX_OUTCOME_DISMISSED, NULL);
#endif
}
