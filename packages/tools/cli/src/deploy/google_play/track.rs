//! Typed Google Play Android Publisher API v3 release status (`completed`, `draft`,
//! `inProgress`, `halted`), strict `(status, rollout_fraction)` validation, and track JSON
//! payload construction.

use nativeview_cli::manifest::GooglePlayDeploySection;
use serde_json::{json, Value};

use super::super::DeployOptions;

/// Typed Google Play Android Publisher API v3 track release status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum PlayReleaseStatus {
    /// Release is live to 100% of users on the target track (`"completed"`).
    Completed,
    /// Release is staged as an unpublished draft (`"draft"`).
    Draft,
    /// Staged rollout to a strict fraction `0.0 < userFraction < 1.0` (`"inProgress"`).
    InProgress,
    /// Halts an existing active release (`"halted"`).
    Halted,
}

impl PlayReleaseStatus {
    /// Parses a CLI `--status` value into a typed [`PlayReleaseStatus`].
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("completed") {
            Ok(Self::Completed)
        } else if trimmed.eq_ignore_ascii_case("draft") {
            Ok(Self::Draft)
        } else if trimmed.eq_ignore_ascii_case("inProgress")
            || trimmed.eq_ignore_ascii_case("in-progress")
            || trimmed.eq_ignore_ascii_case("in_progress")
        {
            Ok(Self::InProgress)
        } else if trimmed.eq_ignore_ascii_case("halted") {
            Ok(Self::Halted)
        } else {
            Err(format!(
                "invalid Google Play --status '{raw}' (expected completed, draft, inProgress, or halted)"
            ))
        }
    }

    /// Exact Google Play Android Publisher API v3 `Release.status` string.
    #[must_use]
    pub(crate) const fn as_api_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Draft => "draft",
            Self::InProgress => "inProgress",
            Self::Halted => "halted",
        }
    }
}

/// Validates and converts a CLI `--rollout` fraction in `(0.0, 1.0]` into basis points
/// (`1..=10_000`), rejecting fractions that would silently round to `0` (`0%`) or `10_000`
/// (`100%`, turning a staged rollout into `"status": "completed"`).
pub(crate) fn parse_play_rollout_bps(frac: f64) -> Result<u16, String> {
    if !(frac.is_finite() && frac > 0.0 && frac <= 1.0) {
        return Err(format!("invalid --rollout {frac} (expected fraction in (0.0, 1.0])"));
    }
    if (frac - 1.0).abs() == 0.0 {
        return Ok(10_000);
    }
    let rounded = (frac * 10_000.0).round();
    if rounded <= 0.0 {
        return Err(format!(
            "invalid --rollout {frac}: rounds to 0 basis points (0%); minimum non-zero staged rollout is 0.0001"
        ));
    }
    if rounded >= 10_000.0 {
        return Err(format!(
            "invalid --rollout {frac}: rounds to 10000 basis points (100%) and would silently promote a staged rollout to completed; pass --rollout 1.0 or omit --rollout for a full rollout"
        ));
    }
    Ok(rounded as u16)
}

/// Resolves and validates the `(PlayReleaseStatus, Option<userFraction>)` combination from
/// manifest config and explicit CLI overrides, rejecting every unsafe or contradictory pairing.
pub(crate) fn resolve_play_release_status(
    cfg: &GooglePlayDeploySection,
    opts: &DeployOptions,
) -> Result<(PlayReleaseStatus, Option<f64>), String> {
    let rollout_fraction = cfg.rollout_fraction();
    if let Some(frac) = rollout_fraction
        && !(frac.is_finite() && frac > 0.0 && frac <= 1.0)
    {
        return Err(format!(
            "invalid Google Play rollout fraction {frac} (expected fraction in (0.0, 1.0])"
        ));
    }

    let status = if let Some(explicit) = opts.play_status_override {
        explicit
    } else if opts.draft_override.unwrap_or(cfg.draft) {
        PlayReleaseStatus::Draft
    } else if let Some(frac) = rollout_fraction
        && frac < 1.0
    {
        PlayReleaseStatus::InProgress
    } else {
        PlayReleaseStatus::Completed
    };

    match status {
        PlayReleaseStatus::InProgress => match rollout_fraction {
            Some(frac) if frac > 0.0 && frac < 1.0 => {
                Ok((PlayReleaseStatus::InProgress, Some(frac)))
            }
            Some(frac) => Err(format!(
                "Google Play status 'inProgress' requires a strict partial rollout fraction 0.0 < --rollout < 1.0 (got {frac}; use --status completed for 100%)"
            )),
            None => Err(
                "Google Play status 'inProgress' requires --rollout <FRACTION> in (0.0, 1.0) (e.g. --rollout 0.1)"
                    .to_owned(),
            ),
        },
        PlayReleaseStatus::Completed => {
            if let Some(frac) = rollout_fraction
                && frac < 1.0
            {
                return Err(format!(
                    "Google Play status 'completed' cannot specify partial rollout fraction {frac} (use --status inProgress or omit --rollout)"
                ));
            }
            Ok((PlayReleaseStatus::Completed, None))
        }
        PlayReleaseStatus::Draft => {
            if let Some(frac) = rollout_fraction
                && frac < 1.0
            {
                return Err(format!(
                    "Google Play status 'draft' cannot specify partial rollout fraction {frac} (omit --rollout for draft releases)"
                ));
            }
            Ok((PlayReleaseStatus::Draft, None))
        }
        PlayReleaseStatus::Halted => {
            if let Some(frac) = rollout_fraction
                && frac < 1.0
            {
                return Err(format!(
                    "Google Play status 'halted' cannot specify partial rollout fraction {frac} (omit --rollout when halting)"
                ));
            }
            Ok((PlayReleaseStatus::Halted, None))
        }
    }
}

/// Validates explicit version codes targeted by `--status halted`.
pub(crate) fn validate_explicit_halt_version_codes(codes: &[i64]) -> Result<Vec<String>, String> {
    if codes.is_empty() {
        return Err(
            "Google Play --status halted requires at least one existing --version-code <CODE> to halt \
             (refusing to upload or emit a completed release)"
                .to_owned(),
        );
    }
    let mut out = Vec::with_capacity(codes.len());
    for &c in codes {
        if c <= 0 {
            return Err(format!("invalid Google Play --version-code {c} (must be > 0)"));
        }
        out.push(c.to_string());
    }
    Ok(out)
}

/// Builds the validated Android Publisher API v3 `Track` JSON payload for all 4 statuses
/// (`completed`, `draft`, `inProgress`, `halted`).
pub(crate) fn build_track_release_payload(
    cfg: &GooglePlayDeploySection,
    opts: &DeployOptions,
    version_codes: &[String],
) -> Result<Value, String> {
    let (status, user_fraction) = resolve_play_release_status(cfg, opts)?;
    if version_codes.is_empty() {
        return Err(match status {
            PlayReleaseStatus::Halted => {
                "Google Play --status halted requires at least one existing --version-code <CODE> to halt"
                    .to_owned()
            }
            _ => "Google Play track release requires at least one versionCode".to_owned(),
        });
    }

    let mut release = json!({
        "name": opts.version,
        "status": status.as_api_str(),
        "versionCodes": version_codes,
    });
    if let Some(obj) = release.as_object_mut() {
        if let Some(frac) = user_fraction {
            obj.insert("userFraction".to_owned(), json!(frac));
        }
        if !opts.localized_release_notes.is_empty() {
            let notes: Vec<Value> = opts
                .localized_release_notes
                .iter()
                .map(|(lang, text)| json!({"language": lang, "text": text}))
                .collect();
            obj.insert("releaseNotes".to_owned(), Value::Array(notes));
        } else if let Some(note) = opts.release_notes.as_deref().filter(|s| !s.trim().is_empty()) {
            obj.insert(
                "releaseNotes".to_owned(),
                json!([{"language": "en-US", "text": note}]),
            );
        }
    }

    Ok(json!({
        "track": cfg.track,
        "releases": [release],
    }))
}
