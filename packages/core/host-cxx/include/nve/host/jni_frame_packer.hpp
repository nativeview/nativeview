// NVE host runtime: shared JNI scene-frame packer turning a validated `NveSceneView` /
// `SceneReader` into the generated `NveJniFrame` layout (`long[]` header + cached zero-copy
// `DirectByteBuffer[]` slabs) read by `dev.nve.host.SceneReader`. Only JNI code includes this
// header (it needs `<jni.h>`); every call is CheckJNI-clean.
#pragma once

#include <jni.h>

#include <array>
#include <cstddef>
#include <cstdint>
#include <iterator>
#include <span>

#include <nve/generated/nve_abi.generated.h>
#include <nve/generated/nve_jni_frame.generated.hpp>
#include <nve/host/scene_reader.hpp>

namespace nve::host::jni {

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

/// Packs validated `(SceneReader, NveSceneView)` frames into the generated `NveJniFrame` arrays
/// (`long[]` header + `ByteBuffer[]` slabs) while caching `DirectByteBuffer` global refs across
/// frames. Used by both `hosts/android-shell` and `NveWidgetsAndroid`.
class JniFramePacker {
 public:
  JniFramePacker() noexcept = default;
  JniFramePacker(const JniFramePacker&) = delete;
  JniFramePacker& operator=(const JniFramePacker&) = delete;

  /// Packs `(r, v)` into `header` and `slabs`. Returns `false` (pending JNI exception cleared and
  /// cached slab refs reset) on null arguments, any JNI failure, or `table_count > MAX_TABLES`.
  [[nodiscard]] inline bool pack(JNIEnv* env, const SceneReader& r, const NveSceneView& v,
                                 jlongArray header, jobjectArray slabs) {
    namespace frame = nve::jni_frame;
    if (env == nullptr || header == nullptr || slabs == nullptr || v.table_count > frame::MAX_TABLES) return false;
    auto fail = [&]() noexcept { reset_after_failure(env); return false; };
    jlong h[frame::HEADER_LEN];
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
    h[frame::H_COMMAND_COUNT] = v.command_count;
    h[frame::H_COMMAND_BYTES_LEN] = v.command_bytes_len;
    h[frame::H_OVERLAY_COUNT] = v.overlay_count;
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
                 static_cast<size_t>(v.paragraph_count) * sizeof(NveParagraphSpan)) &&
        set_slab(env, slabs, frame::S_PARAGRAPH_RUNS, v.paragraph_runs,
                 static_cast<size_t>(v.paragraph_run_count) * sizeof(NveTextRun)) &&
        set_slab(env, slabs, frame::S_PARAGRAPH_TEXT, v.paragraph_text, v.paragraph_text_len) &&
        set_slab(env, slabs, frame::S_COMMANDS, r.commands().data(), bytes_of(r.commands())) &&
        set_slab(env, slabs, frame::S_COMMAND_BYTES, r.command_bytes().data(), r.command_bytes().size()) &&
        set_slab(env, slabs, frame::S_OVERLAYS, r.overlays().data(), bytes_of(r.overlays()));
    if (!slabs_ok) return fail();
    // Fact `i` is slab `S_FACTS + i`: the slab `SceneFacts::resolve` validated when
    // `SceneReader::open` accepted the frame (a rejected table never reaches `pack`).
    for (size_t i = 0u; i < std::size(SCENE_FACT_IDS); ++i) {
      const SceneFactBytes b = r.facts().bytes(i);
      if (!set_slab(env, slabs, frame::S_FACTS + i, b.data, b.len)) return fail();
    }
    for (uint32_t t = 0u; t < v.table_count; ++t) {
      const NveTableView& tv = v.tables[t];
      jlong* th = h + frame::H_TABLES + t * frame::TABLE_HEADER_STRIDE;
      th[frame::TH_KEY] = static_cast<jlong>((static_cast<uint64_t>(tv.key_hi) << 32u) | tv.key_lo);
      th[frame::TH_SLOT] = tv.slot;
      th[frame::TH_WORDS] = tv.words;
      th[frame::TH_ROW_COUNT] = tv.row_count;
      th[frame::TH_DIRTY_COUNT] = tv.dirty_count;
      th[frame::TH_ROW_INDEX_DIR_LEN] = tv.row_index_dir_len;
      th[frame::TH_ROW_INDEX_PAGE_COUNT] = tv.row_index_page_count;
      const size_t base = frame::S_TABLES + t * frame::TABLE_SLAB_STRIDE;
      const size_t word = sizeof(uint32_t);
      const size_t row_words = static_cast<size_t>(tv.row_count) * tv.words;
      const size_t page_words = static_cast<size_t>(tv.row_index_page_count) * NVE_ROW_INDEX_PAGE_LEN;
      const bool ok =
          set_slab(env, slabs, base + frame::TS_ROWS, tv.rows, row_words * word) &&
          set_slab(env, slabs, base + frame::TS_OWNERS, tv.owners,
                   tv.owners != nullptr ? tv.row_count * word : 0u) &&
          set_slab(env, slabs, base + frame::TS_DIRTY_ROWS, tv.dirty_rows, tv.dirty_count * word) &&
          set_slab(env, slabs, base + frame::TS_ROW_INDEX_DIR, tv.row_index_dir, tv.row_index_dir_len * word) &&
          set_slab(env, slabs, base + frame::TS_ROW_INDEX_PAGES, tv.row_index_pages, page_words * word);
      if (!ok) return fail();
    }
    // Only tables that disappeared since the previous frame still hold stale buffers.
    const size_t stale_end =
        frame::S_TABLES + static_cast<size_t>(prev_table_count_) * frame::TABLE_SLAB_STRIDE;
    for (size_t slot = frame::S_TABLES + v.table_count * frame::TABLE_SLAB_STRIDE; slot < stale_end; ++slot) {
      if (!set_slab(env, slabs, slot, nullptr, 0u)) return fail();
    }
    prev_table_count_ = v.table_count;
    env->SetLongArrayRegion(header, 0, static_cast<jsize>(frame::H_TABLES + v.table_count * frame::TABLE_HEADER_STRIDE),
                            h);
    return clear_exception(env) ? fail() : true;
  }

  /// Drops every cached slab `DirectByteBuffer` global ref.
  inline void release(JNIEnv* env) noexcept {
    for (CachedDirectBuffer& b : slabs_) b.release(env);
  }

  /// Drops every cached slab buffer and forces the next `pack` to clear all table slots after a
  /// partial failure left `slabs` in an indeterminate state.
  inline void reset_after_failure(JNIEnv* env) noexcept {
    release(env);
    prev_table_count_ = static_cast<uint32_t>(nve::jni_frame::MAX_TABLES);
  }

 private:
  template <class T>
  static size_t bytes_of(std::span<const T> s) noexcept {
    return s.size() * sizeof(T);
  }

  /// Fills one `slabs[slot]`; `false` (exception cleared) on any JNI failure.
  [[nodiscard]] inline bool set_slab(JNIEnv* env, jobjectArray slabs, size_t slot, const void* ptr,
                                     size_t len) {
    jobject buf = nullptr;
    if (!slabs_[slot].sync(env, ptr, len, &buf)) return false;
    env->SetObjectArrayElement(slabs, static_cast<jsize>(slot), buf);
    return !clear_exception(env);  // e.g. ArrayStoreException: `slabs` is not a ByteBuffer[]
  }

  std::array<CachedDirectBuffer, nve::jni_frame::SLABS_LEN> slabs_{};
  /// Tables packed by the previous `pack`: only `[table_count, prev_table_count_)` slab slots need
  /// clearing on the next one.
  uint32_t prev_table_count_ = 0u;
};

}  // namespace nve::host::jni
