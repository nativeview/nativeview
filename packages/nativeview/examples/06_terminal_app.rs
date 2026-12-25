//! A counter in the terminal: `cargo run -p nativeview --example 06_terminal_app --features tui,ui`.
//! `Tab` moves the focus, `Enter` presses, `Ctrl+C` quits.

use nativeview::prelude::*;
use nativeview::tui::{run_reactive_app, TuiAppOptions};

fn counter() -> impl View {
    let count = Signal::new(0);
    view! {
        ThemeProvider(theme: Theme::DARK.with_platform_look(PlatformLook::Terminal)) {
            Col {
                Text(move || format!("Count: {}", count.get()))
                NativeButton(label: "Increment", on_press: move |()| count.set(count.get() + 1))
            }
        }
    }
}

fn main() -> Result<(), String> {
    let options = TuiAppOptions {
        title: Some("Counter".to_owned()),
        ..TuiAppOptions::default()
    };
    run_reactive_app(options, counter)
}
