// region: register
use nativeview_fonts::DirectFontsClient;

fn load_font(client: &DirectFontsClient, path: String) {
    client.register_file(
        "Brand Sans",
        &path,
        Box::new(|result| {
            if let Ok(font) = result {
                println!("Registered {} (handle {})", font.family, font.handle);
            }
        }),
    );
}
// endregion: register

fn main() {
    if let (Some(client), Some(path)) = (DirectFontsClient::new(), std::env::args().nth(1)) {
        load_font(&client, path);
    }
}
