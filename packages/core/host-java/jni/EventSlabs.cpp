// Zero-copy aligned split-slab event dispatch (`dispatchEventSlabs` / `dispatchEventSlabsEx`) and
// cached direct-buffer outbound event draining (`drainEmittedEventsDirect`).
#include "Surface.hpp"

#include <cstring>
#include <limits>
#include <span>

using nv::android::AndroidSurface;
using nv::android::clear_exception;
using nv::android::direct_buffer_span;
using nv::android::owned_surface;
using nv::android::release_scene;
using nv::android::status_of;
using nv::android::write_out;

namespace {

jint dispatch_event_slabs_jni(JNIEnv* env, jlong handle, jobject events_buf, jint events_offset,
                              jint event_count, jobject arena_buf, jint arena_len,
                              jintArray out_changed, jintArray out_disposition, bool use_ex) {
  AndroidSurface* s = owned_surface(handle);
  write_out(env, out_changed, 0);
  write_out(env, out_disposition, static_cast<jint>(NV_INPUT_DISPOSITION_PASS_THROUGH));
  if (s == nullptr || events_offset < 0 || event_count < 0 || arena_len < 0) return NV_RUNTIME_INVALID_ARG;
  std::span<const uint8_t> arena;
  if (!direct_buffer_span(env, arena_buf, arena_len, &arena)) {
    s->last_error = "dispatchEventSlabs needs a direct arena buffer";
    return NV_RUNTIME_INVALID_ARG;
  }
  const uint64_t ev_bytes = static_cast<uint64_t>(event_count) * NV_EVENT_SIZE;
  const uint8_t* ev_raw = nullptr;
  if (event_count > 0) {
    if (events_buf == nullptr) {
      s->last_error = "dispatchEventSlabs needs a direct events buffer";
      return NV_RUNTIME_INVALID_ARG;
    }
    const jlong cap = env->GetDirectBufferCapacity(events_buf);
    const auto* base = static_cast<const uint8_t*>(env->GetDirectBufferAddress(events_buf));
    if (base == nullptr || cap < 0 || static_cast<uint64_t>(events_offset) + ev_bytes > static_cast<uint64_t>(cap)) {
      s->last_error = "dispatchEventSlabs events buffer out of bounds";
      return NV_RUNTIME_INVALID_ARG;
    }
    ev_raw = base + static_cast<size_t>(events_offset);
  }
  const NvEvent* batch_events = nullptr;
  if (event_count > 0) {
    const bool aligned = (reinterpret_cast<uintptr_t>(ev_raw) % NV_EVENT_ALIGN) == 0u;
    bool needs_patch = !aligned;
    if (aligned) {
      const auto* direct_evs = reinterpret_cast<const NvEvent*>(ev_raw);
      for (jint i = 0; i < event_count; ++i) {
        if (!nv::host::validate_event_record(direct_evs[i], arena)) {
          s->last_error = "malformed direct event slab (invalid framing or UTF-8)";
          return NV_RUNTIME_INVALID_ARG;
        }
        const uint32_t cs = nv::host::canonical_event_handle(direct_evs[i].surface);
        const uint32_t cn = nv::host::canonical_event_handle(direct_evs[i].node);
        if (cs == 0u || cs != direct_evs[i].surface || cn != direct_evs[i].node) needs_patch = true;
      }
      if (!needs_patch) batch_events = direct_evs;
    }
    if (needs_patch) {
      s->events.resize(static_cast<size_t>(event_count));
      for (jint i = 0; i < event_count; ++i) {
        std::memcpy(&s->events[static_cast<size_t>(i)], ev_raw + static_cast<size_t>(i) * NV_EVENT_SIZE, NV_EVENT_SIZE);
        if (!aligned && !nv::host::validate_event_record(s->events[static_cast<size_t>(i)], arena)) {
          s->events.clear();
          s->last_error = "malformed direct event slab (invalid framing or UTF-8)";
          return NV_RUNTIME_INVALID_ARG;
        }
        auto& ev = s->events[static_cast<size_t>(i)];
        ev.surface = nv::host::canonical_event_handle(ev.surface);
        ev.node = nv::host::canonical_event_handle(ev.node);
        if (ev.surface == 0u) ev.surface = nv::host::canonical_event_handle(s->surface_id);
      }
      batch_events = s->events.data();
    }
  }
  release_scene(*s);
  bool changed = false;
  uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
  uint32_t outcome = 0u;
  const NvEventBatch batch{batch_events, arena.empty() ? nullptr : arena.data(),
                           static_cast<uint32_t>(event_count), static_cast<uint32_t>(arena.size())};
  const NvRuntimeStatus st = use_ex
      ? s->session.dispatch_events_ex(batch, &changed, out_disposition != nullptr ? &disp : nullptr,
                                      out_disposition != nullptr ? &outcome : nullptr)
      : s->session.dispatch_events(batch, &changed);
  write_out(env, out_changed, changed ? 1 : 0);
  write_out(env, out_disposition, static_cast<jint>(disp | outcome));
  return status_of(*s, st);
}

}  // namespace

extern "C" {

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_dispatchEventSlabs(
    JNIEnv* env, jclass, jlong handle, jobject events_buf, jint events_offset, jint event_count,
    jobject arena_buf, jint arena_len, jintArray out_changed) {
  return dispatch_event_slabs_jni(env, handle, events_buf, events_offset, event_count, arena_buf, arena_len,
                                  out_changed, nullptr, false);
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_dispatchEventSlabsEx(
    JNIEnv* env, jclass, jlong handle, jobject events_buf, jint events_offset, jint event_count,
    jobject arena_buf, jint arena_len, jintArray out_changed, jintArray out_disposition) {
  return dispatch_event_slabs_jni(env, handle, events_buf, events_offset, event_count, arena_buf, arena_len,
                                  out_changed, out_disposition, true);
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_drainEmittedEventsDirect(
    JNIEnv* env, jclass, jlong handle, jobjectArray out_slabs2, jintArray out_counts3) {
  if (out_slabs2 == nullptr || out_counts3 == nullptr ||
      env->GetArrayLength(out_slabs2) < 2 || env->GetArrayLength(out_counts3) < 3) {
    return NV_RUNTIME_INVALID_ARG;
  }
  auto write_counts3 = [&](jint st_code, jint ev_cnt, jint ar_len) {
    const jint vals[3] = {st_code, ev_cnt, ar_len};
    env->SetIntArrayRegion(out_counts3, 0, 3, vals);
    (void)clear_exception(env);
  };
  env->SetObjectArrayElement(out_slabs2, 0, nullptr);
  env->SetObjectArrayElement(out_slabs2, 1, nullptr);
  if (clear_exception(env)) { write_counts3(NV_RUNTIME_INVALID_ARG, 0, 0); return NV_RUNTIME_INVALID_ARG; }
  AndroidSurface* s = owned_surface(handle);
  if (s == nullptr) { write_counts3(NV_RUNTIME_INVALID_ARG, 0, 0); return NV_RUNTIME_INVALID_ARG; }
  release_scene(*s);
  NvEventBatch batch{nullptr, nullptr, 0u, 0u};
  const NvRuntimeStatus st = s->session.drain_emitted_events(&batch);
  if (st == NV_RUNTIME_UNSUPPORTED) { write_counts3(static_cast<jint>(st), 0, 0); return static_cast<jint>(st); }
  const jint code = status_of(*s, st);
  if (st != NV_RUNTIME_OK || batch.events == nullptr || batch.event_count == 0u) {
    write_counts3(code, 0, 0);
    return code;
  }
  const uint64_t ev_bytes = uint64_t{batch.event_count} * NV_EVENT_SIZE;
  if ((batch.bytes_len > 0u && batch.bytes == nullptr) ||
      ev_bytes > static_cast<uint64_t>(std::numeric_limits<jint>::max()) ||
      batch.bytes_len > static_cast<uint32_t>(std::numeric_limits<jint>::max())) {
    s->last_error = "drainEmittedEventsDirect batch invalid or exceeds direct buffer limit";
    write_counts3(NV_RUNTIME_ERROR, 0, 0);
    return NV_RUNTIME_ERROR;
  }
  jobject ev_ref = nullptr;
  jobject ar_ref = nullptr;
  if (!s->emitted_events_buf.sync(env, batch.events, static_cast<size_t>(ev_bytes), &ev_ref) ||
      !s->emitted_arena_buf.sync(env, batch.bytes, batch.bytes_len, &ar_ref)) {
    s->last_error = "out of memory binding direct emitted event slabs";
    write_counts3(NV_RUNTIME_ERROR, 0, 0);
    return NV_RUNTIME_ERROR;
  }
  env->SetObjectArrayElement(out_slabs2, 0, ev_ref);
  env->SetObjectArrayElement(out_slabs2, 1, ar_ref);
  if (clear_exception(env)) { write_counts3(NV_RUNTIME_ERROR, 0, 0); return NV_RUNTIME_ERROR; }
  write_counts3(NV_RUNTIME_OK, static_cast<jint>(batch.event_count), static_cast<jint>(batch.bytes_len));
  return NV_RUNTIME_OK;
}

}  // extern "C"
