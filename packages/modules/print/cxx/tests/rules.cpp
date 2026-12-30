// Replays `tests/fixtures/validation.tsv` against `<nv/print/rules.hpp>`.
#include <nv/print/rules.hpp>
#include <array>
#include <cstdlib>
#include <fstream>
#include <iostream>
#include <sstream>
#include <string>
#include <vector>

namespace {
/// Expands `\u{HEX}`. The vectors only escape code points below U+0800.
std::string unescape(const std::string& text) {
  std::string out;
  for (size_t at = 0; at < text.size();) {
    if (text.compare(at, 3, "\\u{") != 0) { out += text[at++]; continue; }
    const size_t end = text.find('}', at);
    const auto code = std::stoul(text.substr(at + 3, end - at - 3), nullptr, 16);
    if (code < 0x80) {
      out += static_cast<char>(code);
    } else {
      out += static_cast<char>(0xC0 | (code >> 6));
      out += static_cast<char>(0x80 | (code & 0x3F));
    }
    at = end + 1;
  }
  return out;
}

bool accepts(const std::string& kind, const std::string& input) {
  using namespace nv::print;
  if (kind == "pdf") return is_valid_pdf({reinterpret_cast<const uint8_t*>(input.data()), input.size()});
  if (kind == "html") return is_valid_html(input);
  if (kind == "ranges") return is_valid_page_ranges(input);
  std::array<double, 9> n{};
  std::istringstream fields(input);
  for (double& value : n) { std::string field; fields >> field; value = std::strtod(field.c_str(), nullptr); }
  nv::hybrid::PrintOptions opts{};
  opts.copies = static_cast<uint32_t>(n[0]);
  opts.paperSize = static_cast<nv::hybrid::PaperSize>(n[1]);
  opts.customWidthPt = n[2];
  opts.customHeightPt = n[3];
  opts.orientation = static_cast<nv::hybrid::Orientation>(n[4]);
  opts.margins = {n[5], n[6], n[7], n[8]};
  return is_valid_options(opts);
}
}  // namespace

int main() {
  std::ifstream file(NV_PRINT_VECTORS);
  int checked = 0, failed = 0;
  for (std::string line; std::getline(file, line);) {
    if (line.empty() || line[0] == '#') continue;
    const size_t first = line.find('\t'), last = line.rfind('\t');
    const std::string kind = line.substr(0, first), input = line.substr(first + 1, last - first - 1);
    ++checked;
    if (accepts(kind, unescape(input)) != (line.substr(last + 1) == "ok")) {
      ++failed;
      std::cerr << "nv_print_rules_test failed: " << line << "\n";
    }
  }
  std::vector<uint8_t> pdf(64u * 1024u * 1024u, '\n');
  constexpr std::string_view kHead = "%PDF-1.4\n";
  std::copy(kHead.begin(), kHead.end(), pdf.begin());
  const bool fits = nv::print::is_valid_pdf({pdf.data(), pdf.size()});
  pdf.push_back('\n');
  const bool bounded = fits && !nv::print::is_valid_pdf({pdf.data(), pdf.size()}) &&
                       nv::print::is_valid_html(std::string(16u * 1024u * 1024u, 'a')) &&
                       !nv::print::is_valid_html(std::string(16u * 1024u * 1024u + 1, 'a'));
  if (!bounded) std::cerr << "nv_print_rules_test failed: payload bounds\n";
  std::cout << checked << " vectors, " << failed << " failed\n";
  return checked > 90 && failed == 0 && bounded ? 0 : 1;
}
