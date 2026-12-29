//! Typed Web `<iframe>` embed policy (`allow`, `sandbox`, `referrerpolicy`) and safe
//! content-height measurement primitives for `nativeview-webview`.

use core::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign};

use nativeview_store::{word_newtype, WordEnum};

mod height;

pub use self::height::{
    format_content_height_message, parse_content_height_message, sanitize_content_height_px,
    IframeContentHeightPx, WEBVIEW_CONTENT_HEIGHT_MSG_TYPE,
};

word_newtype! {
    /// Opt-in W3C Permissions-Policy `allow` feature mask for embedded Web `<iframe>` elements.
    ///
    /// Defaults to [`Self::NONE`] (no `allow` attribute emitted). Unknown bits are masked out
    /// during serialization so untrusted or out-of-range bits can never inject arbitrary tokens.
    pub struct IframeAllowFlags(pub u32);
}

impl IframeAllowFlags {
    /// No opt-in permissions enabled (`allow` attribute omitted).
    pub const NONE: Self = Self(0);
    /// Grants `autoplay` permission to the embedded iframe.
    pub const AUTOPLAY: Self = Self(1 << 0);
    /// Grants `fullscreen` permission to the embedded iframe.
    pub const FULLSCREEN: Self = Self(1 << 1);
    /// Grants `encrypted-media` permission to the embedded iframe.
    pub const ENCRYPTED_MEDIA: Self = Self(1 << 2);
    /// Grants `picture-in-picture` permission to the embedded iframe.
    pub const PICTURE_IN_PICTURE: Self = Self(1 << 3);
    /// Grants `clipboard-write` permission to the embedded iframe.
    pub const CLIPBOARD_WRITE: Self = Self(1 << 4);
    /// Bitmask of every known safe opt-in `allow` permission.
    pub const KNOWN_MASK: u32 = Self::AUTOPLAY.0
        | Self::FULLSCREEN.0
        | Self::ENCRYPTED_MEDIA.0
        | Self::PICTURE_IN_PICTURE.0
        | Self::CLIPBOARD_WRITE.0;

    /// Masks out any unknown/reserved bits.
    #[must_use]
    #[inline]
    pub const fn canonical(self) -> Self {
        Self(self.0 & Self::KNOWN_MASK)
    }

    /// Returns the raw canonical `u32` bitmask.
    #[must_use]
    #[inline]
    pub const fn bits(self) -> u32 {
        self.0 & Self::KNOWN_MASK
    }

    /// Returns `true` when no known permissions are enabled.
    #[must_use]
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.bits() == 0
    }

    /// Returns `true` when every bit in `other` is enabled in `self`.
    #[must_use]
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        let rhs = other.bits();
        (self.bits() & rhs) == rhs
    }

    /// Combines two permission masks.
    #[must_use]
    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self((self.0 | other.0) & Self::KNOWN_MASK)
    }

    /// Removes `other` bits from `self`.
    #[must_use]
    #[inline]
    pub const fn without(self, other: Self) -> Self {
        Self((self.0 & !other.0) & Self::KNOWN_MASK)
    }

    /// Encodes the canonical mask into its `NvTable` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self.bits()
    }

    /// Appends the canonical semicolon-separated Permissions-Policy `allow` attribute value into
    /// `out` without emitting any unrecognized or attacker-controlled text.
    pub fn format_allow_attr(self, out: &mut String) {
        const TOKENS: [(u32, &str); 5] = [
            (IframeAllowFlags::AUTOPLAY.0, "autoplay"),
            (IframeAllowFlags::FULLSCREEN.0, "fullscreen"),
            (IframeAllowFlags::ENCRYPTED_MEDIA.0, "encrypted-media"),
            (IframeAllowFlags::PICTURE_IN_PICTURE.0, "picture-in-picture"),
            (IframeAllowFlags::CLIPBOARD_WRITE.0, "clipboard-write"),
        ];
        let bits = self.bits();
        let mut first = true;
        for (bit, name) in TOKENS {
            if (bits & bit) != 0 {
                if !first {
                    out.push_str("; ");
                }
                out.push_str(name);
                first = false;
            }
        }
    }

    /// Serializes enabled permissions into a canonical `allow` attribute string.
    #[must_use]
    pub fn to_allow_attr(self) -> String {
        let mut out = String::new();
        self.format_allow_attr(&mut out);
        out
    }

    /// Strictly parses a semicolon-separated `allow` attribute string against the known allowlist.
    ///
    /// Rejects empty tokens (other than an all-empty string, which maps to [`Self::NONE`]),
    /// unknown permissions, origin-policy overrides, control characters, quotes, and HTML/script
    /// injection payloads.
    #[must_use]
    pub fn parse_allow_attr(raw: &str) -> Option<Self> {
        if raw.bytes().any(|b| b < 0x20 || b == 0x7F) {
            return None;
        }
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Some(Self::NONE);
        }
        let mut mask = 0u32;
        for part in trimmed.split(';') {
            let token = part.trim();
            if token.is_empty() {
                return None;
            }
            let bit = match token {
                "autoplay" => Self::AUTOPLAY.0,
                "fullscreen" => Self::FULLSCREEN.0,
                "encrypted-media" => Self::ENCRYPTED_MEDIA.0,
                "picture-in-picture" => Self::PICTURE_IN_PICTURE.0,
                "clipboard-write" => Self::CLIPBOARD_WRITE.0,
                _ => return None,
            };
            mask |= bit;
        }
        Some(Self(mask))
    }
}

impl BitOr for IframeAllowFlags {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl BitOrAssign for IframeAllowFlags {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        *self = self.union(rhs);
    }
}

impl BitAnd for IframeAllowFlags {
    type Output = Self;
    #[inline]
    fn bitand(self, rhs: Self) -> Self::Output {
        Self((self.0 & rhs.0) & Self::KNOWN_MASK)
    }
}

impl BitAndAssign for IframeAllowFlags {
    #[inline]
    fn bitand_assign(&mut self, rhs: Self) {
        *self = *self & rhs;
    }
}

word_newtype! {
    /// Configurable HTML5 `<iframe sandbox="...">` token mask for embedded Web `<iframe>` elements.
    ///
    /// Defaults to [`Self::DEFAULT`] (`allow-scripts allow-forms`), intentionally omitting
    /// `allow-same-origin`. Combining [`Self::ALLOW_SCRIPTS`] with [`Self::ALLOW_SAME_ORIGIN`]
    /// allows a same-origin iframe to escape its sandbox; ephemeral sessions in `host.js` always
    /// strip `allow-same-origin` unconditionally.
    pub struct IframeSandboxFlags(pub u32);
}

impl IframeSandboxFlags {
    /// Maximum sandbox lockdown (`sandbox=""` — no relaxations granted).
    pub const STRICT: Self = Self(0);
    /// Allows JavaScript execution (`allow-scripts`).
    pub const ALLOW_SCRIPTS: Self = Self(1 << 0);
    /// Allows HTML form submission (`allow-forms`).
    pub const ALLOW_FORMS: Self = Self(1 << 1);
    /// Allows opening popups (`allow-popups`).
    pub const ALLOW_POPUPS: Self = Self(1 << 2);
    /// Allows popups opened by the iframe to avoid inheriting its sandbox
    /// (`allow-popups-to-escape-sandbox`).
    pub const ALLOW_POPUPS_TO_ESCAPE_SANDBOX: Self = Self(1 << 3);
    /// Allows starting presentation sessions (`allow-presentation`).
    pub const ALLOW_PRESENTATION: Self = Self(1 << 4);
    /// Allows modal dialogs such as `alert()`/`confirm()` (`allow-modals`).
    pub const ALLOW_MODALS: Self = Self(1 << 5);
    /// Allows user-initiated file downloads (`allow-downloads`).
    pub const ALLOW_DOWNLOADS: Self = Self(1 << 6);
    /// Allows top-level navigation strictly on user activation
    /// (`allow-top-navigation-by-user-activation`).
    pub const ALLOW_TOP_NAVIGATION_BY_USER_ACTIVATION: Self = Self(1 << 7);
    /// Opt-in `allow-same-origin` token. Never included in [`Self::DEFAULT`] and always stripped
    /// for `ephemeral` sessions.
    pub const ALLOW_SAME_ORIGIN: Self = Self(1 << 8);
    /// Safe default sandbox (`allow-scripts allow-forms`), omitting `allow-same-origin`.
    pub const DEFAULT: Self = Self(Self::ALLOW_SCRIPTS.0 | Self::ALLOW_FORMS.0);
    /// Bitmask of every supported sandbox token.
    pub const KNOWN_MASK: u32 = Self::ALLOW_SCRIPTS.0
        | Self::ALLOW_FORMS.0
        | Self::ALLOW_POPUPS.0
        | Self::ALLOW_POPUPS_TO_ESCAPE_SANDBOX.0
        | Self::ALLOW_PRESENTATION.0
        | Self::ALLOW_MODALS.0
        | Self::ALLOW_DOWNLOADS.0
        | Self::ALLOW_TOP_NAVIGATION_BY_USER_ACTIVATION.0
        | Self::ALLOW_SAME_ORIGIN.0;

    /// Masks out any unknown/reserved bits.
    #[must_use]
    #[inline]
    pub const fn canonical(self) -> Self {
        Self(self.0 & Self::KNOWN_MASK)
    }

    /// Returns the raw canonical `u32` bitmask.
    #[must_use]
    #[inline]
    pub const fn bits(self) -> u32 {
        self.0 & Self::KNOWN_MASK
    }

    /// Returns `true` when every sandbox relaxation is disabled (`sandbox=""`).
    #[must_use]
    #[inline]
    pub const fn is_strict(self) -> bool {
        self.bits() == 0
    }

    /// Returns `true` when every bit in `other` is enabled in `self`.
    #[must_use]
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        let rhs = other.bits();
        (self.bits() & rhs) == rhs
    }

    /// Combines two sandbox flag masks.
    #[must_use]
    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self((self.0 | other.0) & Self::KNOWN_MASK)
    }

    /// Removes `other` bits from `self`.
    #[must_use]
    #[inline]
    pub const fn without(self, other: Self) -> Self {
        Self((self.0 & !other.0) & Self::KNOWN_MASK)
    }

    /// Returns a copy with `allow-scripts` stripped.
    #[must_use]
    #[inline]
    pub const fn without_scripts(self) -> Self {
        self.without(Self::ALLOW_SCRIPTS)
    }

    /// Returns a copy with `allow-same-origin` stripped.
    #[must_use]
    #[inline]
    pub const fn without_same_origin(self) -> Self {
        self.without(Self::ALLOW_SAME_ORIGIN)
    }

    /// Returns `true` when both `allow-scripts` and `allow-same-origin` are set, which allows a
    /// same-origin document to remove its own `sandbox` attribute.
    #[must_use]
    #[inline]
    pub const fn has_sandbox_escape_risk(self) -> bool {
        self.contains(Self::ALLOW_SCRIPTS) && self.contains(Self::ALLOW_SAME_ORIGIN)
    }

    /// Encodes the canonical mask into its `NvTable` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self.bits()
    }

    /// Appends the canonical space-separated `sandbox` attribute value into `out`.
    pub fn format_sandbox_attr(self, out: &mut String) {
        const TOKENS: [(u32, &str); 9] = [
            (IframeSandboxFlags::ALLOW_SCRIPTS.0, "allow-scripts"),
            (IframeSandboxFlags::ALLOW_FORMS.0, "allow-forms"),
            (IframeSandboxFlags::ALLOW_POPUPS.0, "allow-popups"),
            (
                IframeSandboxFlags::ALLOW_POPUPS_TO_ESCAPE_SANDBOX.0,
                "allow-popups-to-escape-sandbox",
            ),
            (IframeSandboxFlags::ALLOW_PRESENTATION.0, "allow-presentation"),
            (IframeSandboxFlags::ALLOW_MODALS.0, "allow-modals"),
            (IframeSandboxFlags::ALLOW_DOWNLOADS.0, "allow-downloads"),
            (
                IframeSandboxFlags::ALLOW_TOP_NAVIGATION_BY_USER_ACTIVATION.0,
                "allow-top-navigation-by-user-activation",
            ),
            (IframeSandboxFlags::ALLOW_SAME_ORIGIN.0, "allow-same-origin"),
        ];
        let bits = self.bits();
        let mut first = true;
        for (bit, name) in TOKENS {
            if (bits & bit) != 0 {
                if !first {
                    out.push(' ');
                }
                out.push_str(name);
                first = false;
            }
        }
    }

    /// Serializes enabled sandbox tokens into a canonical `sandbox` attribute string.
    #[must_use]
    pub fn to_sandbox_attr(self) -> String {
        let mut out = String::new();
        self.format_sandbox_attr(&mut out);
        out
    }

    /// Strictly parses a whitespace-separated `sandbox` attribute value against the safe token
    /// allowlist.
    ///
    /// Rejects unguarded `allow-top-navigation`, unknown tokens, control bytes, quotes, and
    /// HTML/attribute-injection payloads. An empty/whitespace-only string maps to [`Self::STRICT`].
    #[must_use]
    pub fn parse_sandbox_attr(raw: &str) -> Option<Self> {
        if raw.bytes().any(|b| b < 0x20 || b == 0x7F) {
            return None;
        }
        let mut mask = 0u32;
        for token in raw.split(' ') {
            if token.is_empty() {
                continue;
            }
            let bit = match token {
                "allow-scripts" => Self::ALLOW_SCRIPTS.0,
                "allow-forms" => Self::ALLOW_FORMS.0,
                "allow-popups" => Self::ALLOW_POPUPS.0,
                "allow-popups-to-escape-sandbox" => Self::ALLOW_POPUPS_TO_ESCAPE_SANDBOX.0,
                "allow-presentation" => Self::ALLOW_PRESENTATION.0,
                "allow-modals" => Self::ALLOW_MODALS.0,
                "allow-downloads" => Self::ALLOW_DOWNLOADS.0,
                "allow-top-navigation-by-user-activation" => {
                    Self::ALLOW_TOP_NAVIGATION_BY_USER_ACTIVATION.0
                }
                "allow-same-origin" => Self::ALLOW_SAME_ORIGIN.0,
                _ => return None,
            };
            mask |= bit;
        }
        Some(Self(mask))
    }
}

impl BitOr for IframeSandboxFlags {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl BitOrAssign for IframeSandboxFlags {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        *self = self.union(rhs);
    }
}

impl BitAnd for IframeSandboxFlags {
    type Output = Self;
    #[inline]
    fn bitand(self, rhs: Self) -> Self::Output {
        Self((self.0 & rhs.0) & Self::KNOWN_MASK)
    }
}

impl BitAndAssign for IframeSandboxFlags {
    #[inline]
    fn bitand_assign(&mut self, rhs: Self) {
        *self = *self & rhs;
    }
}

/// W3C `referrerpolicy` attribute value for embedded Web `<iframe>` elements.
///
/// Defaults to [`Self::NoReferrer`] (`"no-referrer"`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, WordEnum)]
pub enum IframeReferrerPolicy {
    /// Never send the `Referer` header (`"no-referrer"`).
    #[default]
    NoReferrer = 0,
    /// Send full URL except on HTTPS -> HTTP downgrade (`"no-referrer-when-downgrade"`).
    NoReferrerWhenDowngrade = 1,
    /// Send only the origin (`"origin"`).
    Origin = 2,
    /// Send full URL for same-origin and origin-only for cross-origin (`"origin-when-cross-origin"`).
    OriginWhenCrossOrigin = 3,
    /// Send referrer only for same-origin requests (`"same-origin"`).
    SameOrigin = 4,
    /// Send origin-only when protocol security level stays the same (`"strict-origin"`).
    StrictOrigin = 5,
    /// Send full URL same-origin, origin-only cross-origin without downgrade
    /// (`"strict-origin-when-cross-origin"`).
    StrictOriginWhenCrossOrigin = 6,
    /// Always send full URL (`"unsafe-url"`).
    UnsafeUrl = 7,
}

impl IframeReferrerPolicy {
    /// Returns the exact W3C HTML `referrerpolicy` attribute value.
    #[must_use]
    #[inline]
    pub const fn as_attr(self) -> &'static str {
        match self {
            Self::NoReferrer => "no-referrer",
            Self::NoReferrerWhenDowngrade => "no-referrer-when-downgrade",
            Self::Origin => "origin",
            Self::OriginWhenCrossOrigin => "origin-when-cross-origin",
            Self::SameOrigin => "same-origin",
            Self::StrictOrigin => "strict-origin",
            Self::StrictOriginWhenCrossOrigin => "strict-origin-when-cross-origin",
            Self::UnsafeUrl => "unsafe-url",
        }
    }

    /// Strictly parses a W3C `referrerpolicy` attribute value, rejecting unknown or injected
    /// values (including leading/trailing whitespace, quotes, or control bytes).
    #[must_use]
    #[inline]
    pub fn from_attr(raw: &str) -> Option<Self> {
        match raw {
            "no-referrer" => Some(Self::NoReferrer),
            "no-referrer-when-downgrade" => Some(Self::NoReferrerWhenDowngrade),
            "origin" => Some(Self::Origin),
            "origin-when-cross-origin" => Some(Self::OriginWhenCrossOrigin),
            "same-origin" => Some(Self::SameOrigin),
            "strict-origin" => Some(Self::StrictOrigin),
            "strict-origin-when-cross-origin" => Some(Self::StrictOriginWhenCrossOrigin),
            "unsafe-url" => Some(Self::UnsafeUrl),
            _ => None,
        }
    }
}
