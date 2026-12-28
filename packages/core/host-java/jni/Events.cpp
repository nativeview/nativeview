// `NV0V` v2 `EventRing` (written by `io.github.nativeview.host.EventRingWriter`) -> aligned `NvEventBatch` ->
// `NvRuntimeApi::dispatch_events`, outbound `drain_emitted_events` -> `NV0V` v2, binary
// `NvBinValue` map props -> `set_props`, plus the host text measurer, wake, intrinsic-size
// invalidation, and `NV_IFACE_HOST = 5` callback bridges into Java.
#include "Surface.hpp"

#include <nv/host/bin_codec.hpp>
#include <nv/host/jni.hpp>
#include <nv/host/value_tree.hpp>

#include <cmath>
#include <cstdint>
#include <cstring>
#include <limits>
#include <span>
#include <utility>

using nv::android::AndroidSurface;
using nv::android::clear_exception;
using nv::android::direct_buffer_span;
using nv::android::owned_surface;
using nv::android::release_scene;
using nv::android::status_of;
using nv::android::with_env;
using nv::android::write_out;

namespace nv::android {

void JavaMeasurer::release_buffers(JNIEnv* env) noexcept {
  text_buf.release(env);
  runs_buf.release(env);
  families_buf.release(env);
  settings_buf.release(env);
}

void JavaMeasurer::release(JNIEnv* env) noexcept {
  release_buffers(env);
  if (target != nullptr && env != nullptr) env->DeleteGlobalRef(target);
  if (view_obj != nullptr && env != nullptr) env->DeleteGlobalRef(view_obj);
  if (ph_node_ids != nullptr && env != nullptr) env->DeleteGlobalRef(ph_node_ids);
  if (ph_rects != nullptr && env != nullptr) env->DeleteGlobalRef(ph_rects);
  target = nullptr;
  view_obj = nullptr;
  view_attach = nullptr;
  view_detach = nullptr;
  measure_view_method = nullptr;
  hit_test_view_method = nullptr;
  layout_placeholders_view_method = nullptr;
  ph_node_ids = nullptr;
  ph_rects = nullptr;
  ph_cap = 0;
}

}  // namespace nv::android

namespace {

/// Validates an `NV0V` v2 wire frame (14-byte header + `count * 64 B NvEvent` + `bytes_len` byte
/// arena), copies the records into the 64-byte-aligned reusable scratch `out` (patching
/// `surface == 0` to `default_surface_id`), and borrows the arena slice into `*out_arena`.
bool decode_nv0v(const uint8_t* data, size_t len, uint32_t default_surface_id,
                 std::vector<NvEvent, nv::host::AlignedAllocator<NvEvent, NV_EVENT_ALIGN>>& out,
                 std::span<const uint8_t>* out_arena) {
  if (len < nv::host::kEventWireHeaderSize) return false;
  if (nv_load_u32_le(data + 0u) != nv::host::kEventWireMagic) return false;
  if (nv_load_u16_le(data + 4u) != nv::host::kEventWireVersion) return false;
  const uint32_t count = nv_load_u32_le(data + 6u);
  const uint32_t blen = nv_load_u32_le(data + 10u);
  const uint64_t ev_bytes = uint64_t{count} * NV_EVENT_SIZE;
  const uint64_t expected = nv::host::kEventWireHeaderSize + ev_bytes + uint64_t{blen};
  if (expected != len) return false;
  const std::span<const uint8_t> arena{
      data + nv::host::kEventWireHeaderSize + static_cast<size_t>(ev_bytes), blen};
  out.resize(count);
  for (uint32_t i = 0u; i < count; ++i) {
    std::memcpy(&out[i], data + nv::host::kEventWireHeaderSize + size_t{i} * NV_EVENT_SIZE, NV_EVENT_SIZE);
    if (!nv::host::validate_event_record(out[i], arena)) {
      out.clear();
      return false;
    }
    out[i].surface = nv::host::canonical_event_handle(out[i].surface);
    out[i].node = nv::host::canonical_event_handle(out[i].node);
    if (out[i].surface == 0u) out[i].surface = nv::host::canonical_event_handle(default_surface_id);
  }
  *out_arena = arena;
  return true;
}

void on_wake(void* ctx) {
  auto* s = static_cast<AndroidSurface*>(ctx);
  if (s->jvm == nullptr || s->wake.target == nullptr) return;
  with_env(s->jvm, [&](JNIEnv* env) { env->CallVoidMethod(s->wake.target, s->wake.method); });
}

void on_intrinsic_size_invalidated(void* ctx) {
  auto* s = static_cast<AndroidSurface*>(ctx);
  if (s->jvm == nullptr || s->intrinsic_size_invalidated.target == nullptr) return;
  with_env(s->jvm, [&](JNIEnv* env) {
    env->CallVoidMethod(s->intrinsic_size_invalidated.target, s->intrinsic_size_invalidated.method);
  });
}

constexpr const char* kParagraphViewAttachSig =
    "(Ljava/nio/ByteBuffer;IILjava/nio/ByteBuffer;ILjava/nio/ByteBuffer;ILjava/nio/ByteBuffer;IIIIIII)V";

/// Binds `para`'s flat POD slices (`text`, `runs`, `font_families_slab`, `font_settings`) onto
/// `m.view_obj` via cached zero-copy `DirectByteBuffer`s (zero C++ heap allocations, zero JVM
/// arrays/strings). When `para.text` sits inside `para.font_families_slab`, `text` aliases
/// `families_buf` at a byte offset without a second `NewDirectByteBuffer`.
bool attach_paragraph_view(JNIEnv* env, nv::android::JavaMeasurer& m, const NvTextParagraphView& para) {
  const uint32_t run_count = (para.runs != nullptr) ? para.run_count : 0u;
  const uint32_t setting_count = (para.font_settings != nullptr) ? para.font_setting_count : 0u;
  if (run_count > static_cast<uint32_t>(std::numeric_limits<jsize>::max()) ||
      setting_count > static_cast<uint32_t>(std::numeric_limits<jsize>::max()) ||
      para.text.len > static_cast<size_t>(std::numeric_limits<jint>::max()) ||
      para.font_families_slab.len > static_cast<size_t>(std::numeric_limits<jint>::max())) {
    return false;
  }
  jobject families_ref = nullptr;
  if (!m.families_buf.sync(env, para.font_families_slab.ptr, para.font_families_slab.len, &families_ref)) {
    return false;
  }
  jobject text_ref = nullptr;
  jint text_off = 0;
  if (para.text.ptr != nullptr && para.text.len > 0u) {
    const auto text_addr = reinterpret_cast<uintptr_t>(para.text.ptr);
    const auto fam_addr = reinterpret_cast<uintptr_t>(para.font_families_slab.ptr);
    if (families_ref != nullptr && text_addr >= fam_addr &&
        (text_addr - fam_addr) <= para.font_families_slab.len &&
        para.text.len <= para.font_families_slab.len - (text_addr - fam_addr)) {
      text_ref = families_ref;
      text_off = static_cast<jint>(text_addr - fam_addr);
    } else if (!m.text_buf.sync(env, para.text.ptr, para.text.len, &text_ref)) {
      return false;
    }
  }
  jobject runs_ref = nullptr;
  const size_t runs_bytes = static_cast<size_t>(run_count) * sizeof(NvTextRun);
  if (!m.runs_buf.sync(env, para.runs, runs_bytes, &runs_ref)) {
    return false;
  }
  jobject settings_ref = nullptr;
  const size_t settings_bytes = static_cast<size_t>(setting_count) * sizeof(NvFontSetting);
  if (!m.settings_buf.sync(env, para.font_settings, settings_bytes, &settings_ref)) {
    return false;
  }
  env->CallVoidMethod(
      m.view_obj, m.view_attach, text_ref, text_off, static_cast<jint>(para.text.len), runs_ref,
      static_cast<jint>(run_count), families_ref, static_cast<jint>(para.font_families_slab.len), settings_ref,
      static_cast<jint>(setting_count), static_cast<jint>(para.text_align), static_cast<jint>(para.base_direction),
      static_cast<jint>(para.max_lines), static_cast<jint>(para.white_space), static_cast<jint>(para.word_break),
      static_cast<jint>(para.overflow_wrap));
  return !env->ExceptionCheck();
}

/// `NvRuntimeMeasureParagraphFn` over `NativeRuntime.TextMeasurer#measureParagraphView`: passes
/// cached zero-copy `DirectByteBuffer` views over `NvTextParagraphView` without per-call marshaling.
void on_measure(void* ctx, const NvTextParagraphView* para, float max_width, float* out_w, float* out_h) {
  if (para == nullptr) return;
  auto* s = static_cast<AndroidSurface*>(ctx);
  if (s->jvm == nullptr || s->measurer.target == nullptr || s->measurer.measure_view_method == nullptr ||
      s->measurer.view_obj == nullptr || s->measure_out == nullptr) {
    return;
  }
  with_env(s->jvm, [&](JNIEnv* env) {
    if (env->PushLocalFrame(16) != JNI_OK) {
      nv::android::clear_exception(env);
      return;
    }
    if (attach_paragraph_view(env, s->measurer, *para)) {
      const float nan_out[2] = {NAN, NAN};
      env->SetFloatArrayRegion(s->measure_out, 0, 2, nan_out);  // a measurer that writes nothing -> 0 x 0
      if (!env->ExceptionCheck()) {
        env->CallVoidMethod(s->measurer.target, s->measurer.measure_view_method, s->measurer.view_obj, max_width,
                            s->measure_out);
        if (!env->ExceptionCheck()) {
          float wh[2] = {NAN, NAN};
          env->GetFloatArrayRegion(s->measure_out, 0, 2, wh);
          if (!env->ExceptionCheck()) {
            *out_w = wh[0];
            *out_h = wh[1];
          }
        }
      }
      // Clear any Java exception before calling `detach()` (`-Xcheck:jni` treats JNI calls with a
      // pending exception as fatal) and unconditionally detach native direct buffers before return.
      nv::android::clear_exception(env);
      env->CallVoidMethod(s->measurer.view_obj, s->measurer.view_detach);
    }
    nv::android::clear_exception(env);
    env->PopLocalFrame(nullptr);
  });
}

/// `NvRuntimeHitTestParagraphFn` over `NativeRuntime.TextMeasurer#hitTestParagraphView`.
uint32_t on_hit_test(void* ctx, const NvTextParagraphView* para, float box_width, float x, float y) {
  if (para == nullptr || para->runs == nullptr || para->run_count == 0u) return 0u;
  auto* s = static_cast<AndroidSurface*>(ctx);
  if (s->jvm == nullptr || s->measurer.target == nullptr || s->measurer.hit_test_view_method == nullptr ||
      s->measurer.view_obj == nullptr) {
    return 0u;
  }
  uint32_t hit = 0u;
  with_env(s->jvm, [&](JNIEnv* env) {
    if (env->PushLocalFrame(16) != JNI_OK) {
      nv::android::clear_exception(env);
      return;
    }
    if (attach_paragraph_view(env, s->measurer, *para)) {
      const jint res = env->CallIntMethod(s->measurer.target, s->measurer.hit_test_view_method, s->measurer.view_obj,
                                          box_width, x, y);
      if (!env->ExceptionCheck()) hit = static_cast<uint32_t>(res);
      nv::android::clear_exception(env);
      env->CallVoidMethod(s->measurer.view_obj, s->measurer.view_detach);
    }
    nv::android::clear_exception(env);
    env->PopLocalFrame(nullptr);
  });
  return hit;
}

/// `NvRuntimeLayoutParagraphPlaceholdersFn` over `NativeRuntime.TextMeasurer#layoutParagraphPlaceholdersView`.
void on_layout_placeholders(void* ctx, const NvTextParagraphView* para, float max_width,
                            NvPlaceholderLayout* out_places, uint32_t out_cap,
                            uint32_t* out_count, float* out_w, float* out_h) {
  if (out_count != nullptr) *out_count = std::numeric_limits<uint32_t>::max();  // unsupported sentinel -> heuristic
  if (out_w != nullptr) *out_w = 0.0f;
  if (out_h != nullptr) *out_h = 0.0f;
  auto* s = static_cast<AndroidSurface*>(ctx);
  constexpr uint32_t kMaxPhCap = static_cast<uint32_t>(std::numeric_limits<jsize>::max() / 4);
  if (para == nullptr || out_cap > kMaxPhCap || s->jvm == nullptr || s->measurer.target == nullptr ||
      s->measurer.layout_placeholders_view_method == nullptr || s->measurer.view_obj == nullptr || s->measure_out == nullptr) return;
  with_env(s->jvm, [&](JNIEnv* env) {
    if (env->PushLocalFrame(16) != JNI_OK) { nv::android::clear_exception(env); return; }
    const jsize need = static_cast<jsize>(std::max<uint32_t>(out_cap, 1u));
    if (s->measurer.ph_cap < need || s->measurer.ph_node_ids == nullptr || s->measurer.ph_rects == nullptr) {
      jintArray ids_loc = env->NewIntArray(need);
      jfloatArray rects_loc = env->NewFloatArray(need * 4);
      if (ids_loc && rects_loc && !env->ExceptionCheck()) {
        auto ids_g = static_cast<jintArray>(env->NewGlobalRef(ids_loc));
        auto rects_g = static_cast<jfloatArray>(env->NewGlobalRef(rects_loc));
        if (ids_g && rects_g && !env->ExceptionCheck()) {
          if (s->measurer.ph_node_ids) env->DeleteGlobalRef(s->measurer.ph_node_ids);
          if (s->measurer.ph_rects) env->DeleteGlobalRef(s->measurer.ph_rects);
          s->measurer.ph_node_ids = ids_g; s->measurer.ph_rects = rects_g; s->measurer.ph_cap = need;
        } else {
          if (ids_g) env->DeleteGlobalRef(ids_g);
          if (rects_g) env->DeleteGlobalRef(rects_g);
        }
      }
      if (ids_loc) env->DeleteLocalRef(ids_loc);
      if (rects_loc) env->DeleteLocalRef(rects_loc);
      nv::android::clear_exception(env);
    }
    if (s->measurer.ph_cap >= need && s->measurer.ph_node_ids && s->measurer.ph_rects &&
        attach_paragraph_view(env, s->measurer, *para)) {
      const float nan_out[2] = {NAN, NAN};
      env->SetFloatArrayRegion(s->measure_out, 0, 2, nan_out);
      const jint n = !env->ExceptionCheck() ? env->CallIntMethod(
          s->measurer.target, s->measurer.layout_placeholders_view_method, s->measurer.view_obj, max_width,
          s->measure_out, s->measurer.ph_node_ids, s->measurer.ph_rects) : -1;
      if (!env->ExceptionCheck() && n >= 0) {
        float wh[2] = {0.0f, 0.0f};
        env->GetFloatArrayRegion(s->measure_out, 0, 2, wh);
        if (!env->ExceptionCheck()) { if (out_w) *out_w = wh[0]; if (out_h) *out_h = wh[1]; }
        const uint32_t take = std::min<uint32_t>(static_cast<uint32_t>(n), std::min<uint32_t>(out_cap, static_cast<uint32_t>(s->measurer.ph_cap)));
        if (take == 0u || out_places == nullptr) {
          if (!env->ExceptionCheck() && out_count) *out_count = 0u;
        } else if (!env->ExceptionCheck()) {
          jint* ids = env->GetIntArrayElements(s->measurer.ph_node_ids, nullptr);
          jfloat* rects = env->GetFloatArrayElements(s->measurer.ph_rects, nullptr);
          if (ids && rects) {
            for (uint32_t i = 0u; i < take; ++i)
              out_places[i] = NvPlaceholderLayout{static_cast<uint32_t>(ids[i]), rects[i * 4u], rects[i * 4u + 1u], rects[i * 4u + 2u], rects[i * 4u + 3u]};
            if (out_count) *out_count = take;
          }
          if (rects) env->ReleaseFloatArrayElements(s->measurer.ph_rects, rects, JNI_ABORT);
          if (ids) env->ReleaseIntArrayElements(s->measurer.ph_node_ids, ids, JNI_ABORT);
        }
      }
      nv::android::clear_exception(env);
      env->CallVoidMethod(s->measurer.view_obj, s->measurer.view_detach);
    }
    nv::android::clear_exception(env);
    env->PopLocalFrame(nullptr);
  });
}

/// Resolves `target`'s `name` + `sig` method and creates a `GlobalRef` into `out` without
/// modifying any existing slot; `false` on failure (with pending JNI exceptions cleared).
bool prepare_callback(JNIEnv* env, nv::android::JavaCallback& out, jobject target, const char* name,
                      const char* sig) {
  out = {};
  if (target == nullptr) return true;
  jclass cls = env->GetObjectClass(target);
  if (cls == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    if (cls != nullptr) env->DeleteLocalRef(cls);
    return false;
  }
  jmethodID mid = env->GetMethodID(cls, name, sig);
  env->DeleteLocalRef(cls);
  if (mid == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    return false;
  }
  jobject ref = env->NewGlobalRef(target);
  if (ref == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    if (ref != nullptr) env->DeleteGlobalRef(ref);
    return false;
  }
  out.target = ref;
  out.method = mid;
  return true;
}

/// Replaces `slot` with `target`'s `name` + `sig` method; `false` (slot cleared) when it has none.
bool bind_callback(JNIEnv* env, nv::android::JavaCallback& slot, jobject target, const char* name,
                   const char* sig) {
  slot.release(env);
  return prepare_callback(env, slot, target, name, sig);
}

}  // namespace

extern "C" {

static jint dispatch_events_jni(JNIEnv* env, jlong handle, jobject ring, jint len,
                                jintArray out_changed, jintArray out_disposition, bool use_ex) {
  AndroidSurface* s = owned_surface(handle);
  write_out(env, out_changed, 0);
  write_out(env, out_disposition, static_cast<jint>(NV_INPUT_DISPOSITION_PASS_THROUGH));
  if (s == nullptr) return NV_RUNTIME_INVALID_ARG;
  const auto* data = ring != nullptr ? static_cast<const uint8_t*>(env->GetDirectBufferAddress(ring)) : nullptr;
  std::span<const uint8_t> arena;
  if (data == nullptr || len < static_cast<jint>(nv::host::kEventWireHeaderSize) ||
      static_cast<jlong>(len) > env->GetDirectBufferCapacity(ring) ||
      !decode_nv0v(data, static_cast<size_t>(len), s->surface_id, s->events, &arena)) {
    s->last_error = "malformed NV0V v2 EventRing (direct buffer, exact length, valid framing & UTF-8 required)";
    return NV_RUNTIME_INVALID_ARG;
  }
  release_scene(*s);
  bool changed = false;
  uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
  uint32_t outcome = 0u;
  const NvEventBatch batch{
      s->events.empty() ? nullptr : s->events.data(),
      arena.empty() ? nullptr : arena.data(),
      static_cast<uint32_t>(s->events.size()),
      static_cast<uint32_t>(arena.size()),
  };
  const NvRuntimeStatus st = use_ex
      ? s->session.dispatch_events_ex(batch, &changed, out_disposition != nullptr ? &disp : nullptr,
                                      out_disposition != nullptr ? &outcome : nullptr)
      : s->session.dispatch_events(batch, &changed);
  write_out(env, out_changed, changed ? 1 : 0);
  write_out(env, out_disposition, static_cast<jint>(disp | outcome));
  return status_of(*s, st);
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_dispatchEvents(JNIEnv* env, jclass, jlong handle,
                                                                     jobject ring, jint len, jintArray out_changed) {
  return dispatch_events_jni(env, handle, ring, len, out_changed, nullptr, false);
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_dispatchEventsEx(
    JNIEnv* env, jclass, jlong handle, jobject ring, jint len, jintArray out_changed, jintArray out_disposition) {
  return dispatch_events_jni(env, handle, ring, len, out_changed, out_disposition, true);
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_setGestureSettings(
    JNIEnv*, jclass, jlong handle, jfloat touch_slop_dp, jfloat mouse_drag_slop_px, jint long_press_ms,
    jint double_tap_ms, jfloat min_fling_dp_s, jint max_pointers) {
  AndroidSurface* s = owned_surface(handle);
  if (s == nullptr) return NV_RUNTIME_INVALID_ARG;
  NvGestureSettings gs{};
  gs.touch_slop_dp = touch_slop_dp;
  gs.mouse_drag_slop_px = mouse_drag_slop_px;
  gs.long_press_ms = long_press_ms > 0 ? static_cast<NvDurationMs>(long_press_ms) : 0u;
  gs.double_tap_ms = double_tap_ms > 0 ? static_cast<NvDurationMs>(double_tap_ms) : 0u;
  gs.min_fling_dp_s = min_fling_dp_s;
  gs.max_pointers = max_pointers > 0 ? static_cast<uint32_t>(max_pointers) : 0u;
  return status_of(*s, s->session.set_gesture_settings(&gs));
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_setReducedMotion(
    JNIEnv*, jclass, jlong handle, jboolean reduced) {
  AndroidSurface* s = owned_surface(handle);
  if (s == nullptr) return NV_RUNTIME_INVALID_ARG;
  return status_of(*s, s->session.set_reduced_motion(reduced != JNI_FALSE));
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_setTextMeasurer(JNIEnv* env, jclass, jlong handle,
                                                                      jobject measurer) {
  AndroidSurface* s = owned_surface(handle);
  if (s == nullptr) return NV_RUNTIME_INVALID_ARG;
  release_scene(*s);
  if (measurer == nullptr) {
    const NvRuntimeStatus st = s->session.clear_paragraph_measurer();
    if (st == NV_RUNTIME_OK) s->measurer.release(env);
    return status_of(*s, st);
  }
  // Prepare the new measurer & out array before touching the runtime so replacing an active
  // measurer triggers only ONE relayout/wake (never clear + set) and leaves the old one intact on error.
  jclass cls = env->GetObjectClass(measurer);
  if (cls == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    if (cls != nullptr) env->DeleteLocalRef(cls);
    s->last_error = "failed resolving TextMeasurer class";
    return NV_RUNTIME_INVALID_ARG;
  }
  jmethodID measure_mid = env->GetMethodID(cls, "measureParagraphView", "(Lio/github/nativeview/host/ParagraphView;F[F)V");
  if (measure_mid == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    measure_mid = nullptr;
  }
  jmethodID hit_mid = env->GetMethodID(cls, "hitTestParagraphView", "(Lio/github/nativeview/host/ParagraphView;FFF)I");
  if (hit_mid == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    hit_mid = nullptr;
  }
  jmethodID ph_mid = env->GetMethodID(
      cls, "layoutParagraphPlaceholdersView", "(Lio/github/nativeview/host/ParagraphView;F[F[I[F)I");
  if (ph_mid == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    ph_mid = nullptr;
  }
  env->DeleteLocalRef(cls);
  if (measure_mid == nullptr || hit_mid == nullptr) {
    s->last_error = "TextMeasurer missing measureParagraphView(ParagraphView, ...) or hitTestParagraphView(ParagraphView, ...)";
    return NV_RUNTIME_INVALID_ARG;
  }
  jclass view_cls = env->FindClass("io/github/nativeview/host/ParagraphView");
  jmethodID view_ctor = view_cls == nullptr || env->ExceptionCheck() ? nullptr : env->GetMethodID(view_cls, "<init>", "()V");
  jmethodID view_attach = view_ctor == nullptr || env->ExceptionCheck()
      ? nullptr : env->GetMethodID(view_cls, "attach", kParagraphViewAttachSig);
  jmethodID view_detach = view_attach == nullptr || env->ExceptionCheck()
      ? nullptr : env->GetMethodID(view_cls, "detach", "()V");
  jobject view_local = view_detach == nullptr || env->ExceptionCheck() ? nullptr : env->NewObject(view_cls, view_ctor);
  if (view_cls != nullptr) env->DeleteLocalRef(view_cls);
  if (view_local == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    if (view_local != nullptr) env->DeleteLocalRef(view_local);
    s->last_error = "failed resolving or allocating ParagraphView";
    return NV_RUNTIME_INVALID_ARG;
  }
  jobject global = env->NewGlobalRef(measurer);
  jobject view_global = env->NewGlobalRef(view_local);
  env->DeleteLocalRef(view_local);
  if (global == nullptr || view_global == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    if (global != nullptr) env->DeleteGlobalRef(global);
    if (view_global != nullptr) env->DeleteGlobalRef(view_global);
    s->last_error = "out of memory binding TextMeasurer";
    return NV_RUNTIME_ERROR;
  }
  if (s->measure_out == nullptr) {
    jfloatArray local = env->NewFloatArray(2);
    if (local == nullptr || env->ExceptionCheck()) {
      clear_exception(env);
      if (local != nullptr) env->DeleteLocalRef(local);
      env->DeleteGlobalRef(global);
      env->DeleteGlobalRef(view_global);
      s->last_error = "out of memory allocating the measurer out array";
      return NV_RUNTIME_ERROR;
    }
    auto global_out = static_cast<jfloatArray>(env->NewGlobalRef(local));
    env->DeleteLocalRef(local);
    if (global_out == nullptr || env->ExceptionCheck()) {
      clear_exception(env);
      if (global_out != nullptr) env->DeleteGlobalRef(global_out);
      env->DeleteGlobalRef(global);
      env->DeleteGlobalRef(view_global);
      s->last_error = "out of memory allocating the measurer out array";
      return NV_RUNTIME_ERROR;
    }
    s->measure_out = global_out;
  }
  jobject prev_target = std::exchange(s->measurer.target, global);
  jmethodID prev_measure = std::exchange(s->measurer.measure_view_method, measure_mid);
  jmethodID prev_hit = std::exchange(s->measurer.hit_test_view_method, hit_mid);
  jmethodID prev_ph = std::exchange(s->measurer.layout_placeholders_view_method, ph_mid);
  jobject prev_view = std::exchange(s->measurer.view_obj, view_global);
  jmethodID prev_attach = std::exchange(s->measurer.view_attach, view_attach);
  jmethodID prev_detach = std::exchange(s->measurer.view_detach, view_detach);
  const bool has_ph = ph_mid != nullptr;
  if (prev_target == nullptr && has_ph) (void)s->session.set_paragraph_placeholder_measurer(&on_layout_placeholders, s);
  const NvRuntimeStatus st = s->session.set_paragraph_measurer(&on_measure, &on_hit_test, s);
  if (st != NV_RUNTIME_OK) {
    if (prev_target == nullptr && has_ph) (void)s->session.set_paragraph_placeholder_measurer(nullptr, nullptr);
    s->measurer.target = prev_target; s->measurer.measure_view_method = prev_measure;
    s->measurer.hit_test_view_method = prev_hit; s->measurer.layout_placeholders_view_method = prev_ph;
    s->measurer.view_obj = prev_view; s->measurer.view_attach = prev_attach; s->measurer.view_detach = prev_detach;
    env->DeleteGlobalRef(global); env->DeleteGlobalRef(view_global);
  } else {
    if (prev_target != nullptr && has_ph != (prev_ph != nullptr))
      (void)s->session.set_paragraph_placeholder_measurer(has_ph ? &on_layout_placeholders : nullptr, s);
    s->measurer.release_buffers(env);
    if (prev_target != nullptr) env->DeleteGlobalRef(prev_target);
    if (prev_view != nullptr) env->DeleteGlobalRef(prev_view);
  }
  return status_of(*s, st);
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_setWakeListener(JNIEnv* env, jclass, jlong handle,
                                                                      jobject listener) {
  AndroidSurface* s = owned_surface(handle);
  if (s == nullptr) return NV_RUNTIME_INVALID_ARG;
  // Clearing drains in-flight wakes, so the old global ref is never used after release.
  NvRuntimeStatus st = s->session.clear_wake_callback();
  if (st != NV_RUNTIME_OK) return status_of(*s, st);
  if (!bind_callback(env, s->wake, listener, "run", "()V")) {
    s->last_error = "wake listener has no run() method";
    return NV_RUNTIME_INVALID_ARG;
  }
  if (listener == nullptr) return status_of(*s, NV_RUNTIME_OK);
  st = s->session.set_wake_callback(&on_wake, s);
  if (st != NV_RUNTIME_OK) s->wake.release(env);
  return status_of(*s, st);
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_setProps(JNIEnv* env, jclass, jlong handle, jobject bin_map,
                                                                jint len, jintArray out_changed) {
  AndroidSurface* s = owned_surface(handle);
  write_out(env, out_changed, 0);
  if (s == nullptr) return NV_RUNTIME_INVALID_ARG;
  std::span<const uint8_t> bytes;
  if (!direct_buffer_span(env, bin_map, len, &bytes)) {
    s->last_error = "setProps needs a direct buffer holding `length` bytes";
    return NV_RUNTIME_INVALID_ARG;
  }
  if (bytes.empty()) {
    release_scene(*s);
    bool changed = false;
    const NvRuntimeStatus st = s->session.set_props(nullptr, 0u, &changed);
    write_out(env, out_changed, changed ? 1 : 0);
    return status_of(*s, st);
  }
  nv::host::BinReader reader(bytes);
  s->props_tree.clear();
  const NvValue root = s->props_tree.read_value(reader);
  if (!reader.ok() || !reader.at_end() || root.tag != NV_VAL_MAP ||
      root.data.map_val.len > std::numeric_limits<uint32_t>::max()) {
    s->props_tree.clear();
    s->last_error = "setProps expects a single valid NvBinValue Map in a direct buffer";
    return NV_RUNTIME_INVALID_ARG;
  }
  release_scene(*s);
  bool changed = false;
  const NvRuntimeStatus st =
      s->session.set_props(root.data.map_val.ptr, static_cast<uint32_t>(root.data.map_val.len), &changed);
  s->props_tree.clear();
  write_out(env, out_changed, changed ? 1 : 0);
  return status_of(*s, st);
}

JNIEXPORT jbyteArray JNICALL Java_io_github_nativeview_host_NativeRuntime_drainEmittedEvents(JNIEnv* env, jclass, jlong handle,
                                                                                jintArray out_status) {
  AndroidSurface* s = owned_surface(handle);
  if (s == nullptr) {
    write_out(env, out_status, NV_RUNTIME_INVALID_ARG);
    return nullptr;
  }
  release_scene(*s);
  NvEventBatch batch{nullptr, nullptr, 0u, 0u};
  const NvRuntimeStatus st = s->session.drain_emitted_events(&batch);
  // Apps without `NV_IFACE_COMPONENT` (or detached/Frame-0/paired surfaces) return UNSUPPORTED:
  // never clobber `last_error` or allocate an error string for a benign capability check.
  if (st == NV_RUNTIME_UNSUPPORTED) {
    write_out(env, out_status, static_cast<jint>(st));
    return nullptr;
  }
  const jint code = status_of(*s, st);
  write_out(env, out_status, code);
  if (st != NV_RUNTIME_OK || batch.events == nullptr || batch.event_count == 0u) return nullptr;
  if (batch.bytes_len > 0u && batch.bytes == nullptr) {
    s->last_error = "drainEmittedEvents returned null arena for non-zero bytes_len";
    write_out(env, out_status, NV_RUNTIME_ERROR);
    return nullptr;
  }
  const uint64_t ev_bytes = uint64_t{batch.event_count} * NV_EVENT_SIZE;
  const uint64_t total = nv::host::kEventWireHeaderSize + ev_bytes + uint64_t{batch.bytes_len};
  if (total > static_cast<uint64_t>(std::numeric_limits<jsize>::max())) {
    s->last_error = "drainEmittedEvents batch exceeds JNI array limit";
    write_out(env, out_status, NV_RUNTIME_ERROR);
    return nullptr;
  }
  uint8_t hdr[nv::host::kEventWireHeaderSize];
  nv_store_u32_le(hdr + 0u, nv::host::kEventWireMagic);
  nv_store_u16_le(hdr + 4u, nv::host::kEventWireVersion);
  nv_store_u32_le(hdr + 6u, batch.event_count);
  nv_store_u32_le(hdr + 10u, batch.bytes_len);
  jbyteArray out = env->NewByteArray(static_cast<jsize>(total));
  if (out == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    s->last_error = "out of memory allocating emitted events byte array";
    write_out(env, out_status, NV_RUNTIME_ERROR);
    return nullptr;
  }
  env->SetByteArrayRegion(out, 0, static_cast<jsize>(nv::host::kEventWireHeaderSize),
                          reinterpret_cast<const jbyte*>(hdr));
  if (clear_exception(env)) {
    s->last_error = "failed writing emitted events header";
    write_out(env, out_status, NV_RUNTIME_ERROR);
    return nullptr;
  }
  env->SetByteArrayRegion(out, static_cast<jsize>(nv::host::kEventWireHeaderSize), static_cast<jsize>(ev_bytes),
                          reinterpret_cast<const jbyte*>(batch.events));
  if (clear_exception(env)) {
    s->last_error = "failed writing emitted events records";
    write_out(env, out_status, NV_RUNTIME_ERROR);
    return nullptr;
  }
  if (batch.bytes_len > 0u) {
    env->SetByteArrayRegion(out, static_cast<jsize>(nv::host::kEventWireHeaderSize + ev_bytes),
                            static_cast<jsize>(batch.bytes_len), reinterpret_cast<const jbyte*>(batch.bytes));
    if (clear_exception(env)) {
      s->last_error = "failed writing emitted events payload";
      write_out(env, out_status, NV_RUNTIME_ERROR);
      return nullptr;
    }
  }
  return out;
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_setIntrinsicSizeInvalidatedListener(JNIEnv* env, jclass,
                                                                                           jlong handle,
                                                                                           jobject listener) {
  AndroidSurface* s = owned_surface(handle);
  if (s == nullptr) return NV_RUNTIME_INVALID_ARG;
  NvRuntimeStatus st = s->session.clear_intrinsic_size_invalidated_callback();
  if (st != NV_RUNTIME_OK) return status_of(*s, st);
  if (!bind_callback(env, s->intrinsic_size_invalidated, listener, "run", "()V")) {
    s->last_error = "intrinsic size listener has no run() method";
    return NV_RUNTIME_INVALID_ARG;
  }
  if (listener == nullptr) return status_of(*s, NV_RUNTIME_OK);
  st = s->session.set_intrinsic_size_invalidated_callback(&on_intrinsic_size_invalidated, s);
  if (st != NV_RUNTIME_OK) s->intrinsic_size_invalidated.release(env);
  return status_of(*s, st);
}

}  // extern "C"
