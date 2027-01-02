/* Test-only C mirror of the generated `NvTableView` / `NvNodeRow` / `NvLayoutRect` /
 * `NvSceneView` shapes (Rust `offset_of!` layout), proving the C-imported structs satisfy
 * `TableViewABI` / `NodeRowABI` / `LayoutRectABI` / `SceneViewABI` unchanged. */
#ifndef NV_HOST_TEST_ABI_H
#define NV_HOST_TEST_ABI_H

#include <stddef.h>
#include <stdint.h>

typedef struct NvTestTableView {
  uint32_t key_lo;
  uint32_t key_hi;
  uint32_t slot;
  uint32_t words;
  uint32_t row_count;
  uint32_t dirty_count;
  uint32_t detached_count;
  uint32_t row_index_dir_len;
  uint32_t row_index_page_count;
  uint32_t _pad0;
  const uint32_t* rows;
  const uint32_t* owners;
  const uint32_t* dirty_owners;
  const uint32_t* detached_owners;
  const uint32_t* row_index_dir;
  const uint32_t* row_index_pages;
} NvTestTableView;

typedef struct NvTestNodeRow {
  uint32_t table_set[4];
  uint32_t parent;
  uint32_t child_off;
  uint32_t child_len;
  uint8_t generation;
  uint8_t primary_slot;
  uint8_t effects;
  uint8_t flags;
} NvTestNodeRow;

typedef struct NvTestLayoutRect {
  float x;
  float y;
  float width;
  float height;
} NvTestLayoutRect;

typedef struct NvTestScrollOffset {
  uint32_t node_id;
  float x;
  float y;
} NvTestScrollOffset;

typedef struct NvTestTextRun {
  uint32_t text_off;
  uint32_t text_len;
  uint32_t node_id;
  uint32_t color;
  uint32_t background;
  float font_size;
  float letter_spacing;
  float line_height;
  uint32_t font_family_off;
  uint32_t font_family_len;
  uint16_t font_weight;
  uint8_t line_height_unit;
  uint8_t font_style;
  uint8_t text_decoration;
  uint8_t run_flags;
  uint8_t text_decoration_style;
  uint8_t text_decoration_set;
  uint32_t font_variations;
  uint16_t font_var_off;
  uint16_t font_var_len;
  uint32_t font_features;
  uint16_t font_feat_off;
  uint16_t font_feat_len;
  float baseline_shift;
  uint32_t font_family;
  uint32_t text_decoration_color;
  float text_decoration_thickness;
  float text_underline_offset;
} NvTestTextRun;

typedef struct NvTestOverlayItem {
  uint32_t node_id;
  float x;
  float y;
  float width;
  float height;
  uint16_t flags;
  uint8_t layer;
  uint8_t placement;
  uint32_t backdrop_color;
  uint32_t anchor_node_id;
} NvTestOverlayItem;

typedef struct NvTestSceneFact {
  uint64_t fact_id;
  uint32_t stride;
  uint32_t count;
  const uint8_t* data;
} NvTestSceneFact;

typedef struct NvTestParagraphSpan {
  uint32_t owner_node_id;
  uint32_t text_off;
  uint32_t text_len;
  uint32_t run_off;
  uint32_t run_len;
  uint32_t max_lines;
  uint8_t text_align;
  uint8_t white_space;
  uint8_t word_break;
  uint8_t overflow_wrap;
  uint8_t base_direction;
  uint8_t flags;
  uint16_t _reserved;
  uint32_t full_text_off;
  uint32_t full_text_len;
} NvTestParagraphSpan;

typedef struct NvTestParamOverride {
  uint32_t node_id;
  uint32_t kind;
  uint64_t key;
  float values[4];
} NvTestParamOverride;

typedef struct NvTestSceneView {
  uint64_t schema_hash;
  uint64_t frame_id;
  uint32_t node_capacity;
  uint32_t dirty_count;
  uint32_t removed_count;
  uint32_t text_slab_len;
  uint32_t children_slab_len;
  uint32_t table_count;
  uint32_t scroll_count;
  uint32_t scene_epoch;
  uint32_t dirty_resource_count;
  uint32_t moved_count;
  uint32_t paragraph_count;
  uint32_t paragraph_run_count;
  uint32_t paragraph_text_len;
  uint32_t overlay_count;
  uint64_t text_slab_epoch;
  uint64_t paragraph_epoch;
  const NvTestNodeRow* rows;
  const NvTestLayoutRect* rects;
  const uint8_t* text_slab;
  const uint32_t* children_slab;
  const uint32_t* dirty_indices;
  const uint32_t* removed_ids;
  const NvTestTableView* tables;
  const NvTestScrollOffset* scroll_offsets;
  const uint32_t* dirty_resources;
  const uint32_t* moved_indices;
  const uint32_t* node_to_paragraph;
  const NvTestParagraphSpan* paragraphs;
  const NvTestTextRun* paragraph_runs;
  const uint8_t* paragraph_text;
  const NvTestOverlayItem* overlays;
  const NvTestSceneFact* facts;
  uint32_t fact_count;
  uint32_t param_override_count;
  const NvTestParamOverride* param_overrides;
} NvTestSceneView;

_Static_assert(sizeof(NvTestNodeRow) == 32, "NvNodeRow is 32 bytes");
_Static_assert(offsetof(NvTestNodeRow, parent) == 16, "NvNodeRow.parent @16");
_Static_assert(offsetof(NvTestNodeRow, flags) == 31, "NvNodeRow.flags @31");
_Static_assert(sizeof(NvTestLayoutRect) == 16, "NvLayoutRect is 16 bytes");
_Static_assert(sizeof(NvTestTextRun) == 84, "NvTextRun is 84 bytes");
_Static_assert(offsetof(NvTestTextRun, baseline_shift) == 64, "NvTextRun.baseline_shift @64");
_Static_assert(offsetof(NvTestTextRun, font_family) == 68, "NvTextRun.font_family @68");
_Static_assert(offsetof(NvTestTextRun, text_underline_offset) == 80, "NvTextRun.text_underline_offset @80");
_Static_assert(sizeof(NvTestParagraphSpan) == 40, "NvParagraphSpan is 40 bytes");
_Static_assert(sizeof(NvTestOverlayItem) == 32, "NvOverlayItem is 32 bytes");
_Static_assert(offsetof(NvTestOverlayItem, backdrop_color) == 24, "NvOverlayItem.backdrop_color @24");
_Static_assert(offsetof(NvTestOverlayItem, anchor_node_id) == 28, "NvOverlayItem.anchor_node_id @28");
_Static_assert(offsetof(NvTestSceneView, table_count) == 36, "NvSceneView.table_count @36");
_Static_assert(offsetof(NvTestSceneView, scene_epoch) == 44, "NvSceneView.scene_epoch @44");
_Static_assert(offsetof(NvTestSceneView, dirty_resource_count) == 48, "NvSceneView.dirty_resource_count @48");
_Static_assert(offsetof(NvTestSceneView, moved_count) == 52, "NvSceneView.moved_count @52");
_Static_assert(offsetof(NvTestSceneView, paragraph_count) == 56, "NvSceneView.paragraph_count @56");
_Static_assert(offsetof(NvTestSceneView, overlay_count) == 68, "NvSceneView.overlay_count @68");
_Static_assert(offsetof(NvTestSceneView, text_slab_epoch) == 72, "NvSceneView.text_slab_epoch @72");
_Static_assert(offsetof(NvTestSceneView, paragraph_epoch) == 80, "NvSceneView.paragraph_epoch @80");
_Static_assert(offsetof(NvTestSceneView, rows) == 88, "NvSceneView.rows @88");
_Static_assert(offsetof(NvTestSceneView, tables) == 136, "NvSceneView.tables @136");
_Static_assert(offsetof(NvTestSceneView, scroll_offsets) == 144, "NvSceneView.scroll_offsets @144");
_Static_assert(offsetof(NvTestSceneView, dirty_resources) == 152, "NvSceneView.dirty_resources @152");
_Static_assert(offsetof(NvTestSceneView, moved_indices) == 160, "NvSceneView.moved_indices @160");
_Static_assert(offsetof(NvTestSceneView, node_to_paragraph) == 168, "NvSceneView.node_to_paragraph @168");
_Static_assert(offsetof(NvTestSceneView, paragraphs) == 176, "NvSceneView.paragraphs @176");
_Static_assert(offsetof(NvTestSceneView, paragraph_runs) == 184, "NvSceneView.paragraph_runs @184");
_Static_assert(offsetof(NvTestSceneView, paragraph_text) == 192, "NvSceneView.paragraph_text @192");
_Static_assert(offsetof(NvTestSceneView, overlays) == 200, "NvSceneView.overlays @200");
_Static_assert(offsetof(NvTestSceneView, facts) == 208, "NvSceneView.facts @208");
_Static_assert(sizeof(NvTestParamOverride) == 32, "NvParamOverride is 32 bytes");
_Static_assert(offsetof(NvTestSceneView, fact_count) == 216, "NvSceneView.fact_count @216");
_Static_assert(sizeof(NvTestSceneView) == 232, "NvTestSceneView is 232 bytes");
_Static_assert(sizeof(NvTestSceneFact) == 24, "NvSceneFact is 24 bytes");
_Static_assert(offsetof(NvTestSceneFact, data) == 16, "NvSceneFact.data @16");
_Static_assert(offsetof(NvTestTableView, detached_count) == 24, "NvTableView.detached_count @24");
_Static_assert(offsetof(NvTestTableView, row_index_dir_len) == 28, "NvTableView.row_index_dir_len @28");
_Static_assert(offsetof(NvTestTableView, rows) == 40, "NvTableView.rows @40");
_Static_assert(offsetof(NvTestTableView, detached_owners) == 64, "NvTableView.detached_owners @64");
_Static_assert(offsetof(NvTestTableView, row_index_pages) == 80, "NvTableView.row_index_pages @80");
_Static_assert(sizeof(NvTestTableView) == 88, "NvTableView is 88 bytes");

/* Static fixture frame published from C memory (schema 0xF00DFACEC0FFEE11, frame 7): slot 0 null,
 * slot 1 live root (children 2v1, 3v2), slot 2 live leaf generation 1, slot 3 dead generation 2. */
const NvTestSceneView* nv_test_scene(void);

/* Counts every malloc-family allocation made by the calling thread between begin and end (freed
 * temporaries included). `begin` returns 0 where the platform has no hook; `end` then returns -1. */
int nv_test_alloc_count_begin(void);
int64_t nv_test_alloc_count_end(void);

#endif /* NV_HOST_TEST_ABI_H */
