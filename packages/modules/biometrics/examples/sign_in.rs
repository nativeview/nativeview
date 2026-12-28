// region: check
use nativeview_biometrics::{DirectBiometricsClient, PasskeyAssertion, Verification};

fn sign_in(
    client: &DirectBiometricsClient,
    options_json: String,
    verify_on_server: impl FnOnce(String) + Send + 'static,
) {
    let options = PasskeyAssertion {
        rp_id: "example.com".into(),
        user_verification: Verification::Required,
        conditional: false,
        options_json,
    };
    client.authenticate_passkey(
        options,
        Box::new(move |result| {
            if let Ok(credential) = result {
                verify_on_server(credential);
            }
        }),
    );
}
// endregion: check

fn main() {
    if let (Some(client), Some(options)) = (DirectBiometricsClient::new(), std::env::args().nth(1))
    {
        sign_in(&client, options, |_| {
            println!("Send the assertion to your sign-in server")
        });
    }
}
