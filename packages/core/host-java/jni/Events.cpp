// `NV0V` v2 `EventRing` (written by `io.github.nativeview.host.EventRingWriter`) -> aligned `NvEventBatch` ->
// `NvRuntimeApi::dispatch_events`, outbound `drain_emitted_events` -> `NV0V` v2, binary
// `NvBinValue` map props -> `set_props`, plus the host text measurer, wake, intrinsic-size
// invalidation, and `NV_IFACE_HOST = 5` callback bridges into Java.
#include "Surface.hpp"

#include <nv/host/bin_codec.hpp>
#include <nv/host/font_settings.hpp>
#include <nv/host/jni.hpp>
#include <nv/host/utf16.hpp>
#include <nv/host/value_tree.hpp>

#include <cmath>
#include <cstring>
#include <limits>
#include <span>

using nv::android::AndroidSurface;
using nv::android::clear_exception;
using nv::android::direct_buffer_span;
using nv::android::owned_surface;
using nv::android::release_scene;
using nv::android::status_of;
using nv::android::with_env;
using nv::android::write_out;

namespace nv::android {

void JavaMeasurer::release(JNIEnv* env) noexcept {
  if (target != nullptr && env != nullptr) env->DeleteGlobalRef(target);
  if (runs_class != nullptr && env != nullptr) env->DeleteGlobalRef(runs_class);
  target = nullptr;
  runs_class = nullptr;
  runs_ctor = nullptr;
  measure_paragraph_method = nullptr;
  hit_test_paragraph_method = nullptr;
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

bool set_jstr_elem(JNIEnv* env, jobjectArray arr, jsize i, std::string_view utf8) {
  if (utf8.empty()) return true;
  const std::u16string s16 = nv::host::utf8_to_utf16_lossy(utf8);
  if (s16.size() > static_cast<size_t>(std::numeric_limits<jsize>::max())) return false;
  jstring js = env->NewString(reinterpret_cast<const jchar*>(s16.data()), static_cast<jsize>(s16.size()));
  if (js == nullptr || env->ExceptionCheck()) return false;
  env->SetObjectArrayElement(arr, i, js);
  env->DeleteLocalRef(js);
  return !env->ExceptionCheck();
}

/// `para` as one `io.github.nativeview.host.ParagraphRuns` (UTF-16 text + per-run parallel
/// arrays, settings as CSS strings), or `nullptr` on failure. Call inside a local frame.
jobject marshal_paragraph(JNIEnv* env, const nv::android::JavaMeasurer& m, const NvTextParagraphView& para) {
  std::u16string u16;
  const uint32_t run_count = (para.runs != nullptr) ? para.run_count : 0u;
  if (run_count > static_cast<uint32_t>(std::numeric_limits<jsize>::max())) return nullptr;
  std::vector<jint> starts, ends, node_ids, flags, font_weights, font_styles, line_height_units;
  std::vector<jfloat> font_sizes, letter_spacings, line_heights, baseline_shifts;
  jclass string_cls = env->FindClass("java/lang/String");
  if (string_cls == nullptr || env->ExceptionCheck()) return nullptr;
  const auto strings = [&]() { return env->NewObjectArray(static_cast<jsize>(run_count), string_cls, nullptr); };
  jobjectArray families = strings(), variations = strings(), features = strings();
  if (families == nullptr || variations == nullptr || features == nullptr || env->ExceptionCheck()) return nullptr;
  for (uint32_t i = 0u; i < run_count; ++i) {
    const NvTextRun& run = para.runs[i];
    starts.push_back(static_cast<jint>(u16.size()));
    u16.append(nv::host::utf8_to_utf16_lossy(nv::host::run_text_view(para, run)));
    ends.push_back(static_cast<jint>(u16.size()));
    node_ids.push_back(static_cast<jint>(run.node_id));
    flags.push_back(static_cast<jint>(run.run_flags));
    font_sizes.push_back(run.font_size);
    font_weights.push_back(static_cast<jint>(run.font_weight));
    font_styles.push_back(static_cast<jint>(run.font_style));
    letter_spacings.push_back(run.letter_spacing);
    line_heights.push_back(run.line_height);
    line_height_units.push_back(static_cast<jint>(run.line_height_unit));
    baseline_shifts.push_back(run.baseline_shift);
    const jsize at = static_cast<jsize>(i);
    const auto vars = nv::host::run_variations(para, run);
    const auto feats = nv::host::run_features(para, run);
    if (!set_jstr_elem(env, families, at, nv::host::run_font_family_view(para, run)) ||
        (!vars.empty() && !set_jstr_elem(env, variations, at, nv::host::format_font_settings_css(vars))) ||
        (!feats.empty() && !set_jstr_elem(env, features, at, nv::host::format_font_settings_css(feats)))) {
      return nullptr;
    }
  }
  if (run_count == 0u) u16 = nv::host::utf8_to_utf16_lossy(nv::host::str_view(para.text));
  if (u16.size() > static_cast<size_t>(std::numeric_limits<jsize>::max())) return nullptr;
  jstring text = env->NewString(reinterpret_cast<const jchar*>(u16.data()), static_cast<jsize>(u16.size()));
  const auto ints = [&](const std::vector<jint>& v) -> jintArray {
    jintArray a = env->NewIntArray(static_cast<jsize>(v.size()));
    if (a != nullptr && !v.empty()) env->SetIntArrayRegion(a, 0, static_cast<jsize>(v.size()), v.data());
    return a;
  };
  const auto floats = [&](const std::vector<jfloat>& v) -> jfloatArray {
    jfloatArray a = env->NewFloatArray(static_cast<jsize>(v.size()));
    if (a != nullptr && !v.empty()) env->SetFloatArrayRegion(a, 0, static_cast<jsize>(v.size()), v.data());
    return a;
  };
  if (text == nullptr || env->ExceptionCheck()) return nullptr;
  jobject out = env->NewObject(
      m.runs_class, m.runs_ctor, text, ints(starts), ints(ends), ints(node_ids), ints(flags), floats(font_sizes),
      ints(font_weights), ints(font_styles), families, variations, features, floats(letter_spacings),
      floats(line_heights), ints(line_height_units), floats(baseline_shifts), static_cast<jint>(para.text_align),
      static_cast<jint>(para.base_direction), static_cast<jint>(para.max_lines), static_cast<jint>(para.white_space),
      static_cast<jint>(para.word_break), static_cast<jint>(para.overflow_wrap));
  return env->ExceptionCheck() ? nullptr : out;
}

/// `NvRuntimeMeasureParagraphFn` over `NativeRuntime.TextMeasurer#measureParagraph`: preserves
/// every run's typography (size, weight, style, family, letter spacing, line height) and paragraph
/// alignment/direction across JNI.
void on_measure(void* ctx, const NvTextParagraphView* para, float max_width, float* out_w, float* out_h) {
  if (para == nullptr) return;
  auto* s = static_cast<AndroidSurface*>(ctx);
  if (s->jvm == nullptr || s->measurer.target == nullptr || s->measurer.measure_paragraph_method == nullptr ||
      s->measure_out == nullptr) {
    return;
  }
  with_env(s->jvm, [&](JNIEnv* env) {
    if (env->PushLocalFrame(32) != JNI_OK) {
      nv::android::clear_exception(env);
      return;
    }
    if (jobject runs = marshal_paragraph(env, s->measurer, *para)) {
      const float nan_out[2] = {NAN, NAN};
      env->SetFloatArrayRegion(s->measure_out, 0, 2, nan_out);  // a measurer that writes nothing -> 0 x 0
      if (!env->ExceptionCheck()) {
        env->CallVoidMethod(s->measurer.target, s->measurer.measure_paragraph_method, runs, max_width, s->measure_out);
        if (!env->ExceptionCheck()) {
          float wh[2] = {NAN, NAN};
          env->GetFloatArrayRegion(s->measure_out, 0, 2, wh);
          if (!env->ExceptionCheck()) {
            *out_w = wh[0];
            *out_h = wh[1];
          }
        }
      }
    }
    // Never call `PopLocalFrame` with a pending JNI exception (`-Xcheck:jni` treats that as fatal).
    nv::android::clear_exception(env);
    env->PopLocalFrame(nullptr);
  });
}

/// `NvRuntimeHitTestParagraphFn` over `NativeRuntime.TextMeasurer#hitTestParagraph`.
uint32_t on_hit_test(void* ctx, const NvTextParagraphView* para, float box_width, float x, float y) {
  if (para == nullptr || para->runs == nullptr || para->run_count == 0u) return 0u;
  auto* s = static_cast<AndroidSurface*>(ctx);
  if (s->jvm == nullptr || s->measurer.target == nullptr || s->measurer.hit_test_paragraph_method == nullptr) {
    return 0u;
  }
  uint32_t hit = 0u;
  with_env(s->jvm, [&](JNIEnv* env) {
    if (env->PushLocalFrame(32) != JNI_OK) {
      nv::android::clear_exception(env);
      return;
    }
    if (jobject runs = marshal_paragraph(env, s->measurer, *para)) {
      const jint res = env->CallIntMethod(s->measurer.target, s->measurer.hit_test_paragraph_method, runs, box_width, x, y);
      if (!env->ExceptionCheck()) hit = static_cast<uint32_t>(res);
    }
    nv::android::clear_exception(env);
    env->PopLocalFrame(nullptr);
  });
  return hit;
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
  jmethodID measure_mid = env->GetMethodID(cls, "measureParagraph", "(Lio/github/nativeview/host/ParagraphRuns;F[F)V");
  if (measure_mid == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    measure_mid = nullptr;
  }
  jmethodID hit_mid = env->GetMethodID(cls, "hitTestParagraph", "(Lio/github/nativeview/host/ParagraphRuns;FFF)I");
  if (hit_mid == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    hit_mid = nullptr;
  }
  env->DeleteLocalRef(cls);
  if (measure_mid == nullptr || hit_mid == nullptr) {
    s->last_error = "TextMeasurer missing measureParagraph(ParagraphRuns, ...) or hitTestParagraph(ParagraphRuns, ...)";
    return NV_RUNTIME_INVALID_ARG;
  }
  jclass runs_local = env->FindClass("io/github/nativeview/host/ParagraphRuns");
  jmethodID runs_ctor = runs_local == nullptr || env->ExceptionCheck() ? nullptr : env->GetMethodID(
      runs_local, "<init>",
      "(Ljava/lang/String;[I[I[I[I[F[I[I[Ljava/lang/String;[Ljava/lang/String;[Ljava/lang/String;[F[F[I[FIIIIII)V");
  if (runs_ctor == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    if (runs_local != nullptr) env->DeleteLocalRef(runs_local);
    s->last_error = "failed resolving ParagraphRuns";
    return NV_RUNTIME_INVALID_ARG;
  }
  jobject global = env->NewGlobalRef(measurer);
  auto runs_class = static_cast<jclass>(env->NewGlobalRef(runs_local));
  env->DeleteLocalRef(runs_local);
  if (global == nullptr || runs_class == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    if (global != nullptr) env->DeleteGlobalRef(global);
    if (runs_class != nullptr) env->DeleteGlobalRef(runs_class);
    s->last_error = "out of memory binding TextMeasurer";
    return NV_RUNTIME_ERROR;
  }
  nv::android::JavaMeasurer next{global, measure_mid, hit_mid, runs_class, runs_ctor};
  if (s->measure_out == nullptr) {
    jfloatArray local = env->NewFloatArray(2);
    if (local == nullptr || env->ExceptionCheck()) {
      clear_exception(env);
      if (local != nullptr) env->DeleteLocalRef(local);
      next.release(env);
      s->last_error = "out of memory allocating the measurer out array";
      return NV_RUNTIME_ERROR;
    }
    auto global_out = static_cast<jfloatArray>(env->NewGlobalRef(local));
    env->DeleteLocalRef(local);
    if (global_out == nullptr || env->ExceptionCheck()) {
      clear_exception(env);
      if (global_out != nullptr) env->DeleteGlobalRef(global_out);
      next.release(env);
      s->last_error = "out of memory allocating the measurer out array";
      return NV_RUNTIME_ERROR;
    }
    s->measure_out = global_out;
  }
  nv::android::JavaMeasurer prev = s->measurer;
  s->measurer = next;
  const NvRuntimeStatus st = s->session.set_paragraph_measurer(&on_measure, &on_hit_test, s);
  if (st != NV_RUNTIME_OK) {
    s->measurer = prev;
    next.release(env);
  } else {
    prev.release(env);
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
