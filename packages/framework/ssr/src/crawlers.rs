//! Text and XML formats for crawler-facing HTTP routes (`sitemap.xml`, `robots.txt`).
use std::fmt::Write as _;

const SITEMAP_HEADER: &str =
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n";
const SITEMAP_FOOTER: &str = "</urlset>\n";
const MAX_SITEMAP_URLS: usize = 50_000;
const MAX_SITEMAP_BYTES: usize = 50 * 1024 * 1024;
const MAX_SITEMAP_LOC_LEN: usize = 2048;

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

fn validate_path_directive(path: &str) -> Result<(), &'static str> {
    if !path.starts_with('/')
        || path.contains('#')
        || path.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err("invalid exclusion path");
    }
    Ok(())
}

fn validate_user_agent(agent: &str) -> Result<(), &'static str> {
    if agent.is_empty()
        || agent.contains('#')
        || agent.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err("invalid user-agent token");
    }
    Ok(())
}

/// Standard Sitemaps 0.9 `<changefreq>` hint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeFreq {
    /// Document changes on every access.
    Always,
    /// Document changes hourly.
    Hourly,
    /// Document changes daily.
    Daily,
    /// Document changes weekly.
    Weekly,
    /// Document changes monthly.
    Monthly,
    /// Document changes yearly.
    Yearly,
    /// Archived document that never changes.
    Never,
}

impl ChangeFreq {
    /// Returns the lowercase Sitemaps 0.9 XML element text for this frequency.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::Hourly => "hourly",
            Self::Daily => "daily",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
            Self::Yearly => "yearly",
            Self::Never => "never",
        }
    }
}

/// Structured `<url>` entry for [`render_sitemap_xml`].
#[derive(Debug, Clone, PartialEq)]
pub struct SitemapEntry {
    /// Absolute, percent-encoded `http://` or `https://` URL.
    pub loc: String,
    /// Optional W3C Datetime `<lastmod>` string (e.g. `"2026-12-28"`).
    pub lastmod: Option<String>,
    /// Optional `<changefreq>` hint.
    pub changefreq: Option<ChangeFreq>,
    /// Optional `<priority>` value in `0.0..=1.0`.
    pub priority: Option<f32>,
}

impl SitemapEntry {
    /// Creates a [`SitemapEntry`] for an absolute HTTP(S) URL.
    pub fn new(loc: impl Into<String>) -> Self {
        Self {
            loc: loc.into(),
            lastmod: None,
            changefreq: None,
            priority: None,
        }
    }

    /// Sets the `<lastmod>` timestamp (e.g. `"2026-12-28"` or RFC 3339).
    pub fn with_lastmod(mut self, lastmod: impl Into<String>) -> Self {
        self.lastmod = Some(lastmod.into());
        self
    }

    /// Sets the `<changefreq>` hint.
    pub const fn with_changefreq(mut self, freq: ChangeFreq) -> Self {
        self.changefreq = Some(freq);
        self
    }

    /// Sets the `<priority>` hint (must be finite and in `0.0..=1.0`; `-0.0` normalizes to `0.0`).
    pub const fn with_priority(mut self, priority: f32) -> Self {
        self.priority = Some(if priority == 0.0 { 0.0 } else { priority });
        self
    }
}

/// One `User-agent` rule block for [`render_robots_txt`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RobotsRule<'a> {
    /// Crawler token (e.g. `"*"` or `"Googlebot"`).
    pub user_agent: &'a str,
    /// Allowed path prefixes (`Allow: /...`).
    pub allow: &'a [&'a str],
    /// Disallowed path prefixes (`Disallow: /...`).
    pub disallow: &'a [&'a str],
    /// Optional `Crawl-delay` in seconds.
    pub crawl_delay: Option<u32>,
}

impl<'a> RobotsRule<'a> {
    /// Creates a wildcard (`User-agent: *`) rule with the given `disallow` paths.
    #[inline]
    pub const fn wildcard(disallow: &'a [&'a str]) -> Self {
        Self {
            user_agent: "*",
            allow: &[],
            disallow,
            crawl_delay: None,
        }
    }

    /// Creates a rule targeting a specific `user_agent` token.
    #[inline]
    pub const fn for_agent(
        user_agent: &'a str,
        allow: &'a [&'a str],
        disallow: &'a [&'a str],
    ) -> Self {
        Self {
            user_agent,
            allow,
            disallow,
            crawl_delay: None,
        }
    }
}

fn push_sitemap_url(
    xml: &mut String,
    first: &mut Option<http::Uri>,
    index: usize,
    loc: &str,
    lastmod: Option<&str>,
    changefreq: Option<ChangeFreq>,
    priority: Option<f32>,
) -> Result<(), &'static str> {
    if loc.len() >= MAX_SITEMAP_LOC_LEN || index >= MAX_SITEMAP_URLS {
        return Err("sitemap limit exceeded");
    }
    let parsed = url(loc)?;
    let base = first.get_or_insert_with(|| parsed.clone());
    if base.scheme() != parsed.scheme() || base.authority() != parsed.authority() {
        return Err("mixed sitemap origins");
    }
    if let Some(lm) = lastmod
        && (lm.is_empty() || lm.chars().any(|c| c.is_control() || c.is_whitespace()))
    {
        return Err("invalid sitemap lastmod");
    }
    if let Some(p) = priority
        && (!p.is_finite() || !(0.0..=1.0).contains(&p))
    {
        return Err("invalid sitemap priority");
    }
    xml.push_str("  <url><loc>");
    nativeview_backend_web::push_attr_escaped(loc, xml);
    xml.push_str("</loc>");
    if let Some(lm) = lastmod {
        xml.push_str("<lastmod>");
        nativeview_backend_web::push_attr_escaped(lm, xml);
        xml.push_str("</lastmod>");
    }
    if let Some(freq) = changefreq {
        xml.push_str("<changefreq>");
        xml.push_str(freq.as_str());
        xml.push_str("</changefreq>");
    }
    if let Some(p) = priority {
        let p = if p == 0.0 { 0.0 } else { p };
        let _ = write!(xml, "<priority>{p:.1}</priority>");
    }
    xml.push_str("</url>\n");
    if xml.len() + SITEMAP_FOOTER.len() > MAX_SITEMAP_BYTES {
        return Err("sitemap too large");
    }
    Ok(())
}

/// Build a single-origin `sitemap.xml` from structured [`SitemapEntry`] records with strict XML
/// escaping and Sitemaps 0.9 validation.
pub fn render_sitemap_xml<'a>(
    entries: impl IntoIterator<Item = &'a SitemapEntry>,
) -> Result<String, &'static str> {
    let mut xml = String::from(SITEMAP_HEADER);
    let mut first = None;
    for (index, entry) in entries.into_iter().enumerate() {
        push_sitemap_url(
            &mut xml,
            &mut first,
            index,
            &entry.loc,
            entry.lastmod.as_deref(),
            entry.changefreq,
            entry.priority,
        )?;
    }
    xml.push_str(SITEMAP_FOOTER);
    Ok(xml)
}

/// Build a single-origin `sitemap.xml`. Supply absolute, percent-encoded URLs.
pub fn sitemap_xml<T: AsRef<str>>(
    locations: impl IntoIterator<Item = T>,
) -> Result<String, &'static str> {
    let mut xml = String::from(SITEMAP_HEADER);
    let mut first = None;
    for (index, location) in locations.into_iter().enumerate() {
        push_sitemap_url(&mut xml, &mut first, index, location.as_ref(), None, None, None)?;
    }
    xml.push_str(SITEMAP_FOOTER);
    Ok(xml)
}

/// Build `robots.txt` from structured [`RobotsRule`] blocks and optional absolute sitemap URLs,
/// rejecting directive/newline injection in every field.
pub fn render_robots_txt(rules: &[RobotsRule<'_>], sitemaps: &[&str]) -> Result<String, &'static str> {
    let mut text = String::new();
    for (idx, rule) in rules.iter().enumerate() {
        validate_user_agent(rule.user_agent)?;
        if idx > 0 {
            text.push('\n');
        }
        let _ = writeln!(text, "User-agent: {}", rule.user_agent);
        for path in rule.allow {
            validate_path_directive(path)?;
            let _ = writeln!(text, "Allow: {path}");
        }
        for path in rule.disallow {
            validate_path_directive(path)?;
            let _ = writeln!(text, "Disallow: {path}");
        }
        if let Some(delay) = rule.crawl_delay {
            let _ = writeln!(text, "Crawl-delay: {delay}");
        }
    }
    for loc in sitemaps {
        url(loc)?;
        let _ = writeln!(text, "Sitemap: {loc}");
    }
    Ok(text)
}

/// Build `robots.txt` for a wildcard user agent with optional sitemap discovery.
pub fn robots_txt(disallow: &[&str], sitemap: Option<&str>) -> Result<String, &'static str> {
    let rules = [RobotsRule::wildcard(disallow)];
    match sitemap {
        Some(loc) => render_robots_txt(&rules, &[loc]),
        None => render_robots_txt(&rules, &[]),
    }
}
