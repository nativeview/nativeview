use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_style_syntax::{parse_classes, parse_css_theme};

const TYPICAL_CLASSES: &str = "flex flex-col gap-4 p-6 bg-card text-card-foreground \
    border border-border-subtle rounded-xl shadow-md \
    hover:bg-accent/50 focus-visible:outline-2 focus-visible:outline-ring \
    dark:bg-surface md:flex-row md:items-center @md/sidebar:grid-cols-3 ios:pt-safe";

const COMPLEX_CLASSES: &str = "group @container/card relative flex items-center justify-between \
    w-full max-w-2xl min-h-[48px] px-4 py-2.5 -mt-2 z-20 \
    bg-[oklch(0.65_0.22_260)] text-primary-foreground font-semibold text-sm leading-tight \
    rounded-lg corner-squircle ring-2 ring-ring/40 ring-offset-2 ring-offset-background \
    dark:md:group-hover:bg-primary/80 data-[state=open]:opacity-100 \
    @[420px]/card:translate-x-2 motion-reduce:transition-none transition-colors duration-150 ease-out";

const SAMPLE_THEME_CSS: &str = r#"
@import "tailwindcss";
@custom-variant dark (&:is(.dark *));

@theme inline {
    --color-background: var(--background);
    --color-foreground: var(--foreground);
    --color-primary: var(--primary);
    --color-accent: light-dark(#2563eb, oklch(0.75 0.19 260));
    --color-hover: color-mix(in oklch, var(--primary) 85%, white);
    --radius-sm: calc(var(--radius) - 4px);
    --radius-md: 0.5rem;
    --spacing-card: 16px;
    --font-sans: "Inter", -apple-system, BlinkMacSystemFont, sans-serif;
}

:root {
    --background: oklch(1 0 0);
    --foreground: oklch(0.145 0 0);
    --primary: oklch(0.205 0 0);
    --radius: 0.625rem;
}

.dark {
    --background: oklch(0.145 0 0);
    --foreground: oklch(0.985 0 0);
    --primary: oklch(0.922 0 0);
}

@layer theme {
    :root {
        @variant light { --surface: #ffffff; }
        @variant dark { --surface: #0b1120; }
    }
}
"#;

fn bench_style_syntax(c: &mut Criterion) {
    c.bench_function("style_syntax_parse_classes_typical", |b| {
        b.iter(|| {
            let parsed = parse_classes(black_box(TYPICAL_CLASSES));
            black_box(parsed).ok();
        });
    });

    c.bench_function("style_syntax_parse_classes_complex", |b| {
        b.iter(|| {
            let parsed = parse_classes(black_box(COMPLEX_CLASSES));
            black_box(parsed).ok();
        });
    });

    c.bench_function("style_syntax_parse_css_theme", |b| {
        b.iter(|| {
            let parsed = parse_css_theme(black_box(SAMPLE_THEME_CSS));
            black_box(parsed).ok();
        });
    });
}

criterion_group!(benches, bench_style_syntax);
criterion_main!(benches);
