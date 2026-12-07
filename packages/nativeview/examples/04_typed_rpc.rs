//! Defines a typed integer-keyed CBOR RPC `Procedure` using `nativeview::rpc::procedures!`,
//! validates and encodes payloads with `CborCodec`, and formats cache invalidation `Tag64` headers.
//!
//! Run with:
//! ```bash
//! cargo run -p nativeview --example 04_typed_rpc --features rpc
//! ```

use nativeview::rpc::{
    format_invalidate_header, procedures, CborCodec, DomainStatus, Procedure, RpcCodec, Tag64,
};

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct EchoInput {
    #[n(0)]
    message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct EchoOutput {
    #[n(0)]
    reply: String,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum EchoError {
    #[n(0)]
    Empty,
}
impl DomainStatus for EchoError {}

procedures! {
    query Echo = "examples.v1.Health/Echo" (EchoInput) -> EchoOutput, EchoError;
}

fn main() {
    let codec = CborCodec::default();
    let req = EchoInput {
        message: "Hello CBOR RPC".to_owned(),
    };
    let mut wire_bytes = Vec::new();
    if let Err(err) = codec.encode_into(&req, &mut wire_bytes) {
        eprintln!("encode failed: {err:?}");
        std::process::exit(1);
    }
    let decoded: EchoInput = match codec.decode_bounded(&wire_bytes) {
        Ok(val) => val,
        Err(err) => {
            eprintln!("decode failed: {err:?}");
            std::process::exit(1);
        }
    };

    let tag = Tag64::keyed("health", 1u64);
    let header = format_invalidate_header(&[tag]);

    println!(
        "Procedure {} (id={:#018x}) encoded {} bytes -> {:?} | Nv-Invalidate: {}",
        Echo::NAME,
        Echo::ID.raw(),
        wire_bytes.len(),
        decoded.message,
        header.as_deref().unwrap_or("<none>")
    );
}
