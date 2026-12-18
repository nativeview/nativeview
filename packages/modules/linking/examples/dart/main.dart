import 'package:nativeview_linking_dart/nativeview_linking_dart.dart';

/// Demonstrates calling [LinkingClient] from Dart using an in-process [WebLinkingHost].
void main() {
  final adapter = RecordingLinkingAdapter();
  final host = WebLinkingHost(adapter: adapter)
    ..deliverLaunchUrl('nvdemo://welcome')
    ..registerDefault();

  // #region quickstart
  final linking = LinkingClient();

  final canOpen = linking.canOpenUrl('https://nativeview.dev/docs');
  linking.openUrl('https://nativeview.dev/docs');
  final pending = linking.takePendingUrl();
  // #endregion quickstart

  assert(canOpen);
  assert(pending == 'nvdemo://welcome');
  assert(adapter.openedUrls.length == 1);
  assert(host.pendingLength == 0);
  print('Dart LinkingClient example passed: $pending');
}
