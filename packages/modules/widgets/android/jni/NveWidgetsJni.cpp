// Shared CheckJNI-clean C++20 JNI bridge for `dev.nve.modules.widgets.NveWidgetsNativeBridge`.
// Reuses `packages/core/host-cxx/include/nve/host/jni_frame_packer.hpp` (`JniFramePacker`) and
// `packages/modules/widgets/include/nve_widgets_scene.h`.
#include <jni.h>

#include <cstddef>
#include <cstdint>
#include <limits>
#include <memory>
#include <mutex>
#include <span>
#include <string>
#include <thread>
#include <unordered_map>
#include <vector>

#include <nve/host/jni.hpp>
#include <nve/host/jni_frame_packer.hpp>
#include <nve/host/scene_reader.hpp>

#include "nve_widgets_scene.h"

namespace {

namespace frame = nve::jni_frame;
using nve::host::jni::clear_exception;
using nve::host::jni::JniFramePacker;
using nve::host::jni::to_jbyte_array;
using nve::host::jni::utf8_of;

struct JniWidgetBatch {
  NveWidgetBatch* raw = nullptr;
  JniFramePacker packer{};
  std::thread::id owner_thread{};
  bool in_use = false;
};

std::mutex& batch_mutex() {
  static std::mutex mu;
  return mu;
}

std::unordered_map<jlong, std::unique_ptr<JniWidgetBatch>>& batch_registry() {
  static std::unordered_map<jlong, std::unique_ptr<JniWidgetBatch>> map;
  return map;
}

jlong next_batch_id() {
  static jlong seq = 1;
  return seq++;
}

/// Exclusive owner-thread lease over a registered `JniWidgetBatch`, preventing concurrent
/// `nativeBatchRender`/`nativeBatchEnd` UAF and GlobalRef races.
class BatchLoan {
 public:
  explicit BatchLoan(jlong handle) noexcept : handle_(handle) {
    if (handle_ == 0) return;
    std::lock_guard<std::mutex> lk(batch_mutex());
    const auto it = batch_registry().find(handle_);
    if (it == batch_registry().end() || !it->second) return;
    JniWidgetBatch* b = it->second.get();
    if (b->in_use || b->owner_thread != std::this_thread::get_id() || b->raw == nullptr) return;
    b->in_use = true;
    batch_ = b;
  }

  ~BatchLoan() {
    if (batch_ != nullptr) {
      std::lock_guard<std::mutex> lk(batch_mutex());
      batch_->in_use = false;
    }
  }

  BatchLoan(const BatchLoan&) = delete;
  BatchLoan& operator=(const BatchLoan&) = delete;

  [[nodiscard]] JniWidgetBatch* get() const noexcept { return batch_; }

 private:
  jlong handle_ = 0;
  JniWidgetBatch* batch_ = nullptr;
};

void write_status(JNIEnv* env, jintArray out_status, int32_t status) noexcept {
  if (env == nullptr) return;
  (void)clear_exception(env);
  if (out_status == nullptr) return;
  if (env->GetArrayLength(out_status) < 1) {
    (void)clear_exception(env);
    return;
  }
  const jint val = static_cast<jint>(status);
  env->SetIntArrayRegion(out_status, 0, 1, &val);
  (void)clear_exception(env);
}

bool read_bytes(JNIEnv* env, jbyteArray arr, std::vector<uint8_t>& out) noexcept {
  out.clear();
  if (arr == nullptr) return true;
  const jsize len = env->GetArrayLength(arr);
  if (clear_exception(env) || len < 0) return false;
  if (len == 0) return true;
  try {
    out.resize(static_cast<size_t>(len));
  } catch (...) {
    out.clear();
    return false;
  }
  env->GetByteArrayRegion(arr, 0, len, reinterpret_cast<jbyte*>(out.data()));
  return !clear_exception(env);
}

bool read_utf8_no_nul(JNIEnv* env, jstring s, std::string& out) noexcept {
  if (s == nullptr) return false;
  try {
    out = utf8_of(env, s);
    if (clear_exception(env)) return false;
    return out.find('\0') == std::string::npos;
  } catch (...) {
    (void)clear_exception(env);
    return false;
  }
}

jbyteArray copy_owned_slice_and_free(JNIEnv* env, NveBufferSlice slice, int32_t rc, jintArray out_status) noexcept {
  struct OwnedGuard {
    NveBufferSlice s;
    ~OwnedGuard() { nve_widget_free_buffer(s); }
  } guard{slice};

  if (rc != NVE_RUNTIME_OK) {
    write_status(env, out_status, rc);
    return nullptr;
  }
  if (slice.len > 0u && slice.ptr == nullptr) {
    write_status(env, out_status, NVE_RUNTIME_ERROR);
    return nullptr;
  }
  try {
    const std::span<const uint8_t> view =
        slice.len > 0u ? std::span<const uint8_t>(slice.ptr, slice.len) : std::span<const uint8_t>{};
    jbyteArray arr = to_jbyte_array(env, view);
    const bool had_exc = clear_exception(env);
    if (arr == nullptr || had_exc) {
      write_status(env, out_status, NVE_RUNTIME_ERROR);
      return nullptr;
    }
    write_status(env, out_status, NVE_RUNTIME_OK);
    return arr;
  } catch (...) {
    (void)clear_exception(env);
    write_status(env, out_status, NVE_RUNTIME_ERROR);
    return nullptr;
  }
}

}  // namespace

extern "C" {

JNIEXPORT jint JNICALL Java_dev_nve_modules_widgets_NveWidgetsNativeBridge_nativeConfigureContainer(
    JNIEnv* env, jclass, jstring container_dir) {
  std::string dir;
  if (!read_utf8_no_nul(env, container_dir, dir) || dir.empty()) {
    return NVE_RUNTIME_INVALID_ARG;
  }
  return static_cast<jint>(nve_widget_configure_container(dir.c_str()));
}

JNIEXPORT jbyteArray JNICALL Java_dev_nve_modules_widgets_NveWidgetsNativeBridge_nativeGetTimeline(
    JNIEnv* env, jclass, jstring kind, jint family, jbyteArray config, jintArray out_status) {
  std::string kind_str;
  if (!read_utf8_no_nul(env, kind, kind_str) || family < 0 || family > 255) {
    write_status(env, out_status, NVE_RUNTIME_INVALID_ARG);
    return nullptr;
  }
  std::vector<uint8_t> cfg;
  if (!read_bytes(env, config, cfg) || cfg.size() > std::numeric_limits<uint32_t>::max()) {
    write_status(env, out_status, NVE_RUNTIME_INVALID_ARG);
    return nullptr;
  }
  NveBufferSlice out{nullptr, 0u};
  const int32_t rc = nve_widget_get_timeline(
      kind_str.c_str(),
      static_cast<uint8_t>(family),
      cfg.empty() ? nullptr : cfg.data(),
      static_cast<uint32_t>(cfg.size()),
      &out);
  return copy_owned_slice_and_free(env, out, rc, out_status);
}

JNIEXPORT jbyteArray JNICALL Java_dev_nve_modules_widgets_NveWidgetsNativeBridge_nativeDispatchAction(
    JNIEnv* env, jclass, jbyteArray req_bytes, jintArray out_status) {
  std::vector<uint8_t> req;
  if (!read_bytes(env, req_bytes, req) || req.size() > std::numeric_limits<uint32_t>::max()) {
    write_status(env, out_status, NVE_RUNTIME_INVALID_ARG);
    return nullptr;
  }
  NveBufferSlice out{nullptr, 0u};
  const int32_t rc = nve_widget_dispatch_action(
      req.empty() ? nullptr : req.data(), static_cast<uint32_t>(req.size()), &out);
  return copy_owned_slice_and_free(env, out, rc, out_status);
}

JNIEXPORT jbyteArray JNICALL Java_dev_nve_modules_widgets_NveWidgetsNativeBridge_nativeCompleteHttpAction(
    JNIEnv* env, jclass, jbyteArray resp_bytes, jintArray out_status) {
  std::vector<uint8_t> resp;
  if (!read_bytes(env, resp_bytes, resp) || resp.size() > std::numeric_limits<uint32_t>::max()) {
    write_status(env, out_status, NVE_RUNTIME_INVALID_ARG);
    return nullptr;
  }
  NveBufferSlice out{nullptr, 0u};
  const int32_t rc = nve_widget_complete_http_action(
      resp.empty() ? nullptr : resp.data(), static_cast<uint32_t>(resp.size()), &out);
  return copy_owned_slice_and_free(env, out, rc, out_status);
}

JNIEXPORT jbyteArray JNICALL Java_dev_nve_modules_widgets_NveWidgetsNativeBridge_nativeListConfigOptions(
    JNIEnv* env, jclass, jstring kind, jstring query, jintArray out_status) {
  std::string kind_str;
  if (!read_utf8_no_nul(env, kind, kind_str)) {
    write_status(env, out_status, NVE_RUNTIME_INVALID_ARG);
    return nullptr;
  }
  std::string query_str;
  const char* query_ptr = nullptr;
  if (query != nullptr) {
    if (!read_utf8_no_nul(env, query, query_str)) {
      write_status(env, out_status, NVE_RUNTIME_INVALID_ARG);
      return nullptr;
    }
    query_ptr = query_str.c_str();
  }
  NveBufferSlice out{nullptr, 0u};
  const int32_t rc = nve_widget_list_config_options(kind_str.c_str(), query_ptr, &out);
  return copy_owned_slice_and_free(env, out, rc, out_status);
}

JNIEXPORT jlong JNICALL Java_dev_nve_modules_widgets_NveWidgetsNativeBridge_nativeBatchBegin(
    JNIEnv* env, jclass, jstring kind, jint family, jbyteArray config, jintArray out_status) {
  std::string kind_str;
  if (!read_utf8_no_nul(env, kind, kind_str) || family < 0 || family > 255) {
    write_status(env, out_status, NVE_RUNTIME_INVALID_ARG);
    return 0;
  }
  std::vector<uint8_t> cfg;
  if (!read_bytes(env, config, cfg) || cfg.size() > std::numeric_limits<uint32_t>::max()) {
    write_status(env, out_status, NVE_RUNTIME_INVALID_ARG);
    return 0;
  }
  int32_t status = NVE_RUNTIME_OK;
  NveWidgetBatch* raw = nve_widget_batch_begin(
      kind_str.c_str(),
      static_cast<uint8_t>(family),
      cfg.empty() ? nullptr : cfg.data(),
      static_cast<uint32_t>(cfg.size()),
      &status);
  if (raw == nullptr || status != NVE_RUNTIME_OK) {
    if (raw != nullptr) nve_widget_batch_end(raw);
    write_status(env, out_status, status != NVE_RUNTIME_OK ? status : NVE_RUNTIME_ERROR);
    return 0;
  }
  jlong handle = 0;
  try {
    auto holder = std::make_unique<JniWidgetBatch>();
    holder->raw = raw;
    holder->owner_thread = std::this_thread::get_id();
    std::lock_guard<std::mutex> lk(batch_mutex());
    handle = next_batch_id();
    batch_registry().emplace(handle, std::move(holder));
  } catch (...) {
    nve_widget_batch_end(raw);
    write_status(env, out_status, NVE_RUNTIME_ERROR);
    return 0;
  }
  write_status(env, out_status, NVE_RUNTIME_OK);
  return handle;
}

JNIEXPORT jint JNICALL Java_dev_nve_modules_widgets_NveWidgetsNativeBridge_nativeBatchRender(
    JNIEnv* env,
    jclass,
    jlong batch_handle,
    jlong effective_epoch_s,
    jbyteArray state_bytes,
    jlongArray header,
    jobjectArray slabs) {
  BatchLoan loan(batch_handle);
  JniWidgetBatch* batch = loan.get();
  if (batch == nullptr || header == nullptr || slabs == nullptr) {
    return NVE_RUNTIME_INVALID_ARG;
  }
  if (static_cast<size_t>(env->GetArrayLength(header)) < frame::HEADER_LEN ||
      static_cast<size_t>(env->GetArrayLength(slabs)) < frame::SLABS_LEN) {
    return NVE_RUNTIME_INVALID_ARG;
  }
  std::vector<uint8_t> state;
  if (!read_bytes(env, state_bytes, state) || state.size() > std::numeric_limits<uint32_t>::max()) {
    return NVE_RUNTIME_INVALID_ARG;
  }
  int32_t status = NVE_RUNTIME_OK;
  const NveSceneView* view = nve_widget_batch_render(
      batch->raw,
      static_cast<int64_t>(effective_epoch_s),
      state.empty() ? nullptr : state.data(),
      static_cast<uint32_t>(state.size()),
      &status);
  if (view == nullptr || status != NVE_RUNTIME_OK) {
    return status != NVE_RUNTIME_OK ? status : NVE_RUNTIME_ERROR;
  }
  nve::host::SceneError scene_err = nve::host::SceneError::None;
  const auto reader_opt = nve::host::SceneReader::open(
      view, nve::host::Key64{NVE_RUNTIME_SCHEMA_HASH}, &scene_err);
  if (!reader_opt.has_value() || scene_err != nve::host::SceneError::None) {
    return NVE_RUNTIME_ERROR;
  }
  if (!batch->packer.pack(env, *reader_opt, *view, header, slabs)) {
    batch->packer.reset_after_failure(env);
    return NVE_RUNTIME_INVALID_ARG;
  }
  return NVE_RUNTIME_OK;
}

JNIEXPORT jbyteArray JNICALL Java_dev_nve_modules_widgets_NveWidgetsNativeBridge_nativeBatchResourcePayload(
    JNIEnv* env, jclass, jlong batch_handle, jint resource_id, jlongArray out_kind, jintArray out_status) {
  BatchLoan loan(batch_handle);
  JniWidgetBatch* batch = loan.get();
  if (batch == nullptr || resource_id == 0) {
    write_status(env, out_status, NVE_RUNTIME_INVALID_ARG);
    return nullptr;
  }
  uint64_t kind = 0u;
  NveBufferSlice borrowed{nullptr, 0u};
  // BORROWED slice: MUST NOT be passed to `nve_widget_free_buffer`!
  const int32_t rc = nve_widget_batch_resource_payload(
      batch->raw, static_cast<uint32_t>(resource_id), &kind, &borrowed);
  if (rc != NVE_RUNTIME_OK) {
    write_status(env, out_status, rc);
    return nullptr;
  }
  if (borrowed.len > 0u && borrowed.ptr == nullptr) {
    write_status(env, out_status, NVE_RUNTIME_ERROR);
    return nullptr;
  }
  if (out_kind != nullptr && env->GetArrayLength(out_kind) >= 1) {
    const jlong jkind = static_cast<jlong>(kind);
    env->SetLongArrayRegion(out_kind, 0, 1, &jkind);
    if (clear_exception(env)) {
      write_status(env, out_status, NVE_RUNTIME_INVALID_ARG);
      return nullptr;
    }
  }
  try {
    const std::span<const uint8_t> view =
        borrowed.len > 0u ? std::span<const uint8_t>(borrowed.ptr, borrowed.len) : std::span<const uint8_t>{};
    jbyteArray copy = to_jbyte_array(env, view);
    const bool had_exc = clear_exception(env);
    if (copy == nullptr || had_exc) {
      write_status(env, out_status, NVE_RUNTIME_ERROR);
      return nullptr;
    }
    write_status(env, out_status, NVE_RUNTIME_OK);
    return copy;
  } catch (...) {
    (void)clear_exception(env);
    write_status(env, out_status, NVE_RUNTIME_ERROR);
    return nullptr;
  }
}

JNIEXPORT void JNICALL Java_dev_nve_modules_widgets_NveWidgetsNativeBridge_nativeBatchEnd(
    JNIEnv* env, jclass, jlong batch_handle) {
  if (batch_handle == 0) return;
  std::unique_ptr<JniWidgetBatch> batch;
  {
    std::lock_guard<std::mutex> lk(batch_mutex());
    const auto it = batch_registry().find(batch_handle);
    if (it != batch_registry().end() && it->second && !it->second->in_use &&
        it->second->owner_thread == std::this_thread::get_id()) {
      batch = std::move(it->second);
      batch_registry().erase(it);
    }
  }
  if (!batch) return;
  batch->packer.release(env);
  if (batch->raw != nullptr) {
    nve_widget_batch_end(batch->raw);
    batch->raw = nullptr;
  }
}

}  // extern "C"
