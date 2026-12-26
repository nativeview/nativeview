//! Sparkle 2 `appcast.xml` feed emitter compatible with `nativeview_updater::providers::sparkle`
//! and official Sparkle 2 macOS/Windows updaters.

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_codegen::xml_escape;

/// Maximum serialized manifest/feed size enforced by `nativeview_updater::policy::MAX_MANIFEST_BYTES`.
pub const MAX_APPCAST_BYTES: usize = 256 * 1024;

/// A binary delta `<enclosure>` emitted inside `<sparkle:deltas>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SparkleDeltaItem {
    /// Source version patched from (`sparkle:deltaFrom="..."`).
    pub from_version: String,
    /// Public HTTPS download URL of the delta archive.
    pub url: String,
    /// Exact delta payload length in bytes.
    pub length: u64,
    /// Optional base64-encoded 64-byte Ed25519 signature over the delta bytes.
    pub ed_signature: Option<String>,
}

/// A single `<item>` entry inside a Sparkle 2 `appcast.xml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SparkleReleaseItem {
    /// Human-readable item `<title>` (e.g. `"Version 1.2.0"`).
    pub title: String,
    /// Build / monotonic sequence version (`<sparkle:version>`).
    pub version: String,
    /// Human-readable SemVer string (`<sparkle:shortVersionString>`).
    pub short_version: String,
    /// Optional publication timestamp in Unix seconds (formatted as RFC 2822 UTC `<pubDate>`).
    pub published_at: Option<u64>,
    /// Optional release notes text (`<description>`).
    pub release_notes: Option<String>,
    /// Optional minimum OS version (`<sparkle:minimumSystemVersion>`, e.g. `"13.0"`).
    pub minimum_system_version: Option<String>,
    /// Optional release channel (`<sparkle:channel>`, e.g. `"beta"`).
    pub channel: Option<String>,
    /// Public HTTPS download URL for the primary `<enclosure>`.
    pub url: String,
    /// Exact primary archive size in bytes (`length="..."`).
    pub length: u64,
    /// Optional base64-encoded 64-byte Ed25519 signature (`sparkle:edSignature="..."`).
    pub ed_signature: Option<String>,
    /// Optional target OS attribute (`sparkle:os="..."`, e.g. `"macos"` or `"windows"`).
    pub os: Option<String>,
    /// Optional MIME type for `<enclosure type="...">` (defaults to `"application/octet-stream"`).
    pub mime_type: Option<String>,
    /// Optional binary delta enclosures emitted under `<sparkle:deltas>`.
    pub deltas: Vec<SparkleDeltaItem>,
}

/// Top-level options for rendering a Sparkle 2 `appcast.xml` feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SparkleAppcastOptions {
    /// RSS `<channel><title>` (e.g. `"MyApp Releases"`).
    pub title: String,
    /// Optional RSS `<channel><link>` URL.
    pub link: Option<String>,
    /// Optional RSS `<channel><description>`.
    pub description: Option<String>,
    /// RSS `<channel><language>` (defaults to `"en"`).
    pub language: Option<String>,
    /// Ordered release items (newest first recommended).
    pub items: Vec<SparkleReleaseItem>,
}

/// Summary returned by [`write_appcast_xml`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SparkleAppcastReport {
    /// Output path for `appcast.xml`.
    pub path: PathBuf,
    /// Rendered XML text.
    pub xml: String,
    /// Number of `<item>` entries emitted.
    pub item_count: usize,
    /// Whether `dry_run` suppressed writing the file.
    pub dry_run: bool,
}

/// Renders a Sparkle 2-compatible `appcast.xml` RSS 2.0 document with full XML escaping.
pub fn render_appcast_xml(opts: &SparkleAppcastOptions) -> Result<String, String> {
    if opts.title.trim().is_empty() {
        return Err("Sparkle appcast title must not be empty".to_owned());
    }
    if opts.items.is_empty() {
        return Err("Sparkle appcast requires at least one release item".to_owned());
    }

    let language = opts
        .language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("en");

    let mut xml = String::with_capacity(1024);
    xml.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    xml.push_str(
        "<rss version=\"2.0\" xmlns:sparkle=\"http://www.andymatuschak.org/xml-namespaces/sparkle\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n",
    );
    xml.push_str("  <channel>\n");
    xml.push_str(&format!("    <title>{}</title>\n", xml_escape(&opts.title)));
    if let Some(link) = opts.link.as_deref().filter(|s| !s.trim().is_empty()) {
        xml.push_str(&format!("    <link>{}</link>\n", xml_escape(link.trim())));
    }
    if let Some(desc) = opts.description.as_deref().filter(|s| !s.trim().is_empty()) {
        xml.push_str(&format!("    <description>{}</description>\n", xml_escape(desc)));
    }
    xml.push_str(&format!("    <language>{}</language>\n", xml_escape(language)));

    for item in &opts.items {
        if item.version.trim().is_empty() || item.short_version.trim().is_empty() {
            return Err("Sparkle item requires non-empty version and short_version".to_owned());
        }
        if item.url.trim().is_empty() {
            return Err(format!(
                "Sparkle item '{}' requires a non-empty enclosure URL",
                item.short_version
            ));
        }

        xml.push_str("    <item>\n");
        xml.push_str(&format!("      <title>{}</title>\n", xml_escape(&item.title)));
        if let Some(ts) = item.published_at {
            xml.push_str(&format!("      <pubDate>{}</pubDate>\n", format_rfc2822_utc(ts)));
        }
        if let Some(notes) = item.release_notes.as_deref().filter(|s| !s.is_empty()) {
            xml.push_str(&format!("      <description>{}</description>\n", xml_escape(notes)));
        }
        xml.push_str(&format!(
            "      <sparkle:version>{}</sparkle:version>\n",
            xml_escape(&item.version)
        ));
        xml.push_str(&format!(
            "      <sparkle:shortVersionString>{}</sparkle:shortVersionString>\n",
            xml_escape(&item.short_version)
        ));
        if let Some(min_sys) = item
            .minimum_system_version
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            xml.push_str(&format!(
                "      <sparkle:minimumSystemVersion>{}</sparkle:minimumSystemVersion>\n",
                xml_escape(min_sys.trim())
            ));
        }
        if let Some(ch) = item.channel.as_deref().filter(|s| !s.trim().is_empty()) {
            xml.push_str(&format!(
                "      <sparkle:channel>{}</sparkle:channel>\n",
                xml_escape(ch.trim())
            ));
        }

        let mime = item
            .mime_type
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("application/octet-stream");
        xml.push_str(&format!(
            "      <enclosure url=\"{}\" sparkle:version=\"{}\" sparkle:shortVersionString=\"{}\"",
            xml_escape(&item.url),
            xml_escape(&item.version),
            xml_escape(&item.short_version),
        ));
        if let Some(sig) = item.ed_signature.as_deref().filter(|s| !s.trim().is_empty()) {
            xml.push_str(&format!(" sparkle:edSignature=\"{}\"", xml_escape(sig.trim())));
        }
        if let Some(os) = item.os.as_deref().filter(|s| !s.trim().is_empty()) {
            xml.push_str(&format!(" sparkle:os=\"{}\"", xml_escape(os.trim())));
        }
        xml.push_str(&format!(
            " length=\"{}\" type=\"{}\" />\n",
            item.length,
            xml_escape(mime)
        ));

        if !item.deltas.is_empty() {
            xml.push_str("      <sparkle:deltas>\n");
            for delta in &item.deltas {
                let path_no_query = delta.url.split(['?', '#']).next().unwrap_or(&delta.url);
                let is_nvdelta = path_no_query
                    .len()
                    .checked_sub(8)
                    .filter(|&start| path_no_query.is_char_boundary(start))
                    .is_some_and(|start| path_no_query[start..].eq_ignore_ascii_case(".nvdelta"));
                if is_nvdelta {
                    return Err(format!(
                        "Sparkle <sparkle:deltas> must not advertise NVDELTA1 patch '{}' (Sparkle uses its own binary delta format)",
                        delta.url
                    ));
                }
                xml.push_str(&format!(
                    "        <enclosure url=\"{}\" sparkle:deltaFrom=\"{}\"",
                    xml_escape(&delta.url),
                    xml_escape(&delta.from_version),
                ));
                if let Some(sig) = delta.ed_signature.as_deref().filter(|s| !s.trim().is_empty()) {
                    xml.push_str(&format!(" sparkle:edSignature=\"{}\"", xml_escape(sig.trim())));
                }
                xml.push_str(&format!(
                    " length=\"{}\" type=\"application/octet-stream\" />\n",
                    delta.length
                ));
            }
            xml.push_str("      </sparkle:deltas>\n");
        }

        xml.push_str("    </item>\n");
    }

    xml.push_str("  </channel>\n");
    xml.push_str("</rss>\n");

    if xml.len() > MAX_APPCAST_BYTES {
        return Err(format!(
            "rendered appcast.xml ({} bytes) exceeds MAX_APPCAST_BYTES ({MAX_APPCAST_BYTES} bytes)",
            xml.len()
        ));
    }
    Ok(xml)
}

/// Renders and writes a Sparkle 2 `appcast.xml` file to `out` (unless `dry_run` is set).
pub fn write_appcast_xml(
    opts: &SparkleAppcastOptions,
    out: &Path,
    dry_run: bool,
) -> Result<SparkleAppcastReport, String> {
    let xml = render_appcast_xml(opts)?;
    if !dry_run {
        if let Some(parent) = out.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
        }
        fs::write(out, xml.as_bytes())
            .map_err(|e| format!("failed to write '{}': {e}", out.display()))?;
    }
    Ok(SparkleAppcastReport {
        path: out.to_path_buf(),
        xml,
        item_count: opts.items.len(),
        dry_run,
    })
}

/// Formats a Unix epoch timestamp (seconds) as an RFC 2822 UTC date string suitable for RSS
/// `<pubDate>` (e.g. `"Fri, 25 Dec 2026 20:14:20 +0000"`).
#[must_use]
pub fn format_rfc2822_utc(unix_secs: u64) -> String {
    const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];

    let (year, month_idx, day, hour, minute, second, weekday_idx) =
        super::sigv4::unix_secs_to_utc_calendar(unix_secs);
    let weekday = WEEKDAYS[weekday_idx];
    let month = MONTHS[(month_idx - 1) as usize];

    format!("{weekday}, {day:02} {month} {year:04} {hour:02}:{minute:02}:{second:02} +0000")
}
