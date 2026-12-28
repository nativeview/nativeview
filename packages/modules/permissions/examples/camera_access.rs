// region: check
use nativeview_permissions::{DirectPermissionsClient, Permission, PermissionState};

fn check_camera(client: &DirectPermissionsClient) {
    client.check(
        Permission::Camera,
        Box::new(|result| match result {
            Ok(PermissionState::Granted) => println!("Camera access is allowed"),
            Ok(PermissionState::NotDetermined) => println!("Ask when the call starts"),
            _ => println!("Join with audio only"),
        }),
    );
}
// endregion: check

fn main() {
    if let Some(client) = DirectPermissionsClient::new() {
        check_camera(&client);
    }
}
