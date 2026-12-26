//! Bounded, path-only catalog for the Find files command.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use crate::workspace::{Checkout, Repo};

const MAX_VISITED_ENTRIES: usize = 100_000;
const MAX_DEPTH: usize = 64;
const MAX_PATH_BYTES: usize = 12 * 1024 * 1024;
const MAX_SCAN_TIME: Duration = Duration::from_secs(3);
pub const MAX_QUICK_FIND_RESULTS: usize = 100;

/// A complete, bounded snapshot of UTF-8 checkout-relative regular-file paths.
#[derive(Debug)]
pub struct QuickFindSnapshot {
    files: Vec<QuickFindFile>,
}

#[derive(Debug)]
struct QuickFindFile {
    path: String,
    folded_path: String,
}

/// Results for one query, with basename matches ahead of path-only matches.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct QuickFindResults {
    pub paths: Vec<String>,
    /// More than [`MAX_QUICK_FIND_RESULTS`] paths matched.
    pub limited: bool,
}

impl QuickFindSnapshot {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Find case-insensitive substring matches in relative paths.
    pub fn search(&self, query: &str) -> QuickFindResults {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return QuickFindResults::default();
        }

        // A slash cannot match a basename. No later match can outrank
        // the first page, so look ahead just once to set the limit flag.
        if query.contains('/') {
            let mut matching = self
                .files
                .iter()
                .filter(|file| file.folded_path.contains(&query));
            let paths = matching
                .by_ref()
                .take(MAX_QUICK_FIND_RESULTS)
                .map(|file| file.path.clone())
                .collect();
            return QuickFindResults {
                paths,
                limited: matching.next().is_some(),
            };
        }

        let mut basenames = Vec::with_capacity(MAX_QUICK_FIND_RESULTS);
        let mut paths = Vec::with_capacity(MAX_QUICK_FIND_RESULTS);
        let mut matching = 0;
        for file in &self.files {
            if !file.folded_path.contains(&query) {
                continue;
            }
            matching += 1;
            let name = file.folded_path.rsplit('/').next().unwrap_or_default();
            let bucket = if name.contains(&query) {
                &mut basenames
            } else {
                &mut paths
            };
            if bucket.len() < MAX_QUICK_FIND_RESULTS {
                bucket.push(&file.path);
            }
            if basenames.len() == MAX_QUICK_FIND_RESULTS && matching > MAX_QUICK_FIND_RESULTS {
                break;
            }
        }
        QuickFindResults {
            paths: basenames
                .into_iter()
                .chain(paths)
                .take(MAX_QUICK_FIND_RESULTS)
                .cloned()
                .collect(),
            limited: matching > MAX_QUICK_FIND_RESULTS,
        }
    }
}

/// Build one complete path catalog. Any scan budget or filesystem failure rejects
/// the snapshot rather than presenting a partial list as complete. Cancellation
/// and the deadline are checked between filesystem operations. Nested Git
/// checkouts and other registered workspace roots are separate search scopes.
pub fn quick_find(
    repo: &Repo,
    checkout: &Checkout,
    registered_roots: &[PathBuf],
    cancelled: impl Fn() -> bool,
) -> Result<QuickFindSnapshot, String> {
    quick_find_with_limits(
        repo,
        checkout,
        registered_roots,
        ScanLimits {
            visited_entries: MAX_VISITED_ENTRIES,
            depth: MAX_DEPTH,
            path_bytes: MAX_PATH_BYTES,
            duration: MAX_SCAN_TIME,
        },
        cancelled,
    )
}

#[derive(Clone, Copy)]
struct ScanLimits {
    visited_entries: usize,
    depth: usize,
    path_bytes: usize,
    duration: Duration,
}

fn quick_find_with_limits(
    repo: &Repo,
    checkout: &Checkout,
    registered_roots: &[PathBuf],
    limits: ScanLimits,
    cancelled: impl Fn() -> bool,
) -> Result<QuickFindSnapshot, String> {
    let deadline = Instant::now() + limits.duration;
    let check_budget = || {
        if cancelled() {
            Err("file search was cancelled")
        } else if Instant::now() >= deadline {
            Err("file search timed out")
        } else {
            Ok(())
        }
    };
    check_budget()?;
    let root = super::root(repo, checkout)?;
    let nested_roots: HashSet<_> = registered_roots
        .iter()
        .filter_map(|path| path.strip_prefix(&root).ok())
        .filter(|path| !path.as_os_str().is_empty())
        .collect();
    let root_handle = super::open_root(&root).map_err(|error| error.to_string())?;
    let mut directories = vec![(String::new(), 0usize)];
    let mut files = Vec::new();
    let mut visited = 0usize;
    let mut total_path_bytes = 0usize;

    while let Some((prefix, depth)) = directories.pop() {
        check_budget()?;
        let directory = super::open_directory(&root_handle, Path::new(&prefix))
            .map_err(|error| error.to_string())?;
        if depth > 0 && super::entry_kind(&directory, c".git")?.is_some() {
            continue;
        }
        let mut stream = super::DirStream::open(&directory)?;
        while let Some(entry) = stream.next().transpose()? {
            check_budget()?;
            visited += 1;
            if visited > limits.visited_entries {
                return Err(format!(
                    "file search exceeded its {}-entry scan limit",
                    limits.visited_entries
                ));
            }
            let name_bytes = entry.to_bytes();
            let candidate_bytes = prefix.len() + usize::from(!prefix.is_empty()) + name_bytes.len();
            total_path_bytes = total_path_bytes.saturating_add(candidate_bytes);
            if total_path_bytes > limits.path_bytes {
                return Err(format!(
                    "file search exceeded its {}-byte path limit",
                    limits.path_bytes
                ));
            }
            if matches!(name_bytes, b"." | b".." | b".git") {
                continue;
            }
            let Ok(name) = entry.to_str() else {
                continue;
            };
            let Some(is_directory) = super::entry_kind(&directory, &entry)? else {
                continue;
            };
            let path = if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            };
            if is_directory {
                if nested_roots.contains(Path::new(&path)) {
                    continue;
                }
                if depth >= limits.depth {
                    return Err(format!(
                        "file search exceeded its {}-directory depth limit",
                        limits.depth
                    ));
                }
                directories.push((path, depth + 1));
            } else {
                files.push(QuickFindFile {
                    folded_path: path.to_lowercase(),
                    path,
                });
            }
        }
    }

    files.sort_by(|left, right| {
        left.folded_path
            .cmp(&right.folded_path)
            .then_with(|| left.path.cmp(&right.path))
    });
    check_budget()?;
    Ok(QuickFindSnapshot { files })
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::symlink};

    use tempfile::tempdir;

    use super::*;

    fn fixture() -> (tempfile::TempDir, Repo, Checkout) {
        let directory = tempdir().unwrap();
        let repo = Repo::plain(directory.path(), "now").unwrap();
        let checkout = repo.checkouts[0].clone();
        (directory, repo, checkout)
    }

    #[test]
    fn catalog_lists_nested_regular_files_without_git_links_or_invalid_names() {
        let (directory, repo, checkout) = fixture();
        fs::create_dir_all(directory.path().join("src/deep")).unwrap();
        fs::write(directory.path().join("src/deep/Needle.rs"), "source").unwrap();
        fs::write(directory.path().join("plain.txt"), "text").unwrap();
        fs::create_dir_all(directory.path().join(".git/objects")).unwrap();
        fs::write(directory.path().join(".git/objects/hidden"), "git data").unwrap();
        #[cfg(target_os = "linux")]
        {
            use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
            fs::write(
                directory.path().join(OsStr::from_bytes(b"invalid-\xff")),
                "unspellable",
            )
            .unwrap();
        }
        let outside = tempdir().unwrap();
        fs::write(outside.path().join("outside.rs"), "outside").unwrap();
        symlink(outside.path(), directory.path().join("linked-dir")).unwrap();
        symlink(
            outside.path().join("outside.rs"),
            directory.path().join("linked-file"),
        )
        .unwrap();

        let snapshot = quick_find(&repo, &checkout, &[], || false).unwrap();
        assert!(snapshot.search("invalid").paths.is_empty());
        assert!(snapshot.search("hidden").paths.is_empty());
        assert!(snapshot.search("linked").paths.is_empty());
        assert_eq!(snapshot.search("NEEDLE").paths, ["src/deep/Needle.rs"]);
        assert_eq!(
            snapshot.search(".").paths,
            ["plain.txt", "src/deep/Needle.rs"]
        );
    }

    #[test]
    fn catalog_does_not_search_nested_workspace_roots() {
        let (directory, repo, checkout) = fixture();
        fs::create_dir_all(directory.path().join("linked-worktree")).unwrap();
        fs::write(
            directory.path().join("linked-worktree/.git"),
            "gitdir: elsewhere",
        )
        .unwrap();
        fs::write(directory.path().join("linked-worktree/match.txt"), "").unwrap();
        fs::create_dir_all(directory.path().join("other-workdir")).unwrap();
        fs::write(directory.path().join("other-workdir/match.txt"), "").unwrap();
        fs::write(directory.path().join("match.txt"), "").unwrap();

        let registered = Path::new(&checkout.canonical_path).join("other-workdir");
        let snapshot = quick_find(&repo, &checkout, &[registered], || false).unwrap();
        assert_eq!(snapshot.search("match").paths, ["match.txt"]);
    }

    #[test]
    fn catalog_refuses_to_publish_a_partial_snapshot_at_its_entry_limit() {
        let (directory, repo, checkout) = fixture();
        fs::write(directory.path().join("one"), "").unwrap();
        fs::write(directory.path().join("two"), "").unwrap();
        let error = quick_find_with_limits(
            &repo,
            &checkout,
            &[],
            ScanLimits {
                visited_entries: 2,
                depth: MAX_DEPTH,
                path_bytes: MAX_PATH_BYTES,
                duration: MAX_SCAN_TIME,
            },
            || false,
        )
        .unwrap_err();
        assert!(error.contains("2-entry scan limit"), "{error}");
    }

    #[test]
    fn search_is_capped_and_prefers_basename_matches() {
        let (directory, repo, checkout) = fixture();
        fs::create_dir_all(directory.path().join("needle-dir")).unwrap();
        fs::write(directory.path().join("needle-dir/other.txt"), "").unwrap();
        for index in 0..=MAX_QUICK_FIND_RESULTS {
            fs::write(
                directory
                    .path()
                    .join(format!("needle-dir/file-{index:03}.txt")),
                "",
            )
            .unwrap();
        }
        fs::write(directory.path().join("z-needle.txt"), "").unwrap();
        let snapshot = quick_find(&repo, &checkout, &[], || false).unwrap();
        let results = snapshot.search("needle");
        assert!(results.limited);
        assert_eq!(results.paths.len(), MAX_QUICK_FIND_RESULTS);
        assert_eq!(results.paths[0], "z-needle.txt");
        assert_eq!(results.paths[1], "needle-dir/file-000.txt");
    }

    #[test]
    fn a_capped_directory_query_can_still_find_the_last_file() {
        let result_limit = MAX_QUICK_FIND_RESULTS;
        let snapshot = synthetic_catalog(result_limit + 1);
        let all = snapshot.search("SRC/");
        assert!(all.limited);
        assert_eq!(all.paths.len(), result_limit);
        let expected = format!("src/module-{result_limit:05}.rs");
        let last = snapshot.search(&expected.to_uppercase());
        assert_eq!(last.paths, [expected]);
        assert!(!last.limited);
        assert!(!synthetic_catalog(result_limit).search("src/").limited);
    }

    fn synthetic_catalog(count: usize) -> QuickFindSnapshot {
        let files = (0..count)
            .map(|n| {
                let path = format!("src/module-{n:05}.rs");
                QuickFindFile {
                    folded_path: path.clone(),
                    path,
                }
            })
            .collect();
        QuickFindSnapshot { files }
    }

    #[test]
    #[ignore = "release timing probe for filtering, not walking the filesystem"]
    fn perf_quick_find_directory_prefix() {
        let catalog = synthetic_catalog(MAX_VISITED_ENTRIES);
        for query in ["src/", "src/module-99999", "not-present", "module-"] {
            let start = Instant::now();
            for _ in 0..100 {
                std::hint::black_box(catalog.search(std::hint::black_box(query)));
            }
            eprintln!("quick find {query}: {:?} per query", start.elapsed() / 100);
        }
    }

    #[test]
    fn cancelling_mid_scan_releases_the_walk_and_a_fresh_scan_is_complete() {
        let (directory, repo, checkout) = fixture();
        for index in 0..32 {
            fs::write(directory.path().join(format!("file-{index:02}")), "").unwrap();
        }
        let checks = std::cell::Cell::new(0);
        let interrupted = quick_find(&repo, &checkout, &[], || {
            checks.set(checks.get() + 1);
            checks.get() >= 12
        });
        assert_eq!(interrupted.unwrap_err(), "file search was cancelled");
        assert_eq!(checks.get(), 12);
        let fresh = quick_find(&repo, &checkout, &[], || false).unwrap();
        assert_eq!(fresh.search("file-").paths.len(), 32);
    }

    #[test]
    fn a_cancelled_search_does_not_publish_a_catalog() {
        let (_, repo, checkout) = fixture();
        assert_eq!(
            quick_find(&repo, &checkout, &[], || true).unwrap_err(),
            "file search was cancelled"
        );
    }
}
