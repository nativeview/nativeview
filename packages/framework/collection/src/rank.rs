//! Places in an order people set by hand.
//!
//! A rank is a fraction written with the digits `0-9a-z`, so ranks sort as text and there is always room between two
//! of them. Moving a record writes one field of that record. If two people move the same record at once, the later
//! move wins as a whole, and nothing is there twice, as it could be with a list that deletes and inserts.
//!
//! The first digit says how many digits the whole part has. Adding records at an end therefore counts up or down
//! (`i0`, `i1`, … `iz`, `j00`) instead of making the rank longer each time.

const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
/// First digits below this stand for negative whole parts, longer ones first.
const ZERO: usize = 18;
/// The rank of the first record.
const FIRST: &str = "i0";

fn digit(byte: u8) -> Option<usize> {
    match byte {
        b'0'..=b'9' => Some(usize::from(byte - b'0')),
        b'a'..=b'z' => Some(usize::from(byte - b'a') + 10),
        _ => None,
    }
}

/// How many digits the whole part has after its first one.
const fn whole_digits(first: usize) -> usize {
    if first >= ZERO { first - ZERO + 1 } else { ZERO - first }
}

/// Splits a rank after its whole part. `None` if it is not a rank.
fn split(rank: &str) -> Option<(&str, &str)> {
    let bytes = rank.as_bytes();
    let whole = whole_digits(digit(*bytes.first()?)?) + 1;
    let valid = bytes.len() >= whole
        && bytes.iter().all(|byte| digit(*byte).is_some())
        && (bytes.len() == whole || bytes.last() != Some(&b'0'));
    valid.then(|| rank.split_at(whole))
}

pub(crate) fn is_rank(text: &str) -> bool {
    split(text).is_some()
}

/// The next whole part above or below. `None` at the end of the range, after more than 10^27 of them.
fn step(whole: &str, up: bool) -> Option<String> {
    let (last, wrapped) = if up { (b'z', b'0') } else { (b'0', b'z') };
    let mut bytes = whole.as_bytes().to_vec();
    let turns = bytes[1..].iter().rposition(|byte| *byte != last);
    let at = turns.map_or(0, |at| at + 1);
    let value = digit(bytes[at])?;
    let next = if up { value + 1 } else { value.checked_sub(1)? };
    bytes[at] = *DIGITS.get(next)?;
    if turns.is_none() {
        bytes.resize(whole_digits(next) + 1, wrapped);
    }
    bytes[at + 1..].fill(wrapped);
    String::from_utf8(bytes).ok()
}

/// Appends a fraction between `low` and `high` to `out`. Without `high` it is below one.
fn push_middle(out: &mut String, mut low: &[u8], mut high: Option<&[u8]>) {
    loop {
        let from = low.first().map_or(0, |byte| digit(*byte).unwrap_or(0));
        let to = high.map_or(DIGITS.len(), |high| {
            high.first().map_or(0, |byte| digit(*byte).unwrap_or(0))
        });
        low = low.get(1..).unwrap_or_default();
        if from == to {
            out.push(char::from(DIGITS[from]));
            high = high.map(|high| &high[1..]);
        } else if to - from > 1 {
            out.push(char::from(DIGITS[(from + to).div_ceil(2)]));
            return;
        } else if high.is_some_and(|high| high.len() > 1) {
            out.push(char::from(DIGITS[to]));
            return;
        } else {
            out.push(char::from(DIGITS[from]));
            high = None;
        }
    }
}

/// A rank after `low` and before `high`. Without one of them, the new rank is at that end.
///
/// `None` if there is nothing between them, because they are equal, in the wrong order, or not ranks.
///
/// ```rust
/// use nativeview_collection::rank_between;
///
/// let first = rank_between(None, None).unwrap();
/// let last = rank_between(Some(&first), None).unwrap();
/// let middle = rank_between(Some(&first), Some(&last)).unwrap();
/// assert!(first < middle && middle < last);
/// ```
#[must_use]
pub fn rank_between(low: Option<&str>, high: Option<&str>) -> Option<String> {
    let parts = |rank: Option<&str>| match rank {
        Some(rank) => split(rank).map(|(whole, rest)| Some((whole.to_owned(), rest.to_owned()))),
        None => Some(None),
    };
    let (low_parts, high_parts) = (parts(low)?, parts(high)?);
    match (low_parts, high_parts) {
        (None, None) => Some(FIRST.to_owned()),
        (None, Some((whole, rest))) => {
            if !rest.is_empty() {
                return Some(whole);
            }
            step(&whole, false)
        }
        (Some((whole, rest)), None) => step(&whole, true).or_else(|| {
            let mut out = whole;
            push_middle(&mut out, rest.as_bytes(), None);
            Some(out)
        }),
        (Some((low_whole, low_rest)), Some((high_whole, high_rest))) => {
            if low >= high {
                return None;
            }
            let mut out = low_whole;
            if out == high_whole {
                push_middle(&mut out, low_rest.as_bytes(), Some(high_rest.as_bytes()));
                return Some(out);
            }
            let next = step(&out, true)?;
            if high.is_some_and(|high| next.as_str() < high) {
                return Some(next);
            }
            push_middle(&mut out, low_rest.as_bytes(), None);
            Some(out)
        }
    }
}

/// `count` ranks in order between `low` and `high`, as short as the space allows.
#[must_use]
pub fn ranks_between(low: Option<&str>, high: Option<&str>, count: usize) -> Option<Vec<String>> {
    let mut out = Vec::with_capacity(count);
    push_between(low, high, count, &mut out)?;
    Some(out)
}

fn push_between(
    low: Option<&str>,
    high: Option<&str>,
    count: usize,
    out: &mut Vec<String>,
) -> Option<()> {
    if count == 0 {
        return Some(());
    }
    if high.is_none() {
        // Counting up keeps them short.
        for _ in 0..count {
            let low = out.last().map(String::as_str).or(low);
            out.push(rank_between(low, None)?);
        }
        return Some(());
    }
    let middle = rank_between(low, high)?;
    let before = out.len();
    let mut below = count / 2;
    if push_between(low, Some(&middle), below, out).is_none() {
        // The middle is close to the least rank there is. Above it, there is always room.
        out.truncate(before);
        below = 0;
    }
    out.push(middle.clone());
    push_between(Some(&middle), high, count - below - 1, out)
}

#[cfg(test)]
mod tests {
    use super::{is_rank, rank_between, ranks_between, step};

    #[test]
    fn whole_parts_count_through_every_change_of_length() {
        for (low, high) in [
            ("i0", "i1"),
            ("iz", "j00"),
            ("j0z", "j10"),
            ("jzz", "k000"),
            ("hz", "i0"),
            ("h0", "h1"),
            ("gzz", "h0"),
            ("g00", "g01"),
            ("fzzz", "g00"),
        ] {
            assert!(low < high);
            assert_eq!(step(low, true).as_deref(), Some(high), "after {low}");
            assert_eq!(step(high, false).as_deref(), Some(low), "before {high}");
        }
        assert_eq!(step(&format!("z{}", "z".repeat(18)), true), None);
        assert_eq!(step(&"0".repeat(19), false), None);
    }

    #[test]
    fn only_ranks_are_ranks() {
        for good in ["i0", "iz", "j00", "hz", "i01", "i0i", "gzz5"] {
            assert!(is_rank(good), "{good}");
        }
        for bad in ["", "i", "j0", "i0A", "i0 ", "i00", "i0é", "I0", "-", "g0"] {
            assert!(!is_rank(bad), "{bad}");
        }
        assert_eq!(rank_between(Some("nope!"), None), None);
        assert_eq!(rank_between(Some("i1"), Some("i1")), None);
        assert_eq!(rank_between(Some("i2"), Some("i1")), None);
    }

    #[test]
    fn there_is_always_room_and_the_order_holds() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut ranks: Vec<String> = Vec::new();
        for _ in 0..5_000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let at = (seed % (ranks.len() as u64 + 1)) as usize;
            let low = at.checked_sub(1).map(|low| ranks[low].as_str());
            let high = ranks.get(at).map(String::as_str);
            let rank = rank_between(low, high).unwrap();
            assert!(is_rank(&rank), "{rank}");
            assert!(low.is_none_or(|low| low < rank.as_str()), "{low:?} {rank}");
            assert!(high.is_none_or(|high| rank.as_str() < high), "{rank} {high:?}");
            ranks.insert(at, rank);
        }
        let longest = ranks.iter().map(String::len).max().unwrap();
        assert!(longest <= 16, "{longest}");
    }

    #[test]
    fn adding_at_an_end_stays_short() {
        let (mut last, mut first) = ("i0".to_owned(), "i0".to_owned());
        for _ in 0..50_000 {
            last = rank_between(Some(&last), None).unwrap();
            first = rank_between(None, Some(&first)).unwrap();
        }
        assert!(last.len() <= 5 && first.len() <= 5, "{last} {first}");
    }

    #[test]
    fn inserting_at_one_spot_grows_slowly() {
        let (low, mut high) = ("i0".to_owned(), "i1".to_owned());
        for _ in 0..500 {
            high = rank_between(Some(&low), Some(&high)).unwrap();
        }
        assert!(high.len() <= 110, "{}", high.len());
    }

    #[test]
    fn many_ranks_fit_just_above_the_least_one() {
        let least = "0".repeat(19);
        assert_eq!(ranks_between(None, Some(&least), 1), None);
        for high in [format!("{least}1"), format!("{least}01"), format!("{}1", "0".repeat(18))] {
            for count in [1, 2, 3, 100] {
                let ranks = ranks_between(None, Some(&high), count).unwrap();
                assert_eq!(ranks.len(), count);
                assert!(ranks.is_sorted_by(|a, b| a < b), "{ranks:?}");
                assert!(ranks.iter().all(|rank| is_rank(rank) && *rank < high), "{ranks:?} {high}");
            }
        }
    }

    #[test]
    fn many_ranks_fit_between_two() {
        for (low, high) in [
            (None, None),
            (Some("i0"), None),
            (None, Some("i0")),
            (Some("i0"), Some("i1")),
            (Some("i0"), Some("i01")),
            (Some("hz"), Some("i0")),
        ] {
            for count in [0, 1, 2, 7, 1_000] {
                let ranks = ranks_between(low, high, count).unwrap();
                assert_eq!(ranks.len(), count);
                assert!(ranks.is_sorted_by(|a, b| a < b));
                assert!(ranks.iter().all(|rank| is_rank(rank)));
                assert!(ranks.first().is_none_or(|rank| low.is_none_or(|low| low < rank.as_str())));
                assert!(ranks.last().is_none_or(|rank| high.is_none_or(|high| rank.as_str() < high)));
                assert!(ranks.iter().all(|rank| rank.len() <= 8), "{low:?} {high:?} {count}");
            }
        }
    }
}
