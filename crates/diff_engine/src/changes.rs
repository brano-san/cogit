use imara_diff::{Algorithm, Diff, Hunk, InternedInput};

pub(crate) fn aligned_replacements<T>(input: &InternedInput<T>) -> Option<u32> {
    let len = input.before.len();
    let distinct = input.interner.num_tokens() as usize;
    if len != input.after.len() || distinct < len {
        return None;
    }
    let replacements = input
        .before
        .iter()
        .zip(&input.after)
        .filter(|(a, b)| a != b)
        .count();
    (distinct - len == replacements).then_some(replacements as u32)
}

pub(crate) fn changes<T: AsRef<[u8]>, R>(
    input: &InternedInput<T>,
    algorithm: Algorithm,
    mut map: impl FnMut(Hunk) -> R,
) -> Vec<R> {
    if matches!(algorithm, Algorithm::Histogram) && aligned_replacements(input).is_some() {
        let mut edits = Vec::new();
        let mut at = 0;
        while at < input.before.len() {
            if input.before[at] == input.after[at] {
                at += 1;
                continue;
            }
            let start = at;
            while at < input.before.len() && input.before[at] != input.after[at] {
                at += 1;
            }
            let range = start as u32..at as u32;
            edits.push(map(Hunk {
                before: range.clone(),
                after: range,
            }));
        }
        return edits;
    }
    let mut diff = Diff::compute(algorithm, input);
    diff.postprocess_lines(input);
    diff.hunks().map(map).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use imara_diff::{Algorithm, Diff, InternedInput};

    #[test]
    fn only_unique_aligned_lines_skip_histogram() {
        for (old, new) in [
            ("a\nb\n", "a\na\n"),
            ("a\nb\n", "b\na\n"),
            ("a\nb\n", "a\n"),
            ("a\na\n", "a\na\n"),
        ] {
            assert_eq!(aligned_replacements(&InternedInput::new(old, new)), None);
        }
    }

    #[test]
    fn every_subset_of_aligned_replacements_matches_histogram() {
        let old: String = (0..10).map(|i| format!("line {i}\n")).collect();
        for mask in 0..1024_u32 {
            let new: String = (0..10)
                .map(|i| format!("line {}\n", if mask & (1 << i) == 0 { i } else { i + 10 }))
                .collect();
            let input = InternedInput::new(old.as_str(), new.as_str());
            let mut reference = Diff::compute(Algorithm::Histogram, &input);
            reference.postprocess_lines(&input);
            assert_eq!(aligned_replacements(&input), Some(mask.count_ones()));
            assert_eq!(
                changes(&input, Algorithm::Histogram, std::convert::identity),
                reference.hunks().collect::<Vec<_>>()
            );
        }
    }
}
