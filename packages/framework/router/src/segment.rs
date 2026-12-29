//! [`Segment`]: text that can stand for one part of a path.

use std::fmt;
use std::ops::Deref;
use std::str::FromStr;

/// Text of one `:param` of a path: any but the three an address cannot hold.
///
/// Without text, `/:org/:repo` would become `//repo`, which is the address of another site; and a
/// browser takes `.` and `..` for steps between folders.
///
/// ```rust
/// use nativeview_router::Segment;
///
/// assert_eq!(Segment::new("a/b #1").unwrap().as_str(), "a/b #1");
/// assert!(["", ".", ".."].into_iter().all(|text| Segment::new(text).is_none()));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Segment(String);

impl Segment {
    /// `text` as a segment; `None` for the empty text, `.`, and `..`.
    pub fn new(text: impl Into<String>) -> Option<Self> {
        let text = text.into();
        Self::is_valid(&text).then_some(Self(text))
    }

    /// Whether a decoded component can be represented as a path segment.
    pub fn is_valid(text: &str) -> bool {
        !matches!(text, "" | "." | "..")
    }

    /// The text.
    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The text cannot be a part of a path, see [`Segment`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoSegment;

impl fmt::Display for NoSegment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an address cannot hold an empty path segment, `.`, or `..`")
    }
}

impl std::error::Error for NoSegment {}

impl FromStr for Segment {
    type Err = NoSegment;

    fn from_str(text: &str) -> Result<Self, NoSegment> {
        Self::new(text).ok_or(NoSegment)
    }
}

impl fmt::Display for Segment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Deref for Segment {
    type Target = str;

    #[inline]
    fn deref(&self) -> &str {
        &self.0
    }
}

impl From<Segment> for String {
    #[inline]
    fn from(segment: Segment) -> Self {
        segment.0
    }
}
