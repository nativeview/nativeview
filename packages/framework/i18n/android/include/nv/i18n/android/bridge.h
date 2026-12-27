#ifndef NV_I18N_ANDROID_BRIDGE_H
#define NV_I18N_ANDROID_BRIDGE_H

#include <jni.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NV_I18N_ANDROID_OPS_ABI_VERSION 1u
#define NV_I18N_ANDROID_EXT_OPS_ABI_VERSION 1u

/** C-ABI mirror of `nativeview_i18n::AndroidIcuOps`. */
typedef struct NvI18nAndroidIcuOps {
    uint32_t abi_version;
    void *ctx;
    ptrdiff_t (*system_locale)(void *ctx, uint8_t *out_buf, size_t out_cap);
    int32_t (*plural_category)(void *ctx, const uint8_t *locale, size_t locale_len, uint8_t kind, double value);
    ptrdiff_t (*format_number)(
        void *ctx,
        const uint8_t *locale,
        size_t locale_len,
        double value,
        uint8_t style,
        uint8_t rounding,
        uint8_t use_grouping,
        int8_t min_frac,
        int8_t max_frac,
        uint8_t *out_buf,
        size_t out_cap
    );
    ptrdiff_t (*format_integer)(
        void *ctx,
        const uint8_t *locale,
        size_t locale_len,
        int64_t value,
        uint8_t *out_buf,
        size_t out_cap
    );
    ptrdiff_t (*format_currency)(
        void *ctx,
        const uint8_t *locale,
        size_t locale_len,
        double amount,
        const uint8_t *currency,
        size_t currency_len,
        uint8_t *out_buf,
        size_t out_cap
    );
    ptrdiff_t (*format_date)(
        void *ctx,
        const uint8_t *locale,
        size_t locale_len,
        int64_t epoch_ms,
        uint8_t style,
        uint8_t *out_buf,
        size_t out_cap
    );
    ptrdiff_t (*format_time)(
        void *ctx,
        const uint8_t *locale,
        size_t locale_len,
        int32_t sec_of_day,
        uint8_t style,
        uint8_t *out_buf,
        size_t out_cap
    );
    ptrdiff_t (*format_relative_time)(
        void *ctx,
        const uint8_t *locale,
        size_t locale_len,
        int64_t value,
        uint8_t unit,
        uint8_t *out_buf,
        size_t out_cap
    );
    int32_t (*first_day_of_week)(void *ctx, const uint8_t *locale, size_t locale_len);
    ptrdiff_t (*locale_metadata)(
        void *ctx,
        const uint8_t *locale,
        size_t locale_len,
        uint8_t *out_buf,
        size_t out_cap
    );
} NvI18nAndroidIcuOps;

/** Extended C-ABI mirror of `nativeview_i18n::AndroidIcuExtOps`. */
typedef struct NvI18nAndroidIcuExtOps {
    uint32_t abi_version;
    void *ctx;
    ptrdiff_t (*system_time_zone)(void *ctx, uint8_t *out_buf, size_t out_cap);
    ptrdiff_t (*list_time_zones)(void *ctx, uint8_t *out_buf, size_t out_cap);
    ptrdiff_t (*time_zone_offset)(
        void *ctx,
        const uint8_t *tz_id,
        size_t tz_len,
        int64_t epoch_ms,
        uint8_t *out_buf,
        size_t out_cap
    );
    ptrdiff_t (*format_zoned_date_time)(
        void *ctx,
        const uint8_t *locale,
        size_t locale_len,
        int64_t epoch_ms,
        const uint8_t *tz_id,
        size_t tz_len,
        int8_t date_style,
        int8_t time_style,
        uint8_t show_tz,
        uint8_t *out_buf,
        size_t out_cap
    );
    ptrdiff_t (*format_date_time_skeleton)(
        void *ctx,
        const uint8_t *locale,
        size_t locale_len,
        int64_t epoch_ms,
        const uint8_t *tz_id,
        size_t tz_len,
        const uint8_t *skeleton,
        size_t skeleton_len,
        uint8_t *out_buf,
        size_t out_cap
    );
    int32_t (*compare_localized)(
        void *ctx,
        const uint8_t *locale,
        size_t locale_len,
        const uint8_t *a,
        size_t a_len,
        const uint8_t *b,
        size_t b_len,
        uint8_t sensitivity
    );
} NvI18nAndroidIcuExtOps;

/** Exported by `nativeview-i18n` on Android targets. */
int32_t nv_i18n_register_android_ops(const NvI18nAndroidIcuOps *ops);
int32_t nv_i18n_register_android_ext_ops(const NvI18nAndroidIcuExtOps *ops);

/**
 * Resolves `io/github/nativeview/i18n/AndroidIcuFormatter` static methods and registers
 * the Android ICU bridge with `nativeview-i18n`. Returns 0 on success, negative on error.
 */
int32_t nv_i18n_android_bridge_init(JNIEnv *env, jclass formatter_class);

/** Unregisters the Android ICU bridge and releases cached global JNI references. */
void nv_i18n_android_bridge_shutdown(JNIEnv *env);

#ifdef __cplusplus
}
#endif

#endif /* NV_I18N_ANDROID_BRIDGE_H */
