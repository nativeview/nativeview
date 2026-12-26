//! `nv debug source`: changes the source of the running app from a terminal.

use clap::{Args, Subcommand};
use nativeview_engine::devtools::{
    ComponentInfo, ComponentQuery, SourceAnswer, SourceChange, SourceEdit, SourcePlace,
    SourceRequest,
};

/// A change of the source, shown on every connected host.
#[derive(Subcommand, Debug, Clone)]
pub(crate) enum SourceAction {
    /// Change a class string, a text, or a value, and save the file.
    Edit {
        /// Where: `FILE:LINE:COLUMN` as `nv debug inspect` shows it.
        place: String,
        #[command(flatten)]
        change: ChangeArgs,
        /// Show the change without saving it, until `end-preview` or the next edit.
        #[arg(long)]
        preview: bool,
    },
    /// Show what is saved again.
    EndPreview,
    /// Take the last saved change back.
    Undo,
    /// Make the change again that was taken back last.
    Redo,
    /// Open a place in your editor (`NV_EDITOR`, `VISUAL`, `EDITOR`, or an installed one).
    Open {
        /// `FILE:LINE:COLUMN`.
        place: String,
    },
    /// Inspect a `#[component]` definition (props, recipe axes/slots, uses, shared styles).
    Component {
        /// Component name (e.g. `KpiCard`) or `FILE:LINE:COLUMN`.
        target: String,
    },
}

/// Exactly one kind of change.
#[derive(Args, Debug, Clone, Default)]
#[group(required = true, multiple = true)]
pub(crate) struct ChangeArgs {
    /// Class to add (repeatable). With `--remove-class` it takes the place of that class.
    #[arg(long = "add-class", value_name = "CLASS", conflicts_with_all = ["text", "input", "arg", "remove_input", "new_variant"])]
    add_class: Vec<String>,
    /// Class to take away (repeatable).
    #[arg(long = "remove-class", value_name = "CLASS", conflicts_with_all = ["text", "input", "arg", "remove_input", "new_variant"])]
    remove_class: Vec<String>,
    /// New text of a string, or of `Text(..)`.
    #[arg(long, conflicts_with_all = ["input", "arg", "remove_input", "new_variant"])]
    text: Option<String>,
    /// New value of a named input: `NAME=EXPRESSION`.
    #[arg(long, value_name = "NAME=EXPRESSION", conflicts_with_all = ["arg", "remove_input", "new_variant"])]
    input: Option<String>,
    /// New value of an argument by its number, from 0: `0=8.0` for `padding(4.0)`.
    #[arg(long, value_name = "NUMBER=EXPRESSION", conflicts_with_all = ["remove_input", "new_variant"])]
    arg: Option<String>,
    /// Named input to take away, so it has its default again.
    #[arg(long, value_name = "NAME", conflicts_with = "new_variant")]
    remove_input: Option<String>,
    /// Derive a first variant or add another PascalCase variant (e.g. `Compact`) on the component.
    #[arg(long = "new-variant", value_name = "NAME")]
    new_variant: Option<String>,
}

impl SourceAction {
    pub(crate) fn request(&self) -> Result<SourceRequest, String> {
        Ok(match self {
            Self::Edit { place, change, preview } => {
                let edit = SourceEdit {
                    place: parse_place(place)?,
                    change: change.change()?,
                    component: None,
                };
                if *preview { SourceRequest::Preview(edit) } else { SourceRequest::Edit(edit) }
            }
            Self::EndPreview => SourceRequest::EndPreview,
            Self::Undo => SourceRequest::Undo,
            Self::Redo => SourceRequest::Redo,
            Self::Open { place } => SourceRequest::Open(parse_place(place)?),
            Self::Component { target } => SourceRequest::Component(parse_component_query(target)?),
        })
    }
}

impl ChangeArgs {
    fn change(&self) -> Result<SourceChange, String> {
        let pair = |text: &str, what: &str| {
            let (name, value) = text.split_once('=').ok_or_else(|| format!("expected {what}, got `{text}`"))?;
            Ok::<_, String>((name.trim().to_owned(), value.to_owned()))
        };
        if let Some(text) = &self.text {
            return Ok(SourceChange::Text(text.clone()));
        }
        if let Some(input) = &self.input {
            let (name, value) = pair(input, "NAME=EXPRESSION")?;
            return Ok(SourceChange::Input { name, value });
        }
        if let Some(arg) = &self.arg {
            let (index, value) = pair(arg, "NUMBER=EXPRESSION")?;
            let index = index.parse().map_err(|_| format!("`{index}` is no number of an argument"))?;
            return Ok(SourceChange::Argument { index, value });
        }
        if let Some(name) = &self.remove_input {
            return Ok(SourceChange::RemoveInput(name.clone()));
        }
        if let Some(name) = &self.new_variant {
            return Ok(SourceChange::AddVariant { name: name.clone() });
        }
        Ok(SourceChange::Classes { remove: self.remove_class.clone(), add: self.add_class.clone() })
    }
}

/// `FILE:LINE:COLUMN`, where the code stands in the file now.
pub(crate) fn parse_place(text: &str) -> Result<SourcePlace, String> {
    let error = || format!("expected FILE:LINE:COLUMN, got `{text}`");
    // The path of a Windows file has a colon as well.
    let mut parts = text.trim().rsplitn(3, ':');
    let mut number = || parts.next().and_then(|n| n.parse::<u32>().ok()).filter(|&n| n > 0).ok_or_else(error);
    let (col, line) = (number()?, number()?);
    let file = parts.next().filter(|file| !file.is_empty()).ok_or_else(error)?;
    Ok(SourcePlace { file: file.to_owned(), now: Some((line, col)), ..SourcePlace::default() })
}

/// Parses either `FILE:LINE:COLUMN` or a bare component identifier into a [`ComponentQuery`].
pub(crate) fn parse_component_query(target: &str) -> Result<ComponentQuery, String> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Err("expected a component name or FILE:LINE:COLUMN".to_owned());
    }
    if let Ok(place) = parse_place(trimmed) {
        Ok(ComponentQuery::Place(place))
    } else {
        Ok(ComponentQuery::Name(trimmed.to_owned()))
    }
}

pub(crate) fn print_component_info(info: &ComponentInfo) {
    println!("{}  {}:{}:{}", info.name, info.file, info.line, info.col);
    if !info.props.is_empty() {
        println!("  props:");
        for prop in &info.props {
            let status = if prop.required {
                "required".to_owned()
            } else if let Some(ref def) = prop.default {
                format!("default = {def}")
            } else {
                "optional".to_owned()
            };
            println!("    {}: {} ({status})", prop.name, prop.ty);
        }
    }
    if let Some(ref recipe) = info.recipe {
        println!("  recipe: {}  slots=[{}]", recipe.name, recipe.slots.join(", "));
        for axis in &recipe.axes {
            let def = axis.default.as_deref().unwrap_or("-");
            println!(
                "    axis {}: {} = [{}] (default: {def})",
                axis.name,
                axis.enum_name,
                axis.cases.join(", ")
            );
        }
    }
    if !info.uses.is_empty() {
        println!("  uses ({}):", info.uses.len());
        for u in &info.uses {
            let args: Vec<String> = u.args.iter().map(|(k, v)| format!("{k}: {v}")).collect();
            println!("    {}:{}:{} ({})", u.file, u.line, u.col, args.join(", "));
        }
    }
    if !info.shared.is_empty() {
        println!("  shared styles ({}):", info.shared.len());
        for s in &info.shared {
            println!("    {}  {}", s, s.code.as_deref().unwrap_or(""));
        }
    }
}

pub(crate) fn print_answer(answer: &SourceAnswer) {
    let files = answer.saved.join(", ");
    match (answer.saved.is_empty(), &answer.needs_build) {
        (false, None) => println!("saved {files}"),
        (false, Some(why)) => println!("saved {files}, building: {why}"),
        (true, Some(why)) => println!("not shown: {why}"),
        (true, None) => println!("ok"),
    }
    if !answer.shared.is_empty() {
        let items: Vec<String> = answer
            .shared
            .iter()
            .map(|p| match &p.code {
                Some(code) => format!("{p} ({code})"),
                None => p.to_string(),
            })
            .collect();
        println!("shared across variants: {}", items.join(", "));
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[derive(Parser)]
    struct Cli {
        #[command(subcommand)]
        action: SourceAction,
    }

    fn request(args: &str) -> Result<SourceRequest, String> {
        let args = std::iter::once("source").chain(args.split(' '));
        Cli::try_parse_from(args).map_err(|e| e.to_string())?.action.request()
    }

    fn change(args: &str) -> SourceChange {
        match request(&format!("edit a/b.rs:3:9 {args}")) {
            Ok(SourceRequest::Edit(edit)) => {
                assert_eq!((edit.place.file.as_str(), edit.place.now), ("a/b.rs", Some((3, 9))));
                edit.change
            }
            other => panic!("{args}: {other:?}"),
        }
    }

    #[test]
    fn each_option_is_one_kind_of_change() {
        let text = |s: &str| s.to_owned();
        assert_eq!(
            change("--remove-class p-4 --add-class p-6 --add-class gap-2"),
            SourceChange::Classes { remove: vec![text("p-4")], add: vec![text("p-6"), text("gap-2")] }
        );
        assert_eq!(change("--text Prices"), SourceChange::Text(text("Prices")));
        assert_eq!(
            change("--input wide=a==b"),
            SourceChange::Input { name: text("wide"), value: text("a==b") }
        );
        assert_eq!(change("--arg 0=8.0"), SourceChange::Argument { index: 0, value: text("8.0") });
        assert_eq!(change("--remove-input wide"), SourceChange::RemoveInput(text("wide")));
        assert_eq!(
            change("--new-variant Compact"),
            SourceChange::AddVariant { name: text("Compact") }
        );
    }

    #[test]
    fn a_change_has_to_be_one_thing() {
        for args in [
            "",
            " --text a --add-class b",
            " --input a",
            " --arg x=1",
            " --input a=1 --arg 0=1",
            " --new-variant Compact --text a",
        ] {
            assert!(request(&format!("edit a.rs:3:9{args}")).is_err(), "{args}");
        }
    }

    #[test]
    fn a_preview_is_not_saved() {
        assert!(matches!(request("edit a.rs:1:1 --text b --preview"), Ok(SourceRequest::Preview(_))));
        assert_eq!(request("end-preview"), Ok(SourceRequest::EndPreview));
        assert_eq!(request("undo"), Ok(SourceRequest::Undo));
        assert_eq!(request("redo"), Ok(SourceRequest::Redo));
    }

    #[test]
    fn a_place_is_a_file_a_line_and_a_column() {
        let place = parse_place(r"C:\app\src\lib.rs:12:5").unwrap();
        assert_eq!((place.file.as_str(), place.now), (r"C:\app\src\lib.rs", Some((12, 5))));
        for text in ["", "a.rs", "a.rs:1", "a.rs:0:1", "a.rs:1:0", "a.rs:x:1", ":1:1", "1:1"] {
            assert!(parse_place(text).is_err(), "{text}");
        }
    }
}
