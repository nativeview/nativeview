#include "nv/swiftui_test/alloc_counter.h"

#if defined(__APPLE__)
#include <pthread.h>
#include <stdatomic.h>

typedef void(NvMallocLogger)(uint32_t type, uintptr_t arg1, uintptr_t arg2, uintptr_t arg3, uintptr_t result,
                             uint32_t frames_to_skip);
extern NvMallocLogger *malloc_logger;

enum { NV_MALLOC_LOG_TYPE_ALLOCATE = 2 };

static NvMallocLogger *g_prev;
static pthread_t g_thread;
static _Atomic int64_t g_count;

static void nv_count_alloc(uint32_t type, uintptr_t arg1, uintptr_t arg2, uintptr_t arg3, uintptr_t result,
                           uint32_t frames_to_skip) {
  if ((type & NV_MALLOC_LOG_TYPE_ALLOCATE) != 0 && pthread_equal(pthread_self(), g_thread)) {
    atomic_fetch_add(&g_count, 1);
  }
  if (g_prev != NULL) g_prev(type, arg1, arg2, arg3, result, frames_to_skip + 1);
}

int nv_swiftui_test_alloc_count_begin(void) {
  g_thread = pthread_self();
  atomic_store(&g_count, 0);
  g_prev = malloc_logger;
  malloc_logger = nv_count_alloc;
  return 1;
}

int64_t nv_swiftui_test_alloc_count_end(void) {
  malloc_logger = g_prev;
  return atomic_load(&g_count);
}
#else
int nv_swiftui_test_alloc_count_begin(void) { return 0; }
int64_t nv_swiftui_test_alloc_count_end(void) { return -1; }
#endif
