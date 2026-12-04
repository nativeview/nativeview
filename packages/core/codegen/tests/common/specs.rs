#![allow(dead_code)]

use nativeview_codegen::{parse_hybrid_rust_spec, HybridFileSpec};

pub const EMBEDDED_SWITCH_SPEC: &str = r#"
/**
 * Copyright (c) Meta Platforms, Inc. and affiliates.
 * @flow strict-local
 */
import type {ViewProps} from '../../../../../Libraries/Components/View/ViewPropTypes';
import type {ColorValue} from '../../../../../Libraries/StyleSheet/StyleSheet';
import type {BubblingEventHandler, Int32, WithDefault} from '../../../../../Libraries/Types/CodegenTypes';
import codegenNativeCommands from '../../../../../Libraries/Utilities/codegenNativeCommands';
import codegenNativeComponent from '../../../../../Libraries/Utilities/codegenNativeComponent';

type NativeSwitchChangeEvent = Readonly<{
  value: boolean,
  target: Int32,
}>;

type SwitchNativeProps = Readonly<{
  ...ViewProps,
  disabled?: WithDefault<boolean, false>,
  value?: WithDefault<boolean, false>,
  tintColor?: ?ColorValue,
  onTintColor?: ?ColorValue,
  thumbTintColor?: ?ColorValue,
  onChange?: ?BubblingEventHandler<NativeSwitchChangeEvent>,
}>;

interface NativeCommands {
  readonly setValue: (viewRef: React.ElementRef<ComponentType>, value: boolean) => void;
}

export const Commands: NativeCommands = codegenNativeCommands<NativeCommands>({
  supportedCommands: ['setValue'],
});

export default codegenNativeComponent<SwitchNativeProps>('Switch', {
  paperComponentName: 'RCTSwitch',
  excludedPlatforms: ['android'],
  interfaceOnly: true,
}) as ComponentType;
"#;

pub fn assert_balanced_delimiters(label: &str, code: &str) {
    let mut braces = 0i32;
    let mut parens = 0i32;
    let mut in_single = false;
    let mut in_double = false;
    let mut in_line_comment = false;
    let mut in_block_comment = false;
    let chars: Vec<char> = code.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();

        if in_line_comment {
            if c == '\n' {
                in_line_comment = false;
            }
            i += 1;
            continue;
        }
        if in_block_comment {
            if c == '*' && next == Some('/') {
                in_block_comment = false;
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if in_single {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == '\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == '"' {
                in_double = false;
            }
            i += 1;
            continue;
        }

        if c == '/' && next == Some('/') {
            in_line_comment = true;
            i += 2;
            continue;
        }
        if c == '/' && next == Some('*') {
            in_block_comment = true;
            i += 2;
            continue;
        }
        if c == '\'' && !label.ends_with(".rs") {
            in_single = true;
            i += 1;
            continue;
        }
        if c == '"' {
            in_double = true;
            i += 1;
            continue;
        }

        match c {
            '{' => braces += 1,
            '}' => braces -= 1,
            '(' => parens += 1,
            ')' => parens -= 1,
            _ => {}
        }
        assert!(braces >= 0, "{label}: negative brace balance near char {i}");
        assert!(parens >= 0, "{label}: negative paren balance near char {i}");
        i += 1;
    }

    assert_eq!(braces, 0, "{label}: unbalanced curly braces");
    assert_eq!(parens, 0, "{label}: unbalanced parentheses");
}

pub const COUNTER_CARD_HYBRID_SPEC: &str = r#"
#[nativeview_hybrid_spec(namespace = "io.github.nativeview.components")]
pub mod counter_card {
    #[nv_hybrid_enum]
    #[repr(u32)]
    pub enum CounterVariant {
        Solid = 0,
        Outline = 1,
        Ghost = 2,
    }

    #[nv_hybrid_struct]
    pub struct CounterBadge {
        pub label: String,
        pub priority: i32,
    }

    /// Interactive counter card rendered natively by NV.
    #[nv_hybrid_view(name = "NvCounterCard", symbol = "nv_get_interface_counter_card")]
    pub trait NvCounterCardSpec {
        /// Initial counter value.
        #[prop(default = 0)]
        fn initial_count(&self) -> i32;

        /// Optional accent tint color.
        #[prop]
        fn accent_color(&self) -> Option<String>;

        /// Visual button style variant.
        #[prop(default = CounterVariant::Solid)]
        fn variant(&self) -> CounterVariant;

        #[prop(default = 1.0)]
        fn step_scale(&self) -> f32;

        #[prop(default = false)]
        fn disabled(&self) -> bool;

        #[prop]
        fn badge(&self) -> Option<CounterBadge>;

        /// Emitted whenever the counter value changes.
        #[event]
        fn on_count_change(&self, count: i32, delta: i32);

        #[event]
        fn on_reset(&self);

        fn set_count(&self, value: i32);
    }
}
"#;

pub fn counter_card_hybrid_spec() -> HybridFileSpec {
    parse_hybrid_rust_spec(COUNTER_CARD_HYBRID_SPEC).expect("parse counter_card_hybrid_spec")
}
