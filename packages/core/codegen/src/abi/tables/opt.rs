//! `OptEncoding` as spelled by each host runtime's enum.

use nativeview_abi::table::OptEncoding;

/// `(encoding, C, Swift / Dart, TypeScript, Java)`.
type Row = (
    OptEncoding,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

const NAMES: [Row; 6] = [
    (
        OptEncoding::Required,
        "NV_OPT_REQUIRED",
        "required",
        "Required",
        "REQUIRED",
    ),
    (
        OptEncoding::ZeroNiche,
        "NV_OPT_ZERO_NICHE",
        "zeroNiche",
        "ZeroNiche",
        "ZERO_NICHE",
    ),
    (
        OptEncoding::Bit0Present,
        "NV_OPT_BIT0_PRESENT",
        "bit0Present",
        "Bit0Present",
        "BIT0_PRESENT",
    ),
    (
        OptEncoding::PlusOne,
        "NV_OPT_PLUS_ONE",
        "plusOne",
        "PlusOne",
        "PLUS_ONE",
    ),
    (
        OptEncoding::TagXor,
        "NV_OPT_TAG_XOR",
        "tagXor",
        "TagXor",
        "TAG_XOR",
    ),
    (
        OptEncoding::WideBit,
        "NV_OPT_WIDE_BIT",
        "wideBit",
        "WideBit",
        "WIDE_BIT",
    ),
];

fn row(o: OptEncoding) -> Row {
    NAMES[o as usize]
}

/// Returns the C `NvOptEncoding` enumerator name for `o`.
pub fn c(o: &OptEncoding) -> &'static str {
    row(*o).1
}
/// Returns the Swift `OptEncoding` case name for `o`.
pub fn swift(o: &OptEncoding) -> &'static str {
    row(*o).2
}
/// Returns the Java `OptEncoding` constant name for `o`.
pub fn java(o: &OptEncoding) -> &'static str {
    row(*o).4
}
/// Returns the TypeScript `OptEncoding` member name for `o`.
pub fn ts(o: &OptEncoding) -> &'static str {
    row(*o).3
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_are_indexed_by_discriminant() {
        for (i, row) in super::NAMES.iter().enumerate() {
            assert_eq!(row.0 as usize, i);
        }
    }
}
