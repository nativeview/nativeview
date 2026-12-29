//! Canonical, site-relative URLs assembled from decoded segments or inbound links.

use crate::{DeepLinkError, QueryParams, Segment, percent_decode, percent_encode_into, split_uri};

pub use crate::deeplink::{InvalidSlugId, SlugId, slugify};

/// Join decoded segments, escaping delimiters inside them. No segments means the site root.
/// Empty segments and dot segments are rejected, even at the end of a path.
pub fn canonical_path(parts: impl IntoIterator<Item = impl AsRef<str>>) -> Option<String> {
    let mut path = String::new();
    for part in parts {
        if part.as_ref().bytes().any(|b| b.is_ascii_control()) {
            return None;
        }
        append_segment(&mut path, part.as_ref())?;
    }
    if path.is_empty() {
        path.push('/');
    }
    Some(path)
}

fn append_segment(path: &mut String, text: &str) -> Option<()> {
    if !Segment::is_valid(text) {
        return None;
    }
    path.push('/');
    percent_encode_into(text, path);
    Some(())
}

/// Normalize an encoded site-relative URI. Split before decoding so encoded slashes remain
/// data. Sort query pairs by decoded key then value, retaining repetitions and the fragment.
/// Use only for routes where the order of repeated parameters does not convey meaning.
pub fn canonical_uri(uri: &str) -> Result<String, DeepLinkError> {
    if uri.bytes().any(|b| b.is_ascii_control()) || uri.contains("%00") {
        return Err(DeepLinkError::InvalidUri(
            "control byte or NUL in canonical URI",
        ));
    }
    let parts = split_uri(uri);
    let invalid =
        DeepLinkError::InvalidUri("expected an absolute path without empty or dot segments");
    let body = crate::route::strip_normalized_bounds(parts.path).ok_or_else(|| invalid.clone())?;
    let mut path = String::with_capacity(uri.len());
    if body.is_empty() {
        path.push('/');
    } else {
        for raw in body.split('/') {
            append_segment(&mut path, &percent_decode(raw)?).ok_or_else(|| invalid.clone())?;
        }
    }
    let mut query = QueryParams::parse_parts(parts.raw_query, parts.raw_fragment)?;
    query.sort_canonical();
    query.append_into(&mut path);
    Ok(path)
}
