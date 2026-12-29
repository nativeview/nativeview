//! How many typing errors lie between two words.

/// The longest word that is compared; nobody types a longer one with an error and expects it to be found.
pub(crate) const LONGEST: usize = 48;

/// The fewest errors (a letter missing, added, changed, or two swapped) that turn `typed` into `word`, or into the
/// beginning of `word` with `open`; `None` for more than `most`.
#[must_use]
pub fn errors(typed: &[char], word: &str, most: usize, open: bool) -> Option<usize> {
    let columns = typed.len();
    if columns == 0 || columns > LONGEST {
        return None;
    }
    let mut before = [0_usize; LONGEST + 1];
    let mut above = [0_usize; LONGEST + 1];
    let mut row = [0_usize; LONGEST + 1];
    for (at, cell) in above.iter_mut().enumerate() {
        *cell = at;
    }
    let mut best = if open { above[columns] } else { usize::MAX };
    let mut last = '\0';
    let mut length = 0;
    for (line, letter) in word.chars().enumerate() {
        length = line + 1;
        row[0] = length;
        let mut least = row[0];
        for column in 1..=columns {
            let changed = above[column - 1] + usize::from(typed[column - 1] != letter);
            let mut cell = changed.min(above[column] + 1).min(row[column - 1] + 1);
            if line > 0 && column > 1 && typed[column - 1] == last && typed[column - 2] == letter {
                cell = cell.min(before[column - 2] + 1);
            }
            row[column] = cell;
            least = least.min(cell);
        }
        if open {
            best = best.min(row[columns]);
        }
        if least > most {
            return (best <= most).then_some(best);
        }
        before = above;
        above = row;
        last = letter;
        if open && length > columns + most {
            break;
        }
    }
    if !open {
        best = if length == 0 { columns } else { above[columns] };
    }
    (best <= most).then_some(best)
}

#[cfg(test)]
mod tests {
    use super::errors;

    fn of(typed: &str, word: &str, most: usize, open: bool) -> Option<usize> {
        errors(&typed.chars().collect::<Vec<_>>(), word, most, open)
    }

    #[test]
    fn one_error_of_each_sort() {
        for typed in ["licht", "lcht", "liicht", "lixht", "lciht"] {
            assert_eq!(
                of(typed, "licht", 1, false),
                Some(usize::from(typed != "licht")),
                "{typed}"
            );
        }
        assert_eq!(of("lxxht", "licht", 1, false), None);
        assert_eq!(of("lxxht", "licht", 2, false), Some(2));
        assert_eq!(of("", "licht", 2, false), None);
    }

    #[test]
    fn the_beginning_is_enough_while_somebody_types() {
        assert_eq!(of("reklae", "erklaerung", 1, true), Some(1));
        assert_eq!(of("reklae", "erklaerung", 1, false), None);
        assert_eq!(of("erklar", "erklaerung", 1, true), Some(1));
        assert_eq!(of(&"x".repeat(60), "x", 2, true), None);
    }

    /// The textbook definition, slow and plain.
    fn slow(a: &[char], b: &[char]) -> usize {
        let mut d = vec![vec![0; b.len() + 1]; a.len() + 1];
        for i in 0..=a.len() {
            for j in 0..=b.len() {
                d[i][j] = if i == 0 || j == 0 {
                    i + j
                } else {
                    let mut best = (d[i - 1][j] + 1)
                        .min(d[i][j - 1] + 1)
                        .min(d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]));
                    if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                        best = best.min(d[i - 2][j - 2] + 1);
                    }
                    best
                };
            }
        }
        d[a.len()][b.len()]
    }

    #[test]
    fn the_same_as_the_textbook_for_every_short_word() {
        let words: Vec<Vec<char>> = (0..5_u32)
            .flat_map(|length| {
                (0..3_u32.pow(length)).map(move |n| {
                    (0..length)
                        .map(|at| ['a', 'b', 'c'][(n / 3_u32.pow(at) % 3) as usize])
                        .collect()
                })
            })
            .collect();
        for a in words.iter().filter(|a| !a.is_empty()) {
            for b in &words {
                let word: String = b.iter().collect();
                let whole = slow(a, b);
                assert_eq!(
                    errors(a, &word, 2, false),
                    Some(whole).filter(|&n| n <= 2),
                    "{a:?} {b:?}"
                );
                let begun = (0..=b.len())
                    .map(|n| slow(a, &b[..n]))
                    .min()
                    .unwrap_or(usize::MAX);
                assert_eq!(
                    errors(a, &word, 2, true),
                    Some(begun).filter(|&n| n <= 2),
                    "{a:?} {b:?} open"
                );
            }
        }
    }
}
