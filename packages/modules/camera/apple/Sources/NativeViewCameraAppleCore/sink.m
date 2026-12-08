/* Thread-safe Direct-FFI event-sink drain barrier with per-core thread-local reentrancy tracking. */
#import "internal.h"

#include <stddef.h>

enum { kNvCamAppleSinkTlsCap = 64u };

typedef struct NvCamAppleSinkTlsStack {
  const void* keys[kNvCamAppleSinkTlsCap];
  uint32_t depth;
} NvCamAppleSinkTlsStack;

static _Thread_local NvCamAppleSinkTlsStack tl_nv_cam_apple_sink_stack = {{NULL}, 0u};

static void nv_cam_apple_tls_push(const void* owner_key) {
  if (tl_nv_cam_apple_sink_stack.depth < kNvCamAppleSinkTlsCap) {
    tl_nv_cam_apple_sink_stack.keys[tl_nv_cam_apple_sink_stack.depth] = owner_key;
  }
  tl_nv_cam_apple_sink_stack.depth += 1u;
}

static void nv_cam_apple_tls_pop(const void* owner_key) {
  if (tl_nv_cam_apple_sink_stack.depth == 0u) return;
  tl_nv_cam_apple_sink_stack.depth -= 1u;
  if (tl_nv_cam_apple_sink_stack.depth < kNvCamAppleSinkTlsCap) {
    const uint32_t top = tl_nv_cam_apple_sink_stack.depth;
    if (tl_nv_cam_apple_sink_stack.keys[top] == owner_key) {
      tl_nv_cam_apple_sink_stack.keys[top] = NULL;
    } else {
      for (uint32_t i = top; i > 0u; --i) {
        if (tl_nv_cam_apple_sink_stack.keys[i - 1u] == owner_key) {
          for (uint32_t j = i - 1u; j < top; ++j) {
            tl_nv_cam_apple_sink_stack.keys[j] = tl_nv_cam_apple_sink_stack.keys[j + 1u];
          }
          tl_nv_cam_apple_sink_stack.keys[top] = NULL;
          break;
        }
      }
    }
  }
}

static uint32_t nv_cam_apple_tls_self_depth(const void* owner_key) {
  const uint32_t limit = tl_nv_cam_apple_sink_stack.depth < kNvCamAppleSinkTlsCap
      ? tl_nv_cam_apple_sink_stack.depth
      : kNvCamAppleSinkTlsCap;
  uint32_t count = 0u;
  for (uint32_t i = 0u; i < limit; ++i) {
    if (tl_nv_cam_apple_sink_stack.keys[i] == owner_key) {
      count += 1u;
    }
  }
  return count;
}

void nv_cam_apple_sink_init(NvCamAppleSinkState* state) {
  if (state == NULL) return;
  pthread_mutex_init(&state->lock, NULL);
  pthread_cond_init(&state->cv, NULL);
  state->inflight = 0u;
  state->waiters = 0u;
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
  pthread_mutex_lock(&state->lock);
  if (state->destroyed || state->draining || state->sink.emit_fn == NULL) {
    pthread_mutex_unlock(&state->lock);
    return false;
  }
  *out_sink = state->sink;
  state->inflight += 1u;
  pthread_mutex_unlock(&state->lock);
  nv_cam_apple_tls_push(owner_key);
  return true;
}

void nv_cam_apple_sink_end(NvCamAppleSinkState* state, const void* owner_key) {
  nv_cam_apple_tls_pop(owner_key);
  if (state == NULL) return;
  pthread_mutex_lock(&state->lock);
  if (state->inflight > 0u) state->inflight -= 1u;
  if (state->waiters > 0u) pthread_cond_broadcast(&state->cv);
  pthread_mutex_unlock(&state->lock);
}

void nv_cam_apple_sink_swap(
    NvCamAppleSinkState* state, const void* owner_key, NvDirectEventSink new_sink) {
  if (state == NULL) return;
  const uint32_t self_depth = nv_cam_apple_tls_self_depth(owner_key);

  pthread_mutex_lock(&state->lock);
  if (state->destroyed) {
    pthread_mutex_unlock(&state->lock);
    return;
  }

  if (state->draining) {
    if (self_depth > 0u) {
      /* Another thread is already draining our active callback on this core. Record the latest
       * sink for that drainer to publish after all in-flight callbacks finish, and drain any
       * other threads' callbacks before returning without deadlocking on `draining`. */
      state->pendingSink = new_sink;
      state->waiters += 1u;
      while (state->inflight > self_depth) {
        pthread_cond_wait(&state->cv, &state->lock);
      }
      state->waiters -= 1u;
      pthread_mutex_unlock(&state->lock);
      return;
    }

    state->waiters += 1u;
    while (state->draining && !state->destroyed) {
      pthread_cond_wait(&state->cv, &state->lock);
    }
    state->waiters -= 1u;
    if (state->destroyed) {
      pthread_mutex_unlock(&state->lock);
      return;
    }
  }

  /* Gate off all new begins and clear the outgoing sink before draining in-flight callbacks. */
  state->draining = true;
  state->sink.sink_ctx = NULL;
  state->sink.emit_fn = NULL;
  state->pendingSink = new_sink;

  state->waiters += 1u;
  while (state->inflight > self_depth) {
    pthread_cond_wait(&state->cv, &state->lock);
  }
  state->waiters -= 1u;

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
  state->waiters += 1u;
  while (state->inflight > self_depth) {
    pthread_cond_wait(&state->cv, &state->lock);
  }
  state->waiters -= 1u;
  pthread_mutex_unlock(&state->lock);
}
