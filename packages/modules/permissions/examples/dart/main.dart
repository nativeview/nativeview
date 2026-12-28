import 'package:nativeview_permissions_dart/web.dart';

Future<void> main(List<String> args) async {
  // #region check
  final access = await PermissionsClient().check(Permission.camera);
  final video = access == PermissionState.granted;
  // #endregion check
  print(video);
}
