#ifndef NVE_WIDGETS_SCENE_H
#define NVE_WIDGETS_SCENE_H

#include <stddef.h>
#include <stdint.h>

#define NVE_WIDGETS_DETAIL_USE_CLANG_CNVEABI_MODULE 0
#if defined(__clang__)
#if defined(__has_feature) && defined(__has_include)
#if __has_feature(modules) && !__has_include("nve/generated/nve_abi.generated.h")
#undef NVE_WIDGETS_DETAIL_USE_CLANG_CNVEABI_MODULE
#define NVE_WIDGETS_DETAIL_USE_CLANG_CNVEABI_MODULE 1
#endif
#endif
#endif
#if NVE_WIDGETS_DETAIL_USE_CLANG_CNVEABI_MODULE
#pragma clang module import CNveAbi
#else
#include "nve/generated/nve_abi.generated.h"
#include "nve/generated/nve_runtime_abi.generated.h"
#endif
#undef NVE_WIDGETS_DETAIL_USE_CLANG_CNVEABI_MODULE

#ifdef __cplusplus
extern "C" {
#endif

/**
 * Opaque thread-confined multi-entry widget render batch.
 *
 * Created on the OS provider thread by `nve_widget_batch_begin`, driven across
 * `0..N` timeline entries by `nve_widget_batch_render` + `nve_widget_batch_resource_payload`,
 * and destroyed on the SAME thread by `nve_widget_batch_end`.
 */
typedef struct NveWidgetBatch NveWidgetBatch;

/**
 * One-time initialization pointing Rust at the OS shared container directory holding
 * `widget-state.nve` and `outbox/`. Thread-safe; returns an `NveRuntimeStatus` (`0` = OK).
 */
int32_t nve_widget_configure_container(const char* container_dir);

/**
 * Computes timeline metadata for `(kind, family, cfg[0..cfg_len])`.
 *
 * On success (`0`), writes a heap-owned binary-encoded `WidgetTimelineMeta` into `*out_meta`.
 * Callers MUST release `*out_meta` with `nve_widget_free_buffer`.
 */
int32_t nve_widget_get_timeline(
    const char* kind,
    uint8_t family,
    const uint8_t* cfg,
    uint32_t cfg_len,
    NveBufferSlice* out_meta);

/**
 * Dispatches a binary-encoded `WidgetActionRequest` (`req_ptr[0..req_len]`).
 *
 * On success (`0`), writes a heap-owned binary-encoded `WidgetActionResult` into `*out_result`.
 * Callers MUST release `*out_result` with `nve_widget_free_buffer`.
 */
int32_t nve_widget_dispatch_action(
    const uint8_t* req_ptr,
    uint32_t req_len,
    NveBufferSlice* out_result);

/**
 * Completes an OS-native HTTP request returned by `WidgetActionResult::PerformHttp`.
 *
 * `resp_ptr[0..resp_len]` is a binary-encoded `HttpActionCompletion`. On success (`0`),
 * writes a heap-owned binary-encoded `WidgetActionResult` into `*out_result`, which
 * callers MUST release with `nve_widget_free_buffer`.
 */
int32_t nve_widget_complete_http_action(
    const uint8_t* resp_ptr,
    uint32_t resp_len,
    NveBufferSlice* out_result);

/**
 * Lists v1 configuration picker options (`Vec<WidgetConfigOption>`) for `kind` filtered by `query`.
 *
 * `query` may be NULL or empty for unfiltered results. On success (`0`), writes a heap-owned
 * binary-encoded option list into `*out_options`, which MUST be released via `nve_widget_free_buffer`.
 */
int32_t nve_widget_list_config_options(
    const char* kind,
    const char* query,
    NveBufferSlice* out_options);

/**
 * Releases an owned buffer returned by `nve_widget_get_timeline`, `nve_widget_dispatch_action`,
 * `nve_widget_complete_http_action`, or `nve_widget_list_config_options`.
 *
 * Safe no-op on `{ NULL, 0 }`. NEVER pass a borrowed slice from `nve_widget_batch_resource_payload`.
 */
void nve_widget_free_buffer(NveBufferSlice buf);

/**
 * Begins a scoped, thread-confined render batch for `(kind, family, cfg[0..cfg_len])`.
 *
 * Returns NULL on error and writes the `NveRuntimeStatus` to `*out_status` when non-NULL.
 * Every non-NULL batch MUST be closed on the SAME thread via `nve_widget_batch_end`.
 */
NveWidgetBatch* nve_widget_batch_begin(
    const char* kind,
    uint8_t family,
    const uint8_t* cfg,
    uint32_t cfg_len,
    int32_t* out_status);

/**
 * Renders one timeline entry inside `batch` and publishes an `NveSceneView`.
 *
 * The returned pointer is BORROWED from `batch` and remains valid ONLY until the next
 * `nve_widget_batch_render` call or `nve_widget_batch_end(batch)`. Must be called on the
 * same thread that created `batch`.
 */
const NveSceneView* nve_widget_batch_render(
    NveWidgetBatch* batch,
    int64_t effective_epoch_s,
    const uint8_t* state_ptr,
    uint32_t state_len,
    int32_t* out_status);

/**
 * Looks up a live flat resource payload by `resource_id` from the current rendered frame of `batch`.
 *
 * BORROWED LIFETIME: `*out_payload` points directly into `batch`'s internal `ResourceStore` slab
 * and remains valid ONLY until the next `nve_widget_batch_render` or `nve_widget_batch_end` call.
 * Callers MUST NOT pass `*out_payload` to `nve_widget_free_buffer`.
 * Must be called on the same thread that created `batch`.
 */
int32_t nve_widget_batch_resource_payload(
    const NveWidgetBatch* batch,
    uint32_t resource_id,
    uint64_t* out_kind,
    NveBufferSlice* out_payload);

/**
 * Ends and destroys a render batch created by `nve_widget_batch_begin`.
 *
 * Safe no-op on NULL. Must be called on the same thread that created `batch`.
 */
void nve_widget_batch_end(NveWidgetBatch* batch);

#ifdef __cplusplus
}
#endif

#endif /* NVE_WIDGETS_SCENE_H */
