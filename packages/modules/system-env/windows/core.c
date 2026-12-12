#include "core.h"
#include "../cxx/include/nv/system_env/theme_helpers_c.h"

#include <stdlib.h>
#include <string.h>

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <dwmapi.h>
#include <wchar.h>
#endif

static const uint32_t kNvDefaultWinAccentRgba = 0x0078D4FFu;

uint16_t nv_system_env_win_dpi_to_scale_x100(uint32_t dpi) {
  if (dpi == 0u) return 100u;
  return nv_sysenv_c_clamp_scale_factor_x100((double)dpi / 96.0);
}

#if defined(_WIN32)

static int nv_win_read_hkcu_dword(LPCWSTR subkey, LPCWSTR value_name, DWORD* out_val) {
  DWORD data = 0u;
  DWORD size = (DWORD)sizeof(data);
  LONG st = RegGetValueW(
      HKEY_CURRENT_USER, subkey, value_name, RRF_RT_REG_DWORD, NULL, &data, &size);
  if (st == ERROR_SUCCESS) {
    *out_val = data;
    return 1;
  }
  return 0;
}

static size_t nv_win_wide_to_utf8_buf(const wchar_t* wide, int wlen, char* out, size_t out_cap) {
  if (wide == NULL || wlen <= 0 || out == NULL || out_cap == 0u) return 0u;
  int written = WideCharToMultiByte(
      CP_UTF8, 0, wide, wlen, out, (int)(out_cap - 1u), NULL, NULL);
  if (written <= 0) return 0u;
  out[written] = '\0';
  return (size_t)written;
}

void nv_system_env_win_get_theme(
    void* owner_hwnd,
    uint32_t fallback_dpi,
    NvSystemEnvWinTheme* out_theme) {
  if (out_theme == NULL) return;
  out_theme->color_scheme = 1u; /* Light */
  out_theme->contrast = 0u;     /* Standard */
  out_theme->reduced_motion = 0u;
  out_theme->reduced_transparency = 0u;
  out_theme->accent_rgba = kNvDefaultWinAccentRgba;
  out_theme->font_scale_x1000 = 1000u;

  static const wchar_t kPersonalizeKey[] =
      L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
  DWORD val = 0u;
  if (nv_win_read_hkcu_dword(kPersonalizeKey, L"AppsUseLightTheme", &val) && val == 0u) {
    out_theme->color_scheme = 2u; /* Dark */
  }
  if (nv_win_read_hkcu_dword(kPersonalizeKey, L"EnableTransparency", &val) && val == 0u) {
    out_theme->reduced_transparency = 1u;
  }

  HIGHCONTRASTW hc;
  memset(&hc, 0, sizeof(hc));
  hc.cbSize = (UINT)sizeof(hc);
  if (SystemParametersInfoW(SPI_GETHIGHCONTRAST, (UINT)sizeof(hc), &hc, 0u) != FALSE &&
      (hc.dwFlags & HCF_HIGHCONTRASTON) != 0u) {
    out_theme->contrast = 1u; /* High */
  }

  BOOL anim = TRUE;
  if (SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0u, &anim, 0u) != FALSE && anim == FALSE) {
    out_theme->reduced_motion = 1u;
  }

  DWORD dwm_color = 0u;
  BOOL opaque = FALSE;
  if (SUCCEEDED(DwmGetColorizationColor(&dwm_color, &opaque))) {
    out_theme->accent_rgba = nv_sysenv_c_argb_to_rgba(dwm_color, 1);
  }

  if (nv_win_read_hkcu_dword(L"Software\\Microsoft\\Accessibility", L"TextScaleFactor", &val) &&
      val > 0u) {
    out_theme->font_scale_x1000 = nv_sysenv_c_clamp_font_scale_x1000((double)val / 100.0);
  }

  UINT dpi = fallback_dpi > 0u ? (UINT)fallback_dpi : 96u;
  if (owner_hwnd != NULL) {
    UINT win_dpi = GetDpiForWindow((HWND)owner_hwnd);
    if (win_dpi > 0u) dpi = win_dpi;
  } else if (dpi == 96u) {
    UINT sys_dpi = GetDpiForSystem();
    if (sys_dpi > 0u) dpi = sys_dpi;
  }
  out_theme->scale_factor_x100 = nv_system_env_win_dpi_to_scale_x100((uint32_t)dpi);

  uint8_t env_scheme = nv_sysenv_c_env_color_scheme_override();
  if (env_scheme != 0u) {
    out_theme->color_scheme = env_scheme;
  }
}

void nv_system_env_win_get_locale(nv_system_env_win_locale_cb cb, void* ctx) {
  if (cb == NULL) return;
  wchar_t locale_buf[LOCALE_NAME_MAX_LENGTH];
  memset(locale_buf, 0, sizeof(locale_buf));
  char raw_tag[256];
  size_t raw_len = 0u;
  int n = GetUserDefaultLocaleName(locale_buf, LOCALE_NAME_MAX_LENGTH);
  if (n > 1) {
    raw_len = nv_win_wide_to_utf8_buf(locale_buf, n - 1, raw_tag, sizeof(raw_tag));
  }
  if (raw_len == 0u) {
    memcpy(raw_tag, "en-US", 6u);
    raw_len = 5u;
  }

  uint8_t uses_24h = 0u;
  wchar_t time_fmt[80];
  memset(time_fmt, 0, sizeof(time_fmt));
  if (GetLocaleInfoEx(LOCALE_NAME_USER_DEFAULT, LOCALE_SSHORTTIME, time_fmt, 80) > 0) {
    uses_24h = wcschr(time_fmt, L'H') != NULL ? 1u : 0u;
  }

  char tz_buf[256];
  size_t tz_len = 0u;
  DYNAMIC_TIME_ZONE_INFORMATION dtzi;
  memset(&dtzi, 0, sizeof(dtzi));
  if (GetDynamicTimeZoneInformation(&dtzi) != TIME_ZONE_ID_INVALID &&
      dtzi.TimeZoneKeyName[0] != L'\0') {
    size_t wlen = wcslen(dtzi.TimeZoneKeyName);
    tz_len = nv_win_wide_to_utf8_buf(dtzi.TimeZoneKeyName, (int)wlen, tz_buf, sizeof(tz_buf));
  }
  if (tz_len == 0u) {
    memcpy(tz_buf, "UTC", 4u);
    tz_len = 3u;
  }

  cb(ctx, (const uint8_t*)raw_tag, raw_len, (const uint8_t*)tz_buf, tz_len, uses_24h);
}

#else

void nv_system_env_win_get_theme(
    void* owner_hwnd,
    uint32_t fallback_dpi,
    NvSystemEnvWinTheme* out_theme) {
  (void)owner_hwnd;
  if (out_theme == NULL) return;
  out_theme->color_scheme = 1u;
  out_theme->contrast = 0u;
  out_theme->reduced_motion = 0u;
  out_theme->reduced_transparency = 0u;
  out_theme->accent_rgba = kNvDefaultWinAccentRgba;
  out_theme->font_scale_x1000 = 1000u;
  out_theme->scale_factor_x100 = nv_system_env_win_dpi_to_scale_x100(fallback_dpi);

  uint8_t env_scheme = nv_sysenv_c_env_color_scheme_override();
  if (env_scheme != 0u) {
    out_theme->color_scheme = env_scheme;
  }
}

void nv_system_env_win_get_locale(nv_system_env_win_locale_cb cb, void* ctx) {
  if (cb == NULL) return;
  const char* raw = getenv("LC_ALL");
  if (raw == NULL || raw[0] == '\0') raw = getenv("LANG");
  if (raw == NULL || raw[0] == '\0') raw = "en-US";
  const char* tz = getenv("TZ");
  if (tz == NULL || tz[0] == '\0') tz = "UTC";
  cb(ctx, (const uint8_t*)raw, strlen(raw), (const uint8_t*)tz, strlen(tz), 0u);
}

#endif
