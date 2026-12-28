//! Launch props a native Rust shell forwards to the loaded app through
//! `NV_IFACE_COMPONENT::set_props` ([`LaunchProps`]), parsed from the shared command-line flags
//! `--prop <k=v>`, `--demo <slug>`, `--theme <dark|light>`, and `--chrome <full|minimal>`.

use nativeview_abi::ColorScheme;

/// Ordered, de-duplicated launch key-value props plus the color scheme they pin.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchProps {
    /// `(key, value)` pairs in first-insertion order; a repeated key keeps its last value.
    pub entries: Vec<(String, String)>,
    /// Scheme pinned by `--theme` or a parseable `--prop theme=<scheme>` (last one wins).
    pub theme: Option<ColorScheme>,
}

impl LaunchProps {
    /// Inserts `key = value`, replacing an earlier value of `key` in place.
    pub fn set(&mut self, key: &str, value: String) {
        if let Some((_, existing)) = self.entries.iter_mut().find(|(k, _)| k == key) {
            *existing = value;
        } else {
            self.entries.push((key.to_owned(), value));
        }
    }

    /// Consumes `arg` when it is one of the launch-prop flags, written `--flag <value>` (the value
    /// pulled from `next`) or `--flag=<value>`. Returns `Ok(false)` for any other argument.
    ///
    /// # Errors
    /// When the flag's value is missing or invalid.
    pub fn parse_flag(&mut self, arg: &str, next: impl FnOnce() -> Option<String>) -> Result<bool, String> {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(value.to_owned())),
            None => (arg, None),
        };
        let missing = match flag {
            "--prop" => "--prop requires a key=value argument",
            "--demo" => "--demo requires a non-empty slug argument",
            "--route" => "--route requires a non-empty route argument",
            "--theme" => "--theme requires 'dark' or 'light'",
            "--chrome" => "--chrome requires 'full' or 'minimal'",
            _ => return Ok(false),
        };
        let value = inline.or_else(next).ok_or(missing)?;
        match flag {
            "--prop" => self.set_kv(&value)?,
            "--demo" => {
                let slug = value.trim();
                if slug.is_empty() {
                    return Err(missing.to_owned());
                }
                self.set("demo", slug.to_owned());
            }
            "--route" => {
                let raw = value.trim();
                if raw.is_empty() || raw.bytes().any(|b| b.is_ascii_control()) {
                    return Err(missing.to_owned());
                }
                let normalized = if raw.starts_with('/') {
                    raw.to_owned()
                } else {
                    format!("/{raw}")
                };
                self.set("route", normalized);
            }
            "--theme" => {
                let scheme = ColorScheme::parse(&value)
                    .ok_or_else(|| format!("invalid --theme '{}' (expected 'dark' or 'light')", value.trim()))?;
                self.theme = Some(scheme);
                self.set("theme", scheme.as_str().to_owned());
            }
            _ => {
                let chrome = value.trim();
                let canonical = ["full", "minimal"]
                    .into_iter()
                    .find(|c| c.eq_ignore_ascii_case(chrome))
                    .ok_or_else(|| format!("invalid --chrome '{chrome}' (expected 'full' or 'minimal')"))?;
                self.set("chrome", canonical.to_owned());
            }
        }
        Ok(true)
    }

    fn set_kv(&mut self, raw: &str) -> Result<(), String> {
        let Some((key, value)) = raw.split_once('=') else {
            return Err(format!("invalid --prop '{raw}' (expected key=value)"));
        };
        if key.is_empty() {
            return Err(format!("invalid --prop '{raw}' (key cannot be empty)"));
        }
        if key == "theme"
            && let Some(scheme) = ColorScheme::parse(value)
        {
            self.theme = Some(scheme);
        }
        self.set(key, value.to_owned());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<LaunchProps, String> {
        let mut props = LaunchProps::default();
        let mut iter = args.iter().map(|s| (*s).to_owned());
        while let Some(arg) = iter.next() {
            assert!(props.parse_flag(&arg, || iter.next())?, "unhandled {arg}");
        }
        Ok(props)
    }

    fn entries(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    #[test]
    fn flags_canonicalize_and_last_value_wins_in_first_position() {
        let p = parse(&["--theme", " DARK ", "--prop", "k=1", "--chrome=Minimal", "--demo=  x ", "--prop=theme=light", "--prop", "k=a=b"])
            .unwrap();
        assert_eq!(p.theme, Some(ColorScheme::Light));
        assert_eq!(p.entries, entries(&[("theme", "light"), ("k", "a=b"), ("chrome", "minimal"), ("demo", "x")]));
    }

    #[test]
    fn unparseable_theme_prop_is_forwarded_without_pinning() {
        let p = parse(&["--theme=dark", "--prop", "theme=sepia"]).unwrap();
        assert_eq!(p.theme, Some(ColorScheme::Dark));
        assert_eq!(p.entries, entries(&[("theme", "sepia")]));
    }

    #[test]
    fn invalid_or_missing_values_are_errors() {
        for (args, err) in [
            (&["--theme", "sepia"][..], "invalid --theme 'sepia' (expected 'dark' or 'light')"),
            (&["--theme"][..], "--theme requires 'dark' or 'light'"),
            (&["--chrome=compact"][..], "invalid --chrome 'compact' (expected 'full' or 'minimal')"),
            (&["--demo", "  "][..], "--demo requires a non-empty slug argument"),
            (&["--prop", "novalue"][..], "invalid --prop 'novalue' (expected key=value)"),
            (&["--prop==v"][..], "invalid --prop '=v' (key cannot be empty)"),
        ] {
            assert_eq!(parse(args).unwrap_err(), err, "{args:?}");
        }
    }

    #[test]
    fn route_flag_normalizes_and_validates() {
        let p = parse(&["--route", "docs/modules/camera"]).unwrap();
        assert_eq!(p.entries, entries(&[("route", "/docs/modules/camera")]));
        let p2 = parse(&["--route=/docs/guides/routing"]).unwrap();
        assert_eq!(p2.entries, entries(&[("route", "/docs/guides/routing")]));
        assert!(parse(&["--route", "  "]).is_err());
        assert!(parse(&["--route"]).is_err());
    }

    #[test]
    fn other_arguments_are_left_alone() {
        let mut props = LaunchProps::default();
        for arg in ["--width", "--themes", "--prop-x", "app.dylib"] {
            assert!(!props.parse_flag(arg, || panic!("must not consume a value for {arg}")).unwrap());
        }
        assert_eq!(props, LaunchProps::default());
    }
}
