import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_context_menu_flutter/nativeview_context_menu_flutter.dart';

void main() {
  test('NvContextMenuFlutterOverlay advertises ContextMenuTable.key and preserves table painting', () {
    const overlay = NvContextMenuFlutterOverlay();
    expect(overlay.tableKey, ContextMenuTable.key);
    expect(overlay.suppressesTablePainter, isFalse);
  });
}
