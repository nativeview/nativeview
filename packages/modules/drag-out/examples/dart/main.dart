import 'package:nativeview_drag_out_dart/web.dart';

Future<void> main() async {
  // #region start
  final client = DragOutClient();
  final result = await client.startDrag(DragOutRequest(
    items: [
      DragOutItem(kind: DragItemKind.file, mimeType: 'application/pdf', text: '/tmp/report.pdf', filename: 'report.pdf'),
    ],
    allowedOperations: 7,
    originX: 24,
    originY: 24,
  ));
  result.accepted;
  // #endregion start
}
