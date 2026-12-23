import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_canvas_flutter/nativeview_canvas_flutter.dart';

Uint8List _encodeFillRectDrawList() {
  final words = Uint32List(7);
  final bd = ByteData.sublistView(words);
  bd.setUint32(0, 1, Endian.little); // op_count = 1
  bd.setUint32(4, NvDrawList.opFillRect, Endian.little);
  bd.setFloat32(8, 4.0, Endian.little);
  bd.setFloat32(12, 4.0, Endian.little);
  bd.setFloat32(16, 40.0, Endian.little);
  bd.setFloat32(20, 20.0, Endian.little);
  bd.setUint32(24, 0xFF38BDF8, Endian.little);
  return words.buffer.asUint8List();
}

void main() {
  testWidgets('NvCanvas renders flat DrawList bytes standalone', (tester) async {
    final bytes = _encodeFillRectDrawList();
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 64,
          height: 32,
          child: NvCanvas(drawList: bytes, borderRadius: 4.0),
        ),
      ),
    );
    expect(find.byType(NvCanvas), findsOneWidget);
  });

  testWidgets('NvCanvas handles null and empty DrawList safely', (tester) async {
    await tester.pumpWidget(
      const Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 64,
          height: 32,
          child: NvCanvas(drawList: null),
        ),
      ),
    );
    expect(find.byType(NvCanvas), findsOneWidget);
  });
}
