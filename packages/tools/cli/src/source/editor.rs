//! Opens a place in the developer's editor.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Editors looked for on `PATH` when no variable names one.
const EDITORS: [&str; 7] = [
    "zed",
    "cursor",
    "code",
    "windsurf",
    "subl",
    "rustrover",
    "idea",
];

/// Opens the file `path` in the editor named by `NV_EDITOR`, `VISUAL` or `EDITOR`, else in the first
/// one installed.
pub(super) fn open(path: &Path, line: u32, col: u32) -> Result<(), String> {
    let installed = |name: &str| installed(name, &std::env::var_os("PATH").unwrap_or_default());
    let named = ["NV_EDITOR", "VISUAL", "EDITOR"]
        .into_iter()
        .filter_map(|v| std::env::var(v).ok());
    let (program, args) = named
        .map(|editor| split(&editor, Path::is_file))
        .chain(
            EDITORS
                .into_iter()
                .filter(|name| installed(name).is_some())
                .map(|name| vec![name.to_owned()]),
        )
        .find_map(|editor| command(&editor, path, line, col))
        .ok_or("no editor found: set NV_EDITOR, for example to `code` or `zed`")?;
    let mut child = Command::new(installed(&program).unwrap_or_else(|| PathBuf::from(&program)))
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot start `{program}`: {e}"))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// The file that runs when `name` is typed in a terminal. Windows adds an extension to the name,
/// and most editors install a script there, which only starts under its full name.
fn installed(name: &str, path_var: &OsStr) -> Option<PathBuf> {
    let extensions: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    std::env::split_paths(path_var)
        .flat_map(|dir| {
            extensions
                .iter()
                .map(move |ext| dir.join(format!("{name}{ext}")))
        })
        .find(|path| path.is_file())
}

/// Program and arguments in the value of a variable such as `EDITOR`. Quotes hold a word together.
/// Without quotes a program path may still have spaces: it is the longest start of the value that
/// `is_program`.
fn split(value: &str, is_program: impl Fn(&Path) -> bool) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut quote = None;
    let mut open = false;
    for c in value.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => {
                quote = Some(c);
                if !open {
                    words.push(String::new());
                    open = true;
                }
            }
            (None, c) if c.is_whitespace() => open = false,
            (_, c) => {
                if !open {
                    words.push(String::new());
                    open = true;
                }
                words.last_mut().expect("a word is open").push(c);
            }
        }
    }
    if !value.contains(['"', '\''])
        && let Some(count) = (2..=words.len())
            .rev()
            .find(|&n| is_program(Path::new(&words[..n].join(" "))))
    {
        let program = words.drain(..count).collect::<Vec<_>>().join(" ");
        words.insert(0, program);
    }
    words
}

/// The program and arguments that open the file `path` with `editor`. `None` for an
/// editor that runs in a terminal, which a window cannot open.
fn command(editor: &[String], path: &Path, line: u32, col: u32) -> Option<(String, Vec<String>)> {
    let (program, args) = editor.split_first()?;
    let raw_name = program.rsplit(['/', '\\']).next()?;
    let name = [".exe", ".cmd", ".bat"]
        .iter()
        .find_map(|ext| {
            let cut = raw_name.len().checked_sub(ext.len())?;
            raw_name
                .get(cut..)
                .filter(|tail| tail.eq_ignore_ascii_case(ext))
                .map(|_| &raw_name[..cut])
        })
        .unwrap_or(raw_name);
    let eq_any = |choices: &[&str]| choices.iter().any(|c| name.eq_ignore_ascii_case(c));
    let path = path.display();
    let mut out = args.to_vec();
    if eq_any(&["code", "code-insiders", "codium", "vscodium", "cursor", "windsurf", "positron"]) {
        out.extend(["--goto".to_owned(), format!("{path}:{line}:{col}")]);
    } else if eq_any(&["zed", "zeditor", "subl", "sublime_text"]) {
        out.push(format!("{path}:{line}:{col}"));
    } else if eq_any(&["idea", "rustrover", "clion", "webstorm", "studio"]) {
        out.extend([
            "--line".to_owned(),
            line.to_string(),
            "--column".to_owned(),
            col.to_string(),
            path.to_string(),
        ]);
    } else if name.eq_ignore_ascii_case("xed") {
        out.extend(["--line".to_owned(), line.to_string(), path.to_string()]);
    } else if name.eq_ignore_ascii_case("mate") {
        out.extend([
            "--line".to_owned(),
            format!("{line}:{col}"),
            path.to_string(),
        ]);
    } else if name.eq_ignore_ascii_case("emacsclient") {
        out.extend([format!("+{line}:{col}"), path.to_string()]);
    } else if eq_any(&["gvim", "mvim"]) {
        out.extend([format!("+call cursor({line},{col})"), path.to_string()]);
    } else {
        return None;
    }
    Some((program.clone(), out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_where(editor: &str, is_program: impl Fn(&Path) -> bool) -> Option<String> {
        let (program, args) = command(&split(editor, is_program), Path::new("/w/a.rs"), 7, 3)?;
        Some([vec![program], args].concat().join("|"))
    }

    fn run(editor: &str) -> Option<String> {
        run_where(editor, |_| false)
    }

    #[test]
    fn each_editor_gets_the_line_the_way_it_reads_it() {
        assert_eq!(run("code").unwrap(), "code|--goto|/w/a.rs:7:3");
        assert_eq!(run("zed").unwrap(), "zed|/w/a.rs:7:3");
        assert_eq!(
            run("rustrover").unwrap(),
            "rustrover|--line|7|--column|3|/w/a.rs"
        );
        assert_eq!(run("xed").unwrap(), "xed|--line|7|/w/a.rs");
        assert_eq!(run("mvim").unwrap(), "mvim|+call cursor(7,3)|/w/a.rs");
    }

    #[test]
    fn arguments_and_paths_with_spaces_are_kept() {
        assert_eq!(
            run("code --wait -n").unwrap(),
            "code|--wait|-n|--goto|/w/a.rs:7:3"
        );
        let subl = "/Applications/Sublime Text.app/Contents/SharedSupport/bin/subl";
        let expected = format!("{subl}|-w|/w/a.rs:7:3");
        assert_eq!(
            run_where(&format!("{subl} -w"), |p| p == Path::new(subl)),
            Some(expected.clone())
        );
        for quoted in [
            format!("\"{subl}\" -w"),
            format!("'{subl}' -w"),
            format!("  \"{subl}\"   '-w' "),
        ] {
            assert_eq!(run(&quoted), Some(expected.clone()), "{quoted}");
        }
        assert_eq!(
            split("code --reuse-window \"\"", |_| false),
            ["code", "--reuse-window", ""]
        );
    }

    #[test]
    fn windows_names_are_recognized() {
        let code = r"C:\Program Files\Microsoft VS Code\Code.exe";
        assert_eq!(
            run(&format!("\"{code}\"")),
            Some(format!("{code}|--goto|/w/a.rs:7:3"))
        );
        assert_eq!(run("ZED.EXE").unwrap(), "ZED.EXE|/w/a.rs:7:3");
        assert_eq!(
            run("idea.bat").unwrap(),
            "idea.bat|--line|7|--column|3|/w/a.rs"
        );
    }

    #[test]
    fn terminal_editors_are_passed_over() {
        for editor in ["vim", "nvim", "nano", "/usr/bin/vi", "", "  ", "\"\""] {
            assert_eq!(run(editor), None, "{editor:?}");
        }
    }

    #[test]
    fn a_program_is_found_on_the_path() {
        let dir = std::env::temp_dir().join(format!("nv-editor-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(if cfg!(windows) {
            "nvedit.cmd"
        } else {
            "nvedit"
        });
        std::fs::write(&file, "").unwrap();
        let path_var = std::env::join_paths([Path::new("/no/such/folder"), &dir]).unwrap();
        assert_eq!(installed("nvedit", &path_var), Some(file));
        assert_eq!(installed("nvedi", &path_var), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
