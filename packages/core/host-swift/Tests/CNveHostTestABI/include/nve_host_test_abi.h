/* Test-only C mirror of the generated `NveTableView` / `NveNodeRow` / `NveLayoutRect` /
 * `NveSceneView` shapes (Rust `offset_of!` layout), proving the C-imported structs satisfy
 * `TableViewABI` / `NodeRowABI` / `LayoutRectABI` / `SceneViewABI` unchanged. */
#ifndef NVE_HOST_TEST_ABI_H
#define NVE_HOST_TEST_ABI_H

#include <stddef.h>
#include <stdint.h>

typedef struct NveTestTableView {
  uint32_t key_lo;
  uint32_t key_hi;
  uint32_t slot;
  uint32_t words;
  uint32_t row_count;
  uint32_t dirty_count;
  uint32_t row_index_dir_len;
  uint32_t row_index_page_count;
  const uint32_t* rows;
  const uint32_t* owners;
  const uint32_t* dirty_rows;
  const uint32_t* row_index_dir;
  const uint32_t* row_index_pages;
} NveTestTableView;

typedef struct NveTestNodeRow {
  uint32_t table_set[4];
  uint32_t parent;
  uint32_t child_off;
  uint32_t child_len;
  uint8_t generation;
  uint8_t primary_slot;
  uint8_t effects;
  uint8_t flags;
} NveTestNodeRow;

typedef struct NveTestLayoutRect {
  float x;
  float y;
  float width;
  float height;
} NveTestLayoutRect;

typedef struct NveTestScrollOffset {
  uint32_t node_id;
  float x;
  float y;
} NveTestScrollOffset;

typedef struct NveTestTableCommand {
  uint32_t table_key_lo;
  uint32_t table_key_hi;
  uint32_t node;
  uint32_t op;
  uint32_t payload_off;
  uint32_t payload_len;
} NveTestTableCommand;

typedef struct NveTestTextRun {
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
  uint8_t vertical_align;
  uint8_t run_flags;
  uint8_t _reserved;
} NveTestTextRun;

typedef struct NveTestOverlayItem {
  uint32_t node_id;
  float x;
  float y;
  float width;
  float height;
  uint16_t flags;
  uint8_t layer;
  uint8_t _pad;
  uint32_t backdrop_color;
  uint32_t anchor_node_id;
} NveTestOverlayItem;

typedef struct NveTestSceneFact {
  uint64_t fact_id;
  uint32_t stride;
  uint32_t count;
  const uint8_t* data;
} NveTestSceneFact;

typedef struct NveTestParagraphSpan {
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
} NveTestParagraphSpan;

typedef struct NveTestSceneView {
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
  uint32_t command_count;
  uint32_t command_bytes_len;
  uint32_t overlay_count;
  const NveTestNodeRow* rows;
  const NveTestLayoutRect* rects;
  const uint8_t* text_slab;
  const uint32_t* children_slab;
  const uint32_t* dirty_indices;
  const uint32_t* removed_ids;
  const NveTestTableView* tables;
  const NveTestScrollOffset* scroll_offsets;
  const uint32_t* dirty_resources;
  const uint32_t* moved_indices;
  const uint32_t* node_to_paragraph;
  const NveTestParagraphSpan* paragraphs;
  const NveTestTextRun* paragraph_runs;
  const uint8_t* paragraph_text;
  const NveTestTableCommand* commands;
  const uint8_t* command_bytes;
  const NveTestOverlayItem* overlays;
  const NveTestSceneFact* facts;
  uint32_t fact_count;
} NveTestSceneView;

_Static_assert(sizeof(NveTestNodeRow) == 32, "NveNodeRow is 32 bytes");
_Static_assert(offsetof(NveTestNodeRow, parent) == 16, "NveNodeRow.parent @16");
_Static_assert(offsetof(NveTestNodeRow, flags) == 31, "NveNodeRow.flags @31");
_Static_assert(sizeof(NveTestLayoutRect) == 16, "NveLayoutRect is 16 bytes");
_Static_assert(sizeof(NveTestTextRun) == 48, "NveTextRun is 48 bytes");
_Static_assert(sizeof(NveTestParagraphSpan) == 32, "NveParagraphSpan is 32 bytes");
_Static_assert(sizeof(NveTestTableCommand) == 24, "NveTableCommand is 24 bytes");
_Static_assert(sizeof(NveTestOverlayItem) == 32, "NveOverlayItem is 32 bytes");
_Static_assert(offsetof(NveTestOverlayItem, backdrop_color) == 24, "NveOverlayItem.backdrop_color @24");
_Static_assert(offsetof(NveTestOverlayItem, anchor_node_id) == 28, "NveOverlayItem.anchor_node_id @28");
_Static_assert(offsetof(NveTestSceneView, table_count) == 36, "NveSceneView.table_count @36");
_Static_assert(offsetof(NveTestSceneView, scene_epoch) == 44, "NveSceneView.scene_epoch @44");
_Static_assert(offsetof(NveTestSceneView, dirty_resource_count) == 48, "NveSceneView.dirty_resource_count @48");
_Static_assert(offsetof(NveTestSceneView, moved_count) == 52, "NveSceneView.moved_count @52");
_Static_assert(offsetof(NveTestSceneView, paragraph_count) == 56, "NveSceneView.paragraph_count @56");
_Static_assert(offsetof(NveTestSceneView, command_count) == 68, "NveSceneView.command_count @68");
_Static_assert(offsetof(NveTestSceneView, command_bytes_len) == 72, "NveSceneView.command_bytes_len @72");
_Static_assert(offsetof(NveTestSceneView, overlay_count) == 76, "NveSceneView.overlay_count @76");
_Static_assert(offsetof(NveTestSceneView, rows) == 80, "NveSceneView.rows @80");
_Static_assert(offsetof(NveTestSceneView, tables) == 128, "NveSceneView.tables @128");
_Static_assert(offsetof(NveTestSceneView, scroll_offsets) == 136, "NveSceneView.scroll_offsets @136");
_Static_assert(offsetof(NveTestSceneView, dirty_resources) == 144, "NveSceneView.dirty_resources @144");
_Static_assert(offsetof(NveTestSceneView, moved_indices) == 152, "NveSceneView.moved_indices @152");
_Static_assert(offsetof(NveTestSceneView, node_to_paragraph) == 160, "NveSceneView.node_to_paragraph @160");
_Static_assert(offsetof(NveTestSceneView, paragraphs) == 168, "NveSceneView.paragraphs @168");
_Static_assert(offsetof(NveTestSceneView, paragraph_runs) == 176, "NveSceneView.paragraph_runs @176");
_Static_assert(offsetof(NveTestSceneView, paragraph_text) == 184, "NveSceneView.paragraph_text @184");
_Static_assert(offsetof(NveTestSceneView, commands) == 192, "NveSceneView.commands @192");
_Static_assert(offsetof(NveTestSceneView, command_bytes) == 200, "NveSceneView.command_bytes @200");
_Static_assert(offsetof(NveTestSceneView, overlays) == 208, "NveSceneView.overlays @208");
_Static_assert(offsetof(NveTestSceneView, facts) == 216, "NveSceneView.facts @216");
_Static_assert(offsetof(NveTestSceneView, fact_count) == 224, "NveSceneView.fact_count @224");
_Static_assert(sizeof(NveTestSceneView) == 232, "NveSceneView is 232 bytes");
_Static_assert(sizeof(NveTestSceneFact) == 24, "NveSceneFact is 24 bytes");
_Static_assert(offsetof(NveTestSceneFact, data) == 16, "NveSceneFact.data @16");
_Static_assert(offsetof(NveTestTableView, row_index_dir_len) == 24, "NveTableView.row_index_dir_len @24");
_Static_assert(offsetof(NveTestTableView, rows) == 32, "NveTableView.rows @32");
_Static_assert(offsetof(NveTestTableView, row_index_pages) == 64, "NveTableView.row_index_pages @64");
_Static_assert(sizeof(NveTestTableView) == 72, "NveTableView is 72 bytes");

/* Static fixture frame published from C memory (schema 0xF00DFACEC0FFEE11, frame 7): slot 0 null,
 * slot 1 live root (children 2v1, 3v2), slot 2 live leaf generation 1, slot 3 dead generation 2. */
const NveTestSceneView* nve_test_scene(void);

/* Counts every malloc-family allocation made by the calling thread between begin and end (freed
 * temporaries included). `begin` returns 0 where the platform has no hook; `end` then returns -1. */
int nve_test_alloc_count_begin(void);
int64_t nve_test_alloc_count_end(void);

#endif /* NVE_HOST_TEST_ABI_H */
