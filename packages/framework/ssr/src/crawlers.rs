//! Text formats for crawler-facing HTTP routes.
use std::fmt::Write as _;

fn url(value: &str) -> Result<http::Uri, &'static str> {
    if value.contains(['#', '\\']) || value.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("invalid absolute URL");
    }
    let url = value.parse::<http::Uri>().map_err(|_| "invalid URL")?;
    if !matches!(url.scheme_str(), Some("https" | "http"))
        || url
            .authority()
            .is_none_or(|a| a.as_str().contains('@') || a.host().is_empty())
    {
        return Err("expected absolute HTTP(S) URL");
    }
    Ok(url)
}

/// Build a single-origin sitemap.xml. Supply absolute, percent-encoded URLs.
pub fn sitemap_xml<T: AsRef<str>>(
    locations: impl IntoIterator<Item = T>,
) -> Result<String, &'static str> {
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    let mut first = None;
    for (index, location) in locations.into_iter().enumerate() {
        let value = location.as_ref();
        if value.len() >= 2048 || index >= 50_000 {
            return Err("sitemap limit exceeded");
        }
        let parsed = url(value)?;
        let base = first.get_or_insert_with(|| parsed.clone());
        if base.scheme() != parsed.scheme() || base.authority() != parsed.authority() {
            return Err("mixed sitemap origins");
        }
        xml.push_str("  <url><loc>");
        nativeview_backend_web::push_attr_escaped(value, &mut xml);
        xml.push_str("</loc></url>\n");
        if xml.len() + "</urlset>\n".len() > 50 * 1024 * 1024 {
            return Err("sitemap too large");
        }
    }
    xml.push_str("</urlset>\n");
    Ok(xml)
}

/// Build robots.txt for a wildcard user agent with optional sitemap discovery.
pub fn robots_txt(disallow: &[&str], sitemap: Option<&str>) -> Result<String, &'static str> {
    let mut text = String::from("User-agent: *\n");
    for path in disallow {
        if !path.starts_with('/')
            || path.contains('#')
            || path.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err("invalid exclusion path");
        }
        let _ = writeln!(text, "Disallow: {path}");
    }
    if let Some(loc) = sitemap {
        url(loc)?;
        let _ = writeln!(text, "Sitemap: {loc}");
    }
    Ok(text)
}
