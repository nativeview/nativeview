#include "nv/i18n/android/bridge.h"

#include <pthread.h>
#include <stdbool.h>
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
        if ((*vm)->AttachCurrentThread(vm, &env, NULL) == JNI_OK && env != NULL) {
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

static ptrdiff_t copy_jstring_utf8(JNIEnv *env, jstring js, uint8_t *out_buf, size_t out_cap) {
    if (!js) return -1;
    const char *utf = (*env)->GetStringUTFChars(env, js, NULL);
    if (!utf || clear_if_exception(env)) {
        (*env)->DeleteLocalRef(env, js);
        return -1;
    }
    size_t len = strlen(utf);
    if (len <= out_cap && out_buf != NULL) {
        memcpy(out_buf, utf, len);
    }
    (*env)->ReleaseStringUTFChars(env, js, utf);
    (*env)->DeleteLocalRef(env, js);
    return (ptrdiff_t)len;
}

static ptrdiff_t jni_system_locale(void *ctx, uint8_t *out_buf, size_t out_cap) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false; jclass cls = NULL; JavaVM *vm = NULL;
    JNIEnv *env = enter_jni(st, &attached, &cls, &vm);
    if (!env) return -1;
    jstring res = (jstring)(*env)->CallStaticObjectMethod(env, cls, st->m_system_locale);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    leave_jni(vm, attached);
    return rc;
}

static int32_t jni_plural_category(
    void *ctx, const uint8_t *locale, size_t locale_len, uint8_t kind, double value
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false; jclass cls = NULL; JavaVM *vm = NULL;
    JNIEnv *env = enter_jni(st, &attached, &cls, &vm);
    if (!env) return -1;
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    if (!jloc) { leave_jni(vm, attached); return -1; }
    jint rc = (*env)->CallStaticIntMethod(env, cls, st->m_plural_category, jloc, (jint)kind, (jdouble)value);
    (*env)->DeleteLocalRef(env, jloc);
    if (clear_if_exception(env)) rc = -1;
    leave_jni(vm, attached);
    return (int32_t)rc;
}

static JNIEnv *enter_jni_with_locale(
    NvI18nJniState *st, const uint8_t *locale, size_t locale_len,
    bool *attached, jclass *cls, JavaVM **vm, jstring *jloc
) {
    JNIEnv *env = enter_jni(st, attached, cls, vm);
    if (!env) return NULL;
    *jloc = new_jstring_bytes(env, locale, locale_len);
    if (!*jloc) { leave_jni(*vm, *attached); return NULL; }
    return env;
}

static ptrdiff_t finish_locale_string_call(
    JNIEnv *env, JavaVM *vm, bool attached, jstring jloc, jstring res,
    uint8_t *out_buf, size_t out_cap
) {
    if (jloc) (*env)->DeleteLocalRef(env, jloc);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    leave_jni(vm, attached);
    return rc;
}

static ptrdiff_t jni_format_number(
    void *ctx, const uint8_t *locale, size_t locale_len, double value, uint8_t style,
    uint8_t rounding, uint8_t use_grouping, int8_t min_frac, int8_t max_frac,
    uint8_t *out_buf, size_t out_cap
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false; jclass cls = NULL; JavaVM *vm = NULL; jstring jloc = NULL;
    JNIEnv *env = enter_jni_with_locale(st, locale, locale_len, &attached, &cls, &vm, &jloc);
    if (!env) return -1;
    jstring res = (jstring)(*env)->CallStaticObjectMethod(
        env, cls, st->m_format_number, jloc, (jdouble)value, (jint)style, (jint)rounding,
        (jboolean)(use_grouping ? JNI_TRUE : JNI_FALSE), (jint)min_frac, (jint)max_frac
    );
    return finish_locale_string_call(env, vm, attached, jloc, res, out_buf, out_cap);
}

static ptrdiff_t jni_format_integer(
    void *ctx, const uint8_t *locale, size_t locale_len, int64_t value, uint8_t *out_buf, size_t out_cap
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false; jclass cls = NULL; JavaVM *vm = NULL;
    JNIEnv *env = enter_jni(st, &attached, &cls, &vm);
    if (!env) return -1;
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    if (!jloc) { leave_jni(vm, attached); return -1; }
    jstring res = (jstring)(*env)->CallStaticObjectMethod(env, cls, st->m_format_integer, jloc, (jlong)value);
    (*env)->DeleteLocalRef(env, jloc);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    leave_jni(vm, attached);
    return rc;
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
    (*env)->DeleteLocalRef(env, jloc);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    leave_jni(vm, attached);
    return rc;
}

static ptrdiff_t jni_format_date(
    void *ctx, const uint8_t *locale, size_t locale_len, int64_t epoch_ms, uint8_t style,
    uint8_t *out_buf, size_t out_cap
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false; jclass cls = NULL; JavaVM *vm = NULL;
    JNIEnv *env = enter_jni(st, &attached, &cls, &vm);
    if (!env) return -1;
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    if (!jloc) { leave_jni(vm, attached); return -1; }
    jstring res = (jstring)(*env)->CallStaticObjectMethod(env, cls, st->m_format_date, jloc, (jlong)epoch_ms, (jint)style);
    (*env)->DeleteLocalRef(env, jloc);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    leave_jni(vm, attached);
    return rc;
}

static ptrdiff_t jni_format_time(
    void *ctx, const uint8_t *locale, size_t locale_len, int32_t sec_of_day, uint8_t style,
    uint8_t *out_buf, size_t out_cap
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false; jclass cls = NULL; JavaVM *vm = NULL; jstring jloc = NULL;
    JNIEnv *env = enter_jni_with_locale(st, locale, locale_len, &attached, &cls, &vm, &jloc);
    if (!env) return -1;
    jstring res = (jstring)(*env)->CallStaticObjectMethod(env, cls, st->m_format_time, jloc, (jint)sec_of_day, (jint)style);
    return finish_locale_string_call(env, vm, attached, jloc, res, out_buf, out_cap);
}

static ptrdiff_t jni_format_relative_time(
    void *ctx, const uint8_t *locale, size_t locale_len, int64_t value, uint8_t unit,
    uint8_t *out_buf, size_t out_cap
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false; jclass cls = NULL; JavaVM *vm = NULL;
    JNIEnv *env = enter_jni(st, &attached, &cls, &vm);
    if (!env) return -1;
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    if (!jloc) { leave_jni(vm, attached); return -1; }
    jstring res = (jstring)(*env)->CallStaticObjectMethod(env, cls, st->m_format_relative_time, jloc, (jlong)value, (jint)unit);
    (*env)->DeleteLocalRef(env, jloc);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    leave_jni(vm, attached);
    return rc;
}

static int32_t jni_first_day_of_week(void *ctx, const uint8_t *locale, size_t locale_len) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false; jclass cls = NULL; JavaVM *vm = NULL;
    JNIEnv *env = enter_jni(st, &attached, &cls, &vm);
    if (!env) return -1;
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    if (!jloc) { leave_jni(vm, attached); return -1; }
    jint rc = (*env)->CallStaticIntMethod(env, cls, st->m_first_day_of_week, jloc);
    (*env)->DeleteLocalRef(env, jloc);
    if (clear_if_exception(env)) rc = -1;
    leave_jni(vm, attached);
    return (int32_t)rc;
}

static ptrdiff_t jni_locale_metadata(
    void *ctx, const uint8_t *locale, size_t locale_len, uint8_t *out_buf, size_t out_cap
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false; jclass cls = NULL; JavaVM *vm = NULL;
    JNIEnv *env = enter_jni(st, &attached, &cls, &vm);
    if (!env) return -1;
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    if (!jloc) { leave_jni(vm, attached); return -1; }
    jstring res = (jstring)(*env)->CallStaticObjectMethod(env, cls, st->m_locale_metadata, jloc);
    (*env)->DeleteLocalRef(env, jloc);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    leave_jni(vm, attached);
    return rc;
}

static ptrdiff_t jni_call_noarg_string(
    NvI18nJniState *st, jmethodID method, uint8_t *out_buf, size_t out_cap
) {
    bool attached = false; jclass cls = NULL; JavaVM *vm = NULL;
    JNIEnv *env = enter_jni(st, &attached, &cls, &vm);
    if (!env) return -1;
    if (!method) { leave_jni(vm, attached); return -1; }
    jstring res = (jstring)(*env)->CallStaticObjectMethod(env, cls, method);
    return finish_locale_string_call(env, vm, attached, NULL, res, out_buf, out_cap);
}

static ptrdiff_t jni_system_time_zone(void *ctx, uint8_t *out_buf, size_t out_cap) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    return jni_call_noarg_string(st, st->m_system_time_zone, out_buf, out_cap);
}

static ptrdiff_t jni_list_time_zones(void *ctx, uint8_t *out_buf, size_t out_cap) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    return jni_call_noarg_string(st, st->m_list_time_zones, out_buf, out_cap);
}

static ptrdiff_t jni_time_zone_offset(
    void *ctx, const uint8_t *tz_id, size_t tz_len, int64_t epoch_ms, uint8_t *out_buf, size_t out_cap
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false; jclass cls = NULL; JavaVM *vm = NULL;
    JNIEnv *env = enter_jni(st, &attached, &cls, &vm);
    if (!env) return -1;
    if (!st->m_time_zone_offset) { leave_jni(vm, attached); return -1; }
    jstring jtz = new_jstring_bytes(env, tz_id, tz_len);
    if (!jtz) { leave_jni(vm, attached); return -1; }
    jstring res = (jstring)(*env)->CallStaticObjectMethod(env, cls, st->m_time_zone_offset, jtz, (jlong)epoch_ms);
    (*env)->DeleteLocalRef(env, jtz);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    leave_jni(vm, attached);
    return rc;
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
    g_state.m_system_locale = (*env)->GetStaticMethodID(env, global_cls, "systemLocale", "()Ljava/lang/String;");
    g_state.m_plural_category = (*env)->GetStaticMethodID(env, global_cls, "pluralCategory", "(Ljava/lang/String;ID)I");
    g_state.m_format_number = (*env)->GetStaticMethodID(env, global_cls, "formatNumber", "(Ljava/lang/String;DIIZII)Ljava/lang/String;");
    g_state.m_format_integer = (*env)->GetStaticMethodID(env, global_cls, "formatInteger", "(Ljava/lang/String;J)Ljava/lang/String;");
    g_state.m_format_currency = (*env)->GetStaticMethodID(env, global_cls, "formatCurrency", "(Ljava/lang/String;DLjava/lang/String;)Ljava/lang/String;");
    g_state.m_format_date = (*env)->GetStaticMethodID(env, global_cls, "formatDate", "(Ljava/lang/String;JI)Ljava/lang/String;");
    g_state.m_format_time = (*env)->GetStaticMethodID(env, global_cls, "formatTime", "(Ljava/lang/String;II)Ljava/lang/String;");
    g_state.m_format_relative_time = (*env)->GetStaticMethodID(env, global_cls, "formatRelativeTime", "(Ljava/lang/String;JI)Ljava/lang/String;");
    g_state.m_first_day_of_week = (*env)->GetStaticMethodID(env, global_cls, "firstDayOfWeek", "(Ljava/lang/String;)I");
    g_state.m_locale_metadata = (*env)->GetStaticMethodID(env, global_cls, "localeMetadata", "(Ljava/lang/String;)Ljava/lang/String;");
    g_state.m_system_time_zone = (*env)->GetStaticMethodID(env, global_cls, "systemTimeZone", "()Ljava/lang/String;");
    g_state.m_list_time_zones = (*env)->GetStaticMethodID(env, global_cls, "listTimeZonesJoined", "()Ljava/lang/String;");
    g_state.m_time_zone_offset = (*env)->GetStaticMethodID(env, global_cls, "timeZoneOffset", "(Ljava/lang/String;J)Ljava/lang/String;");
    g_state.m_format_zoned_date_time = (*env)->GetStaticMethodID(env, global_cls, "formatZonedDateTime", "(Ljava/lang/String;JLjava/lang/String;IIZ)Ljava/lang/String;");
    g_state.m_format_date_time_skeleton = (*env)->GetStaticMethodID(env, global_cls, "formatDateTimeSkeleton", "(Ljava/lang/String;JLjava/lang/String;Ljava/lang/String;)Ljava/lang/String;");
    g_state.m_compare_localized = (*env)->GetStaticMethodID(env, global_cls, "compareLocalized", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;I)I");
    bool ok = !clear_if_exception(env) && g_state.m_system_locale && g_state.m_plural_category &&
              g_state.m_format_number && g_state.m_format_integer && g_state.m_format_currency &&
              g_state.m_format_date && g_state.m_format_time && g_state.m_format_relative_time &&
              g_state.m_first_day_of_week && g_state.m_locale_metadata;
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
