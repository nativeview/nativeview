#include "nv/i18n/android/bridge.h"

#include <pthread.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct NvI18nJniState {
    JavaVM *vm;
    jclass cls;
    jmethodID m_system_locale;
    jmethodID m_plural_category;
    jmethodID m_format_number;
    jmethodID m_format_integer;
    jmethodID m_format_currency;
    jmethodID m_format_date;
    jmethodID m_format_time;
    jmethodID m_format_relative_time;
    jmethodID m_first_day_of_week;
    jmethodID m_locale_metadata;
    jmethodID m_system_time_zone;
    jmethodID m_list_time_zones;
    jmethodID m_time_zone_offset;
    jmethodID m_format_zoned_date_time;
    jmethodID m_format_date_time_skeleton;
    jmethodID m_compare_localized;
} NvI18nJniState;

static NvI18nJniState g_state;
static pthread_rwlock_t g_state_lock = PTHREAD_RWLOCK_INITIALIZER;

static JNIEnv *attach_env(JavaVM *vm, bool *did_attach) {
    *did_attach = false;
    if (!vm) return NULL;
    JNIEnv *env = NULL;
    jint rc = (*vm)->GetEnv(vm, (void **)&env, JNI_VERSION_1_6);
    if (rc == JNI_OK && env != NULL) return env;
    if (rc == JNI_EDETACHED) {
#if defined(__ANDROID__)
        const jint attach_rc = (*vm)->AttachCurrentThread(vm, &env, NULL);
#else
        const jint attach_rc = (*vm)->AttachCurrentThread(vm, (void **)&env, NULL);
#endif
        if (attach_rc == JNI_OK && env != NULL) {
            *did_attach = true;
            return env;
        }
    }
    return NULL;
}

static void detach_if_needed(JavaVM *vm, bool did_attach) {
    if (did_attach && vm) {
        (*vm)->DetachCurrentThread(vm);
    }
}

static JNIEnv *enter_jni(NvI18nJniState *st, bool *did_attach, jclass *out_cls, JavaVM **out_vm) {
    pthread_rwlock_rdlock(&g_state_lock);
    if (!st || !st->vm || !st->cls) {
        pthread_rwlock_unlock(&g_state_lock);
        return NULL;
    }
    JNIEnv *env = attach_env(st->vm, did_attach);
    if (!env) {
        pthread_rwlock_unlock(&g_state_lock);
        return NULL;
    }
    *out_cls = st->cls;
    *out_vm = st->vm;
    return env;
}

static void leave_jni(JavaVM *vm, bool did_attach) {
    detach_if_needed(vm, did_attach);
    pthread_rwlock_unlock(&g_state_lock);
}

static bool clear_if_exception(JNIEnv *env) {
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env);
        return true;
    }
    return false;
}

/* Decodes arbitrary valid UTF-8 (including embedded NUL and 4-byte supplementary code points)
 * directly to UTF-16 `jchar` for `NewString`, avoiding `NewStringUTF` Modified-UTF-8 hazards. */
static jstring new_jstring_bytes(JNIEnv *env, const uint8_t *bytes, size_t len) {
    if (!bytes && len > 0) return NULL;
    jchar stack[128];
    jchar *u16 = stack;
    if (len > sizeof(stack) / sizeof(stack[0])) {
        u16 = (jchar *)malloc(len * sizeof(jchar));
        if (!u16) return NULL;
    }
    size_t i = 0, out_len = 0;
    while (i < len) {
        uint8_t b0 = bytes[i];
        uint32_t cp = 0xFFFDu;
        if (b0 < 0x80u) {
            cp = b0;
            i += 1u;
        } else if ((b0 & 0xE0u) == 0xC0u && i + 1u < len) {
            cp = ((uint32_t)(b0 & 0x1Fu) << 6u) | (uint32_t)(bytes[i + 1u] & 0x3Fu);
            i += 2u;
        } else if ((b0 & 0xF0u) == 0xE0u && i + 2u < len) {
            cp = ((uint32_t)(b0 & 0x0Fu) << 12u) | ((uint32_t)(bytes[i + 1u] & 0x3Fu) << 6u) |
                 (uint32_t)(bytes[i + 2u] & 0x3Fu);
            i += 3u;
        } else if ((b0 & 0xF8u) == 0xF0u && i + 3u < len) {
            cp = ((uint32_t)(b0 & 0x07u) << 18u) | ((uint32_t)(bytes[i + 1u] & 0x3Fu) << 12u) |
                 ((uint32_t)(bytes[i + 2u] & 0x3Fu) << 6u) | (uint32_t)(bytes[i + 3u] & 0x3Fu);
            i += 4u;
        } else {
            i += 1u;
        }
        if (cp <= 0xFFFFu) {
            u16[out_len++] = (jchar)cp;
        } else if (cp <= 0x10FFFFu) {
            uint32_t v = cp - 0x10000u;
            u16[out_len++] = (jchar)(0xD800u + (v >> 10u));
            u16[out_len++] = (jchar)(0xDC00u + (v & 0x3FFu));
        } else {
            u16[out_len++] = (jchar)0xFFFDu;
        }
    }
    jstring js = (*env)->NewString(env, u16, (jsize)out_len);
    if (u16 != stack) free(u16);
    if (clear_if_exception(env)) return NULL;
    return js;
}

/* Encodes UTF-16 `jstring` directly to standard UTF-8 (handling supplementary surrogate pairs
 * `U+10000..U+10FFFF` without Modified-UTF-8 hazards) with zero heap allocations. */
static ptrdiff_t copy_jstring_utf8(JNIEnv *env, jstring js, uint8_t *out_buf, size_t out_cap) {
    if (!js) return -1;
    const jsize u16_len = (*env)->GetStringLength(env, js);
    if (clear_if_exception(env) || u16_len < 0 || (size_t)u16_len > (size_t)PTRDIFF_MAX / 3u) {
        (*env)->DeleteLocalRef(env, js);
        return -1;
    }
    if (u16_len == 0) {
        (*env)->DeleteLocalRef(env, js);
        return 0;
    }
    const jchar *u16 = (*env)->GetStringChars(env, js, NULL);
    const bool had_exc = clear_if_exception(env);
    if (!u16 || had_exc) {
        if (u16) (*env)->ReleaseStringChars(env, js, u16);
        (*env)->DeleteLocalRef(env, js);
        return -1;
    }
    size_t out_len = 0u;
    for (size_t i = 0u; i < (size_t)u16_len; ++i) {
        uint32_t cp = (uint32_t)u16[i];
        if (cp >= 0xD800u && cp <= 0xDBFFu) {
            if (i + 1u < (size_t)u16_len && u16[i + 1u] >= 0xDC00u && u16[i + 1u] <= 0xDFFFu) {
                cp = 0x10000u + (((cp - 0xD800u) << 10u) | ((uint32_t)u16[++i] - 0xDC00u));
            } else {
                cp = 0xFFFDu;
            }
        } else if (cp >= 0xDC00u && cp <= 0xDFFFu) {
            cp = 0xFFFDu;
        }
        uint8_t tmp[4];
        size_t n = 0u;
        if (cp < 0x80u) {
            tmp[n++] = (uint8_t)cp;
        } else if (cp < 0x800u) {
            tmp[n++] = (uint8_t)(0xC0u | (cp >> 6u));
            tmp[n++] = (uint8_t)(0x80u | (cp & 0x3Fu));
        } else if (cp < 0x10000u) {
            tmp[n++] = (uint8_t)(0xE0u | (cp >> 12u));
            tmp[n++] = (uint8_t)(0x80u | ((cp >> 6u) & 0x3Fu));
            tmp[n++] = (uint8_t)(0x80u | (cp & 0x3Fu));
        } else {
            tmp[n++] = (uint8_t)(0xF0u | (cp >> 18u));
            tmp[n++] = (uint8_t)(0x80u | ((cp >> 12u) & 0x3Fu));
            tmp[n++] = (uint8_t)(0x80u | ((cp >> 6u) & 0x3Fu));
            tmp[n++] = (uint8_t)(0x80u | (cp & 0x3Fu));
        }
        if (out_buf != NULL && out_len + n <= out_cap) {
            memcpy(out_buf + out_len, tmp, n);
        }
        out_len += n;
    }
    (*env)->ReleaseStringChars(env, js, u16);
    (*env)->DeleteLocalRef(env, js);
    return (ptrdiff_t)out_len;
}

typedef struct NvJniCallFrame {
    JNIEnv *env;
    JavaVM *vm;
    jclass cls;
    jmethodID method;
    jstring s0;
    bool attached;
} NvJniCallFrame;

static ptrdiff_t finish_locale_string_call(
    JNIEnv *env, JavaVM *vm, bool attached, jstring jloc, jstring res,
    uint8_t *out_buf, size_t out_cap
) {
    if (jloc) (*env)->DeleteLocalRef(env, jloc);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    leave_jni(vm, attached);
    return rc;
}

static bool begin_jni_method_call(
    void *ctx, size_t method_offset, const uint8_t *s0, size_t s0_len, bool has_s0,
    const jvalue *extra, size_t extra_count, jvalue *out_args, NvJniCallFrame *f
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    if (!st || method_offset > sizeof(NvI18nJniState) - sizeof(jmethodID) ||
        extra_count > (has_s0 ? 7u : 8u)) {
        return false;
    }
    f->attached = false;
    f->cls = NULL;
    f->vm = NULL;
    f->method = NULL;
    f->s0 = NULL;
    f->env = enter_jni(st, &f->attached, &f->cls, &f->vm);
    if (!f->env) return false;
    memcpy(&f->method, (const char *)st + method_offset, sizeof(f->method));
    if (!f->method) {
        leave_jni(f->vm, f->attached);
        return false;
    }
    size_t dst = 0u;
    if (has_s0) {
        f->s0 = new_jstring_bytes(f->env, s0, s0_len);
        if (!f->s0) {
            leave_jni(f->vm, f->attached);
            return false;
        }
        out_args[dst++].l = f->s0;
    }
    if (extra_count > 0u) memcpy(&out_args[dst], extra, extra_count * sizeof(jvalue));
    return true;
}

static ptrdiff_t call_jni_string(
    void *ctx, size_t method_offset, const uint8_t *s0, size_t s0_len, bool has_s0,
    const jvalue *extra, size_t extra_count, uint8_t *out_buf, size_t out_cap
) {
    NvJniCallFrame f;
    jvalue args[8] = {0};
    if (!begin_jni_method_call(ctx, method_offset, s0, s0_len, has_s0, extra, extra_count, args, &f)) {
        return -1;
    }
    jstring res = (jstring)(*f.env)->CallStaticObjectMethodA(f.env, f.cls, f.method, args);
    return finish_locale_string_call(f.env, f.vm, f.attached, f.s0, res, out_buf, out_cap);
}

static ptrdiff_t call_locale_string(
    void *ctx, size_t method_offset, const uint8_t *locale, size_t locale_len,
    const jvalue *extra, size_t extra_count, uint8_t *out_buf, size_t out_cap
) {
    return call_jni_string(ctx, method_offset, locale, locale_len, true, extra, extra_count, out_buf, out_cap);
}

static int32_t call_locale_int(
    void *ctx, size_t method_offset, const uint8_t *locale, size_t locale_len,
    const jvalue *extra, size_t extra_count, int32_t err_val
) {
    NvJniCallFrame f;
    jvalue args[8] = {0};
    if (!begin_jni_method_call(ctx, method_offset, locale, locale_len, true, extra, extra_count, args, &f)) {
        return err_val;
    }
    jint rc = (*f.env)->CallStaticIntMethodA(f.env, f.cls, f.method, args);
    (*f.env)->DeleteLocalRef(f.env, f.s0);
    if (clear_if_exception(f.env)) rc = err_val;
    leave_jni(f.vm, f.attached);
    return (int32_t)rc;
}

static ptrdiff_t jni_system_locale(void *ctx, uint8_t *out_buf, size_t out_cap) {
    return call_jni_string(ctx, offsetof(NvI18nJniState, m_system_locale), NULL, 0u, false, NULL, 0u, out_buf, out_cap);
}

static int32_t jni_plural_category(
    void *ctx, const uint8_t *locale, size_t locale_len, uint8_t kind, double value
) {
    const jvalue extra[] = {{.i = (jint)kind}, {.d = (jdouble)value}};
    return call_locale_int(ctx, offsetof(NvI18nJniState, m_plural_category), locale, locale_len, extra, 2u, -1);
}

static ptrdiff_t jni_format_number(
    void *ctx, const uint8_t *locale, size_t locale_len, double value, uint8_t style,
    uint8_t rounding, uint8_t use_grouping, int8_t min_frac, int8_t max_frac,
    uint8_t *out_buf, size_t out_cap
) {
    const jvalue extra[] = {
        {.d = (jdouble)value},
        {.i = (jint)style},
        {.i = (jint)rounding},
        {.z = (jboolean)(use_grouping ? JNI_TRUE : JNI_FALSE)},
        {.i = (jint)min_frac},
        {.i = (jint)max_frac},
    };
    return call_locale_string(ctx, offsetof(NvI18nJniState, m_format_number), locale, locale_len, extra, 6u, out_buf, out_cap);
}

static ptrdiff_t jni_format_integer(
    void *ctx, const uint8_t *locale, size_t locale_len, int64_t value, uint8_t *out_buf, size_t out_cap
) {
    const jvalue extra[] = {{.j = (jlong)value}};
    return call_locale_string(ctx, offsetof(NvI18nJniState, m_format_integer), locale, locale_len, extra, 1u, out_buf, out_cap);
}

static ptrdiff_t jni_format_currency(
    void *ctx, const uint8_t *locale, size_t locale_len, double amount,
    const uint8_t *currency, size_t currency_len, uint8_t *out_buf, size_t out_cap
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false; jclass cls = NULL; JavaVM *vm = NULL;
    JNIEnv *env = enter_jni(st, &attached, &cls, &vm);
    if (!env) return -1;
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    jstring jcur = jloc ? new_jstring_bytes(env, currency, currency_len) : NULL;
    if (!jloc || !jcur) {
        if (jloc) (*env)->DeleteLocalRef(env, jloc);
        if (jcur) (*env)->DeleteLocalRef(env, jcur);
        leave_jni(vm, attached);
        return -1;
    }
    jstring res = (jstring)(*env)->CallStaticObjectMethod(env, cls, st->m_format_currency, jloc, (jdouble)amount, jcur);
    (*env)->DeleteLocalRef(env, jcur);
    return finish_locale_string_call(env, vm, attached, jloc, res, out_buf, out_cap);
}

static ptrdiff_t jni_format_date(
    void *ctx, const uint8_t *locale, size_t locale_len, int64_t epoch_ms, uint8_t style,
    uint8_t *out_buf, size_t out_cap
) {
    const jvalue extra[] = {{.j = (jlong)epoch_ms}, {.i = (jint)style}};
    return call_locale_string(ctx, offsetof(NvI18nJniState, m_format_date), locale, locale_len, extra, 2u, out_buf, out_cap);
}

static ptrdiff_t jni_format_time(
    void *ctx, const uint8_t *locale, size_t locale_len, int32_t sec_of_day, uint8_t style,
    uint8_t *out_buf, size_t out_cap
) {
    const jvalue extra[] = {{.i = (jint)sec_of_day}, {.i = (jint)style}};
    return call_locale_string(ctx, offsetof(NvI18nJniState, m_format_time), locale, locale_len, extra, 2u, out_buf, out_cap);
}

static ptrdiff_t jni_format_relative_time(
    void *ctx, const uint8_t *locale, size_t locale_len, int64_t value, uint8_t unit,
    uint8_t *out_buf, size_t out_cap
) {
    const jvalue extra[] = {{.j = (jlong)value}, {.i = (jint)unit}};
    return call_locale_string(ctx, offsetof(NvI18nJniState, m_format_relative_time), locale, locale_len, extra, 2u, out_buf, out_cap);
}

static int32_t jni_first_day_of_week(void *ctx, const uint8_t *locale, size_t locale_len) {
    return call_locale_int(ctx, offsetof(NvI18nJniState, m_first_day_of_week), locale, locale_len, NULL, 0u, -1);
}

static ptrdiff_t jni_locale_metadata(
    void *ctx, const uint8_t *locale, size_t locale_len, uint8_t *out_buf, size_t out_cap
) {
    return call_locale_string(ctx, offsetof(NvI18nJniState, m_locale_metadata), locale, locale_len, NULL, 0u, out_buf, out_cap);
}

static ptrdiff_t jni_system_time_zone(void *ctx, uint8_t *out_buf, size_t out_cap) {
    return call_jni_string(ctx, offsetof(NvI18nJniState, m_system_time_zone), NULL, 0u, false, NULL, 0u, out_buf, out_cap);
}

static ptrdiff_t jni_list_time_zones(void *ctx, uint8_t *out_buf, size_t out_cap) {
    return call_jni_string(ctx, offsetof(NvI18nJniState, m_list_time_zones), NULL, 0u, false, NULL, 0u, out_buf, out_cap);
}

static ptrdiff_t jni_time_zone_offset(
    void *ctx, const uint8_t *tz_id, size_t tz_len, int64_t epoch_ms, uint8_t *out_buf, size_t out_cap
) {
    const jvalue extra[] = {{.j = (jlong)epoch_ms}};
    return call_locale_string(ctx, offsetof(NvI18nJniState, m_time_zone_offset), tz_id, tz_len, extra, 1u, out_buf, out_cap);
}

static ptrdiff_t jni_format_zoned_date_time(
    void *ctx, const uint8_t *locale, size_t locale_len, int64_t epoch_ms,
    const uint8_t *tz_id, size_t tz_len, int8_t date_style, int8_t time_style,
    uint8_t show_tz, uint8_t *out_buf, size_t out_cap
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false; jclass cls = NULL; JavaVM *vm = NULL;
    JNIEnv *env = enter_jni(st, &attached, &cls, &vm);
    if (!env) return -1;
    if (!st->m_format_zoned_date_time) { leave_jni(vm, attached); return -1; }
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    jstring jtz = jloc ? new_jstring_bytes(env, tz_id, tz_len) : NULL;
    if (!jloc || !jtz) {
        if (jloc) (*env)->DeleteLocalRef(env, jloc);
        if (jtz) (*env)->DeleteLocalRef(env, jtz);
        leave_jni(vm, attached);
        return -1;
    }
    jstring res = (jstring)(*env)->CallStaticObjectMethod(
        env, cls, st->m_format_zoned_date_time, jloc, (jlong)epoch_ms, jtz,
        (jint)date_style, (jint)time_style, (jboolean)(show_tz ? JNI_TRUE : JNI_FALSE)
    );
    (*env)->DeleteLocalRef(env, jtz);
    (*env)->DeleteLocalRef(env, jloc);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    leave_jni(vm, attached);
    return rc;
}

static ptrdiff_t jni_format_date_time_skeleton(
    void *ctx, const uint8_t *locale, size_t locale_len, int64_t epoch_ms,
    const uint8_t *tz_id, size_t tz_len, const uint8_t *skeleton, size_t skeleton_len,
    uint8_t *out_buf, size_t out_cap
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false; jclass cls = NULL; JavaVM *vm = NULL;
    JNIEnv *env = enter_jni(st, &attached, &cls, &vm);
    if (!env) return -1;
    if (!st->m_format_date_time_skeleton) { leave_jni(vm, attached); return -1; }
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    jstring jtz = jloc ? new_jstring_bytes(env, tz_id, tz_len) : NULL;
    jstring jsk = jtz ? new_jstring_bytes(env, skeleton, skeleton_len) : NULL;
    if (!jloc || !jtz || !jsk) {
        if (jloc) (*env)->DeleteLocalRef(env, jloc);
        if (jtz) (*env)->DeleteLocalRef(env, jtz);
        if (jsk) (*env)->DeleteLocalRef(env, jsk);
        leave_jni(vm, attached);
        return -1;
    }
    jstring res = (jstring)(*env)->CallStaticObjectMethod(
        env, cls, st->m_format_date_time_skeleton, jloc, (jlong)epoch_ms, jtz, jsk
    );
    (*env)->DeleteLocalRef(env, jsk);
    (*env)->DeleteLocalRef(env, jtz);
    (*env)->DeleteLocalRef(env, jloc);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    leave_jni(vm, attached);
    return rc;
}

static int32_t jni_compare_localized(
    void *ctx, const uint8_t *locale, size_t locale_len,
    const uint8_t *a, size_t a_len, const uint8_t *b, size_t b_len, uint8_t sensitivity
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false; jclass cls = NULL; JavaVM *vm = NULL;
    JNIEnv *env = enter_jni(st, &attached, &cls, &vm);
    if (!env) return 127;
    if (!st->m_compare_localized) { leave_jni(vm, attached); return 127; }
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    jstring ja = jloc ? new_jstring_bytes(env, a, a_len) : NULL;
    jstring jb = ja ? new_jstring_bytes(env, b, b_len) : NULL;
    if (!jloc || !ja || !jb) {
        if (jloc) (*env)->DeleteLocalRef(env, jloc);
        if (ja) (*env)->DeleteLocalRef(env, ja);
        if (jb) (*env)->DeleteLocalRef(env, jb);
        leave_jni(vm, attached);
        return 127;
    }
    jint rc = (*env)->CallStaticIntMethod(
        env, cls, st->m_compare_localized, jloc, ja, jb, (jint)sensitivity
    );
    (*env)->DeleteLocalRef(env, jb);
    (*env)->DeleteLocalRef(env, ja);
    (*env)->DeleteLocalRef(env, jloc);
    if (clear_if_exception(env)) rc = 127;
    leave_jni(vm, attached);
    return (int32_t)rc;
}

static const NvI18nAndroidIcuExtOps g_ext_ops = {
    .abi_version = NV_I18N_ANDROID_EXT_OPS_ABI_VERSION,
    .ctx = &g_state,
    .system_time_zone = jni_system_time_zone,
    .list_time_zones = jni_list_time_zones,
    .time_zone_offset = jni_time_zone_offset,
    .format_zoned_date_time = jni_format_zoned_date_time,
    .format_date_time_skeleton = jni_format_date_time_skeleton,
    .compare_localized = jni_compare_localized,
};

static const NvI18nAndroidIcuOps g_ops = {
    .abi_version = NV_I18N_ANDROID_OPS_ABI_VERSION,
    .ctx = &g_state,
    .system_locale = jni_system_locale,
    .plural_category = jni_plural_category,
    .format_number = jni_format_number,
    .format_integer = jni_format_integer,
    .format_currency = jni_format_currency,
    .format_date = jni_format_date,
    .format_time = jni_format_time,
    .format_relative_time = jni_format_relative_time,
    .first_day_of_week = jni_first_day_of_week,
    .locale_metadata = jni_locale_metadata,
};

static jmethodID lookup_static_method(JNIEnv *env, jclass cls, const char *name, const char *sig) {
    jmethodID m = (*env)->GetStaticMethodID(env, cls, name, sig);
    if (clear_if_exception(env)) return NULL;
    return m;
}

int32_t nv_i18n_android_bridge_init(JNIEnv *env, jclass formatter_class) {
    if (!env || !formatter_class) return -1;
    nv_i18n_android_bridge_shutdown(env);

    JavaVM *vm = NULL;
    if ((*env)->GetJavaVM(env, &vm) != JNI_OK || !vm) return -2;
    jclass global_cls = (jclass)(*env)->NewGlobalRef(env, formatter_class);
    if (!global_cls || clear_if_exception(env)) return -3;

    pthread_rwlock_wrlock(&g_state_lock);
    g_state.vm = vm;
    g_state.cls = global_cls;
    bool ok =
        (g_state.m_system_locale = lookup_static_method(env, global_cls, "systemLocale", "()Ljava/lang/String;")) &&
        (g_state.m_plural_category = lookup_static_method(env, global_cls, "pluralCategory", "(Ljava/lang/String;ID)I")) &&
        (g_state.m_format_number = lookup_static_method(env, global_cls, "formatNumber", "(Ljava/lang/String;DIIZII)Ljava/lang/String;")) &&
        (g_state.m_format_integer = lookup_static_method(env, global_cls, "formatInteger", "(Ljava/lang/String;J)Ljava/lang/String;")) &&
        (g_state.m_format_currency = lookup_static_method(env, global_cls, "formatCurrency", "(Ljava/lang/String;DLjava/lang/String;)Ljava/lang/String;")) &&
        (g_state.m_format_date = lookup_static_method(env, global_cls, "formatDate", "(Ljava/lang/String;JI)Ljava/lang/String;")) &&
        (g_state.m_format_time = lookup_static_method(env, global_cls, "formatTime", "(Ljava/lang/String;II)Ljava/lang/String;")) &&
        (g_state.m_format_relative_time = lookup_static_method(env, global_cls, "formatRelativeTime", "(Ljava/lang/String;JI)Ljava/lang/String;")) &&
        (g_state.m_first_day_of_week = lookup_static_method(env, global_cls, "firstDayOfWeek", "(Ljava/lang/String;)I")) &&
        (g_state.m_locale_metadata = lookup_static_method(env, global_cls, "localeMetadata", "(Ljava/lang/String;)Ljava/lang/String;"));
    if (ok) {
        g_state.m_system_time_zone = lookup_static_method(env, global_cls, "systemTimeZone", "()Ljava/lang/String;");
        g_state.m_list_time_zones = lookup_static_method(env, global_cls, "listTimeZonesJoined", "()Ljava/lang/String;");
        g_state.m_time_zone_offset = lookup_static_method(env, global_cls, "timeZoneOffset", "(Ljava/lang/String;J)Ljava/lang/String;");
        g_state.m_format_zoned_date_time = lookup_static_method(env, global_cls, "formatZonedDateTime", "(Ljava/lang/String;JLjava/lang/String;IIZ)Ljava/lang/String;");
        g_state.m_format_date_time_skeleton = lookup_static_method(env, global_cls, "formatDateTimeSkeleton", "(Ljava/lang/String;JLjava/lang/String;Ljava/lang/String;)Ljava/lang/String;");
        g_state.m_compare_localized = lookup_static_method(env, global_cls, "compareLocalized", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;I)I");
    }
    pthread_rwlock_unlock(&g_state_lock);

    if (!ok) {
        nv_i18n_android_bridge_shutdown(env);
        return -4;
    }

    int32_t rc = nv_i18n_register_android_ops(&g_ops);
    if (rc == 0) {
        (void)nv_i18n_register_android_ext_ops(&g_ext_ops);
    }
    return rc;
}

void nv_i18n_android_bridge_shutdown(JNIEnv *env) {
    (void)nv_i18n_register_android_ext_ops(NULL);
    (void)nv_i18n_register_android_ops(NULL);
    pthread_rwlock_wrlock(&g_state_lock);
    if (env && g_state.cls) {
        (*env)->DeleteGlobalRef(env, g_state.cls);
    }
    memset(&g_state, 0, sizeof(g_state));
    pthread_rwlock_unlock(&g_state_lock);
}
