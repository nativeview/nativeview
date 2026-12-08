/* Thread-safe Direct-FFI event-sink drain barrier with per-core thread-local reentrancy tracking. */
#import "internal.h"

#include <limits.h>
#include <stddef.h>
#include <stdlib.h>

enum { kNvCamAppleSinkTlsCap = 64u };

typedef struct NvCamAppleSinkTlsEntry {
  const void* owner_key;
  uint64_t gen;
} NvCamAppleSinkTlsEntry;

typedef struct NvCamAppleSinkTlsOverflow {
  NvCamAppleSinkTlsEntry* entries;
  uint32_t cap;
} NvCamAppleSinkTlsOverflow;

typedef struct NvCamAppleSinkTlsStack {
  NvCamAppleSinkTlsEntry entries[kNvCamAppleSinkTlsCap];
  uint32_t depth;
} NvCamAppleSinkTlsStack;

static _Thread_local NvCamAppleSinkTlsStack tl_nv_cam_apple_sink_stack = {{{NULL, 0u}}, 0u};
static pthread_once_t g_nv_cam_apple_tls_key_once = PTHREAD_ONCE_INIT;
static pthread_key_t g_nv_cam_apple_tls_overflow_key;
static bool g_nv_cam_apple_tls_key_ready = false;

static void nv_cam_apple_tls_overflow_dtor(void* ptr) {
  NvCamAppleSinkTlsOverflow* ov = (NvCamAppleSinkTlsOverflow*)ptr;
  if (ov != NULL) {
    free(ov->entries);
    free(ov);
  }
}

static void nv_cam_apple_tls_init_key(void) {
  if (pthread_key_create(&g_nv_cam_apple_tls_overflow_key, nv_cam_apple_tls_overflow_dtor) == 0) {
    g_nv_cam_apple_tls_key_ready = true;
  }
}

static NvCamAppleSinkTlsOverflow* nv_cam_apple_tls_get_overflow(void) {
  pthread_once(&g_nv_cam_apple_tls_key_once, nv_cam_apple_tls_init_key);
  if (!g_nv_cam_apple_tls_key_ready) return NULL;
  return (NvCamAppleSinkTlsOverflow*)pthread_getspecific(g_nv_cam_apple_tls_overflow_key);
}

static NvCamAppleSinkTlsEntry* nv_cam_apple_tls_slot(uint32_t idx, NvCamAppleSinkTlsOverflow* ov) {
  if (idx < kNvCamAppleSinkTlsCap) {
    return &tl_nv_cam_apple_sink_stack.entries[idx];
  }
  const uint32_t ov_idx = idx - kNvCamAppleSinkTlsCap;
  if (ov != NULL && ov_idx < ov->cap) {
    return &ov->entries[ov_idx];
  }
  return NULL;
}

static bool nv_cam_apple_tls_push(const void* owner_key, uint64_t gen) {
  const uint32_t depth = tl_nv_cam_apple_sink_stack.depth;
  if (depth == UINT32_MAX) return false;
  if (depth < kNvCamAppleSinkTlsCap) {
    tl_nv_cam_apple_sink_stack.entries[depth].owner_key = owner_key;
    tl_nv_cam_apple_sink_stack.entries[depth].gen = gen;
    tl_nv_cam_apple_sink_stack.depth = depth + 1u;
    return true;
  }

  pthread_once(&g_nv_cam_apple_tls_key_once, nv_cam_apple_tls_init_key);
  if (!g_nv_cam_apple_tls_key_ready) return false;

  NvCamAppleSinkTlsOverflow* ov =
      (NvCamAppleSinkTlsOverflow*)pthread_getspecific(g_nv_cam_apple_tls_overflow_key);
  if (ov == NULL) {
    ov = (NvCamAppleSinkTlsOverflow*)calloc(1u, sizeof(NvCamAppleSinkTlsOverflow));
    if (ov == NULL) return false;
    if (pthread_setspecific(g_nv_cam_apple_tls_overflow_key, ov) != 0) {
      free(ov);
      return false;
    }
  }

  const uint32_t ov_idx = depth - kNvCamAppleSinkTlsCap;
  if (ov_idx >= ov->cap) {
    uint32_t new_cap = ov->cap == 0u ? 64u : ov->cap * 2u;
    if (new_cap < ov->cap || new_cap <= ov_idx) {
      new_cap = ov_idx + 1u;
    }
    if ((size_t)new_cap > SIZE_MAX / sizeof(NvCamAppleSinkTlsEntry)) return false;
    NvCamAppleSinkTlsEntry* grown =
        (NvCamAppleSinkTlsEntry*)realloc(ov->entries, (size_t)new_cap * sizeof(NvCamAppleSinkTlsEntry));
    if (grown == NULL) return false;
    ov->entries = grown;
    ov->cap = new_cap;
  }

  ov->entries[ov_idx].owner_key = owner_key;
  ov->entries[ov_idx].gen = gen;
  tl_nv_cam_apple_sink_stack.depth = depth + 1u;
  return true;
}

static void nv_cam_apple_tls_set_top_gen(uint64_t gen) {
  const uint32_t depth = tl_nv_cam_apple_sink_stack.depth;
  if (depth == 0u) return;
  const uint32_t top = depth - 1u;
  NvCamAppleSinkTlsOverflow* ov =
      top >= kNvCamAppleSinkTlsCap ? nv_cam_apple_tls_get_overflow() : NULL;
  NvCamAppleSinkTlsEntry* top_slot = nv_cam_apple_tls_slot(top, ov);
  if (top_slot != NULL) {
    top_slot->gen = gen;
  }
}

static bool nv_cam_apple_tls_pop(const void* owner_key, uint64_t* out_gen) {
  const uint32_t depth = tl_nv_cam_apple_sink_stack.depth;
  if (depth == 0u) return false;
  const uint32_t top = depth - 1u;

  NvCamAppleSinkTlsOverflow* ov =
      top >= kNvCamAppleSinkTlsCap ? nv_cam_apple_tls_get_overflow() : NULL;
  NvCamAppleSinkTlsEntry* top_slot = nv_cam_apple_tls_slot(top, ov);
  if (top_slot != NULL && top_slot->owner_key == owner_key) {
    if (out_gen != NULL) *out_gen = top_slot->gen;
    top_slot->owner_key = NULL;
    top_slot->gen = 0u;
    tl_nv_cam_apple_sink_stack.depth = top;
    return true;
  }

  for (uint32_t i = top; i > 0u; --i) {
    NvCamAppleSinkTlsEntry* cur = nv_cam_apple_tls_slot(i - 1u, ov);
    if (cur != NULL && cur->owner_key == owner_key) {
      if (out_gen != NULL) *out_gen = cur->gen;
      for (uint32_t j = i - 1u; j < top; ++j) {
        NvCamAppleSinkTlsEntry* dst = nv_cam_apple_tls_slot(j, ov);
        NvCamAppleSinkTlsEntry* src = nv_cam_apple_tls_slot(j + 1u, ov);
        if (dst != NULL && src != NULL) {
          *dst = *src;
        }
      }
      if (top_slot != NULL) {
        top_slot->owner_key = NULL;
        top_slot->gen = 0u;
      }
      tl_nv_cam_apple_sink_stack.depth = top;
      return true;
    }
  }
  return false;
}

static uint32_t nv_cam_apple_tls_self_depth(const void* owner_key) {
  const uint32_t depth = tl_nv_cam_apple_sink_stack.depth;
  if (depth == 0u) return 0u;
  NvCamAppleSinkTlsOverflow* ov =
      depth > kNvCamAppleSinkTlsCap ? nv_cam_apple_tls_get_overflow() : NULL;
  uint32_t count = 0u;
  for (uint32_t i = 0u; i < depth; ++i) {
    NvCamAppleSinkTlsEntry* slot = nv_cam_apple_tls_slot(i, ov);
    if (slot != NULL && slot->owner_key == owner_key) {
      count += 1u;
    }
  }
  return count;
}

static uint32_t nv_cam_apple_tls_retired_depth(const void* owner_key, uint64_t current_gen) {
  const uint32_t depth = tl_nv_cam_apple_sink_stack.depth;
  if (depth == 0u) return 0u;
  NvCamAppleSinkTlsOverflow* ov =
      depth > kNvCamAppleSinkTlsCap ? nv_cam_apple_tls_get_overflow() : NULL;
  uint32_t count = 0u;
  for (uint32_t i = 0u; i < depth; ++i) {
    NvCamAppleSinkTlsEntry* slot = nv_cam_apple_tls_slot(i, ov);
    if (slot != NULL && slot->owner_key == owner_key && slot->gen != current_gen) {
      count += 1u;
    }
  }
  return count;
}

static inline uint32_t nv_cam_apple_sink_total_inflight(const NvCamAppleSinkState* state) {
  return state->active_inflight + state->retired_inflight;
}

static void nv_cam_apple_sink_wait_locked(NvCamAppleSinkState* state, uint32_t self_depth) {
  state->waiters += 1u;
  if (self_depth == 0u) {
    /* External callers must drain every active and retired callback before returning. */
    while (nv_cam_apple_sink_total_inflight(state) > 0u) {
      pthread_cond_wait(&state->cv, &state->lock);
    }
  } else {
    /* Track combined in-flight depth of waiting callbacks so mutually re-entrant swaps/destroys
     * break cycles instead of deadlocking while still draining non-waiting callbacks. */
    state->inflight_waiter_depth += self_depth;
    if (state->waiters > 1u) {
      pthread_cond_broadcast(&state->cv);
    }
    while (nv_cam_apple_sink_total_inflight(state) > state->inflight_waiter_depth) {
      pthread_cond_wait(&state->cv, &state->lock);
    }
    state->inflight_waiter_depth -= self_depth;
  }
  state->waiters -= 1u;
}

static void nv_cam_apple_sink_retire_active_locked(NvCamAppleSinkState* state) {
  state->sink_gen += 1u;
  state->retired_inflight += state->active_inflight;
  state->active_inflight = 0u;
}

void nv_cam_apple_sink_init(NvCamAppleSinkState* state) {
  if (state == NULL) return;
  pthread_mutex_init(&state->lock, NULL);
  pthread_cond_init(&state->cv, NULL);
  state->sink_gen = 1u;
  state->active_inflight = 0u;
  state->retired_inflight = 0u;
  state->waiters = 0u;
  state->inflight_waiter_depth = 0u;
  state->retired_waiter_depth = 0u;
  state->draining = false;
  state->destroyed = false;
  state->sink.sink_ctx = NULL;
  state->sink.emit_fn = NULL;
  state->pendingSink.sink_ctx = NULL;
  state->pendingSink.emit_fn = NULL;
}

void nv_cam_apple_sink_deinit(NvCamAppleSinkState* state) {
  if (state == NULL) return;
  pthread_cond_destroy(&state->cv);
  pthread_mutex_destroy(&state->lock);
}

bool nv_cam_apple_sink_begin(
    NvCamAppleSinkState* state, const void* owner_key, NvDirectEventSink* out_sink) {
  if (state == NULL || out_sink == NULL) return false;
  if (!nv_cam_apple_tls_push(owner_key, 0u)) return false;
  pthread_mutex_lock(&state->lock);
  if (state->destroyed || state->draining || state->sink.emit_fn == NULL) {
    pthread_mutex_unlock(&state->lock);
    (void)nv_cam_apple_tls_pop(owner_key, NULL);
    return false;
  }
  *out_sink = state->sink;
  const uint64_t gen = state->sink_gen;
  state->active_inflight += 1u;
  pthread_mutex_unlock(&state->lock);
  nv_cam_apple_tls_set_top_gen(gen);
  return true;
}

void nv_cam_apple_sink_end(NvCamAppleSinkState* state, const void* owner_key) {
  uint64_t entry_gen = 0u;
  const bool popped = nv_cam_apple_tls_pop(owner_key, &entry_gen);
  if (state == NULL) return;
  pthread_mutex_lock(&state->lock);
  if (popped && entry_gen == state->sink_gen) {
    if (state->active_inflight > 0u) {
      state->active_inflight -= 1u;
    } else if (state->retired_inflight > 0u) {
      state->retired_inflight -= 1u;
    }
  } else {
    if (state->retired_inflight > 0u) {
      state->retired_inflight -= 1u;
    } else if (state->active_inflight > 0u) {
      state->active_inflight -= 1u;
    }
  }
  if (state->waiters > 0u) pthread_cond_broadcast(&state->cv);
  pthread_mutex_unlock(&state->lock);
}

void nv_cam_apple_sink_swap(
    NvCamAppleSinkState* state, const void* owner_key, NvDirectEventSink new_sink) {
  if (state == NULL) return;
  const uint32_t self_depth = nv_cam_apple_tls_self_depth(owner_key);

  pthread_mutex_lock(&state->lock);
  if (state->destroyed) {
    nv_cam_apple_sink_wait_locked(state, self_depth);
    pthread_mutex_unlock(&state->lock);
    return;
  }

  if (state->draining) {
    if (self_depth > 0u) {
      /* Another thread is already draining our active callback on this core. Record the latest
       * sink for that drainer to publish after all in-flight callbacks finish, and drain any
       * other non-waiting callbacks before returning without deadlocking on `draining`. */
      state->pendingSink = new_sink;
      nv_cam_apple_sink_wait_locked(state, self_depth);
      pthread_mutex_unlock(&state->lock);
      return;
    }

    state->waiters += 1u;
    while (state->draining && !state->destroyed) {
      pthread_cond_wait(&state->cv, &state->lock);
    }
    state->waiters -= 1u;
    if (state->destroyed) {
      nv_cam_apple_sink_wait_locked(state, self_depth);
      pthread_mutex_unlock(&state->lock);
      return;
    }
  }

  /* Gate off all new begins and clear the outgoing sink before draining in-flight callbacks. */
  state->draining = true;
  state->sink.sink_ctx = NULL;
  state->sink.emit_fn = NULL;
  state->pendingSink = new_sink;

  nv_cam_apple_sink_wait_locked(state, self_depth);

  nv_cam_apple_sink_retire_active_locked(state);
  state->draining = false;
  if (!state->destroyed) {
    state->sink = state->pendingSink;
  }
  state->pendingSink.sink_ctx = NULL;
  state->pendingSink.emit_fn = NULL;
  if (state->waiters > 0u) {
    pthread_cond_broadcast(&state->cv);
  }
  pthread_mutex_unlock(&state->lock);
}

bool nv_cam_apple_sink_clear_if_ctx(
    NvCamAppleSinkState* state, const void* owner_key, const void* expected_ctx) {
  if (state == NULL) return false;
  const uint32_t self_depth = nv_cam_apple_tls_self_depth(owner_key);

  pthread_mutex_lock(&state->lock);
  if (state->destroyed) {
    nv_cam_apple_sink_wait_locked(state, self_depth);
    pthread_mutex_unlock(&state->lock);
    return false;
  }

  if (state->draining) {
    if (self_depth > 0u) {
      bool matched = false;
      if (state->pendingSink.emit_fn != NULL && state->pendingSink.sink_ctx == expected_ctx) {
        state->pendingSink.sink_ctx = NULL;
        state->pendingSink.emit_fn = NULL;
        matched = true;
      }
      nv_cam_apple_sink_wait_locked(state, self_depth);
      pthread_mutex_unlock(&state->lock);
      return matched;
    }

    /* Wait for the active drain to finish so any in-flight callbacks for `expected_ctx` have
     * completed before we inspect the newly installed sink and return. */
    state->waiters += 1u;
    while (state->draining && !state->destroyed) {
      pthread_cond_wait(&state->cv, &state->lock);
    }
    state->waiters -= 1u;
    if (state->destroyed) {
      nv_cam_apple_sink_wait_locked(state, self_depth);
      pthread_mutex_unlock(&state->lock);
      return false;
    }
  }

  if (state->sink.emit_fn == NULL || state->sink.sink_ctx != expected_ctx) {
    /* A re-entrant swap/clear may have already retired `expected_ctx` while its callback is still
     * executing on another thread. Drain retired callbacks regardless of whether this caller is
     * itself inside an active or retired callback, without starving on replacement-sink traffic. */
    if (state->retired_inflight > 0u) {
      state->waiters += 1u;
      uint32_t my_retired = 0u;
      if (self_depth > 0u) {
        state->inflight_waiter_depth += self_depth;
        my_retired = nv_cam_apple_tls_retired_depth(owner_key, state->sink_gen);
        state->retired_waiter_depth += my_retired;
        if (state->waiters > 1u) {
          pthread_cond_broadcast(&state->cv);
        }
      }
      while (state->retired_inflight > (my_retired > 0u ? state->retired_waiter_depth : 0u)) {
        pthread_cond_wait(&state->cv, &state->lock);
        if (self_depth > 0u) {
          const uint32_t now_retired = nv_cam_apple_tls_retired_depth(owner_key, state->sink_gen);
          if (now_retired != my_retired) {
            state->retired_waiter_depth = state->retired_waiter_depth - my_retired + now_retired;
            my_retired = now_retired;
            if (state->waiters > 1u) {
              pthread_cond_broadcast(&state->cv);
            }
          }
        }
      }
      if (self_depth > 0u) {
        state->retired_waiter_depth -= my_retired;
        state->inflight_waiter_depth -= self_depth;
      }
      state->waiters -= 1u;
    }
    pthread_mutex_unlock(&state->lock);
    return false;
  }

  state->draining = true;
  state->sink.sink_ctx = NULL;
  state->sink.emit_fn = NULL;
  state->pendingSink.sink_ctx = NULL;
  state->pendingSink.emit_fn = NULL;

  nv_cam_apple_sink_wait_locked(state, self_depth);

  nv_cam_apple_sink_retire_active_locked(state);
  state->draining = false;
  if (!state->destroyed) {
    state->sink = state->pendingSink;
  }
  state->pendingSink.sink_ctx = NULL;
  state->pendingSink.emit_fn = NULL;
  if (state->waiters > 0u) {
    pthread_cond_broadcast(&state->cv);
  }
  pthread_mutex_unlock(&state->lock);
  return true;
}

void nv_cam_apple_sink_destroy_and_drain(NvCamAppleSinkState* state, const void* owner_key) {
  if (state == NULL) return;
  const uint32_t self_depth = nv_cam_apple_tls_self_depth(owner_key);

  pthread_mutex_lock(&state->lock);
  state->destroyed = true;
  state->sink.sink_ctx = NULL;
  state->sink.emit_fn = NULL;
  state->pendingSink.sink_ctx = NULL;
  state->pendingSink.emit_fn = NULL;
  if (state->waiters > 0u) {
    pthread_cond_broadcast(&state->cv);
  }
  nv_cam_apple_sink_wait_locked(state, self_depth);
  pthread_mutex_unlock(&state->lock);
}

bool nv_cam_apple_sink_is_draining(NvCamAppleSinkState* state) {
  if (state == NULL) return false;
  pthread_mutex_lock(&state->lock);
  const bool draining = state->draining;
  pthread_mutex_unlock(&state->lock);
  return draining;
}

uint32_t nv_cam_apple_sink_waiter_count(NvCamAppleSinkState* state) {
  if (state == NULL) return 0u;
  pthread_mutex_lock(&state->lock);
  const uint32_t waiters = state->waiters;
  pthread_mutex_unlock(&state->lock);
  return waiters;
}
