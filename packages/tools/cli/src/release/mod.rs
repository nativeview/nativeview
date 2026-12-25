//! Release engineering primitives: pure-Rust Ed25519 signing/verification, ES256/RS256 JWT
//! minting, AWS SigV4 request signing, and streaming SHA-256 digests.

pub mod crypto;
mod sigv4;

pub use crypto::{
    decode_pem_block, encode_pem_block, format_amz_date, generate_ed25519_keypair,
    mint_asc_es256_jwt, mint_es256_jwt, mint_google_service_account_jwt, mint_rs256_jwt,
    sha256_bytes_hex, sha256_file_hex, sha256_reader_hex, sign_aws_sigv4, sign_domain_ed25519,
    sign_ed25519, sign_ed25519_base64, verify_domain_ed25519, verify_ed25519, AwsSigV4Headers,
    AwsSigV4Params, CryptoError, Ed25519KeypairMaterial,
};
