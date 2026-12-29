//! Stable, readable route parameters. The numeric suffix identifies the record.

use std::{borrow::Cow, fmt, str::FromStr};

/// Lowercase words separated by a single dash. Keeps Unicode letters and numbers.
/// Punctuation-only titles produce an empty slug. Already-normalized text is borrowed.
pub fn slugify(title: &str) -> Cow<'_, str> {
    let mut separator = true;
    if title.chars().all(|c| {
        let valid = if c == '-' {
            !separator
        } else {
            c.is_alphanumeric() && c.to_lowercase().eq(std::iter::once(c))
        };
        separator = c == '-';
        valid
    }) && !title.ends_with('-')
    {
        return Cow::Borrowed(title);
    }
    let mut slug = String::with_capacity(title.len());
    let mut gap = false;
    for c in title.chars() {
        if c.is_alphanumeric() {
            if gap {
                slug.push('-');
            }
            slug.extend(c.to_lowercase().filter(|c| c.is_alphanumeric()));
            gap = false;
        } else {
            gap = !slug.is_empty();
        }
    }
    Cow::Owned(slug)
}

/// One decoded `:param` for [`crate::define_routes!`]. Look up the record with
/// [`Self::id`], then use [`Self::redirect`] with its current title to repair old links.
/// A title with no words uses the decimal ID alone.
#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct SlugId {
    slug: String,
    id: u64,
    padded: bool,
}

impl SlugId {
    /// Build the canonical segment for this record.
    pub fn new(title: &str, id: u64) -> Self {
        Self {
            slug: slugify(title).into_owned(),
            id,
            padded: false,
        }
    }

    /// The stable record identifier.
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// The slug as received, without the numeric suffix.
    pub fn slug(&self) -> &str {
        &self.slug
    }

    /// Return the replacement parameter only when the spelling is stale.
    pub fn redirect(&self, current_title: &str) -> Option<Self> {
        let slug = slugify(current_title);
        (self.padded || self.slug != slug).then(|| Self {
            slug: slug.into_owned(),
            id: self.id,
            padded: false,
        })
    }
}

/// A missing or malformed decimal ID or an invalid slug.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidSlugId;

impl fmt::Display for InvalidSlugId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected a decimal ID optionally preceded by a slug and a dash")
    }
}

impl std::error::Error for InvalidSlugId {}

impl FromStr for SlugId {
    type Err = InvalidSlugId;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (slug, digits) = match text.rsplit_once('-') {
            Some((slug, _))
                if slug.is_empty()
                    || slug.contains(['/', '\\', '?', '#'])
                    || slug.contains(char::is_control) =>
            {
                return Err(InvalidSlugId);
            }
            Some(parts) => parts,
            None => ("", text),
        };
        if !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(InvalidSlugId);
        }
        Ok(Self {
            slug: slug.to_owned(),
            id: digits.parse().map_err(|_| InvalidSlugId)?,
            padded: digits.len() > 1 && digits.starts_with('0'),
        })
    }
}

impl fmt::Display for SlugId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.slug.is_empty() {
            write!(f, "{}-", self.slug)?;
        }
        self.id.fmt(f)
    }
}
