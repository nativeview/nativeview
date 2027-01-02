//! Deterministic A/B/B/A trial scheduling, SplitMix64 PRNG, and shell-word command parsing.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Deterministic SplitMix64 PRNG used for block orientation randomization and seeded bootstrap.
///
/// Avoids any external RNG dependency and produces identical sequences across platforms.
#[derive(Debug, Clone, Copy)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    /// Creates a new generator from a 64-bit seed.
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Derives a child seed by mixing an ASCII label into `base_seed` via SplitMix64 avalanche.
    pub fn derive_seed(base_seed: u64, label: &str) -> u64 {
        let mut acc = base_seed ^ 0x9e37_79b9_7f4a_7c15;
        for &byte in label.as_bytes() {
            acc = acc.wrapping_add(u64::from(byte).wrapping_add(0x9e37_79b9_7f4a_7c15));
            acc = Self::avalanche(acc);
        }
        acc
    }

    #[inline]
    const fn avalanche(mut z: u64) -> u64 {
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Generates the next pseudo-random `u64`.
    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        Self::avalanche(self.state)
    }

    /// Generates an unbiased `usize` in `0..bound` (returns `0` if `bound <= 1`).
    #[inline]
    pub fn next_usize(&mut self, bound: usize) -> usize {
        if bound <= 1 {
            return 0;
        }
        let b = bound as u64;
        let threshold = b.wrapping_neg() % b;
        loop {
            let r = self.next_u64();
            if r >= threshold {
                return (r % b) as usize;
            }
        }
    }

    /// Generates an unbiased boolean using the top bit of SplitMix64 output.
    #[inline]
    pub fn next_bool(&mut self) -> bool {
        (self.next_u64() >> 63) != 0
    }
}

/// Which benchmark variant is executed in a trial slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum BenchSide {
    A,
    B,
}

impl BenchSide {
    /// Returns `"A"` or `"B"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
        }
    }
}

impl fmt::Display for BenchSide {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Counterbalanced 4-slot block order (`A, B, B, A` or `B, A, A, B`).
///
/// Both orientations place variant A and variant B at equal average time index (`1.5`), so any
/// linear thermal drift or clock ramp cancels identically within every single block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum BlockOrientation {
    Abba,
    Baab,
}

impl BlockOrientation {
    /// Returns the exact 4-slot execution sequence for this block.
    pub const fn slots(self) -> [BenchSide; 4] {
        match self {
            Self::Abba => [BenchSide::A, BenchSide::B, BenchSide::B, BenchSide::A],
            Self::Baab => [BenchSide::B, BenchSide::A, BenchSide::A, BenchSide::B],
        }
    }

    /// Returns `"ABBA"` or `"BAAB"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Abba => "ABBA",
            Self::Baab => "BAAB",
        }
    }
}

impl fmt::Display for BlockOrientation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One planned trial in the warmup + measured execution schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledTrial {
    /// Zero-based sequential execution index across warmup and measured trials.
    pub run_index: usize,
    /// Zero-based block index (warmup blocks are indexed `0..warmup_blocks`; measured blocks `0..blocks`).
    pub block_index: usize,
    /// Slot index within the 4-trial block (`0..4`).
    pub slot_in_block: usize,
    /// `true` for warmup trials excluded from statistical analysis.
    pub is_warmup: bool,
    /// Orientation of the enclosing 4-trial block (`ABBA` or `BAAB`).
    pub orientation: BlockOrientation,
    /// BenchSide (`A` = baseline, `B` = candidate) executed in this slot.
    pub variant: BenchSide,
}

/// Builds the complete deterministic warmup + measured A/B/B/A trial schedule.
///
/// When `randomize_blocks` is `false`, every block executes in `A, B, B, A` order.
/// When `randomize_blocks` is `true`, each block independently selects `ABBA` or `BAAB`
/// using `SplitMix64::new(seed)` so quadratic or periodic drift is also unbiased.
pub fn build_schedule(
    warmup_blocks: usize,
    measured_blocks: usize,
    randomize_blocks: bool,
    seed: u64,
) -> Vec<ScheduledTrial> {
    let mut rng = SplitMix64::new(SplitMix64::derive_seed(seed, "schedule"));
    let total_blocks = warmup_blocks.saturating_add(measured_blocks);
    let mut schedule = Vec::with_capacity(total_blocks.saturating_mul(4));
    let mut run_index = 0usize;

    for block_index in 0..warmup_blocks {
        let orientation = if randomize_blocks && rng.next_bool() {
            BlockOrientation::Baab
        } else {
            BlockOrientation::Abba
        };
        for (slot_in_block, variant) in orientation.slots().into_iter().enumerate() {
            schedule.push(ScheduledTrial {
                run_index,
                block_index,
                slot_in_block,
                is_warmup: true,
                orientation,
                variant,
            });
            run_index += 1;
        }
    }

    for block_index in 0..measured_blocks {
        let orientation = if randomize_blocks && rng.next_bool() {
            BlockOrientation::Baab
        } else {
            BlockOrientation::Abba
        };
        for (slot_in_block, variant) in orientation.slots().into_iter().enumerate() {
            schedule.push(ScheduledTrial {
                run_index,
                block_index,
                slot_in_block,
                is_warmup: false,
                orientation,
                variant,
            });
            run_index += 1;
        }
    }

    schedule
}

/// Parsed direct-exec command specification (program + arguments, never wrapped in `/bin/sh`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
}

impl CommandSpec {
    /// Parses a POSIX-style command string into `(program, args)` and appends `extra_args`.
    ///
    /// Direct execution without a shell wrapper guarantees `perf_event_open` and `wait4`
    /// measure the benchmark executable itself rather than `/bin/sh` startup overhead.
    pub fn parse(cmdline: &str, extra_args: &[String]) -> Result<Self, String> {
        let mut words = split_shell_words(cmdline)?;
        if words.is_empty() {
            return Err("command string must not be empty".to_owned());
        }
        let program = words.remove(0);
        if program.is_empty() {
            return Err("command program must not be empty".to_owned());
        }
        words.extend(extra_args.iter().cloned());
        Ok(Self {
            program,
            args: words,
        })
    }

    /// Formats the command for display in reports.
    pub fn display_command(&self) -> String {
        let mut out = quote_if_needed(&self.program);
        for arg in &self.args {
            out.push(' ');
            out.push_str(&quote_if_needed(arg));
        }
        out
    }
}

fn quote_if_needed(word: &str) -> String {
    if !word.is_empty()
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'-' | b'_' | b'=' | b':' | b','))
    {
        return word.to_owned();
    }
    let escaped = word.replace('\'', "'\\''");
    format!("'{escaped}'")
}

/// Splits a command string following POSIX single-quote, double-quote, and backslash rules.
pub fn split_shell_words(input: &str) -> Result<Vec<String>, String> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum State {
        Unquoted,
        SingleQuoted,
        DoubleQuoted,
    }

    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut state = State::Unquoted;
    let mut chars = input.chars();

    while let Some(ch) = chars.next() {
        match state {
            State::Unquoted => match ch {
                c if c.is_whitespace() => {
                    if in_word {
                        words.push(std::mem::take(&mut current));
                        in_word = false;
                    }
                }
                '\'' => {
                    in_word = true;
                    state = State::SingleQuoted;
                }
                '"' => {
                    in_word = true;
                    state = State::DoubleQuoted;
                }
                '\\' => {
                    in_word = true;
                    if let Some(escaped) = chars.next() {
                        current.push(escaped);
                    } else {
                        return Err("trailing backslash escape in command string".to_owned());
                    }
                }
                other => {
                    in_word = true;
                    current.push(other);
                }
            },
            State::SingleQuoted => {
                if ch == '\'' {
                    state = State::Unquoted;
                } else {
                    current.push(ch);
                }
            }
            State::DoubleQuoted => match ch {
                '"' => {
                    state = State::Unquoted;
                }
                '\\' => {
                    let Some(escaped) = chars.next() else {
                        return Err("unterminated escape inside double-quoted string".to_owned());
                    };
                    if matches!(escaped, '"' | '\\' | '$' | '`') {
                        current.push(escaped);
                    } else {
                        current.push('\\');
                        current.push(escaped);
                    }
                }
                other => current.push(other),
            },
        }
    }

    match state {
        State::Unquoted => {
            if in_word {
                words.push(current);
            }
            Ok(words)
        }
        State::SingleQuoted => Err("unterminated single quote in command string".to_owned()),
        State::DoubleQuoted => Err("unterminated double quote in command string".to_owned()),
    }
}
