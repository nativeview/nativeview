/// Web-safe test suite verifying `package:nativeview_filesystem_dart/web.dart` compiles and runs
/// with zero `dart:ffi` or `dart:io` imports.
import 'package:nativeview_filesystem_dart/web.dart';
import 'package:test/test.dart';

void main() {
  test('web-safe filesystem path helpers and picker option types work without dart:ffi/dart:io', () {
    expect(normalizeDirectoryPath('/tmp/nv///'), '/tmp/nv');
    expect(normalizeDirectoryPath('/'), '/');
    expect(normalizeDirectoryPath(r'C:\'), r'C:\');
    expect(normalizeDirectoryPath(r'C:\Users\demo\\'), r'C:\Users\demo');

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
}
