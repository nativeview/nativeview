import { Permission, PermissionState, PermissionsClient } from '../../web/ts/permissions_hybrid.generated.js';

export async function checkAccess(): Promise<boolean> {
  // #region check
  const access = await new PermissionsClient().check(Permission.Camera);
  const video = access === PermissionState.Granted;
  // #endregion check
  return video;
}
