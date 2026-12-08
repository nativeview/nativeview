/// Web-safe test suite verifying `package:nativeview_filesystem_dart/web.dart` compiles and runs
/// with zero `dart:ffi` or `dart:io` imports.
import 'package:nativeview_filesystem_dart/web.dart';
import 'package:test/test.dart';

void main() {
  test('web-safe filesystem path helpers and picker option types work without dart:ffi/dart:io', () {
    expect(normalizeDirectoryPath('/tmp/nv///'), '/tmp/nv');
    expect(normalizeDirectoryPath('/'), '/');
    expect(normalizeDirectoryPath(r'C:\'), r'C:\');
    expect(normalizeDirectoryPath(r'C:\Projects\demo\\'), r'C:\Projects\demo');

    const opts = FilePickerOptions(
      title: 'Open',
      initialDir: '/tmp',
      filters: <FileFilter>[
        FileFilter(name: 'Markdown', extensions: <String>['md', 'mdx']),
      ],
      allowMultiple: true,
      pickDirectories: false,
    );
    expect(opts.allowMultiple, isTrue);
    expect(opts.filters.single.extensions, const <String>['md', 'mdx']);
  });

  test('sanitizeFilterExtension and isWildcardExtension match helpers_c.h exactly', () {
    expect(isWildcardExtension('*'), isTrue);
    expect(isWildcardExtension('*.*'), isTrue);
    expect(isWildcardExtension(' \t*\t '), isTrue);
    expect(isWildcardExtension('\t*.* '), isTrue);
    expect(isWildcardExtension(''), isFalse);
    expect(isWildcardExtension('*.png'), isFalse);
    // Only ASCII space/tab are trimmed; CR/LF must not be trimmed into a wildcard.
    expect(isWildcardExtension('\n*'), isFalse);
    expect(isWildcardExtension('*\r'), isFalse);

    expect(sanitizeFilterExtension('png'), 'png');
    expect(sanitizeFilterExtension('.md'), 'md');
    expect(sanitizeFilterExtension('..txt'), 'txt');
    expect(sanitizeFilterExtension('*.webp'), 'webp');
    expect(sanitizeFilterExtension(' \t*.tar.gz\t '), 'tar.gz');

    for (final invalid in <String>[
      '',
      '   \t ',
      '.',
      '*.',
      '*',
      '*.*',
      '\npng',
      'png\n',
      'png\r',
      'a b',
      'bad\u0000ext',
      'bad\u001fext',
      'bad\u007fext',
      'bad/ext',
      r'bad\ext',
      'a;b',
      'a:b',
      'a*b',
      'a?b',
    ]) {
      expect(
        sanitizeFilterExtension(invalid),
        isNull,
        reason: 'expected null for ${invalid.codeUnits}',
      );
    }
  });
}
