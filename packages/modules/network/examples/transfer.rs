// region: check
use nativeview_network::DirectNetworkClient;

fn can_download(client: &DirectNetworkClient) -> bool {
    client
        .status()
        .is_ok_and(|route| route.online && !route.constrained && !route.metered && !route.expensive)
}
// endregion: check

fn main() {
    if let Some(client) = DirectNetworkClient::new() {
        println!("Ready to download: {}", can_download(&client));
    }
}
