//! Word-level (intra-line) diff ranges for a hunk's two blocks.
//!
//! Everything smart — which lines of the block are pairs, which tokens
//! changed — comes from `similar`'s inline changes. This module only maps that
//! result back onto the block's lines as byte ranges of `DiffLine::content`.
//! No pairing rule, tokenizer or threshold of its own lives here: the one
//! number the library takes, `REGION_MIN_RATIO`'s caller-supplied value, comes
//! from the config.

use similar::{InlineChangeOptions, TextDiff};

use crate::model::LineOrigin;

/// How similar a replaced region must be before `similar` refines it into
/// per-token emphasis, unless the config says otherwise (`word_diff_min_ratio`).
///
/// A region is compared as a whole, so the library's 0.5 rejects a paragraph
/// whose lines were merely rewrapped — ten lines reviewed against four — and
/// that whole hunk comes back with no emphasis at all. Lowering it trades that
/// silence for emphasis on less similar pairs.
pub const DEFAULT_REGION_MIN_RATIO: f32 = 0.5;

/// Byte ranges of emphasized tokens per line of a hunk's two blocks.
///
/// `old_block` / `new_block` are the hunk's deletion / addition lines joined
/// with `\n` (so a block's own trailing newline is not part of it). The result
/// is indexed by line position inside the block: `old[i]` describes the i-th
/// deletion line, `new[j]` the j-th addition line. `None` means the line has
/// no emphasized tokens. A block line that the library left unpaired — an
/// extra addition line of a replace region, or any line of a pure insertion —
/// comes back fully emphasized, which is the library's answer and not filtered
/// here.
// The per-line range shape is the approved `DiffLine::word_diff_ranges` type,
// so it is spelled out rather than hidden behind an alias.
#[allow(clippy::type_complexity)]
pub(crate) fn word_diff_ranges(
    old_block: &str,
    new_block: &str,
    region_min_ratio: f32,
) -> (
    Vec<Option<Box<[(usize, usize)]>>>,
    Vec<Option<Box<[(usize, usize)]>>>,
) {
    let mut old_ranges: Vec<Option<Box<[(usize, usize)]>>> =
        vec![None; old_block.split('\n').count()];
    let mut new_ranges: Vec<Option<Box<[(usize, usize)]>>> =
        vec![None; new_block.split('\n').count()];

    let diff = TextDiff::configure().diff_lines(old_block, new_block);
    let mut options = InlineChangeOptions::new();
    options.min_ratio(region_min_ratio);
    for change in diff.iter_all_inline_changes_with_options(options) {
        // One change carries exactly one side: `old_index` for a deletion line,
        // `new_index` for an addition line. An equal region carries both and
        // emphasizes nothing, so it is skipped.
        let (line_idx, ranges) = match (change.old_index(), change.new_index()) {
            (Some(idx), None) => (idx, &mut old_ranges),
            (None, Some(idx)) => (idx, &mut new_ranges),
            _ => continue,
        };

        // Emphasis is per token, offsets are byte offsets into the line. The
        // values of a line concatenate to `content` plus the block's `\n` at
        // the end, which the library never emphasizes, so no run can reach
        // past `content`.
        let mut offset = 0;
        let mut emphasized: Vec<(usize, usize)> = Vec::new();
        for (is_emphasized, value) in change.values() {
            if *is_emphasized {
                emphasized.push((offset, offset + value.len()));
            }
            offset += value.len();
        }
        if emphasized.is_empty() {
            continue;
        }
        if let Some(slot) = ranges.get_mut(line_idx) {
            *slot = Some(emphasized.into_boxed_slice());
        }
    }

    (old_ranges, new_ranges)
}

/// Per-line ranges for a hunk, indexed like `contents` / `origins`.
///
/// Splits the hunk into its deletion and addition blocks, asks
/// [`word_diff_ranges`] about them, and spreads the answer back over the
/// hunk's lines. A hunk with no deletion or no addition line has nothing to
/// pair, so the pure function is not called at all and every line stays
/// `None`. `contents` must already be tabified and newline-free (see
/// `vcs::tabify`), because the ranges are byte offsets into that text.
#[allow(clippy::type_complexity)]
pub(crate) fn word_diff_ranges_for_hunk(
    contents: &[String],
    origins: &[LineOrigin],
    region_min_ratio: f32,
) -> Vec<Option<Box<[(usize, usize)]>>> {
    debug_assert_eq!(contents.len(), origins.len());

    let mut ranges: Vec<Option<Box<[(usize, usize)]>>> = vec![None; contents.len()];
    let has_deletions = origins.contains(&LineOrigin::Deletion);
    let has_additions = origins.contains(&LineOrigin::Addition);
    if !has_deletions || !has_additions {
        return ranges;
    }

    let mut old_block = String::new();
    let mut new_block = String::new();
    let mut old_count = 0usize;
    let mut new_count = 0usize;
    for (content, origin) in contents.iter().zip(origins) {
        match origin {
            LineOrigin::Deletion => {
                if old_count > 0 {
                    old_block.push('\n');
                }
                old_block.push_str(content);
                old_count += 1;
            }
            LineOrigin::Addition => {
                if new_count > 0 {
                    new_block.push('\n');
                }
                new_block.push_str(content);
                new_count += 1;
            }
            LineOrigin::Context => {}
        }
    }

    let (old_ranges, new_ranges) = word_diff_ranges(&old_block, &new_block, region_min_ratio);
    let mut old_idx = 0;
    let mut new_idx = 0;
    for (line_idx, origin) in origins.iter().enumerate() {
        match origin {
            LineOrigin::Deletion => {
                ranges[line_idx] = old_ranges.get(old_idx).cloned().flatten();
                old_idx += 1;
            }
            LineOrigin::Addition => {
                ranges[line_idx] = new_ranges.get(new_idx).cloned().flatten();
                new_idx += 1;
            }
            LineOrigin::Context => {}
        }
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ranges of a hunk built from a deletion block and an addition block, in
    /// the order the parse layer lays them out (`-` lines then `+` lines).
    #[allow(clippy::type_complexity)]
    fn ranges_for(old: &[&str], new: &[&str]) -> (Vec<String>, Vec<Option<Box<[(usize, usize)]>>>) {
        let mut contents: Vec<String> = Vec::new();
        let mut origins: Vec<LineOrigin> = Vec::new();
        for line in old {
            contents.push((*line).to_string());
            origins.push(LineOrigin::Deletion);
        }
        for line in new {
            contents.push((*line).to_string());
            origins.push(LineOrigin::Addition);
        }
        let ranges = word_diff_ranges_for_hunk(
            &contents,
            &origins,
            crate::vcs::word_diff::DEFAULT_REGION_MIN_RATIO,
        );
        (contents, ranges)
    }

    /// The emphasized text of one line, so assertions read as words, not offsets.
    fn highlighted<'a>(content: &'a str, ranges: Option<&'a [(usize, usize)]>) -> Vec<&'a str> {
        ranges
            .map(|ranges| ranges.iter().map(|&(s, e)| &content[s..e]).collect())
            .unwrap_or_default()
    }

    #[allow(clippy::type_complexity)]
    fn ranges_of<'a>(
        contents: &'a [String],
        ranges: &'a [Option<Box<[(usize, usize)]>>],
        index: usize,
    ) -> Vec<&'a str> {
        highlighted(&contents[index], ranges[index].as_deref())
    }

    #[test]
    fn should_highlight_one_changed_word_on_both_sides() {
        let (contents, ranges) = ranges_for(&["let x = foo;"], &["let x = bar;"]);

        assert_eq!(ranges_of(&contents, &ranges, 0), vec!["foo"]);
        assert_eq!(ranges_of(&contents, &ranges, 1), vec!["bar"]);
    }

    #[test]
    fn should_highlight_every_changed_word_in_one_line() {
        let (contents, ranges) = ranges_for(&["foo bar baz"], &["qux bar quux"]);

        assert_eq!(ranges_of(&contents, &ranges, 0), vec!["foo", "baz"]);
        assert_eq!(ranges_of(&contents, &ranges, 1), vec!["qux", "quux"]);
    }

    #[test]
    fn should_highlight_a_whitespace_only_change() {
        // Reversed spaces are invisible in a terminal; the ranges are still
        // produced, and that is what this asserts.
        let (contents, ranges) = ranges_for(&["let x = 1;"], &["let x  = 1;"]);

        assert!(!ranges_of(&contents, &ranges, 0).is_empty());
        assert!(!ranges_of(&contents, &ranges, 1).is_empty());
    }

    #[test]
    fn should_highlight_a_unicode_word_by_uax29_boundaries() {
        let (contents, ranges) = ranges_for(&["let x = wörld;"], &["let x = wörldx;"]);

        assert_eq!(ranges_of(&contents, &ranges, 0), vec!["wörld"]);
        assert_eq!(ranges_of(&contents, &ranges, 1), vec!["wörldx"]);
    }

    #[test]
    fn should_not_highlight_an_unchanged_line() {
        let (contents, ranges) = ranges_for(&["let x = 1;"], &["let x = 1;"]);

        assert!(ranges_of(&contents, &ranges, 0).is_empty());
        assert!(ranges_of(&contents, &ranges, 1).is_empty());
    }

    #[test]
    fn should_not_highlight_when_the_hunk_has_no_deletions() {
        // The pure function is not called at all for a pure insertion; the
        // wrapper reports every line as unpaired.
        let (contents, ranges) = ranges_for(&[], &["added", "lines"]);

        assert_eq!(ranges.len(), contents.len());
        assert!(ranges.iter().all(Option::is_none));
    }

    #[test]
    fn should_not_highlight_when_the_hunk_has_no_additions() {
        let (contents, ranges) = ranges_for(&["removed"], &[]);

        assert_eq!(ranges.len(), contents.len());
        assert!(ranges.iter().all(Option::is_none));
    }

    #[test]
    fn should_emphasize_the_whole_extra_line_of_an_uneven_replace_region() {
        // `similar` pairs what it can and emphasizes the rest of the region in
        // full; that is the library's answer, and it is passed through.
        let (contents, ranges) = ranges_for(
            &["removed 1", "removed 2"],
            &["added 1", "added 2", "added 3"],
        );

        assert_eq!(ranges_of(&contents, &ranges, 0), vec!["removed"]);
        assert_eq!(ranges_of(&contents, &ranges, 1), vec!["removed"]);
        assert_eq!(ranges_of(&contents, &ranges, 2), vec!["added"]);
        assert_eq!(ranges_of(&contents, &ranges, 3), vec!["added"]);
        assert_eq!(ranges_of(&contents, &ranges, 4), vec!["added 3"]);
    }

    #[test]
    fn should_keep_line_indices_aligned_across_an_empty_line() {
        let (contents, ranges) = ranges_for(&["a b", "", "c d"], &["a x", "", "c y"]);

        assert_eq!(ranges_of(&contents, &ranges, 0), vec!["b"]);
        assert!(ranges_of(&contents, &ranges, 1).is_empty());
        assert_eq!(ranges_of(&contents, &ranges, 2), vec!["d"]);
        assert_eq!(ranges_of(&contents, &ranges, 3), vec!["x"]);
        assert!(ranges_of(&contents, &ranges, 4).is_empty());
        assert_eq!(ranges_of(&contents, &ranges, 5), vec!["y"]);
    }

    #[test]
    fn should_index_lines_within_the_block_not_the_hunk() {
        // The unchanged line is block line 0, so the changed line's ranges land
        // on index 1 on both sides.
        let (contents, ranges) =
            ranges_for(&["ctx line", "let x = foo;"], &["ctx line", "let x = bar;"]);

        assert!(ranges_of(&contents, &ranges, 0).is_empty());
        assert_eq!(ranges_of(&contents, &ranges, 1), vec!["foo"]);
        assert!(ranges_of(&contents, &ranges, 2).is_empty());
        assert_eq!(ranges_of(&contents, &ranges, 3), vec!["bar"]);
    }

    #[test]
    fn should_assign_each_side_to_its_own_index() {
        // One change carries one side only: old lines land on the deletion
        // block, new lines on the addition block.
        let (contents, ranges) = ranges_for(&["old text here"], &["new text here"]);

        assert_eq!(contents.len(), 2);
        assert!(ranges[0].is_some());
        assert!(ranges[1].is_some());
        assert_eq!(
            (contents[0].as_str(), contents[1].as_str()),
            ("old text here", "new text here")
        );
    }

    #[test]
    fn should_keep_ranges_inside_their_line() {
        // The block text carries a newline after every line but the last, and
        // the library never emphasizes it, so no range may reach past the
        // stored line content or split a character.
        let (contents, ranges) = ranges_for(
            &["let a = 1;", "let b = wörld;"],
            &["let a = 2;", "let b = wörld!"],
        );

        for (content, line_ranges) in contents.iter().zip(ranges.iter()) {
            for &(start, end) in line_ranges.as_deref().unwrap_or_default() {
                assert!(end <= content.len(), "{content:?} {start}..{end}");
                assert!(content.is_char_boundary(start), "{content:?} {start}");
                assert!(content.is_char_boundary(end), "{content:?} {end}");
                assert!(start < end);
            }
        }
    }

    #[test]
    fn should_size_blocks_by_their_own_line_count() {
        let (old, new) = word_diff_ranges(
            "a\nb",
            "a\nb\nc",
            crate::vcs::word_diff::DEFAULT_REGION_MIN_RATIO,
        );

        assert_eq!(old.len(), 2);
        assert_eq!(new.len(), 3);
    }

    #[test]
    fn should_treat_an_empty_block_as_one_empty_line() {
        // A block string is "" both for "no lines" and for "one empty line";
        // the caller decides which, and here it is one empty line.
        let (old, new) =
            word_diff_ranges("", "added", crate::vcs::word_diff::DEFAULT_REGION_MIN_RATIO);

        assert_eq!(old.len(), 1);
        assert_eq!(new.len(), 1);
        assert!(old[0].is_none());
    }
    #[test]
    fn should_apply_the_caller_s_region_ratio() {
        // A paragraph whose lines were only rewrapped: the same words, ten old
        // lines against four new ones. The library's own 0.5 rejects the region
        // and the whole hunk comes back unemphasized; the config can lower it.
        let old = "Связь строки признаков с валютной таблицей — время **совпавшей** валютной свечи\n(`currency_t`, `Int64`): asof-join `backward` по `t`, стратегия «последняя\nсвеча не позже строки»; до первой валютной свечи — `null`. Значение считается\nлениво, один раз за вызов `predict` (`LazyFeatures.currency_t`), и нигде не\nхранится — ни в таблице признаков, ни в кеше: ключ берётся из самой timeline,\nпоэтому раскладка валютной таблицы в контракт не входит. Считается только при\n`usd_`-признаках. Ключ проводит узкий кадр `(candle_ix, t)`: сортировка по `t`\nс `candle_ix`, asof-join, возврат в исходный порядок по `candle_ix` — полная\nтаблица свечей для этого не копируется и остаётся нужна только относительным\nпризнакам.";
        let new = "Связь строки признаков с валютной таблицей — время **совпавшей** валютной\nсвечи: asof-join `backward` по `t`, стратегия «последняя свеча не позже\nстроки». Строк раньше первой валютной свечи не бывает (инвариант данных),\nсоединение это проверяет, падая на нарушении. Ключ нигде не хранится.";

        let (old_ranges, new_ranges) = word_diff_ranges(old, new, DEFAULT_REGION_MIN_RATIO);
        assert!(
            old_ranges.iter().all(Option::is_none) && new_ranges.iter().all(Option::is_none),
            "the library's own ratio rejects a rewrapped region"
        );

        let (old_ranges, new_ranges) = word_diff_ranges(old, new, 0.4);
        let emphasized = old_ranges.iter().filter(|r| r.is_some()).count()
            + new_ranges.iter().filter(|r| r.is_some()).count();
        assert_eq!(emphasized, 13, "a lower ratio refines the same region");
    }
}
