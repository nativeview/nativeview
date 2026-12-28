import 'package:nativeview_app_lifecycle_dart/web.dart';

void main() {
  // #region state
  final client = AppLifecycleClient();
  final snapshot = client.state();
  snapshot.state;
  // #endregion state
}
