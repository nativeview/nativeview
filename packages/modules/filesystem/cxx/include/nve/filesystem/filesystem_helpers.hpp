// Portable file-dialog filter normalization helpers shared by desktop Filesystem leaves.
#pragma once

#include <nve/filesystem/FilesystemHybridSpec.generated.hpp>
#include <nve/host/utf16.hpp>

#include <string>
#include <string_view>
#include <vector>

namespace nve::filesystem_cxx {

/// Normalizes a user-supplied file extension (`".png"`, `"*.png"`, `"png"`) to `"png"`.
/// Returns an empty string if the extension contains control chars, separators, or wildcards.
[[nodiscard]] inline std::string sanitize_extension(std::string_view raw) {
  while (!raw.empty() && (raw.front() == ' ' || raw.front() == '\t')) raw.remove_prefix(1u);
  while (!raw.empty() && (raw.back() == ' ' || raw.back() == '\t')) raw.remove_suffix(1u);
  if (raw.size() >= 2u && raw[0] == '*' && raw[1] == '.') raw.remove_prefix(2u);
  while (!raw.empty() && raw.front() == '.') raw.remove_prefix(1u);
  if (raw.empty()) return {};
  for (const char c : raw) {
    const auto u = static_cast<unsigned char>(c);
    if (u <= 0x20u || u == 0x7Fu || c == '/' || c == '\\' || c == ';' || c == ':' || c == '*' ||
        c == '?') {
      return {};
    }
  }
  return std::string(raw);
}

/// Formats `FileFilter` entries into Qt `QFileDialog::setNameFilters` strings (`"Images (*.png *.jpg)"`).
[[nodiscard]] inline std::vector<std::string> format_qt_name_filters(
    const std::vector<nve::hybrid::FileFilter>& filters) {
  std::vector<std::string> out;
  out.reserve(filters.size());
  for (const auto& f : filters) {
    std::string patterns;
    for (const auto& raw_ext : f.extensions) {
      if (raw_ext == "*" || raw_ext == "*.*") {
        if (!patterns.empty()) patterns.push_back(' ');
        patterns.append("*");
        continue;
      }
      const std::string ext = sanitize_extension(raw_ext);
      if (ext.empty()) continue;
      if (!patterns.empty()) patterns.push_back(' ');
      patterns.append("*.");
      patterns.append(ext);
    }
    if (patterns.empty()) continue;
    const std::string label = f.name.empty() ? std::string("Files") : f.name;
    out.push_back(label + " (" + patterns + ")");
  }
  return out;
}

struct Win32FilterEntry {
  std::u16string name;
  std::u16string pattern;
};

/// Formats `FileFilter` entries into UTF-16LE `(name, L"*.png;*.jpg")` specs for Win32 `IFileDialog`.
[[nodiscard]] inline std::vector<Win32FilterEntry> build_win32_filter_entries(
    const std::vector<nve::hybrid::FileFilter>& filters) {
  std::vector<Win32FilterEntry> out;
  out.reserve(filters.size());
  for (const auto& f : filters) {
    std::string spec;
    for (const auto& raw_ext : f.extensions) {
      if (raw_ext == "*" || raw_ext == "*.*") {
        if (!spec.empty()) spec.push_back(';');
        spec.append("*.*");
        continue;
      }
      const std::string ext = sanitize_extension(raw_ext);
      if (ext.empty()) continue;
      if (!spec.empty()) spec.push_back(';');
      spec.append("*.");
      spec.append(ext);
    }
    if (spec.empty()) continue;
    const std::string label = f.name.empty() ? std::string("Files") : f.name;
    out.push_back(Win32FilterEntry{
        .name = nve::host::utf8_to_utf16_lossy(label),
        .pattern = nve::host::utf8_to_utf16_lossy(spec),
    });
  }
  return out;
}

}  // namespace nve::filesystem_cxx
