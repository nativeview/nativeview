#include "nv/i18n/android/bridge.h"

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
} NvI18nJniState;

static NvI18nJniState g_state;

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

static bool clear_if_exception(JNIEnv *env) {
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env);
        return true;
    }
    return false;
}

static jstring new_jstring_bytes(JNIEnv *env, const uint8_t *bytes, size_t len) {
    if (!bytes && len > 0) return NULL;
    char stack[128];
    char *tmp = stack;
    if (len >= sizeof(stack)) {
        tmp = (char *)malloc(len + 1u);
        if (!tmp) return NULL;
    }
    if (len > 0) memcpy(tmp, bytes, len);
    tmp[len] = '\0';
    jstring js = (*env)->NewStringUTF(env, tmp);
    if (tmp != stack) free(tmp);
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
    bool attached = false;
    JNIEnv *env = attach_env(st->vm, &attached);
    if (!env) return -1;
    jstring res = (jstring)(*env)->CallStaticObjectMethod(env, st->cls, st->m_system_locale);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    detach_if_needed(st->vm, attached);
    return rc;
}

static int32_t jni_plural_category(
    void *ctx, const uint8_t *locale, size_t locale_len, uint8_t kind, double value
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false;
    JNIEnv *env = attach_env(st->vm, &attached);
    if (!env) return -1;
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    if (!jloc) {
        detach_if_needed(st->vm, attached);
        return -1;
    }
    jint rc = (*env)->CallStaticIntMethod(
        env, st->cls, st->m_plural_category, jloc, (jint)kind, (jdouble)value
    );
    (*env)->DeleteLocalRef(env, jloc);
    if (clear_if_exception(env)) rc = -1;
    detach_if_needed(st->vm, attached);
    return (int32_t)rc;
}

static ptrdiff_t jni_format_number(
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
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false;
    JNIEnv *env = attach_env(st->vm, &attached);
    if (!env) return -1;
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    if (!jloc) {
        detach_if_needed(st->vm, attached);
        return -1;
    }
    jstring res = (jstring)(*env)->CallStaticObjectMethod(
        env,
        st->cls,
        st->m_format_number,
        jloc,
        (jdouble)value,
        (jint)style,
        (jint)rounding,
        (jboolean)(use_grouping ? JNI_TRUE : JNI_FALSE),
        (jint)min_frac,
        (jint)max_frac
    );
    (*env)->DeleteLocalRef(env, jloc);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    detach_if_needed(st->vm, attached);
    return rc;
}

static ptrdiff_t jni_format_integer(
    void *ctx, const uint8_t *locale, size_t locale_len, int64_t value, uint8_t *out_buf, size_t out_cap
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false;
    JNIEnv *env = attach_env(st->vm, &attached);
    if (!env) return -1;
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    if (!jloc) {
        detach_if_needed(st->vm, attached);
        return -1;
    }
    jstring res = (jstring)(*env)->CallStaticObjectMethod(
        env, st->cls, st->m_format_integer, jloc, (jlong)value
    );
    (*env)->DeleteLocalRef(env, jloc);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    detach_if_needed(st->vm, attached);
    return rc;
}

static ptrdiff_t jni_format_currency(
    void *ctx,
    const uint8_t *locale,
    size_t locale_len,
    double amount,
    const uint8_t *currency,
    size_t currency_len,
    uint8_t *out_buf,
    size_t out_cap
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false;
    JNIEnv *env = attach_env(st->vm, &attached);
    if (!env) return -1;
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    jstring jcur = jloc ? new_jstring_bytes(env, currency, currency_len) : NULL;
    if (!jloc || !jcur) {
        if (jloc) (*env)->DeleteLocalRef(env, jloc);
        if (jcur) (*env)->DeleteLocalRef(env, jcur);
        detach_if_needed(st->vm, attached);
        return -1;
    }
    jstring res = (jstring)(*env)->CallStaticObjectMethod(
        env, st->cls, st->m_format_currency, jloc, (jdouble)amount, jcur
    );
    (*env)->DeleteLocalRef(env, jcur);
    (*env)->DeleteLocalRef(env, jloc);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    detach_if_needed(st->vm, attached);
    return rc;
}

static ptrdiff_t jni_format_date(
    void *ctx,
    const uint8_t *locale,
    size_t locale_len,
    int64_t epoch_ms,
    uint8_t style,
    uint8_t *out_buf,
    size_t out_cap
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false;
    JNIEnv *env = attach_env(st->vm, &attached);
    if (!env) return -1;
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    if (!jloc) {
        detach_if_needed(st->vm, attached);
        return -1;
    }
    jstring res = (jstring)(*env)->CallStaticObjectMethod(
        env, st->cls, st->m_format_date, jloc, (jlong)epoch_ms, (jint)style
    );
    (*env)->DeleteLocalRef(env, jloc);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    detach_if_needed(st->vm, attached);
    return rc;
}

static ptrdiff_t jni_format_time(
    void *ctx,
    const uint8_t *locale,
    size_t locale_len,
    int32_t sec_of_day,
    uint8_t style,
    uint8_t *out_buf,
    size_t out_cap
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false;
    JNIEnv *env = attach_env(st->vm, &attached);
    if (!env) return -1;
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    if (!jloc) {
        detach_if_needed(st->vm, attached);
        return -1;
    }
    jstring res = (jstring)(*env)->CallStaticObjectMethod(
        env, st->cls, st->m_format_time, jloc, (jint)sec_of_day, (jint)style
    );
    (*env)->DeleteLocalRef(env, jloc);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    detach_if_needed(st->vm, attached);
    return rc;
}

static ptrdiff_t jni_format_relative_time(
    void *ctx,
    const uint8_t *locale,
    size_t locale_len,
    int64_t value,
    uint8_t unit,
    uint8_t *out_buf,
    size_t out_cap
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false;
    JNIEnv *env = attach_env(st->vm, &attached);
    if (!env) return -1;
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    if (!jloc) {
        detach_if_needed(st->vm, attached);
        return -1;
    }
    jstring res = (jstring)(*env)->CallStaticObjectMethod(
        env, st->cls, st->m_format_relative_time, jloc, (jlong)value, (jint)unit
    );
    (*env)->DeleteLocalRef(env, jloc);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    detach_if_needed(st->vm, attached);
    return rc;
}

static int32_t jni_first_day_of_week(void *ctx, const uint8_t *locale, size_t locale_len) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false;
    JNIEnv *env = attach_env(st->vm, &attached);
    if (!env) return -1;
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    if (!jloc) {
        detach_if_needed(st->vm, attached);
        return -1;
    }
    jint rc = (*env)->CallStaticIntMethod(env, st->cls, st->m_first_day_of_week, jloc);
    (*env)->DeleteLocalRef(env, jloc);
    if (clear_if_exception(env)) rc = -1;
    detach_if_needed(st->vm, attached);
    return (int32_t)rc;
}

static ptrdiff_t jni_locale_metadata(
    void *ctx, const uint8_t *locale, size_t locale_len, uint8_t *out_buf, size_t out_cap
) {
    NvI18nJniState *st = (NvI18nJniState *)ctx;
    bool attached = false;
    JNIEnv *env = attach_env(st->vm, &attached);
    if (!env) return -1;
    jstring jloc = new_jstring_bytes(env, locale, locale_len);
    if (!jloc) {
        detach_if_needed(st->vm, attached);
        return -1;
    }
    jstring res = (jstring)(*env)->CallStaticObjectMethod(env, st->cls, st->m_locale_metadata, jloc);
    (*env)->DeleteLocalRef(env, jloc);
    ptrdiff_t rc = clear_if_exception(env) ? -1 : copy_jstring_utf8(env, res, out_buf, out_cap);
    detach_if_needed(st->vm, attached);
    return rc;
}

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

    if (clear_if_exception(env) || !g_state.m_system_locale || !g_state.m_plural_category ||
        !g_state.m_format_number || !g_state.m_format_integer || !g_state.m_format_currency ||
        !g_state.m_format_date || !g_state.m_format_time || !g_state.m_format_relative_time ||
        !g_state.m_first_day_of_week || !g_state.m_locale_metadata) {
        nv_i18n_android_bridge_shutdown(env);
        return -4;
    }

    return nv_i18n_register_android_ops(&g_ops);
}

void nv_i18n_android_bridge_shutdown(JNIEnv *env) {
    (void)nv_i18n_register_android_ops(NULL);
    if (env && g_state.cls) {
        (*env)->DeleteGlobalRef(env, g_state.cls);
    }
    memset(&g_state, 0, sizeof(g_state));
}
