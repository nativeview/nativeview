/// CSS `font-family` lists (`nv.typography.font_family`, `NvTextRun.font_family_{off,len}`) split
/// into family names, and the CSS generic families: the Dart twin of `nv/host/font_family.hpp`, so
/// every host resolves an authored list the same way.
library;

/// A CSS generic font family (`font-family` keyword), mapped by each host to its platform default.
enum NvGenericFontFamily { none, serif, sansSerif, monospace, cursive, fantasy, systemUi }

const Map<String, NvGenericFontFamily> _generics = <String, NvGenericFontFamily>{
  'serif': NvGenericFontFamily.serif,
  'ui-serif': NvGenericFontFamily.serif,
  'sans-serif': NvGenericFontFamily.sansSerif,
  'ui-sans-serif': NvGenericFontFamily.sansSerif,
  'monospace': NvGenericFontFamily.monospace,
  'ui-monospace': NvGenericFontFamily.monospace,
  'cursive': NvGenericFontFamily.cursive,
  'fantasy': NvGenericFontFamily.fantasy,
  'system-ui': NvGenericFontFamily.systemUi,
};

/// The generic family an unquoted list entry names (ASCII case-insensitive, `ui-*` aliases
/// included), else [NvGenericFontFamily.none].
NvGenericFontFamily nvGenericFontFamily(String name) => _generics[name.toLowerCase()] ?? NvGenericFontFamily.none;

/// Every non-empty entry of the CSS list [list] as `(name, quoted)`, in order: a quoted entry
/// (`"Foo, Bar"` / `'Foo'`) is its content verbatim (commas included, never a generic keyword); an
/// unquoted one is trimmed of ASCII spaces / tabs. Text between a closing quote and the next comma
/// is dropped.
List<(String, bool)> nvSplitFontFamilies(String list) {
  bool space(int c) => c == 0x20 || c == 0x09;
  final out = <(String, bool)>[];
  var i = 0;
  while (i < list.length) {
    while (i < list.length && space(list.codeUnitAt(i))) {
      i++;
    }
    if (i == list.length) break;
    var name = '';
    var quoted = false;
    final c = list.codeUnitAt(i);
    if (c == 0x22 || c == 0x27) {
      final close = list.indexOf(String.fromCharCode(c), i + 1);
      final end = close < 0 ? list.length : close;
      name = list.substring(i + 1, end);
      quoted = true;
      i = end;
    }
    final comma = list.indexOf(',', i);
    if (!quoted) {
      var end = comma < 0 ? list.length : comma;
      while (end > i && space(list.codeUnitAt(end - 1))) {
        end--;
      }
      name = list.substring(i, end);
    }
    i = comma < 0 ? list.length : comma + 1;
    if (name.isNotEmpty) out.add((name, quoted));
  }
  return out;
}
