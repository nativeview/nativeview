//! `nv debug source`: changes the source of the running app from a terminal.

use clap::{Args, Subcommand};
use nativeview_engine::devtools::{
    ComponentCatalogEntry, ComponentInfo, ComponentQuery, SourceAnswer, SourceChange, SourceEdit,
    SourcePlace, SourcePlacement, SourceRequest,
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
    /// Insert a new `view!` element or component relative to `place`.
    Insert {
        /// Anchor `FILE:LINE:COLUMN`.
        place: String,
        /// Element or component tag (e.g. `Node`, `Text`, `Button`, `ui::Badge`).
        #[arg(long)]
        tag: String,
        /// Placement relative to `place`: `before`, `after`, `first`, `last`, or 0-based index.
        #[arg(long = "at", default_value = "after")]
        at: String,
        /// Prop assignment `KEY=EXPR` (repeatable).
        #[arg(long = "prop", value_name = "KEY=EXPR")]
        prop: Vec<String>,
        /// Optional text content (positional string for `Text(...)` or inner text child).
        #[arg(long)]
        text: Option<String>,
    },
    /// Remove the `view!` element at `place`.
    Remove {
        /// Target `FILE:LINE:COLUMN`.
        place: String,
    },
    /// Move the `view!` element at `place` to `--to <DEST_PLACE>` at `--at <PLACEMENT>`.
    Move {
        /// Source element `FILE:LINE:COLUMN`.
        place: String,
        /// Destination anchor `FILE:LINE:COLUMN`.
        #[arg(long = "to")]
        to: String,
        /// Placement relative to `--to`: `before`, `after`, `first`, `last`, or 0-based index.
        #[arg(long = "at")]
        at: String,
    },
    /// Wrap the `view!` element at `place` inside `tag(props...) { ... }`.
    Wrap {
        /// Target `FILE:LINE:COLUMN`.
        place: String,
        /// Wrapper tag name (e.g. `Node`, `Card`).
        #[arg(long)]
        tag: String,
        /// Prop assignment `KEY=EXPR` on the wrapper (repeatable).
        #[arg(long = "prop", value_name = "KEY=EXPR")]
        prop: Vec<String>,
    },
    /// Unwrap the container element at `place`, hoisting its children into its parent.
    Unwrap {
        /// Container `FILE:LINE:COLUMN`.
        place: String,
        /// Unwrap even when the container carries non-trivial props or classes.
        #[arg(long, default_value_t = false)]
        force: bool,
    },
    /// Extract the `view!` subtree at `place` into a new `#[component] fn <NAME>`.
    Extract {
        /// Subtree root `FILE:LINE:COLUMN`.
        place: String,
        /// PascalCase name of the extracted component (e.g. `HeroBanner`).
        #[arg(long)]
        name: String,
    },
    /// List available primitive, project, and `nativeview-ui` components for insertion.
    Components,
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
            Self::Edit {
                place,
                change,
                preview,
            } => {
                let edit = SourceEdit {
                    place: parse_place(place)?,
                    change: change.change()?,
                    component: None,
                };
                if *preview {
                    SourceRequest::preview(edit)
                } else {
                    SourceRequest::edit(edit)
                }
            }
            Self::EndPreview => SourceRequest::EndPreview,
            Self::Undo => SourceRequest::Undo,
            Self::Redo => SourceRequest::Redo,
            Self::Open { place } => SourceRequest::Open(parse_place(place)?),
            Self::Component { target } => SourceRequest::Component(parse_component_query(target)?),
            Self::Insert {
                place,
                tag,
                at,
                prop,
                text,
            } => SourceRequest::edit(SourceEdit {
                place: parse_place(place)?,
                change: SourceChange::Insert {
                    placement: parse_placement(at)?,
                    tag: tag.clone(),
                    props: parse_prop_pairs(prop)?,
                    text: text.clone(),
                },
                component: None,
            }),
            Self::Remove { place } => SourceRequest::edit(SourceEdit {
                place: parse_place(place)?,
                change: SourceChange::Remove,
                component: None,
            }),
            Self::Move { place, to, at } => SourceRequest::edit(SourceEdit {
                place: parse_place(place)?,
                change: SourceChange::Move {
                    target: parse_place(to)?,
                    placement: parse_placement(at)?,
                },
                component: None,
            }),
            Self::Wrap { place, tag, prop } => SourceRequest::edit(SourceEdit {
                place: parse_place(place)?,
                change: SourceChange::Wrap {
                    tag: tag.clone(),
                    props: parse_prop_pairs(prop)?,
                },
                component: None,
            }),
            Self::Unwrap { place, force } => SourceRequest::edit(SourceEdit {
                place: parse_place(place)?,
                change: SourceChange::Unwrap { force: *force },
                component: None,
            }),
            Self::Extract { place, name } => SourceRequest::edit(SourceEdit {
                place: parse_place(place)?,
                change: SourceChange::ExtractComponent { name: name.clone() },
                component: None,
            }),
            Self::Components => SourceRequest::ListComponents,
        })
    }
}

impl ChangeArgs {
    fn change(&self) -> Result<SourceChange, String> {
        let pair = |text: &str, what: &str| {
            let (name, value) = text
                .split_once('=')
                .ok_or_else(|| format!("expected {what}, got `{text}`"))?;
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
            let index = index
                .parse()
                .map_err(|_| format!("`{index}` is no number of an argument"))?;
            return Ok(SourceChange::Argument { index, value });
        }
        if let Some(name) = &self.remove_input {
            return Ok(SourceChange::RemoveInput(name.clone()));
        }
        if let Some(name) = &self.new_variant {
            return Ok(SourceChange::AddVariant { name: name.clone() });
        }
        Ok(SourceChange::Classes {
            remove: self.remove_class.clone(),
            add: self.add_class.clone(),
        })
    }
}

/// Parses a placement token (`before`, `after`, `first` / `inside_first`, `last` / `inside_last`,
/// or a 0-based integer child index) into a [`SourcePlacement`].
fn parse_placement(raw: &str) -> Result<SourcePlacement, String> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("before") {
        Ok(SourcePlacement::Before)
    } else if trimmed.eq_ignore_ascii_case("after") {
        Ok(SourcePlacement::After)
    } else if trimmed.eq_ignore_ascii_case("first")
        || trimmed.eq_ignore_ascii_case("inside_first")
        || trimmed.eq_ignore_ascii_case("inside-first")
    {
        Ok(SourcePlacement::InsideFirst)
    } else if trimmed.eq_ignore_ascii_case("last")
        || trimmed.eq_ignore_ascii_case("inside_last")
        || trimmed.eq_ignore_ascii_case("inside-last")
    {
        Ok(SourcePlacement::InsideLast)
    } else if !trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_digit()) {
        trimmed
            .parse::<u32>()
            .map(SourcePlacement::InsideAt)
            .map_err(|_| format!("placement index `{raw}` exceeds u32 range"))
    } else {
        Err(format!(
            "expected placement `before`, `after`, `first`, `last`, or 0-based index, got `{raw}`"
        ))
    }
}

fn parse_prop_pairs(items: &[String]) -> Result<Vec<(String, String)>, String> {
    items
        .iter()
        .map(|raw| {
            let (k, v) = raw
                .split_once('=')
                .ok_or_else(|| format!("expected KEY=EXPR for `--prop`, got `{raw}`"))?;
            let key = k.trim();
            if key.is_empty() {
                return Err(format!("empty prop name in `--prop {raw}`"));
            }
            if v.trim().is_empty() {
                return Err(format!("empty prop value in `--prop {raw}`"));
            }
            Ok((key.to_owned(), v.to_owned()))
        })
        .collect()
}

/// `FILE:LINE:COLUMN`, where the code stands in the file now.
pub(crate) fn parse_place(text: &str) -> Result<SourcePlace, String> {
    let error = || format!("expected FILE:LINE:COLUMN, got `{text}`");
    // The path of a Windows file has a colon as well.
    let mut parts = text.trim().rsplitn(3, ':');
    let mut number = || {
        parts
            .next()
            .and_then(|n| n.parse::<u32>().ok())
            .filter(|&n| n > 0)
            .ok_or_else(error)
    };
    let (col, line) = (number()?, number()?);
    let file = parts
        .next()
        .filter(|file| !file.is_empty())
        .ok_or_else(error)?;
    Ok(SourcePlace {
        file: file.to_owned(),
        now: Some((line, col)),
        ..SourcePlace::default()
    })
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
        println!(
            "  recipe: {}  slots=[{}]",
            recipe.name,
            recipe.slots.join(", ")
        );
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
    if !answer.components.is_empty() {
        print_component_catalog(&answer.components);
        return;
    }
    let files = answer.saved.join(", ");
    match (answer.saved.is_empty(), &answer.needs_build) {
        (false, None) => println!("saved {files}"),
        (false, Some(why)) => println!("saved {files}, building: {why}"),
        (true, Some(why)) => println!("not shown: {why}"),
        (true, None) => println!("ok"),
    }
    if let Some(ref focus) = answer.focus_place {
        println!("focus: {focus}");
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

fn print_component_catalog(entries: &[ComponentCatalogEntry]) {
    for group in ["primitive", "project", "library"] {
        let items: Vec<&ComponentCatalogEntry> =
            entries.iter().filter(|e| e.source == group).collect();
        if items.is_empty() {
            continue;
        }
        println!("[{group}] ({}):", items.len());
        for entry in items {
            let children = if entry.accepts_children {
                " {children}"
            } else {
                ""
            };
            let props: Vec<String> = entry
                .props
                .iter()
                .map(|p| {
                    if p.required {
                        format!("{}*: {}", p.name, p.ty)
                    } else {
                        format!("{}: {}", p.name, p.ty)
                    }
                })
                .collect();
            let file_suffix = entry
                .file
                .as_deref()
                .map(|f| format!("  ({f})"))
                .unwrap_or_default();
            if props.is_empty() {
                println!("  {}{children}{file_suffix}", entry.name);
            } else {
                println!(
                    "  {}({}){children}{file_suffix}",
                    entry.name,
                    props.join(", ")
                );
            }
        }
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
        Cli::try_parse_from(args)
            .map_err(|e| e.to_string())?
            .action
            .request()
    }

    fn change(args: &str) -> SourceChange {
        match request(&format!("edit a/b.rs:3:9 {args}")) {
            Ok(SourceRequest::Edit(edit)) => {
                assert_eq!(
                    (edit.place.file.as_str(), edit.place.now),
                    ("a/b.rs", Some((3, 9)))
                );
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
            SourceChange::Classes {
                remove: vec![text("p-4")],
                add: vec![text("p-6"), text("gap-2")]
            }
        );
        assert_eq!(change("--text Prices"), SourceChange::Text(text("Prices")));
        assert_eq!(
            change("--input wide=a==b"),
            SourceChange::Input {
                name: text("wide"),
                value: text("a==b")
            }
        );
        assert_eq!(
            change("--arg 0=8.0"),
            SourceChange::Argument {
                index: 0,
                value: text("8.0")
            }
        );
        assert_eq!(
            change("--remove-input wide"),
            SourceChange::RemoveInput(text("wide"))
        );
        assert_eq!(
            change("--new-variant Compact"),
            SourceChange::AddVariant {
                name: text("Compact")
            }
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
        assert!(matches!(
            request("edit a.rs:1:1 --text b --preview"),
            Ok(SourceRequest::Preview(_))
        ));
        assert_eq!(request("end-preview"), Ok(SourceRequest::EndPreview));
        assert_eq!(request("undo"), Ok(SourceRequest::Undo));
        assert_eq!(request("redo"), Ok(SourceRequest::Redo));
    }

    #[test]
    fn a_place_is_a_file_a_line_and_a_column() {
        let place = parse_place(r"C:\app\src\lib.rs:12:5").unwrap();
        assert_eq!(
            (place.file.as_str(), place.now),
            (r"C:\app\src\lib.rs", Some((12, 5)))
        );
        for text in [
            "", "a.rs", "a.rs:1", "a.rs:0:1", "a.rs:1:0", "a.rs:x:1", ":1:1", "1:1",
        ] {
            assert!(parse_place(text).is_err(), "{text}");
        }
    }

    #[test]
    fn structural_subcommands_parse_cleanly() {
        assert_eq!(
            request(
                "insert src/app.rs:5:9 --tag Text --at before --prop class=\"p-4\" --text Hello"
            ),
            Ok(SourceRequest::edit(SourceEdit {
                place: parse_place("src/app.rs:5:9").unwrap(),
                change: SourceChange::Insert {
                    placement: SourcePlacement::Before,
                    tag: "Text".into(),
                    props: vec![("class".into(), "\"p-4\"".into())],
                    text: Some("Hello".into()),
                },
                component: None,
            }))
        );
        assert_eq!(
            request("insert src/app.rs:5:9 --tag Node --at 2"),
            Ok(SourceRequest::edit(SourceEdit {
                place: parse_place("src/app.rs:5:9").unwrap(),
                change: SourceChange::Insert {
                    placement: SourcePlacement::InsideAt(2),
                    tag: "Node".into(),
                    props: vec![],
                    text: None,
                },
                component: None,
            }))
        );
        assert_eq!(
            request("remove src/app.rs:5:9"),
            Ok(SourceRequest::edit(SourceEdit {
                place: parse_place("src/app.rs:5:9").unwrap(),
                change: SourceChange::Remove,
                component: None,
            }))
        );
        assert_eq!(
            request("move src/app.rs:5:9 --to src/app.rs:9:9 --at first"),
            Ok(SourceRequest::edit(SourceEdit {
                place: parse_place("src/app.rs:5:9").unwrap(),
                change: SourceChange::Move {
                    target: parse_place("src/app.rs:9:9").unwrap(),
                    placement: SourcePlacement::InsideFirst,
                },
                component: None,
            }))
        );
        assert_eq!(
            request("wrap src/app.rs:5:9 --tag Card --prop compact=true"),
            Ok(SourceRequest::edit(SourceEdit {
                place: parse_place("src/app.rs:5:9").unwrap(),
                change: SourceChange::Wrap {
                    tag: "Card".into(),
                    props: vec![("compact".into(), "true".into())],
                },
                component: None,
            }))
        );
        assert_eq!(
            request("unwrap src/app.rs:5:9 --force"),
            Ok(SourceRequest::edit(SourceEdit {
                place: parse_place("src/app.rs:5:9").unwrap(),
                change: SourceChange::Unwrap { force: true },
                component: None,
            }))
        );
        assert_eq!(
            request("unwrap src/app.rs:5:9"),
            Ok(SourceRequest::edit(SourceEdit {
                place: parse_place("src/app.rs:5:9").unwrap(),
                change: SourceChange::Unwrap { force: false },
                component: None,
            }))
        );
        assert_eq!(
            request("extract src/app.rs:5:9 --name HeroCard"),
            Ok(SourceRequest::edit(SourceEdit {
                place: parse_place("src/app.rs:5:9").unwrap(),
                change: SourceChange::ExtractComponent {
                    name: "HeroCard".into(),
                },
                component: None,
            }))
        );
        assert_eq!(request("components"), Ok(SourceRequest::ListComponents));

        // Invalid placements and props are rejected cleanly (including leading `+` / `-`).
        for bad in ["sideways", "+1", "-1", "+0", ""] {
            assert!(parse_placement(bad).is_err(), "must reject `{bad}`");
        }
        assert!(request("insert src/app.rs:5:9 --tag Node --at sideways").is_err());
        assert!(request("insert src/app.rs:5:9 --tag Node --at +1").is_err());
        assert!(request("insert src/app.rs:5:9 --tag Node --prop badprop").is_err());
        assert!(request("move src/app.rs:5:9 --to src/app.rs:9:9").is_err());
    }
}
