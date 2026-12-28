import 'package:nativeview_network_dart/web.dart';

Future<void> main(List<String> args) async {
  // #region check
  final route = NetworkClient().status();
  final download = route.online && !route.constrained && !route.metered && !route.expensive;
  // #endregion check
  print(download);
}
