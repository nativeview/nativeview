/* Bounded, non-blocking reads of small regular files (portal icons, push state) on the worker. */
#if defined(NV_NOTIFICATIONS_LINUX_HAS_GIO)

#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif

#include "internal.h"

#include <errno.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>

#ifndef O_NOFOLLOW
#define O_NOFOLLOW 0
#endif
#ifndef O_CLOEXEC
#define O_CLOEXEC 0
#endif

GBytes* nv_linux_read_file(const char* path, size_t max_bytes) {
  if (path == NULL) return NULL;
  /* `O_NONBLOCK` keeps a FIFO from stalling the worker; `O_NOFOLLOW` refuses symlinked leaves. */
  const int fd = open(path, O_RDONLY | O_NONBLOCK | O_CLOEXEC | O_NOFOLLOW);
  if (fd < 0) return NULL;
  struct stat st;
  if (fstat(fd, &st) != 0 || !S_ISREG(st.st_mode) || st.st_size <= 0 ||
      (unsigned long long)st.st_size > (unsigned long long)max_bytes) {
    close(fd);
    return NULL;
  }
  const size_t want = (size_t)st.st_size;
  guint8* buf = (guint8*)g_malloc(want);
  size_t got = 0u;
  while (got < want) {
    const ssize_t n = read(fd, buf + got, want - got);
    if (n < 0 && errno == EINTR) continue;
    if (n <= 0) break;
    got += (size_t)n;
  }
  close(fd);
  if (got != want) {
    g_free(buf);
    return NULL;
  }
  return g_bytes_new_take(buf, got);
}

#endif /* NV_NOTIFICATIONS_LINUX_HAS_GIO */
