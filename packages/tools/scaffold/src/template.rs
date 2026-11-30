//! The template language: `{{var}}` placeholders and whole-line `{{#flag}}` … `{{/flag}}` sections
//! (kept when the flag is set, dropped otherwise; `{{^flag}}` inverts; sections nest). An unknown
//! placeholder or flag,
//! or an unbalanced section, is an error, so a template typo never reaches a generated file.

use crate::ScaffoldError;

/// Values of one rendering.
pub struct Context<'a> {
    pub vars: &'a [(&'a str, &'a str)],
    pub flags: &'a [(&'a str, bool)],
}

impl Context<'_> {
    fn flag(&self, name: &str, at: &str) -> Result<bool, ScaffoldError> {
        self.flags
            .iter()
            .find(|(n, _)| *n == name)
            .map(|&(_, on)| on)
            .ok_or_else(|| ScaffoldError(format!("{at}: unknown section flag `{name}`")))
    }

    fn var(&self, name: &str, at: &str) -> Result<&str, ScaffoldError> {
        self.vars
            .iter()
            .find(|(n, _)| *n == name)
            .map(|&(_, v)| v)
            .ok_or_else(|| ScaffoldError(format!("{at}: unknown placeholder `{{{{{name}}}}}`")))
    }
}

/// Renders `template` (named `at` in errors).
pub fn render(at: &str, template: &str, ctx: &Context<'_>) -> Result<String, ScaffoldError> {
    let mut out = String::with_capacity(template.len());
    // Open sections: (flag, whether this line range is kept).
    let mut open: Vec<(&str, bool)> = Vec::new();
    for (i, line) in template.lines().enumerate() {
        let here = format!("{at}:{}", i + 1);
        let trimmed = line.trim();
        for (opener, when) in [("{{#", true), ("{{^", false)] {
            if let Some(flag) = trimmed.strip_prefix(opener).and_then(|r| r.strip_suffix("}}")) {
                let keep = open.last().is_none_or(|&(_, k)| k) && ctx.flag(flag, &here)? == when;
                open.push((flag, keep));
            }
        }
        if trimmed.starts_with("{{#") || trimmed.starts_with("{{^") {
            continue;
        }
        if let Some(flag) = trimmed.strip_prefix("{{/").and_then(|r| r.strip_suffix("}}")) {
            match open.pop() {
                Some((f, _)) if f == flag => continue,
                _ => return Err(ScaffoldError(format!("{here}: `{{{{/{flag}}}}}` closes no open `{{{{#{flag}}}}}`"))),
            }
        }
        if open.last().is_some_and(|&(_, keep)| !keep) {
            continue;
        }
        substitute(line, ctx, &here, &mut out)?;
        out.push('\n');
    }
    if let Some((flag, _)) = open.last() {
        return Err(ScaffoldError(format!("{at}: section `{{{{#{flag}}}}}` is never closed")));
    }
    Ok(out)
}

/// Renders a single line (e.g. a file path) without sections.
pub fn render_line(at: &str, line: &str, ctx: &Context<'_>) -> Result<String, ScaffoldError> {
    let mut out = String::with_capacity(line.len());
    substitute(line, ctx, at, &mut out)?;
    Ok(out)
}

fn substitute(line: &str, ctx: &Context<'_>, at: &str, out: &mut String) -> Result<(), ScaffoldError> {
    let mut rest = line;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let end = after.find("}}").ok_or_else(|| ScaffoldError(format!("{at}: unterminated `{{{{`")))?;
        out.push_str(ctx.var(&after[..end], at)?);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{render, Context};

    const CTX: Context<'static> = Context { vars: &[("name", "x")], flags: &[("on", true), ("off", false)] };

    #[test]
    fn sections_nest_and_placeholders_resolve() {
        let t = "a {{name}}\n{{#on}}\nb\n{{#off}}\nc\n{{/off}}\n{{/on}}\n{{#off}}\n{{#on}}\nd\n{{/on}}\n{{/off}}\n{{^off}}\ne\n{{/off}}\n{{^on}}\nf\n{{/on}}\n";
        assert_eq!(render("t", t, &CTX).as_deref(), Ok("a x\nb\ne\n"));
    }

    #[test]
    fn typos_fail_instead_of_leaking() {
        for bad in ["{{nmae}}", "{{#of}}\n{{/of}}", "{{#on}}\nx", "{{/on}}", "{{name"] {
            assert!(render("t", bad, &CTX).is_err(), "{bad:?} must fail");
        }
    }
}
