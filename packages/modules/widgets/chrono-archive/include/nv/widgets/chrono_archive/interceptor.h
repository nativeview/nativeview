#ifndef NV_WIDGETS_CHRONO_ARCHIVE_INTERCEPTOR_H
#define NV_WIDGETS_CHRONO_ARCHIVE_INTERCEPTOR_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/// Result buffer returned by a Swift/Rust archive splice callback.
///
/// The interceptor copies the bytes into `chronod`'s write-only file descriptor and then invokes
/// `release_fn(release_ctx)` if non-null.
typedef struct NvChronoOwnedBytes {
    const uint8_t *ptr;
    size_t len;
    void (*release_fn)(void *ctx);
    void *release_ctx;
} NvChronoOwnedBytes;

/// Callback invoked right before `WidgetArchiver` closes a `.chrono-timeline` file handle.
///
/// Receives the dummy `Color.clear` archive written by Apple's `WidgetArchiver` (containing the
/// real iOS `WidgetArchivableMetadata` `bplist00` + `ArchivedViewCore.Metadata` JSON) and returns
/// the spliced replacement `0xD1561A71` bytes. Returning `{ NULL, 0, NULL, NULL }` falls back to
/// writing the original dummy bytes verbatim.
typedef NvChronoOwnedBytes (*NvChronoSpliceCallback)(
    const uint8_t *dummy_bytes,
    size_t dummy_len,
    bool is_placeholder,
    const char *widget_kind_utf8,
    int64_t widget_family,
    void *user_ctx
);

/// Installs the experimental `WidgetKit` staging-fd swizzle once per process.
///
/// Returns `true` if `NSConcreteFileHandle` and at least one of `TimelineRequest` /
/// `PlaceholderRequest` were hooked successfully.
bool nv_chrono_interceptor_install(NvChronoSpliceCallback callback, void *user_ctx);

/// Updates the active splice callback after installation.
void nv_chrono_interceptor_set_callback(NvChronoSpliceCallback callback, void *user_ctx);

/// Diagnostic counters for tests and simulator verification.
typedef struct NvChronoInterceptorStats {
    uint64_t timeline_requests_hooked;
    uint64_t placeholder_requests_hooked;
    uint64_t archives_spliced;
    uint64_t archives_passthrough;
    uint64_t write_errors;
} NvChronoInterceptorStats;

/// Reads a snapshot of the interceptor's atomic counters.
NvChronoInterceptorStats nv_chrono_interceptor_stats(void);

#ifdef __cplusplus
}
#endif

#endif /* NV_WIDGETS_CHRONO_ARCHIVE_INTERCEPTOR_H */
