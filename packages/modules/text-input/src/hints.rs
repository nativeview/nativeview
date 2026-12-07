//! Typed, zero-serialization cross-platform text-input kind, virtual keyboard input-mode, and
//! autofill / password-manager / OTP SMS hints (`InputKind`, `InputMode`, and `AutofillHint`).
//!
//! Maps single platform-agnostic Rust enums directly to native platform identifiers:
//! - Web HTML5: `<input type="..." autocomplete="..." inputmode="...">`
//! - Apple UIKit/AppKit: `UITextContentType` / `NSTextContentType` & `UIKeyboardType`
//! - Android: `View.AUTOFILL_HINT_*` & `android.text.InputType`

use core::fmt;

use nativeview_store::WordEnum;

/// Semantic kind of a text input field (`<input type="...">` on web, native keyboard/masking hints).
///
/// # Examples
///
/// ```rust
/// use nativeview_text_input::InputKind;
///
/// assert_eq!(InputKind::Email.keyword(), "email");
/// assert_eq!(InputKind::parse("PASSWORD"), Some(InputKind::Password));
/// ```
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum InputKind {
    /// Standard single- or multi-line plain text input.
    #[default]
    Text = 0,
    /// Email address input.
    Email = 1,
    /// Masked password input.
    Password = 2,
    /// Telephone number input.
    Tel = 3,
    /// URL input.
    Url = 4,
    /// Numeric input.
    Number = 5,
    /// Search query input.
    Search = 6,
    /// Calendar date input.
    Date = 7,
    /// Time-of-day input.
    Time = 8,
    /// Non-visible hidden form input.
    Hidden = 9,
}

impl InputKind {
    /// Canonical WHATWG HTML `<input type="...">` keyword.
    #[inline]
    pub const fn keyword(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Email => "email",
            Self::Password => "password",
            Self::Tel => "tel",
            Self::Url => "url",
            Self::Number => "number",
            Self::Search => "search",
            Self::Date => "date",
            Self::Time => "time",
            Self::Hidden => "hidden",
        }
    }

    /// Parses a canonical HTML `<input type="...">` token (case-insensitive, trimmed).
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("text") {
            Some(Self::Text)
        } else if s.eq_ignore_ascii_case("email") {
            Some(Self::Email)
        } else if s.eq_ignore_ascii_case("password") {
            Some(Self::Password)
        } else if s.eq_ignore_ascii_case("tel") {
            Some(Self::Tel)
        } else if s.eq_ignore_ascii_case("url") {
            Some(Self::Url)
        } else if s.eq_ignore_ascii_case("number") {
            Some(Self::Number)
        } else if s.eq_ignore_ascii_case("search") {
            Some(Self::Search)
        } else if s.eq_ignore_ascii_case("date") {
            Some(Self::Date)
        } else if s.eq_ignore_ascii_case("time") {
            Some(Self::Time)
        } else if s.eq_ignore_ascii_case("hidden") {
            Some(Self::Hidden)
        } else {
            None
        }
    }
}

/// Semantic autofill, password manager, and OTP SMS hint for text inputs.
///
/// Maps directly to canonical browser HTML `autocomplete`, Apple `UITextContentType`, and
/// Android `AUTOFILL_HINT_*` identifiers with zero heap allocation or JSON serialization.
///
/// # Examples
///
/// ```rust
/// use nativeview_text_input::AutofillHint;
///
/// let otp = AutofillHint::OneTimeCode;
/// assert_eq!(otp.whatwg_token(), "one-time-code");
/// assert_eq!(otp.as_apple_content_type(), Some("oneTimeCode"));
/// assert_eq!(otp.as_android_autofill_hint(), Some("smsOTPCode"));
/// ```
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum AutofillHint {
    /// Explicitly disables platform autofill.
    Off = 0,
    /// Full person name.
    Name = 1,
    /// Given / first name.
    GivenName = 2,
    /// Family / last name.
    FamilyName = 3,
    /// Email address.
    Email = 4,
    /// Account username or handle.
    Username = 5,
    /// Existing account password.
    CurrentPassword = 6,
    /// Newly created password (signup / password reset).
    NewPassword = 7,
    /// SMS or authenticator one-time verification code.
    OneTimeCode = 8,
    /// Telephone number.
    Tel = 9,
    /// Street mailing address.
    StreetAddress = 10,
    /// Postal / ZIP code.
    PostalCode = 11,
    /// Country name or code.
    Country = 12,
    /// Payment card number.
    CcNumber = 13,
    /// Payment card expiration date.
    CcExp = 14,
    /// Payment card security code (CVV/CVC).
    CcCsc = 15,
}

impl AutofillHint {
    /// Canonical WHATWG HTML `<input autocomplete="...">` token.
    #[inline]
    pub const fn whatwg_token(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Name => "name",
            Self::GivenName => "given-name",
            Self::FamilyName => "family-name",
            Self::Email => "email",
            Self::Username => "username",
            Self::CurrentPassword => "current-password",
            Self::NewPassword => "new-password",
            Self::OneTimeCode => "one-time-code",
            Self::Tel => "tel",
            Self::StreetAddress => "street-address",
            Self::PostalCode => "postal-code",
            Self::Country => "country",
            Self::CcNumber => "cc-number",
            Self::CcExp => "cc-exp",
            Self::CcCsc => "cc-csc",
        }
    }

    /// Parses a canonical HTML `autocomplete` token (case-insensitive, trimmed) back into
    /// [`AutofillHint`].
    pub fn from_whatwg_token(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("off") {
            Some(Self::Off)
        } else if s.eq_ignore_ascii_case("name") {
            Some(Self::Name)
        } else if s.eq_ignore_ascii_case("given-name") {
            Some(Self::GivenName)
        } else if s.eq_ignore_ascii_case("family-name") {
            Some(Self::FamilyName)
        } else if s.eq_ignore_ascii_case("email") {
            Some(Self::Email)
        } else if s.eq_ignore_ascii_case("username") {
            Some(Self::Username)
        } else if s.eq_ignore_ascii_case("current-password") {
            Some(Self::CurrentPassword)
        } else if s.eq_ignore_ascii_case("new-password") {
            Some(Self::NewPassword)
        } else if s.eq_ignore_ascii_case("one-time-code") {
            Some(Self::OneTimeCode)
        } else if s.eq_ignore_ascii_case("tel") {
            Some(Self::Tel)
        } else if s.eq_ignore_ascii_case("street-address") {
            Some(Self::StreetAddress)
        } else if s.eq_ignore_ascii_case("postal-code") {
            Some(Self::PostalCode)
        } else if s.eq_ignore_ascii_case("country") {
            Some(Self::Country)
        } else if s.eq_ignore_ascii_case("cc-number") {
            Some(Self::CcNumber)
        } else if s.eq_ignore_ascii_case("cc-exp") {
            Some(Self::CcExp)
        } else if s.eq_ignore_ascii_case("cc-csc") {
            Some(Self::CcCsc)
        } else {
            None
        }
    }

    /// Canonical Apple `UITextContentType` raw identifier (`None` for [`AutofillHint::Off`], where
    /// UIKit disables autofill by clearing `textContentType`).
    #[inline]
    pub const fn as_apple_content_type(self) -> Option<&'static str> {
        match self {
            Self::Off => None,
            Self::Name => Some("name"),
            Self::GivenName => Some("givenName"),
            Self::FamilyName => Some("familyName"),
            Self::Email => Some("emailAddress"),
            Self::Username => Some("username"),
            Self::CurrentPassword => Some("password"),
            Self::NewPassword => Some("newPassword"),
            Self::OneTimeCode => Some("oneTimeCode"),
            Self::Tel => Some("telephoneNumber"),
            Self::StreetAddress => Some("fullStreetAddress"),
            Self::PostalCode => Some("postalCode"),
            Self::Country => Some("countryName"),
            Self::CcNumber => Some("creditCardNumber"),
            Self::CcExp => Some("creditCardExpiration"),
            Self::CcCsc => Some("creditCardSecurityCode"),
        }
    }

    /// Canonical Android `View.AUTOFILL_HINT_*` / `androidx.autofill.HintConstants` string
    /// (`None` for [`AutofillHint::Off`], where Android sets `IMPORTANT_FOR_AUTOFILL_NO`).
    #[inline]
    pub const fn as_android_autofill_hint(self) -> Option<&'static str> {
        match self {
            Self::Off => None,
            Self::Name => Some("personName"),
            Self::GivenName => Some("personGivenName"),
            Self::FamilyName => Some("personFamilyName"),
            Self::Email => Some("emailAddress"),
            Self::Username => Some("username"),
            Self::CurrentPassword => Some("password"),
            Self::NewPassword => Some("newPassword"),
            Self::OneTimeCode => Some("smsOTPCode"),
            Self::Tel => Some("phoneNumber"),
            Self::StreetAddress => Some("streetAddress"),
            Self::PostalCode => Some("postalCode"),
            Self::Country => Some("addressCountry"),
            Self::CcNumber => Some("creditCardNumber"),
            Self::CcExp => Some("creditCardExpirationDate"),
            Self::CcCsc => Some("creditCardSecurityCode"),
        }
    }
}

impl fmt::Display for AutofillHint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.whatwg_token())
    }
}

/// Virtual keyboard layout hint for text inputs (WHATWG HTML `inputmode` + native OS keyboards).
///
/// # Examples
///
/// ```rust
/// use nativeview_text_input::InputMode;
///
/// assert_eq!(InputMode::Decimal.whatwg_token(), "decimal");
/// assert_eq!(InputMode::Decimal.as_apple_keyboard_type(), "decimalPad");
/// ```
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum InputMode {
    /// Standard locale-appropriate text keyboard.
    #[default]
    Text = 0,
    /// Keyboard optimized for email entry (`@`, `.`).
    Email = 1,
    /// Telephone keypad (`0-9`, `*`, `#`).
    Tel = 2,
    /// Keyboard optimized for URL entry (`/`, `.com`).
    Url = 3,
    /// Whole-number numeric keypad.
    Numeric = 4,
    /// Fractional numeric keypad with locale decimal separator.
    Decimal = 5,
    /// Text keyboard with a search submit action key.
    Search = 6,
}

impl InputMode {
    /// Canonical WHATWG HTML `<input inputmode="...">` token.
    #[inline]
    pub const fn whatwg_token(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Email => "email",
            Self::Tel => "tel",
            Self::Url => "url",
            Self::Numeric => "numeric",
            Self::Decimal => "decimal",
            Self::Search => "search",
        }
    }

    /// Parses a canonical HTML `inputmode` token (case-insensitive, trimmed) into [`InputMode`].
    pub fn from_whatwg_token(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("text") {
            Some(Self::Text)
        } else if s.eq_ignore_ascii_case("email") {
            Some(Self::Email)
        } else if s.eq_ignore_ascii_case("tel") {
            Some(Self::Tel)
        } else if s.eq_ignore_ascii_case("url") {
            Some(Self::Url)
        } else if s.eq_ignore_ascii_case("numeric") {
            Some(Self::Numeric)
        } else if s.eq_ignore_ascii_case("decimal") {
            Some(Self::Decimal)
        } else if s.eq_ignore_ascii_case("search") {
            Some(Self::Search)
        } else {
            None
        }
    }

    /// Canonical Apple `UIKeyboardType` identifier for iOS/iPadOS virtual keyboards.
    #[inline]
    pub const fn as_apple_keyboard_type(self) -> &'static str {
        match self {
            Self::Text => "default",
            Self::Email => "emailAddress",
            Self::Tel => "phonePad",
            Self::Url => "URL",
            Self::Numeric => "numberPad",
            Self::Decimal => "decimalPad",
            Self::Search => "webSearch",
        }
    }

    /// Canonical Android `android.text.InputType` symbolic flag combination.
    #[inline]
    pub const fn as_android_input_type(self) -> &'static str {
        match self {
            Self::Text => "TYPE_CLASS_TEXT",
            Self::Email => "TYPE_CLASS_TEXT|TYPE_TEXT_VARIATION_EMAIL_ADDRESS",
            Self::Tel => "TYPE_CLASS_PHONE",
            Self::Url => "TYPE_CLASS_TEXT|TYPE_TEXT_VARIATION_URI",
            Self::Numeric => "TYPE_CLASS_NUMBER",
            Self::Decimal => "TYPE_CLASS_NUMBER|TYPE_NUMBER_FLAG_DECIMAL",
            Self::Search => "TYPE_CLASS_TEXT|IME_ACTION_SEARCH",
        }
    }
}

impl fmt::Display for InputMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.whatwg_token())
    }
}
