import 'package:nativeview_share_dart/nativeview_share_dart.dart';

/// Demonstrates calling [ShareClient] from Dart using an in-process adapter.
Future<void> main() async {
  InMemoryShareAdapter().registerDefault();

  // #region quickstart
  final share = ShareClient();

  final available = share.canShare();
  final result = await share.share(
    const SharePayload(
      title: 'NativeView Docs',
      text: 'Cross-platform native UI',
      url: 'https://nativeview.dev/docs',
      filePaths: <String>[],
      subject: 'NativeView',
    ),
  );
  // #endregion quickstart

  assert(available);
  assert(result.outcome == ShareOutcome.completed);
  print('Dart ShareClient example passed: ${result.activityType}');
}
