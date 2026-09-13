//! `:set word-diff` toggling: the flag, the ranges on the loaded diff, and the
//! two cached clones a later commit-range switch restores.

use crate::app::*;
use crate::model::{DiffFile, DiffHunk, DiffLine, FileStatus, LineOrigin};
use crate::vcs::traits::{VcsBackend, VcsInfo, VcsType};
use std::path::{Path, PathBuf};

struct StubVcs(VcsInfo);

impl VcsBackend for StubVcs {
    fn info(&self) -> &VcsInfo {
        &self.0
    }

    fn get_working_tree_diff(
        &self,
        _highlighter: &crate::syntax::SyntaxHighlighter,
        _word_diff: bool,
    ) -> crate::error::Result<Vec<DiffFile>> {
        Ok(Vec::new())
    }

    fn fetch_context_lines(
        &self,
        _path: &Path,
        _status: FileStatus,
        _ref_commit: Option<&str>,
        _start: u32,
        _end: u32,
    ) -> crate::error::Result<Vec<DiffLine>> {
        Ok(Vec::new())
    }

    fn file_line_count(
        &self,
        _path: &Path,
        _status: FileStatus,
        _ref_commit: Option<&str>,
    ) -> crate::error::Result<u32> {
        Ok(0)
    }
}

/// A `-`/`+` pair whose ranges come from the production computation.
fn pair_file(path: &str, word_diff: bool) -> DiffFile {
    let contents = vec!["let x = foo;".to_string(), "let x = bar;".to_string()];
    let origins = vec![LineOrigin::Deletion, LineOrigin::Addition];
    let ranges = if word_diff {
        crate::vcs::word_diff::word_diff_ranges_for_hunk(
            &contents,
            &origins,
            crate::vcs::word_diff::DEFAULT_REGION_MIN_RATIO,
        )
    } else {
        vec![None, None]
    };
    let lines = vec![
        DiffLine {
            origin: LineOrigin::Deletion,
            content: contents[0].clone(),
            old_lineno: Some(1),
            new_lineno: None,
            highlighted_spans: None,
            word_diff_ranges: ranges[0].clone(),
        },
        DiffLine {
            origin: LineOrigin::Addition,
            content: contents[1].clone(),
            old_lineno: None,
            new_lineno: Some(1),
            highlighted_spans: None,
            word_diff_ranges: ranges[1].clone(),
        },
    ];
    let hunks = vec![DiffHunk {
        header: "@@ -1,1 +1,1 @@".to_string(),
        lines,
        old_start: 1,
        old_count: 1,
        new_start: 1,
        new_count: 1,
    }];
    let content_hash = DiffFile::compute_content_hash(&hunks);
    DiffFile {
        old_path: Some(PathBuf::from(path)),
        new_path: Some(PathBuf::from(path)),
        status: FileStatus::Modified,
        hunks,
        is_binary: false,
        is_too_large: false,
        is_commit_message: false,
        content_hash,
    }
}

fn file_has_ranges(file: &DiffFile) -> bool {
    file.hunks
        .iter()
        .flat_map(|hunk| hunk.lines.iter())
        .any(|line| line.word_diff_ranges.is_some())
}

fn any_file_has_ranges(files: &[DiffFile]) -> bool {
    files.iter().any(file_has_ranges)
}

/// A `-`/`+` pair `similar` refines only under a low region ratio: the two
/// sides share no words, so nothing is emphasized at the library's own 0.5.
fn dissimilar_pair_file(path: &str) -> DiffFile {
    let lines: Vec<(&str, LineOrigin, bool)> = vec![
        ("первая строка текста", LineOrigin::Deletion, false),
        ("вторая строка текста", LineOrigin::Deletion, false),
        ("третья строка текста", LineOrigin::Deletion, false),
        ("совсем другой текст", LineOrigin::Addition, true),
    ];
    let diff_lines: Vec<DiffLine> = lines
        .iter()
        .enumerate()
        .map(|(idx, (content, origin, is_addition))| DiffLine {
            origin: *origin,
            content: (*content).to_string(),
            old_lineno: (!*is_addition).then_some(idx as u32 + 1),
            new_lineno: is_addition.then_some(idx as u32 + 1),
            highlighted_spans: None,
            word_diff_ranges: None,
        })
        .collect();
    let hunks = vec![DiffHunk {
        header: "@@ -1,3 +1,1 @@".to_string(),
        lines: diff_lines,
        old_start: 1,
        old_count: 3,
        new_start: 1,
        new_count: 1,
    }];
    let content_hash = DiffFile::compute_content_hash(&hunks);
    DiffFile {
        old_path: Some(PathBuf::from(path)),
        new_path: Some(PathBuf::from(path)),
        status: FileStatus::Modified,
        hunks,
        is_binary: false,
        is_too_large: false,
        is_commit_message: false,
        content_hash,
    }
}

fn app_with(files: Vec<DiffFile>) -> App {
    let vcs_info = VcsInfo {
        root_path: PathBuf::from("/tmp"),
        head_commit: "head".into(),
        branch_name: Some("main".into()),
        vcs_type: VcsType::Git,
    };
    let session = ReviewSession::new(
        vcs_info.root_path.clone(),
        vcs_info.head_commit.clone(),
        vcs_info.branch_name.clone(),
        SessionDiffSource::WorkingTree,
    );
    App::build(
        Box::new(StubVcs(vcs_info.clone())),
        vcs_info,
        crate::theme::Theme::dark(),
        None,
        false,
        files,
        session,
        DiffSource::WorkingTree,
        InputMode::Normal,
        Vec::new(),
        None,
        None,
    )
    .expect("build app")
}

/// The toggle has to refresh what is on screen without re-reading the VCS diff.
#[test]
fn should_clear_and_recompute_ranges_of_the_loaded_diff() {
    let mut app = app_with(vec![pair_file("src/lib.rs", true)]);
    assert!(file_has_ranges(&app.diff_files[0]));

    app.set_word_diff(false);

    assert!(!app.word_diff);
    assert!(
        !file_has_ranges(&app.diff_files[0]),
        "disabling must drop the loaded ranges"
    );

    app.set_word_diff(true);

    assert!(app.word_diff);
    assert!(
        file_has_ranges(&app.diff_files[0]),
        "enabling must recompute the loaded ranges"
    );
}

#[test]
fn should_toggle_the_flag() {
    let mut app = app_with(vec![pair_file("src/lib.rs", true)]);
    assert!(app.word_diff, "word-level highlighting is on by default");

    app.toggle_word_diff();
    assert!(!app.word_diff);

    app.toggle_word_diff();
    assert!(app.word_diff);
}

/// Records the flag `App`'s diff loaders hand down to the backend, which is
/// where the parse layer picks it up.
struct FlagVcs {
    info: VcsInfo,
    seen: std::cell::RefCell<Vec<bool>>,
}

impl FlagVcs {
    fn new() -> Self {
        Self {
            info: VcsInfo {
                root_path: PathBuf::from("/tmp"),
                head_commit: "head".into(),
                branch_name: Some("main".into()),
                vcs_type: VcsType::Git,
            },
            seen: std::cell::RefCell::new(Vec::new()),
        }
    }
}

impl VcsBackend for FlagVcs {
    fn info(&self) -> &VcsInfo {
        &self.info
    }

    fn get_working_tree_diff(
        &self,
        _highlighter: &crate::syntax::SyntaxHighlighter,
        word_diff: bool,
    ) -> crate::error::Result<Vec<DiffFile>> {
        self.seen.borrow_mut().push(word_diff);
        Ok(vec![pair_file("src/lib.rs", word_diff)])
    }

    fn fetch_context_lines(
        &self,
        _path: &Path,
        _status: FileStatus,
        _ref_commit: Option<&str>,
        _start: u32,
        _end: u32,
    ) -> crate::error::Result<Vec<DiffLine>> {
        Ok(Vec::new())
    }

    fn file_line_count(
        &self,
        _path: &Path,
        _status: FileStatus,
        _ref_commit: Option<&str>,
    ) -> crate::error::Result<u32> {
        Ok(0)
    }
}

#[test]
fn should_thread_the_flag_from_the_app_to_the_backend() {
    let vcs = FlagVcs::new();
    let highlighter = crate::syntax::SyntaxHighlighter::plain();

    let off = App::get_working_tree_diff_with_ignore(
        &vcs,
        &PathBuf::from("/tmp"),
        &highlighter,
        None,
        false,
    )
    .expect("load with word diff off");
    assert_eq!(vcs.seen.borrow().as_slice(), &[false]);
    assert!(!any_file_has_ranges(&off));

    let on = App::get_working_tree_diff_with_ignore(
        &vcs,
        &PathBuf::from("/tmp"),
        &highlighter,
        None,
        true,
    )
    .expect("load with word diff on");
    assert_eq!(vcs.seen.borrow().as_slice(), &[false, true]);
    assert!(any_file_has_ranges(&on));
}

/// `range_diff_files` and `commit_diff_cache` hold clones that a commit-range
/// switch restores, so a toggle that only refreshed `diff_files` would bring
/// the highlighting back on the next switch.
#[test]
fn should_clear_cached_range_and_commit_diffs_too() {
    let mut app = app_with(vec![pair_file("src/lib.rs", true)]);
    app.range_diff_files = Some(vec![pair_file("src/lib.rs", true)]);
    app.commit_diff_cache
        .insert((0, 0), vec![pair_file("src/lib.rs", true)]);

    app.set_word_diff(false);

    assert!(!any_file_has_ranges(
        app.range_diff_files.as_ref().expect("range cache")
    ));
    assert!(!any_file_has_ranges(&app.commit_diff_cache[&(0, 0)]));

    app.set_word_diff(true);

    assert!(any_file_has_ranges(
        app.range_diff_files.as_ref().expect("range cache")
    ));
    assert!(any_file_has_ranges(&app.commit_diff_cache[&(0, 0)]));
}

/// A toggle on a diff that was parsed with the flag off must not leave the
/// caches behind either.
#[test]
fn should_recompute_ranges_for_a_diff_parsed_with_the_flag_off() {
    let mut app = app_with(vec![pair_file("src/lib.rs", false)]);
    app.word_diff = false;
    app.range_diff_files = Some(vec![pair_file("src/lib.rs", false)]);

    app.toggle_word_diff();

    assert!(app.word_diff);
    assert!(file_has_ranges(&app.diff_files[0]));
    assert!(any_file_has_ranges(
        app.range_diff_files.as_ref().expect("range cache")
    ));
}

/// The recompute path — a `:set word-diff` toggle, `:e`, a watch landing — has
/// to use the config's ratio rather than the library's default.
#[test]
fn should_recompute_with_the_configured_region_ratio() {
    let mut app = app_with(vec![dissimilar_pair_file("src/lib.rs")]);
    app.word_diff = false;

    app.set_word_diff(true);
    assert!(
        !any_file_has_ranges(&app.diff_files),
        "the library's own ratio declines this region"
    );

    app.word_diff_min_ratio = 0.0;
    app.set_word_diff(true);
    assert!(any_file_has_ranges(&app.diff_files));
}
