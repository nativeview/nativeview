#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "biometrics")]
pub mod ffi {
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum Authenticator {
        FaceId = 0,
        TouchId = 1,
        Fingerprint = 2,
        Iris = 3,
        Passkey = 4,
        DeviceCredential = 5,
        Face = 6,
    }

    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum Availability {
        Unavailable = 0,
        Available = 1,
        NotEnrolled = 2,
        LockedOut = 3,
        Restricted = 4,
        /// Available hardware or provider, enrollment not disclosed.
        UnknownEnrollment = 5,
    }

    /// WebAuthn authenticator selection preference.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum Verification {
        Required = 0,
        Preferred = 1,
        Discouraged = 2,
    }

    #[nv_hybrid_struct]
    pub struct PasskeyRegistration {
        /// Server-issued PublicKeyCredentialCreationOptionsJSON.
        pub options_json: String,
        /// Domain of the relying party, without scheme or port.
        pub rp_id: String,
        pub resident_key: Verification,
        pub user_verification: Verification,
    }

    #[nv_hybrid_struct]
    pub struct PasskeyAssertion {
        /// Server-issued PublicKeyCredentialRequestOptionsJSON.
        pub options_json: String,
        pub rp_id: String,
        pub user_verification: Verification,
        pub conditional: bool,
    }

    #[nv_hybrid_module(name = "Biometrics", binding = "direct", impl = "host")]
    pub trait BiometricsSpec {
        async fn probe(&self, authenticator: Authenticator) -> Result<Availability, NvModStatus>;
        /// Authenticate locally. Only a verified OS result returns true.
        async fn authenticate(
            &self,
            reason: String,
            allow_device_credential: bool,
        ) -> Result<bool, NvModStatus>;
        /// Return the credential JSON for the relying party to verify.
        async fn create_passkey(&self, options: PasskeyRegistration)
        -> Result<String, NvModStatus>;
        /// Return the signed assertion JSON for the relying party to verify.
        async fn authenticate_passkey(
            &self,
            options: PasskeyAssertion,
        ) -> Result<String, NvModStatus>;
        async fn is_conditional_mediation_available(&self) -> Result<bool, NvModStatus>;
        /// Abort the active ceremony, if any.
        fn abort(&self) -> Result<(), NvModStatus>;
    }
}
pub use ffi::*;
