// Strict C++20 mock provider implementing all 10 `extern "C"` functions of `nve_widgets_scene.h`
// for live JVM `-Xcheck:jni` verification of `NveWidgetsJni.cpp` + `JniFramePacker`.
#include <jni.h>

#include <array>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <string>
#include <thread>
#include <unordered_set>
#include <vector>

#include <nve/generated/nve_tables.generated.h>
#include <nve/host/scene_reader.hpp>
#include <nve/widgets/nve_widgets_tables.generated.h>

#include "nve_widgets_scene.h"

namespace {

std::mutex& state_mu() {
  static std::mutex mu;
  return mu;
}

std::string& container_dir_storage() {
  static std::string dir;
  return dir;
}

std::unordered_set<const uint8_t*>& owned_allocs() {
  static std::unordered_set<const uint8_t*> set;
  return set;
}

NveBufferSlice alloc_owned(const std::vector<uint8_t>& bytes) {
  if (bytes.empty()) return {nullptr, 0u};
  auto* copy = new uint8_t[bytes.size()];
  std::memcpy(copy, bytes.data(), bytes.size());
  {
    std::lock_guard<std::mutex> lk(state_mu());
    owned_allocs().insert(copy);
  }
  return {copy, bytes.size()};
}

void put_u8(std::vector<uint8_t>& w, uint8_t v) { w.push_back(v); }
void put_u32(std::vector<uint8_t>& w, uint32_t v) {
  w.push_back(static_cast<uint8_t>(v & 0xFFu));
  w.push_back(static_cast<uint8_t>((v >> 8u) & 0xFFu));
  w.push_back(static_cast<uint8_t>((v >> 16u) & 0xFFu));
  w.push_back(static_cast<uint8_t>((v >> 24u) & 0xFFu));
}
void put_u64(std::vector<uint8_t>& w, uint64_t v) {
  put_u32(w, static_cast<uint32_t>(v & 0xFFFFFFFFu));
  put_u32(w, static_cast<uint32_t>(v >> 32u));
}
void put_f32(std::vector<uint8_t>& w, float v) {
  uint32_t bits = 0u;
  std::memcpy(&bits, &v, sizeof(bits));
  put_u32(w, bits);
}
void put_str(std::vector<uint8_t>& w, const std::string& s) {
  put_u32(w, static_cast<uint32_t>(s.size()));
  w.insert(w.end(), s.begin(), s.end());
}
void put_bytes(std::vector<uint8_t>& w, const std::vector<uint8_t>& b) {
  put_u32(w, static_cast<uint32_t>(b.size()));
  w.insert(w.end(), b.begin(), b.end());
}

}  // namespace

struct NveWidgetBatch {
  std::thread::id owner_thread;
  uint64_t frame_id = 0u;
  std::array<NveNodeRow, 3> rows{};
  std::array<NveLayoutRect, 3> rects{};
  std::string text_slab;
  std::array<uint32_t, 1> children_slab{};

  std::array<uint8_t, 3> top_layer_states{};
  std::array<uint8_t, 3> box_kinds{};
  std::array<uint8_t, 3> focusable{};
  std::array<float, 12> image_dest_rects{};
  std::array<uint32_t, 3> value_generations{};
  uint32_t close_target = 0u;
  uint32_t topmost_modal = 0u;
  std::array<NveSceneFact, 7> facts{};

  // Sparse tables: slot 0 = nve.text (2w), slot 1 = nve.widget.style (1w), slot 2 = nve.widget.action (8w)
  std::array<uint32_t, 2> text_rows{};
  std::array<uint32_t, 1> text_owners{};
  std::array<uint32_t, 1> style_rows{};
  std::array<uint32_t, 1> style_owners{};
  std::array<uint32_t, 8> action_rows{};
  std::array<uint32_t, 1> action_owners{};
  std::array<uint32_t, 1> row_index_dir{};
  std::array<uint32_t, NVE_ROW_INDEX_PAGE_LEN> row_index_page{};
  std::array<NveTableView, 3> tables{};

  // Borrowed canonical WidgetActionPayload (len = 5, 3 zero pad bytes)
  std::array<uint8_t, 12> borrowed_action_payload{};

  NveSceneView view{};

  NveWidgetBatch() : owner_thread(std::this_thread::get_id()) {
    text_slab = "Hello JNI Widget/items/42";
    const uint32_t root_id = (1u << 24u) | 1u;
    const uint32_t child_id = (1u << 24u) | 2u;

    // Node 1 (root)
    rows[1].parent = 0u;
    rows[1].child_off = 0u;
    rows[1].child_len = 1u;
    rows[1].generation = 1u;
    rows[1].primary_slot = NVE_PRIMARY_SLOT_NONE;
    rows[1].flags = NVE_NODE_ROW_FLAG_LIVE;

    // Node 2 (text + widget.style + widget.action)
    rows[2].table_set[0] = (1u << 0u) | (1u << 1u) | (1u << 2u);
    rows[2].parent = root_id;
    rows[2].child_off = 0u;
    rows[2].child_len = 0u;
    rows[2].generation = 1u;
    rows[2].primary_slot = 0u;
    rows[2].flags = NVE_NODE_ROW_FLAG_LIVE;

    children_slab[0] = child_id;
    box_kinds.fill(NVE_BOX_KIND_BOX);

    // Paged row index: node index 2 -> row 0 (stored as row + 1 = 1)
    row_index_dir[0] = 0;
    row_index_page.fill(0u);
    row_index_page[2] = 1u;

    // Table 0: nve.text ("Hello JNI Widget", off=0, len=16)
    text_rows[0] = 0u;
    text_rows[1] = 16u;
    text_owners[0] = child_id;
    tables[0] = make_sparse_table(NVE_TABLE_TEXT_KEY, 0u, 2u, text_rows.data(), text_owners.data());

    // Table 1: nve.widget.style (flags = ACCENTABLE(1), accent_mode = ACCENTED(3))
    style_rows[0] = 1u | (3u << 8u);
    style_owners[0] = child_id;
    tables[1] = make_sparse_table(NVE_TABLE_WIDGET_STYLE_KEY, 1u, 1u, style_rows.data(), style_owners.data());

    // Table 2: nve.widget.action (8 words)
    action_rows[0] = 0x55667788u;  // action_id lo
    action_rows[1] = 0x11223344u;  // action_id hi
    action_rows[2] = 0x44332211u;  // schema_hash lo
    action_rows[3] = 0x88776655u;  // schema_hash hi
    action_rows[4] = 1u | (0u << 8u);  // flags=TAKES_TOGGLE_BOOL, codec=NVE_CODEC
    action_rows[5] = 16u;          // route off ("/items/42")
    action_rows[6] = 9u;           // route len
    action_rows[7] = 7u;           // payload resource id = 7
    action_owners[0] = child_id;
    tables[2] = make_sparse_table(NVE_TABLE_WIDGET_ACTION_KEY, 2u, 8u, action_rows.data(), action_owners.data());

    // Borrowed canonical WidgetActionPayload: [5, 0, 0, 0, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0, 0, 0]
    borrowed_action_payload = {5, 0, 0, 0, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0, 0, 0};

    // Exhaustive 7 SceneFacts
    facts[0] = {nve::host::SCENE_FACT_TOP_LAYER_STATES_ID, 1u, 3u, top_layer_states.data()};
    facts[1] = {nve::host::SCENE_FACT_CLOSE_TARGET_ID, 4u, 1u, reinterpret_cast<const uint8_t*>(&close_target)};
    facts[2] = {nve::host::SCENE_FACT_TOPMOST_MODAL_ID, 4u, 1u, reinterpret_cast<const uint8_t*>(&topmost_modal)};
    facts[3] = {nve::host::SCENE_FACT_BOX_KINDS_ID, 1u, 3u, box_kinds.data()};
    facts[4] = {nve::host::SCENE_FACT_FOCUSABLE_ID, 1u, 3u, focusable.data()};
    facts[5] = {nve::host::SCENE_FACT_IMAGE_DEST_RECT_ID, 16u, 3u, reinterpret_cast<const uint8_t*>(image_dest_rects.data())};
    facts[6] = {nve::host::SCENE_FACT_VALUE_GENERATION_ID, 4u, 3u, reinterpret_cast<const uint8_t*>(value_generations.data())};

    view.schema_hash = NVE_RUNTIME_SCHEMA_HASH;
    view.frame_id = 0u;
    view.node_capacity = 3u;
    view.text_slab_len = static_cast<uint32_t>(text_slab.size());
    view.children_slab_len = 1u;
    view.table_count = 3u;
    view.scene_epoch = 1u;
    view.rows = rows.data();
    view.rects = rects.data();
    view.text_slab = reinterpret_cast<const uint8_t*>(text_slab.data());
    view.children_slab = children_slab.data();
    view.tables = tables.data();
    view.facts = facts.data();
    view.fact_count = static_cast<uint32_t>(facts.size());
  }

  NveTableView make_sparse_table(
      uint64_t key, uint32_t slot, uint32_t words, const uint32_t* rows_ptr, const uint32_t* owners_ptr) {
    NveTableView tv{};
    tv.key_lo = static_cast<uint32_t>(key & 0xFFFFFFFFu);
    tv.key_hi = static_cast<uint32_t>(key >> 32u);
    tv.slot = slot;
    tv.words = words;
    tv.row_count = 1u;
    tv.dirty_count = 0u;
    tv.detached_count = 0u;
    tv._pad0 = 0u;
    tv.rows = rows_ptr;
    tv.owners = owners_ptr;
    tv.dirty_owners = nullptr;
    tv.detached_owners = nullptr;
    tv.row_index_dir = row_index_dir.data();
    tv.row_index_dir_len = 1u;
    tv.row_index_pages = row_index_page.data();
    tv.row_index_page_count = 1u;
    return tv;
  }
};

extern "C" {

int32_t nve_widget_configure_container(const char* container_dir) {
  if (container_dir == nullptr || container_dir[0] == '\0') return NVE_RUNTIME_INVALID_ARG;
  std::lock_guard<std::mutex> lk(state_mu());
  container_dir_storage() = container_dir;
  return NVE_RUNTIME_OK;
}

int32_t nve_widget_get_timeline(
    const char* kind, uint8_t family, const uint8_t* /*cfg*/, uint32_t /*cfg_len*/, NveBufferSlice* out_meta) {
  if (kind == nullptr || out_meta == nullptr || family > 10u) return NVE_RUNTIME_INVALID_ARG;
  std::vector<uint8_t> w;
  put_u32(w, 2u);  // 2 entries
  put_u64(w, 1700000000ULL);
  put_f32(w, 1.0f);
  put_bytes(w, {1, 2, 3});
  put_u64(w, 1700000600ULL);
  put_f32(w, 0.5f);
  put_bytes(w, {4, 5});
  put_u8(w, 1u);  // AfterEpochS
  put_u64(w, 1700001200ULL);
  *out_meta = alloc_owned(w);
  return NVE_RUNTIME_OK;
}

int32_t nve_widget_dispatch_action(const uint8_t* req_ptr, uint32_t req_len, NveBufferSlice* out_result) {
  if (out_result == nullptr || (req_len > 0u && req_ptr == nullptr) || req_len < 16u) {
    return NVE_RUNTIME_INVALID_ARG;
  }
  uint64_t action_id = 0u;
  std::memcpy(&action_id, req_ptr, sizeof(action_id));
  std::vector<uint8_t> w;
  if (action_id == 0x1122334455667788ULL) {
    // PerformHttp
    put_u8(w, 2u);
    put_u64(w, 999999ULL);  // op_id.hlc_ns
    put_u32(w, 1u);         // op_id.logical_seq
    put_u32(w, 42u);        // op_id.writer_nonce
    put_str(w, "todos");
    put_str(w, "POST");
    put_str(w, "/rpc/complete");
    put_str(w, "application/cbor");
    put_bytes(w, {0xA1, 0x01});
    put_u8(w, 1u);          // reload_optimistic = true
  } else {
    // Completed { reload_kind: Some("todos") }
    put_u8(w, 0u);
    put_u8(w, 1u);
    put_str(w, "todos");
  }
  *out_result = alloc_owned(w);
  return NVE_RUNTIME_OK;
}

int32_t nve_widget_complete_http_action(const uint8_t* resp_ptr, uint32_t resp_len, NveBufferSlice* out_result) {
  if (out_result == nullptr || (resp_len > 0u && resp_ptr == nullptr) || resp_len < 16u) {
    return NVE_RUNTIME_INVALID_ARG;
  }
  std::vector<uint8_t> w;
  put_u8(w, 0u);  // Completed
  put_u8(w, 1u);  // Some
  put_str(w, "todos");
  *out_result = alloc_owned(w);
  return NVE_RUNTIME_OK;
}

int32_t nve_widget_list_config_options(const char* kind, const char* query, NveBufferSlice* out_options) {
  if (kind == nullptr || out_options == nullptr) return NVE_RUNTIME_INVALID_ARG;
  const std::string q = query != nullptr ? query : "";
  std::vector<uint8_t> w;
  if (q == "work") {
    put_u32(w, 1u);
    put_str(w, "work");
    put_str(w, "Work Tasks");
    put_u8(w, 1u);
    put_str(w, "Active sprint");
  } else {
    put_u32(w, 2u);
    put_str(w, "inbox");
    put_str(w, "Inbox");
    put_u8(w, 0u);
    put_str(w, "work");
    put_str(w, "Work Tasks");
    put_u8(w, 1u);
    put_str(w, "Active sprint");
  }
  *out_options = alloc_owned(w);
  return NVE_RUNTIME_OK;
}

void nve_widget_free_buffer(NveBufferSlice buf) {
  if (buf.ptr == nullptr || buf.len == 0u) return;
  std::lock_guard<std::mutex> lk(state_mu());
  const auto it = owned_allocs().find(buf.ptr);
  if (it == owned_allocs().end()) {
    std::fprintf(stderr, "FATAL: nve_widget_free_buffer called on non-owned/borrowed pointer!\n");
    std::abort();
  }
  owned_allocs().erase(it);
  delete[] buf.ptr;
}

NveWidgetBatch* nve_widget_batch_begin(
    const char* kind, uint8_t family, const uint8_t* /*cfg*/, uint32_t /*cfg_len*/, int32_t* out_status) {
  if (kind == nullptr || family > 10u) {
    if (out_status != nullptr) *out_status = NVE_RUNTIME_INVALID_ARG;
    return nullptr;
  }
  if (out_status != nullptr) *out_status = NVE_RUNTIME_OK;
  return new NveWidgetBatch();
}

const NveSceneView* nve_widget_batch_render(
    NveWidgetBatch* batch,
    int64_t /*effective_epoch_s*/,
    const uint8_t* /*state_ptr*/,
    uint32_t /*state_len*/,
    int32_t* out_status) {
  if (batch == nullptr) {
    if (out_status != nullptr) *out_status = NVE_RUNTIME_INVALID_ARG;
    return nullptr;
  }
  if (std::this_thread::get_id() != batch->owner_thread) {
    if (out_status != nullptr) *out_status = NVE_RUNTIME_BUSY;
    return nullptr;
  }
  batch->frame_id += 1u;
  batch->view.frame_id = batch->frame_id;
  if (out_status != nullptr) *out_status = NVE_RUNTIME_OK;
  return &batch->view;
}

int32_t nve_widget_batch_resource_payload(
    const NveWidgetBatch* batch, uint32_t resource_id, uint64_t* out_kind, NveBufferSlice* out_payload) {
  if (batch == nullptr || out_kind == nullptr || out_payload == nullptr) return NVE_RUNTIME_INVALID_ARG;
  if (std::this_thread::get_id() != batch->owner_thread) return NVE_RUNTIME_BUSY;
  if (resource_id != 7u) return NVE_RUNTIME_NOT_FOUND;
  *out_kind = NVE_TABLE_WIDGET_ACTION_PAYLOAD_RESOURCE_KIND;
  // Borrowed slice (NOT inserted in `owned_allocs()`): freeing it would abort!
  out_payload->ptr = batch->borrowed_action_payload.data();
  out_payload->len = batch->borrowed_action_payload.size();
  return NVE_RUNTIME_OK;
}

void nve_widget_batch_end(NveWidgetBatch* batch) {
  if (batch == nullptr) return;
  if (std::this_thread::get_id() != batch->owner_thread) {
    std::fprintf(stderr, "FATAL: nve_widget_batch_end called on wrong thread!\n");
    std::abort();
  }
  delete batch;
}

JNIEXPORT jint JNICALL Java_dev_nve_modules_widgets_jni_WidgetsJniTest_nativeLiveOwnedBufferCount(
    JNIEnv*, jclass) {
  std::lock_guard<std::mutex> lk(state_mu());
  return static_cast<jint>(owned_allocs().size());
}

}  // extern "C"
