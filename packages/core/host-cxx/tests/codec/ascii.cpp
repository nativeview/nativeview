// C++20 suite: locale-independent ASCII character classes and string helpers (`ascii.hpp`).
#include <clocale>
#include <string>
#include <string_view>
#include <vector>

#include "../check.h"
#include "nv/host/ascii.hpp"

namespace {

using namespace nv::host;

// Compile-time checks for constexpr helpers.
static_assert(ascii_alpha('a') && ascii_alpha('z') && ascii_alpha('A') && ascii_alpha('Z'));
static_assert(!ascii_alpha('0') && !ascii_alpha('@') && !ascii_alpha('[') && !ascii_alpha('`') && !ascii_alpha('{'));
static_assert(!ascii_alpha(static_cast<char>(0xC9)));
static_assert(ascii_digit('0') && ascii_digit('9') && !ascii_digit('/') && !ascii_digit(':'));
static_assert(ascii_alnum('a') && ascii_alnum('Z') && ascii_alnum('5') && !ascii_alnum('_'));
static_assert(ascii_lower('A') == 'a' && ascii_lower('Z') == 'z' && ascii_lower('a') == 'a' && ascii_lower('9') == '9');
static_assert(ascii_upper('a') == 'A' && ascii_upper('z') == 'Z' && ascii_upper('A') == 'A' && ascii_upper('9') == '9');
static_assert(ascii_is_ws(' ') && ascii_is_ws('\t') && ascii_is_ws('\n') && ascii_is_ws('\f') && ascii_is_ws('\r'));
static_assert(!ascii_is_ws('\v') && !ascii_is_ws('\0') && !ascii_is_ws('a'));
static_assert(ascii_control('\0') && ascii_control('\x1F') && ascii_control('\x7F'));
static_assert(!ascii_control(' ') && !ascii_control('~') && !ascii_control(static_cast<char>(0x80)));
static_assert(ascii_has_control(std::string_view("a\0b", 3)));
static_assert(ascii_has_control("hi\n") && ascii_has_control("hi\x7F") && !ascii_has_control("hi ~ \xC3\xA9"));
static_assert(ascii_trim_ws(" \t\r\n\f hello \t ") == "hello");
static_assert(ascii_trim_ws(" \t\n ").empty());
static_assert(ascii_trim_ws("\vhello\v") == "\vhello\v");
static_assert(ascii_trim_leading_spaces("   hi  ") == "hi  ");
static_assert(ascii_trim_leading_spaces("\thi") == "\thi");
static_assert(ascii_trim_spaces("   hi  ") == "hi");
static_assert(ascii_trim_spaces("  \thi\n  ") == "\thi\n");
static_assert(ascii_trim_spaces("   ").empty());
static_assert(ascii_iequals("Hello", "hELLo") && !ascii_iequals("Hello", "Hell"));
static_assert(!ascii_iequals("\xC3\x89", "\xC3\xA9"));  // non-ASCII bytes compare verbatim
static_assert(ascii_starts_with_ci("HTTPS://example.com", "https://"));
static_assert(ascii_starts_with_ci("abc", "") && !ascii_starts_with_ci("ab", "abc"));
static_assert(ascii_contains_ci("data:image/png;BASE64", ";base64") && ascii_contains_ci("ab", "B"));
static_assert(!ascii_contains_ci("abc", "") && !ascii_contains_ci("ab", "abc") && !ascii_contains_ci("", "a"));
static_assert(ascii_hex('0') == 0 && ascii_hex('9') == 9 && ascii_hex('a') == 10 && ascii_hex('f') == 15 &&
              ascii_hex('A') == 10 && ascii_hex('F') == 15);
static_assert(ascii_hex('/') == -1 && ascii_hex(':') == -1 && ascii_hex('g') == -1 && ascii_hex('G') == -1);

void test_case_folding_and_splitting() {
  CHECK(ascii_to_lower("HeLLo 123 \xC3\x89!") == "hello 123 \xC3\x89!");
  CHECK(ascii_to_lower("").empty());
  CHECK(ascii_to_upper("HeLLo 123 \xC3\xA9!") == "HELLO 123 \xC3\xA9!");
  CHECK(ascii_to_upper("").empty());

  CHECK(split_ascii_ws("").empty());
  CHECK(split_ascii_ws(" \t\n\f\r ").empty());
  CHECK(split_ascii_ws("one") == (std::vector<std::string_view>{"one"}));
  CHECK(split_ascii_ws("  alpha\tbeta\r\ngamma\fdelta  ") ==
        (std::vector<std::string_view>{"alpha", "beta", "gamma", "delta"}));
  // Vertical tab is NOT WHATWG ASCII whitespace.
  CHECK(split_ascii_ws("a\vb c") == (std::vector<std::string_view>{"a\vb", "c"}));
}

void test_locale_independence() {
  for (const char* name : {"tr_TR.ISO8859-9", "tr_TR.ISO-8859-9", "tr_TR.UTF-8", "tr_TR"}) {
    if (std::setlocale(LC_ALL, name) != nullptr) break;
  }
  CHECK(ascii_lower('I') == 'i');
  CHECK(ascii_upper('i') == 'I');
  CHECK(ascii_to_lower("TITLE") == "title");
  CHECK(ascii_to_upper("title") == "TITLE");
  CHECK(ascii_iequals("FILE", "file"));
  CHECK(ascii_starts_with_ci("IMAGE/PNG", "image/"));
  std::setlocale(LC_ALL, "C");
}

void test_join_path_with_sep() {
  // POSIX (`sep == '/'`): literal trailing `\` preserved, roots preserved, no double `/`.
  CHECK(join_path_with_sep("/srv/files", "app", '/') == "/srv/files/app");
  CHECK(join_path_with_sep("/srv/files///", "app", '/') == "/srv/files/app");
  CHECK(join_path_with_sep("/srv/files/", "/app", '/') == "/srv/files/app");
  CHECK(join_path_with_sep("/srv/files\\", "app", '/') == "/srv/files\\/app");
  CHECK(join_path_with_sep("/", "app", '/') == "/app");
  CHECK(join_path_with_sep("/", "/app", '/') == "/app");
  CHECK(join_path_with_sep("///", "///app", '/') == "/app");
  CHECK(join_path_with_sep("/srv/files", "", '/') == "/srv/files");
  CHECK(join_path_with_sep("/srv/files", "///", '/') == "/srv/files");
  CHECK(join_path_with_sep("", "app", '/') == "app");
  CHECK(join_path_with_sep("", "/app", '/') == "/app");
  CHECK(join_path_with_sep("", "", '/') == "");
  // Windows (`sep == '\\'`): drive roots and UNC roots preserved, both `/` and `\` treated as seps.
  CHECK(join_path_with_sep("C:\\Users\\Alice\\", "App", '\\') == "C:\\Users\\Alice\\App");
  CHECK(join_path_with_sep("C:\\Users\\Alice\\\\", "\\App", '\\') == "C:\\Users\\Alice\\App");
  CHECK(join_path_with_sep("C:\\Users\\Alice/", "/App", '\\') == "C:\\Users\\Alice\\App");
  CHECK(join_path_with_sep("C:\\", "App", '\\') == "C:\\App");
  CHECK(join_path_with_sep("C:\\", "\\App", '\\') == "C:\\App");
  CHECK(join_path_with_sep("C:\\\\\\", "App", '\\') == "C:\\App");
  CHECK(join_path_with_sep("C:/", "App", '\\') == "C:/App");
  CHECK(join_path_with_sep("C:/", "/App", '\\') == "C:/App");
  CHECK(join_path_with_sep("\\\\", "server", '\\') == "\\\\server");
  CHECK(join_path_with_sep("\\\\", "\\server", '\\') == "\\\\server");
  CHECK(join_path_with_sep("\\\\\\", "server", '\\') == "\\\\server");
  CHECK(join_path_with_sep("\\\\server\\share\\", "App", '\\') == "\\\\server\\share\\App");
  CHECK(join_path_with_sep("C:\\", "", '\\') == "C:\\");
  CHECK(join_path_with_sep("", "App", '\\') == "App");
  CHECK(join_path_with_sep("", "\\App", '\\') == "\\App");
}

}  // namespace

int main() {
  test_case_folding_and_splitting();
  test_locale_independence();
  test_join_path_with_sep();
  if (g_failures != 0) {
    fprintf(stderr, "nv_host_ascii_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nv_host_ascii_test: ok\n");
  return 0;
}
