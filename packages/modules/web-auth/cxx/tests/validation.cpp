#include <nv/web_auth/validation.h>

#include <cstdio>
#include <cstring>
#include <string>

static int check_url(const char* url, int expected) {
  int actual = nv_web_auth_validate_auth_url(
      reinterpret_cast<const uint8_t*>(url), std::strlen(url));
  if (actual != expected) {
    std::fprintf(stderr, "FAIL url '%s': expected %d, got %d\n", url, expected, actual);
    return 1;
  }
  return 0;
}

static int check_scheme(const char* scheme, int expected) {
  int actual = nv_web_auth_validate_callback_scheme(
      reinterpret_cast<const uint8_t*>(scheme), std::strlen(scheme));
  if (actual != expected) {
    std::fprintf(stderr, "FAIL scheme '%s': expected %d, got %d\n", scheme, expected, actual);
    return 1;
  }
  return 0;
}

static int check_callback(const char* url, const char* expected_scheme, int expected) {
  int actual = nv_web_auth_validate_callback_url(
      reinterpret_cast<const uint8_t*>(url), std::strlen(url),
      reinterpret_cast<const uint8_t*>(expected_scheme), std::strlen(expected_scheme));
  if (actual != expected) {
    std::fprintf(stderr, "FAIL callback '%s' (scheme '%s'): expected %d, got %d\n",
                 url, expected_scheme, expected, actual);
    return 1;
  }
  return 0;
}

int main() {
  int failures = 0;
  failures += check_url("https://accounts.example.com/authorize?state=1", 1);
  failures += check_url("http://127.0.0.1:8080/callback", 1);
  failures += check_url("http://[::1]:8080/callback", 1);
  failures += check_url("http://localhost:3000/oauth", 1);

  failures += check_url("", 0);
  failures += check_url("http://example.com/oauth", 0);
  failures += check_url("http://localhost.evil.com/oauth", 0);
  failures += check_url("http://127.0.0.1.evil.com/oauth", 0);
  failures += check_url("http://user@127.0.0.1/oauth", 0);
  failures += check_url("http://@127.0.0.1/oauth", 0);
  failures += check_url("javascript:alert(1)", 0);
  failures += check_url("file:///etc/passwd", 0);
  failures += check_url("data:text/html,hi", 0);
  failures += check_url("https://example.com/a b", 0);
  failures += check_url("https://example.com/a\nb", 0);
  /* RFC 3986 / Windows ShellExecuteW CLI argument injection disallowed chars. */
  failures += check_url("https://example.com/\"quote", 0);
  failures += check_url("https://example.com/<tag>", 0);
  failures += check_url("https://example.com/a\\b", 0);
  failures += check_url("https://example.com/`cmd`", 0);
  failures += check_url("https://example.com/{brace}", 0);
  failures += check_url("https://example.com/a|b", 0);
  failures += check_url("https://example.com/a^b", 0);
  /* Unicode zero-width and bidi chars. */
  failures += check_url("https://example.com/\xE2\x80\x8Bzwsp", 0);
  failures += check_url("https://example.com/\xE2\x80\xAEspoof", 0);

  std::string huge = "https://example.com/" + std::string(NV_MAX_WEB_AUTH_URL_BYTES, 'a');
  failures += check_url(huge.c_str(), 0);

  failures += check_scheme("nvauth", 1);
  failures += check_scheme("com.example.app", 1);
  failures += check_scheme("http", 1);
  failures += check_scheme("https", 1);

  failures += check_scheme("", 0);
  failures += check_scheme("1bad", 0);
  failures += check_scheme("my_app", 0);
  failures += check_scheme("javascript", 0);
  failures += check_scheme("JavaScript", 0);
  failures += check_scheme("file", 0);
  failures += check_scheme("data", 0);
  failures += check_scheme("about", 0);
  failures += check_scheme("vbscript", 0);

  /* Callback URL scheme enforcement & denylist. */
  failures += check_callback("nvauth://cb?code=123", "nvauth", 1);
  failures += check_callback("NVAUTH://cb?code=123", "nvauth", 1);
  failures += check_callback("http://127.0.0.1:8080/cb?code=1", "http", 1);
  failures += check_callback("javascript:alert(1)", "nvauth", 0);
  failures += check_callback("javascript:alert(1)", "javascript", 0);
  failures += check_callback("other://cb?code=1", "nvauth", 0);
  failures += check_callback("nvauth://cb?x=\"quoted\"", "nvauth", 0);

  return failures == 0 ? 0 : 1;
}
