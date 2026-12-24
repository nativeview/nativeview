//! C ABI between the client and an operating system transport, rendered by `cargo xtask codegen abi`
//! into `cxx/include/nv/http/nv_transport_abi.generated.h`.
//!
//! The transport carries one request to one origin. Everything that spans requests (redirects,
//! cookies, caching, time limits, transfers) stays in this crate.

use nativeview_abi::schema::{
    AbiFileDescriptor, AbiRecordDescriptor, NvEnumSchema, NvStructSchema,
};
use nativeview_abi::{NvAbi, NvStrSlice};

/// Where a request connects to.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NvAbi)]
#[nativeview_abi(c_prefix = "NV_HTTP_ROUTE_")]
pub enum NvHttpRoute {
    /// To the origin.
    Direct = 0,
    /// Wherever the system's proxy settings say, including PAC scripts.
    Automatic = 1,
    /// To the proxy named in the request.
    Proxy = 2,
}

/// Result of waiting for an exchange.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NvAbi)]
#[nativeview_abi(c_prefix = "NV_HTTP_WAIT_")]
pub enum NvHttpWait {
    /// The operation completed.
    Done = 0,
    /// The operation is still running.
    Pending = 1,
    /// The exchange failed; its failure says why.
    Failed = 2,
}

/// Why an exchange failed.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NvAbi)]
#[nativeview_abi(c_prefix = "NV_HTTP_FAULT_")]
pub enum NvHttpFault {
    /// The connection could not be made or broke.
    Connection = 0,
    /// The system gave up waiting.
    Timeout = 1,
    /// TLS failed or the server's certificate is not trusted.
    Untrusted = 2,
    /// No certificate on the verified path has a pinned key.
    Unpinned = 3,
    /// A loopback name resolved to an address of another machine.
    NotLoopback = 4,
    /// The server wants a client certificate and has none.
    CertificateNeeded = 5,
    /// The same request has to be sent again on this exchange.
    Resend = 6,
    /// The system refused an argument.
    Invalid = 7,
}

/// Where a client certificate comes from.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NvAbi)]
#[nativeview_abi(c_prefix = "NV_HTTP_IDENTITY_")]
pub enum NvHttpIdentityKind {
    /// Connect without a certificate.
    Absent = 0,
    /// `data` names a certificate in the user's or the machine's personal store.
    Store = 1,
    /// `data` is a PKCS#12 archive locked by `secret`.
    Pkcs12 = 2,
    /// `data` is a PKCS#8 private key; `chain` holds its certificate first.
    Key = 3,
}

/// A client certificate and its private key.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 56)]
pub struct NvHttpIdentity {
    /// Alias, archive, or key, depending on `kind`.
    #[nativeview_abi(offset = 0)]
    pub data: NvStrSlice,
    /// Passphrase of an archive.
    #[nativeview_abi(offset64 = 16)]
    pub secret: NvStrSlice,
    /// DER certificates belonging to a key.
    #[nativeview_abi(offset64 = 32)]
    pub chain: *const NvStrSlice,
    /// Number of certificates in `chain`.
    #[nativeview_abi(offset64 = 40)]
    pub chain_len: usize,
    /// Raw [`NvHttpIdentityKind`].
    #[nativeview_abi(offset64 = 48)]
    pub kind: u8,
}

/// Settings shared by all exchanges of a session.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 96)]
pub struct NvHttpTransportConfig {
    /// Client certificate offered to servers that ask for one.
    #[nativeview_abi(offset = 0)]
    pub identity: NvHttpIdentity,
    /// DER certificates trusted in addition to the system's.
    #[nativeview_abi(offset64 = 56)]
    pub authorities: *const NvStrSlice,
    /// Number of certificates in `authorities`.
    #[nativeview_abi(offset64 = 64)]
    pub authorities_len: usize,
    /// `host:port` of the session's proxy, or empty.
    #[nativeview_abi(offset64 = 72)]
    pub proxy: NvStrSlice,
    /// Lowest TLS version, as `HttpTlsVersion`.
    #[nativeview_abi(offset64 = 88)]
    pub tls_min: u8,
    /// Highest TLS version, as `HttpTlsVersion`.
    #[nativeview_abi(offset64 = 89)]
    pub tls_max: u8,
    /// Whether the system's proxy settings apply.
    #[nativeview_abi(offset64 = 90)]
    pub automatic_proxy: u8,
}

/// One request to one origin.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 112)]
pub struct NvHttpHop {
    /// Method token.
    #[nativeview_abi(offset = 0)]
    pub method: NvStrSlice,
    /// Host name or IP literal without brackets.
    #[nativeview_abi(offset64 = 16)]
    pub host: NvStrSlice,
    /// ASCII path and query, sent unchanged.
    #[nativeview_abi(offset64 = 32)]
    pub target: NvStrSlice,
    /// Header lines, each terminated by CR LF.
    #[nativeview_abi(offset64 = 48)]
    pub headers: NvStrSlice,
    /// `host:port` of the proxy for `NV_HTTP_ROUTE_PROXY`.
    #[nativeview_abi(offset64 = 64)]
    pub proxy: NvStrSlice,
    /// Accepted SHA-256 digests of public keys, 32 bytes each; none accepts any trusted server.
    #[nativeview_abi(offset64 = 80)]
    pub pins: NvStrSlice,
    /// Length of the body; ignored when `chunked` is set.
    #[nativeview_abi(offset64 = 96)]
    pub content_length: u64,
    /// Time allowed to resolve the name and to connect.
    #[nativeview_abi(offset64 = 104)]
    pub connect_timeout_ms: u32,
    /// Port of the origin.
    #[nativeview_abi(offset64 = 108)]
    pub port: u16,
    /// Bits of `NV_HTTP_HOP_*`.
    #[nativeview_abi(offset64 = 110)]
    pub flags: u8,
    /// Raw [`NvHttpRoute`].
    #[nativeview_abi(offset64 = 111)]
    pub route: u8,
}

nativeview_abi::abi_consts! {
    pub(crate) const TRANSPORT_ABI_CONSTS;

    /// Use TLS.
    pub const NV_HTTP_HOP_SECURE: u32 = 1;
    /// The body arrives with HTTP/1.1 chunk framing, so the request must use that version.
    pub const NV_HTTP_HOP_CHUNKED: u32 = 2;
    /// Refuse to connect to anything but this machine.
    pub const NV_HTTP_HOP_LOOPBACK_ONLY: u32 = 4;
    /// Do not keep the connection for later requests.
    pub const NV_HTTP_HOP_CLOSE: u32 = 8;
    /// Credentials follow. Without this bit, WinHTTP never authenticates.
    pub const NV_HTTP_HOP_AUTHENTICATE: u32 = 16;
}

/// What is known about the connection of an exchange.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size = 40)]
pub struct NvHttpConnection {
    /// Time to resolve the name.
    #[nativeview_abi(offset = 0)]
    pub dns_ms: u32,
    /// Time to connect.
    #[nativeview_abi(offset = 4)]
    pub connect_ms: u32,
    /// Time from being connected to sending the request over TLS.
    #[nativeview_abi(offset = 8)]
    pub tls_ms: u32,
    /// System error code of the failure, or `0`.
    #[nativeview_abi(offset = 12)]
    pub error: u32,
    /// Port connected to: that of the proxy when there is one.
    #[nativeview_abi(offset = 16)]
    pub port: u16,
    /// Raw [`NvHttpFault`] of the failure.
    #[nativeview_abi(offset = 18)]
    pub fault: u8,
    /// Whether the request went out on a connection that was already open.
    #[nativeview_abi(offset = 19)]
    pub reused: u8,
    /// Whether the response came through TLS with the origin.
    #[nativeview_abi(offset = 20)]
    pub secured: u8,
    /// `HttpProtocol` of the response when it is not HTTP/1.
    #[nativeview_abi(offset = 21)]
    pub protocol: u8,
    /// Bytes used in `address`: 4 for IPv4, 16 for IPv6, 0 when unknown.
    #[nativeview_abi(offset = 22)]
    pub address_len: u8,
    /// Address connected to, in network order.
    #[nativeview_abi(offset = 23)]
    pub address: [u8; 16],
}

impl NvHttpConnection {
    /// Nothing is known yet.
    pub const UNKNOWN: Self = Self {
        dns_ms: 0,
        connect_ms: 0,
        tls_ms: 0,
        error: 0,
        port: 0,
        fault: 0,
        reused: 0,
        secured: 0,
        protocol: 0,
        address_len: 0,
        address: [0; 16],
    };
}

/// Descriptor of the transport ABI.
pub const TRANSPORT_ABI_DESC: AbiFileDescriptor = AbiFileDescriptor {
    namespace: Some("NvHttpTransportAbi"),
    consts: TRANSPORT_ABI_CONSTS,
    aliases: &[],
    callbacks: &[],
    enums: &[
        <NvHttpRoute as NvEnumSchema>::SCHEMA,
        <NvHttpWait as NvEnumSchema>::SCHEMA,
        <NvHttpFault as NvEnumSchema>::SCHEMA,
        <NvHttpIdentityKind as NvEnumSchema>::SCHEMA,
    ],
    records: &[
        AbiRecordDescriptor::Struct(<NvHttpIdentity as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvHttpTransportConfig as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvHttpHop as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvHttpConnection as NvStructSchema>::SCHEMA),
    ],
    vtables: &[],
};
