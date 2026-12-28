// NV host runtime: shared JNI scene-frame packer turning a validated `NvSceneView` /
// `SceneReader` into the generated `NvJniFrame` layout (`long[]` header + cached zero-copy
// `DirectByteBuffer[]` slabs) read by `io.github.nativeview.host.SceneReader`. Only JNI code includes this
// header (it needs `<jni.h>`); every call is CheckJNI-clean.
#pragma once

#include <jni.h>

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <iterator>
#include <span>
#include <utility>
#include <vector>

#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_jni_frame.generated.hpp>
#include <nv/host/scene_reader.hpp>

namespace nv::host::jni {

/// `true` (and the exception cleared) when a JNI call left an exception pending.
[[nodiscard]] inline bool clear_exception(JNIEnv* env) noexcept {
  if (!env->ExceptionCheck()) return false;
  env->ExceptionClear();
  return true;
}

/// `GlobalRef` `DirectByteBuffer` over native memory, recreated only when `(ptr, len)` changes.
class CachedDirectBuffer {
 public:
  CachedDirectBuffer() noexcept = default;
  CachedDirectBuffer(const CachedDirectBuffer&) = delete;
  CachedDirectBuffer& operator=(const CachedDirectBuffer&) = delete;
  CachedDirectBuffer(CachedDirectBuffer&& o) noexcept
      : ptr_(std::exchange(o.ptr_, nullptr)), len_(std::exchange(o.len_, 0u)), ref_(std::exchange(o.ref_, nullptr)) {}

  /// Sets `*out` to the global ref for `[ptr, ptr + len)` (`nullptr` for an empty range). `false`
  /// on a JNI failure, with the pending exception cleared and `*out == nullptr`.
  [[nodiscard]] inline bool sync(JNIEnv* env, const void* ptr, size_t len, jobject* out) {
    *out = nullptr;
    if (ptr == nullptr || len == 0u) { release(env); return true; }
    if (ref_ != nullptr && ptr_ == ptr && len_ == len) { *out = ref_; return true; }
    release(env);
    jobject local = env->NewDirectByteBuffer(const_cast<void*>(ptr), static_cast<jlong>(len));
    if (local == nullptr) { (void)clear_exception(env); return false; }
    ref_ = env->NewGlobalRef(local);
    env->DeleteLocalRef(local);
    if (ref_ == nullptr) { (void)clear_exception(env); return false; }  // OOM may leave exception
    ptr_ = ptr;
    len_ = len;
    *out = ref_;
    return true;
  }

  inline void release(JNIEnv* env) noexcept {
    if (ref_ != nullptr && env != nullptr) env->DeleteGlobalRef(ref_);
    ref_ = nullptr; ptr_ = nullptr; len_ = 0u;
  }

 private:
  const void* ptr_ = nullptr;
  size_t len_ = 0u;
  jobject ref_ = nullptr;
};

/// Packs validated `(SceneReader, NvSceneView)` frames into the generated `NvJniFrame` arrays
/// (`long[]` header + `ByteBuffer[]` slabs) while caching `DirectByteBuffer` global refs across
/// frames. Used by both `hosts/android-shell` and `NvWidgetsAndroid`.
class JniFramePacker {
 public:
  JniFramePacker() noexcept = default;
  JniFramePacker(const JniFramePacker&) = delete;
  JniFramePacker& operator=(const JniFramePacker&) = delete;

  /// Packs `(r, v)` into `header` and `slabs`. Returns `false` (pending JNI exception cleared and
  /// cached slab refs reset) on null arguments, any JNI failure, or `table_count > MAX_TABLES`.
  [[nodiscard]] inline bool pack(JNIEnv* env, const SceneReader& r, const NvSceneView& v,
                                 jlongArray header, jobjectArray slabs) {
    namespace frame = nv::jni_frame;
    if (env == nullptr || header == nullptr || slabs == nullptr || v.table_count > frame::MAX_TABLES) return false;
    const size_t header_words = frame::header_len(v.table_count);
    const size_t active_slabs = frame::slabs_len(v.table_count);
    const size_t header_len = static_cast<size_t>(env->GetArrayLength(header));
    const size_t slabs_len = static_cast<size_t>(env->GetArrayLength(slabs));
    if (header_len < header_words || slabs_len < active_slabs) {
      if (header_len >= frame::H_TABLES) {
        const jlong needed = static_cast<jlong>(v.table_count);
        env->SetLongArrayRegion(header, static_cast<jsize>(frame::H_TABLE_COUNT), 1, &needed);
        (void)clear_exception(env);
      }
      return false;
    }
    auto fail = [&]() noexcept { reset_after_failure(env); return false; };
    if (header_buf_.size() < header_words) header_buf_.resize(header_words);
    if (slabs_.size() < active_slabs) slabs_.resize(active_slabs);
    jlong* h = header_buf_.data();
    h[frame::H_SCHEMA] = static_cast<jlong>(v.schema_hash);
    h[frame::H_FRAME_ID] = static_cast<jlong>(v.frame_id);
    h[frame::H_NODE_CAPACITY] = v.node_capacity;
    h[frame::H_DIRTY_COUNT] = v.dirty_count;
    h[frame::H_MOVED_COUNT] = v.moved_count;
    h[frame::H_REMOVED_COUNT] = v.removed_count;
    h[frame::H_TEXT_LEN] = v.text_slab_len;
    h[frame::H_CHILDREN_LEN] = v.children_slab_len;
    h[frame::H_TABLE_COUNT] = v.table_count;
    h[frame::H_SCROLL_COUNT] = v.scroll_count;
    h[frame::H_SCENE_EPOCH] = v.scene_epoch;
    h[frame::H_DIRTY_RESOURCE_COUNT] = v.dirty_resource_count;
    h[frame::H_PARAGRAPH_COUNT] = v.paragraph_count;
    h[frame::H_PARAGRAPH_RUN_COUNT] = v.paragraph_run_count;
    h[frame::H_PARAGRAPH_TEXT_LEN] = v.paragraph_text_len;
    h[frame::H_OVERLAY_COUNT] = v.overlay_count;
    h[frame::H_TEXT_SLAB_EPOCH] = static_cast<jlong>(v.text_slab_epoch);
    h[frame::H_PARAGRAPH_EPOCH] = static_cast<jlong>(v.paragraph_epoch);
    h[frame::H_PARAM_OVERRIDE_COUNT] = v.param_override_count;
    const size_t n2p_bytes =
        v.node_to_paragraph != nullptr ? static_cast<size_t>(v.node_capacity) * sizeof(uint32_t) : 0u;
    const bool slabs_ok =
        set_slab(env, slabs, frame::S_ROWS, r.rows().data(), bytes_of(r.rows())) &&
        set_slab(env, slabs, frame::S_RECTS, r.rects().data(), bytes_of(r.rects())) &&
        set_slab(env, slabs, frame::S_TEXT, r.text_slab().data(), r.text_slab().size()) &&
        set_slab(env, slabs, frame::S_CHILDREN, r.children_slab().data(), bytes_of(r.children_slab())) &&
        set_slab(env, slabs, frame::S_DIRTY, r.dirty_indices().data(), bytes_of(r.dirty_indices())) &&
        set_slab(env, slabs, frame::S_MOVED, r.moved_indices().data(), bytes_of(r.moved_indices())) &&
        set_slab(env, slabs, frame::S_REMOVED, r.removed_ids().data(), bytes_of(r.removed_ids())) &&
        set_slab(env, slabs, frame::S_DIRTY_RESOURCES, r.dirty_resources().data(), bytes_of(r.dirty_resources())) &&
        set_slab(env, slabs, frame::S_SCROLL_OFFSETS, r.scroll_offsets().data(), bytes_of(r.scroll_offsets())) &&
        set_slab(env, slabs, frame::S_NODE_TO_PARAGRAPH, v.node_to_paragraph, n2p_bytes) &&
        set_slab(env, slabs, frame::S_PARAGRAPHS, v.paragraphs,
                 static_cast<size_t>(v.paragraph_count) * sizeof(NvParagraphSpan)) &&
        set_slab(env, slabs, frame::S_PARAGRAPH_RUNS, v.paragraph_runs,
                 static_cast<size_t>(v.paragraph_run_count) * sizeof(NvTextRun)) &&
        set_slab(env, slabs, frame::S_PARAGRAPH_TEXT, v.paragraph_text, v.paragraph_text_len) &&
        set_slab(env, slabs, frame::S_OVERLAYS, r.overlays().data(), bytes_of(r.overlays())) &&
        set_slab(env, slabs, frame::S_PARAM_OVERRIDES, r.param_overrides().data(), bytes_of(r.param_overrides()));
    if (!slabs_ok) return fail();
    // Fact `i` is slab `S_FACTS + i`: the slab `SceneFacts::resolve` validated when
    // `SceneReader::open` accepted the frame (a rejected table never reaches `pack`).
    for (size_t i = 0u; i < std::size(SCENE_FACT_IDS); ++i) {
      const SceneFactBytes b = r.facts().bytes(i);
      if (!set_slab(env, slabs, frame::S_FACTS + i, b.data, b.len)) return fail();
    }
    for (uint32_t t = 0u; t < v.table_count; ++t) {
      const NvTableView& tv = v.tables[t];
      jlong* th = h + frame::H_TABLES + t * frame::TABLE_HEADER_STRIDE;
      th[frame::TH_KEY] = static_cast<jlong>((static_cast<uint64_t>(tv.key_hi) << 32u) | tv.key_lo);
      th[frame::TH_SLOT] = tv.slot;
      th[frame::TH_WORDS] = tv.words;
      th[frame::TH_ROW_COUNT] = tv.row_count;
      th[frame::TH_DIRTY_COUNT] = tv.dirty_count;
      th[frame::TH_DETACHED_COUNT] = tv.detached_count;
      th[frame::TH_ROW_INDEX_DIR_LEN] = tv.row_index_dir_len;
      th[frame::TH_ROW_INDEX_PAGE_COUNT] = tv.row_index_page_count;
      const size_t base = frame::S_TABLES + static_cast<size_t>(t) * frame::TABLE_SLAB_STRIDE;
      const size_t word = sizeof(uint32_t);
      const size_t row_words = static_cast<size_t>(tv.row_count) * tv.words;
      const size_t page_words = static_cast<size_t>(tv.row_index_page_count) * NV_ROW_INDEX_PAGE_LEN;
      const bool ok =
          set_slab(env, slabs, base + frame::TS_ROWS, tv.rows, row_words * word) &&
          set_slab(env, slabs, base + frame::TS_OWNERS, tv.owners, tv.owners != nullptr ? tv.row_count * word : 0u) &&
          set_slab(env, slabs, base + frame::TS_DIRTY_OWNERS, tv.dirty_owners, tv.dirty_count * word) &&
          set_slab(env, slabs, base + frame::TS_DETACHED_OWNERS, tv.detached_owners, tv.detached_count * word) &&
          set_slab(env, slabs, base + frame::TS_ROW_INDEX_DIR, tv.row_index_dir, tv.row_index_dir_len * word) &&
          set_slab(env, slabs, base + frame::TS_ROW_INDEX_PAGES, tv.row_index_pages, page_words * word);
      if (!ok) return fail();
    }
    // Release cached GlobalRefs for disappeared tables unconditionally (even on compact `slabs`),
    // and null out stale Java array entries that exist within `slabs_len`.
    const size_t stale_end = std::min(std::max(slabs_.size(), slabs_len), frame::slabs_len(prev_table_count_));
    for (size_t slot = active_slabs; slot < stale_end; ++slot) {
      if (slot < slabs_.size()) slabs_[slot].release(env);
      if (slot < slabs_len) {
        env->SetObjectArrayElement(slabs, static_cast<jsize>(slot), nullptr);
        if (clear_exception(env)) return fail();
      }
    }
    prev_table_count_ = v.table_count;
    env->SetLongArrayRegion(header, 0, static_cast<jsize>(header_words), h);
    return clear_exception(env) ? fail() : true;
  }

  /// Drops every cached slab `DirectByteBuffer` global ref.
  inline void release(JNIEnv* env) noexcept {
    for (CachedDirectBuffer& b : slabs_) b.release(env);
    slabs_.clear();
  }

  /// Drops every cached slab buffer and forces the next `pack` to clear all previously-touched
  /// table slots after a partial failure left `slabs` in an indeterminate state.
  inline void reset_after_failure(JNIEnv* env) noexcept {
    release(env);
    prev_table_count_ = static_cast<uint32_t>(nv::jni_frame::MAX_TABLES);
  }

 private:
  template <class T>
  static size_t bytes_of(std::span<const T> s) noexcept {
    return s.size() * sizeof(T);
  }

  [[nodiscard]] inline bool set_slab(JNIEnv* env, jobjectArray slabs, size_t slot, const void* ptr, size_t len) {
    jobject buf = nullptr;
    if (!slabs_[slot].sync(env, ptr, len, &buf)) return false;
    env->SetObjectArrayElement(slabs, static_cast<jsize>(slot), buf);
    return !clear_exception(env);
  }

  /// Pooled slab refs sized lazily to `slabs_len(active_tables)` high-water mark.
  std::vector<CachedDirectBuffer> slabs_;
  std::vector<jlong> header_buf_;
  /// Tables packed by the previous `pack`: only `[table_count, prev_table_count_)` slab slots need
  /// clearing on the next one.
  uint32_t prev_table_count_ = 0u;
};

}  // namespace nv::host::jni
