use super::diffs::{
    parse_numstat_by_path, untracked_lines, validated_checkout_root, NumstatCounts,
};
use super::worktrees::porcelain_path;
use super::*;
use std::collections::HashMap;

/// What a change set is measured from.
///
/// Four answers, and they are four different change sets rather than four views of one:
/// the checkout's own changes since it left the default branch, its changes since it left
/// another branch, the change set `git status` reports about the files on disk, and the
/// change set the index holds against the last commit.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiffOrigin {
    /// The merge base with the repository's own default branch: every commit this checkout
    /// holds above that base, and what is on disk on top of them.
    DefaultBranch,
    /// The merge base with the branch named here: every commit this checkout holds above
    /// that base, and what is on disk on top of them.
    ///
    /// A repository that holds no branch by that name has no base to offer, so its change
    /// set is measured from its own default branch instead.
    Branch(String),
    /// `HEAD`: the files on disk against the last commit, which is what `git status`
    /// reports.
    WorkingTree,
    /// `HEAD`: the files in the index against the last commit, which is what
    /// `git diff --cached` reports -- the changes the next commit will contain.
    ///
    /// A file that was staged and then edited again is two changes in one file, and this
    /// origin is the one that was staged: the edit that came after it belongs to the
    /// working tree's change set.
    Staged,
}

/// What a checkout changed, against the base its origin measures it from.
///
/// Two change sets are one answer, not two: a commit made in the worktree moves every
/// sibling's base, so the panel lists the worktree's own commits as well as its dirty
/// files. Reading only `git diff HEAD` would hide the commits an agent pushed before the
/// terminal was opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitStatus {
    /// `None` while HEAD is detached, which is a state and not a missing answer.
    pub branch: Option<String>,
    /// `None` only in a repository with no commit at all.
    pub head: Option<String>,
    /// The resolved default branch, or empty when this repository has no default ref.
    pub default_branch: String,
    /// The origin requested by the caller.
    pub requested_origin: DiffOrigin,
    /// The origin actually used. A missing named branch falls back to the default branch.
    pub origin: DiffOrigin,
    /// How far the branch is above the default branch.
    ///
    /// `None` where there is no merge base to count from: a branch with no common
    /// ancestor with the default branch has no answer here, which is an unknown answer
    /// and not a zero.
    pub ahead_count: Option<u64>,
    pub files: Vec<ChangedFile>,
}

/// One changed file, as Git names it and as it counts it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    /// The path a rename came from, which is not in the record of a status read.
    pub old_path: Option<String>,
    /// Git's own two-column code with its blank half dropped: `M`, `A`, `MM`, `U`, `??`,
    /// `R`. Deliberately not an enum, because a column this app does not have a case for
    /// is a code to show, and an unknown code a panel must still be able to draw.
    pub status: String,
    /// Absent rather than zero when Git has no count: `--numstat` prints `-` for both
    /// columns of a binary file, and a zero here would be a number nobody measured.
    pub additions: Option<u64>,
    pub deletions: Option<u64>,
}

/// One `@@` header's extent, so a reader can fold what it is not looking at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffHunk {
    pub start_line: u64,
    pub end_line: u64,
}

/// One file's change, as far as this build is willing to carry it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiff {
    pub path: String,
    /// Complete patch under the hard caps. Binary and refused patches are empty;
    /// large text patches remain available to a virtualized reader.
    pub patch: String,
    /// Complete old/new UTF-8 sources from this diff's base and private snapshot,
    /// only for syntax highlighting. Unavailable or oversized sources stay absent.
    pub syntax_sources: Option<[std::sync::Arc<str>; 2]>,
    /// Hash of every line Git printed, including the ones a limit threw away. Two large
    /// diffs both answer with an empty patch, and a reader that compares patches alone
    /// would keep serving the first one's lines for the second. Includes complete
    /// syntax sources when available, so hidden parse context invalidates highlighting.
    pub revision: String,
    pub hunks: Vec<DiffHunk>,
    pub total_lines: usize,
    pub is_binary: bool,
    /// The image this file is, when its bytes say so.
    ///
    /// A binary diff carries no text, so the only way to say *what* changed rather
    /// than that something did is to look at the bytes Git refused to print. The
    /// file has already been copied into the private snapshot this diff reads, so
    /// the answer costs a header's worth of reading and nothing else.
    pub image: Option<ImageFormat>,
    /// A large, complete patch requiring virtualized presentation, not a refusal.
    pub large: bool,
    /// Refused outright: over a line, hunk, line-length or output cap. A refusal is an
    /// explicit answer, because the alternative is a change set that looks complete.
    pub too_large: bool,
    /// The link this file is, for a diff that has no text on either side.
    pub symlink_target: Option<String>,
}

/// An image format, named as the reader would name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Gif,
    WebP,
    Bmp,
    Ico,
}

impl ImageFormat {
    /// The format's own name, lower case and without a dot.
    pub fn name(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
            Self::Gif => "gif",
            Self::WebP => "webp",
            Self::Bmp => "bmp",
            Self::Ico => "ico",
        }
    }
}

/// What the first bytes of a changed file say it is, if they say anything.
///
/// `bytes` is `None` only for a file that is no longer there, which has nothing to ask
/// and whose name is therefore the only answer available; it is believed only when it is
/// one of the names this function could have named from bytes. A file that *is* there is
/// answered by its bytes alone: a `.png` that is a Git LFS pointer is text, an arbitrary
/// blob named `.png` is a blob, and an empty file is not a picture however it is spelled.
/// An empty slice is a header read from a present empty file, not an absence.
fn image_format(bytes: Option<&[u8]>, path: &str) -> Option<ImageFormat> {
    let Some(bytes) = bytes else {
        let name = path.rsplit('.').next()?.to_ascii_lowercase();
        return match name.as_str() {
            "png" => Some(ImageFormat::Png),
            "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
            "gif" => Some(ImageFormat::Gif),
            "webp" => Some(ImageFormat::WebP),
            "bmp" => Some(ImageFormat::Bmp),
            "ico" => Some(ImageFormat::Ico),
            _ => None,
        };
    };
    match bytes {
        [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, ..] => Some(ImageFormat::Png),
        [0xff, 0xd8, 0xff, ..] => Some(ImageFormat::Jpeg),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some(ImageFormat::Gif),
        // RIFF container, the four-byte size field, then the form at its fixed offset:
        // a `WEBP` anywhere else is a suffix coincidence, not a format.
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(ImageFormat::WebP),
        [b'B', b'M', ..] => Some(ImageFormat::Bmp),
        [0x00, 0x00, 0x01, 0x00, ..] => Some(ImageFormat::Ico),
        _ => None,
    }
}

/// Threshold for large-patch metadata. The native viewer virtualizes complete
/// patches under the hard caps; crossing this threshold never discards content.
const SMALL_DIFF_LINES: usize = 1_000;
const SMALL_DIFF_BYTES: usize = 512 * 1024;
const MAX_DIFF_LINES: usize = 100_000;
const MAX_DIFF_HUNKS: usize = 10_000;
const MAX_DIFF_LINE_BYTES: usize = 64 * 1024;
const MAX_DIFF_BYTES: usize = 16 * 1024 * 1024;

/// Every changed file of a checkout, with the lines each one adds and removes.
///
/// The counts come from the same base reference as the list, so a row's number can never
/// describe a different change set than the row it sits in.
pub fn status(
    repo: &Repo,
    checkout: &Checkout,
    origin: DiffOrigin,
    within: GitReadBudget,
) -> Result<GitStatus, String> {
    status_with_diffs(repo, checkout, origin, &HashSet::new(), within).map(|(status, _)| status)
}

/// The membership, comparison and rename metadata of one requested status row.
/// Private fields keep this tied to the checkout and path Git actually reported.
pub struct StatusDiff {
    root: PathBuf,
    base: String,
    origin: DiffOrigin,
    file: ChangedFile,
}

impl StatusDiff {
    /// Consume one row in the refresh that requested it. Only the comparison
    /// is shared: revalidate the checkout and snapshot the file at read time.
    pub fn read_with_images(
        self,
        repo: &Repo,
        checkout: &Checkout,
        within: GitReadBudget,
    ) -> Result<(FileDiff, ImageSources), String> {
        let root = validated_checkout_root(repo, checkout, within)?;
        if root != self.root {
            return Err("The checkout changed. Refresh the diff and retry.".into());
        }
        let relative = validated_relative_path(&self.file.path)?;
        let mut images = [None, None];
        let diff = read_changed_file(
            &root,
            &relative,
            &self.base,
            &self.origin,
            &self.file,
            within,
            DiffRead {
                before_git: || {},
                images: Some(&mut images),
                revision_only: false,
            },
        )?;
        Ok((diff, images))
    }
}

/// Resolve expanded rows from the same Git listing as their status. Files
/// opened later, or absent from this listing, still need an independent read.
pub fn status_with_diffs(
    repo: &Repo,
    checkout: &Checkout,
    origin: DiffOrigin,
    paths: &HashSet<String>,
    within: GitReadBudget,
) -> Result<(GitStatus, HashMap<String, StatusDiff>), String> {
    let root = validated_checkout_root(repo, checkout, within)?;
    let requested_origin = origin.clone();
    let default = checkout_default_ref(repo, root.as_path(), within)?;
    let default_branch = default
        .as_ref()
        .map(|(name, _)| name.clone())
        .unwrap_or_default();
    // A named branch can be measured even when no default branch can be resolved; only
    // its ahead count is then unknown. Reads still fail if neither requested nor default
    // branch exists, and Git errors are never treated as an absent branch.
    let (base, origin) = base_commit(
        root.as_path(),
        &origin,
        default.as_ref().map(|(_, reference)| reference.as_str()),
        within,
    )?;
    let mut files = changed_files(root.as_path(), &base, &origin, within)?;
    let counts = numstat_counts(root.as_path(), &base, &origin, within)?;
    let untracked = untracked_counts(&root, &files, within)?;
    for file in &mut files {
        match counts.get(file.path.as_str()) {
            Some((additions, deletions)) => {
                file.additions = *additions;
                file.deletions = *deletions;
            }
            None => {
                file.additions = untracked.get(file.path.as_str()).copied().flatten();
                file.deletions = None;
            }
        }
    }
    let branch = optional_ref(
        root.as_path(),
        &["symbolic-ref", "--quiet", "--short", "HEAD"],
        within,
    )?;
    let head = optional_ref(root.as_path(), &["rev-parse", "--short", "HEAD"], within)?;
    // How far the branch is above the default branch is a fact about the commits and not
    // about what the changes are measured from, so it is counted from the merge base with
    // the default branch in every origin. A branch with no merge base with the default
    // branch has no count to give, which is an unknown answer and not a zero.
    let ahead_count = match default.as_ref() {
        Some((_, _)) if origin == DiffOrigin::DefaultBranch => {
            Some(count_ahead(root.as_path(), &base, within)?)
        }
        Some((_, reference)) => match optional_merge_base(root.as_path(), reference, within)? {
            Some(merge_base) => Some(count_ahead(root.as_path(), &merge_base, within)?),
            None => None,
        },
        None => None,
    };
    // The branch a row reads, without the `refs/` a ref carries: the ref is what Git is
    // asked with and the name is what a person is shown.
    let mut diffs = HashMap::new();
    if !paths.is_empty() {
        for file in files.iter().filter(|file| paths.contains(&file.path)) {
            diffs.insert(
                file.path.clone(),
                StatusDiff {
                    root: root.clone(),
                    base: base.clone(),
                    origin: origin.clone(),
                    file: file.clone(),
                },
            );
        }
    }
    let status = GitStatus {
        branch,
        head,
        default_branch,
        requested_origin,
        origin,
        ahead_count,
        files,
    };
    Ok((status, diffs))
}

/// One file's change against the base the origin measures it from.
///
/// `path` is checkout-relative as the status spelled it; anything else is refused before
/// Git is asked, because a diff is a read of one file and a path from anywhere else is a
/// read of something nobody selected.
pub fn file_diff(
    repo: &Repo,
    checkout: &Checkout,
    path: &str,
    origin: DiffOrigin,
    within: GitReadBudget,
) -> Result<FileDiff, String> {
    file_diff_before_git(repo, checkout, path, origin, within, || {})
}

/// Encoded pictures from the exact inputs of a binary comparison, before and after.
pub type ImageSources = [Option<Vec<u8>>; 2];

/// Content identities of both encoded sides, preserving absent sides. Binary
/// patch headers alone do not identify the bytes the viewer will decode.
pub fn image_source_ids(sources: &ImageSources) -> [Option<[u8; 32]>; 2] {
    use sha2::{Digest, Sha256};
    sources
        .each_ref()
        .map(|side| side.as_ref().map(|bytes| Sha256::digest(bytes).into()))
}

/// Match the displayed revision without constructing render data or reading image pairs.
pub fn file_diff_revision(
    repo: &Repo,
    checkout: &Checkout,
    path: &str,
    origin: DiffOrigin,
    within: GitReadBudget,
) -> Result<String, String> {
    read_diff(
        repo,
        checkout,
        path,
        origin,
        within,
        DiffRead {
            before_git: || {},
            images: None,
            revision_only: true,
        },
    )
    .map(|diff| diff.revision)
}

pub fn file_diff_with_images(
    repo: &Repo,
    checkout: &Checkout,
    path: &str,
    origin: DiffOrigin,
    within: GitReadBudget,
) -> Result<(FileDiff, ImageSources), String> {
    let mut images = [None, None];
    let diff = read_diff(
        repo,
        checkout,
        path,
        origin,
        within,
        DiffRead {
            before_git: || {},
            images: Some(&mut images),
            revision_only: false,
        },
    )?;
    Ok((diff, images))
}

struct DiffRead<'a, F> {
    before_git: F,
    revision_only: bool,
    images: Option<&'a mut ImageSources>,
}

// The callback allows tests to exchange the working directory at exactly the old
// check/use boundary. Git must read only the private snapshot after this point.
pub(super) fn file_diff_before_git(
    repo: &Repo,
    checkout: &Checkout,
    path: &str,
    origin: DiffOrigin,
    within: GitReadBudget,
    before_git: impl FnOnce(),
) -> Result<FileDiff, String> {
    read_diff(
        repo,
        checkout,
        path,
        origin,
        within,
        DiffRead {
            before_git,
            images: None,
            revision_only: false,
        },
    )
}

fn read_diff(
    repo: &Repo,
    checkout: &Checkout,
    path: &str,
    origin: DiffOrigin,
    within: GitReadBudget,
    read: DiffRead<'_, impl FnOnce()>,
) -> Result<FileDiff, String> {
    let root = validated_checkout_root(repo, checkout, within)?;
    let relative = validated_relative_path(path)?;
    // The branch's file is measured from the merge base with the branch the origin names;
    // the working tree's from the last commit, so the merge base is not asked for there and
    // a checkout with no common ancestor with the default branch still shows its own
    // changes.
    let default = match origin {
        DiffOrigin::WorkingTree | DiffOrigin::Staged => None,
        _ => checkout_default_ref(repo, root.as_path(), within)?,
    };
    let (base, _) = base_commit(
        root.as_path(),
        &origin,
        default.as_ref().map(|(_, reference)| reference.as_str()),
        within,
    )?;
    let changed = changed_files(&root, &base, &origin, within)?
        .into_iter()
        .find(|file| file.path == path)
        .ok_or(match &origin {
            DiffOrigin::DefaultBranch | DiffOrigin::Branch(_) => {
                "Git does not report this file as changed in this checkout"
            }
            DiffOrigin::WorkingTree => {
                "Git does not report this file as changed in the working tree"
            }
            DiffOrigin::Staged => "Git does not report this file as staged in this checkout",
        })?;
    read_changed_file(&root, &relative, &base, &origin, &changed, within, read)
}

/// Resolve membership and comparison once per review. Stream one patch at
/// a time so a large review does not retain all source snapshots at once.
pub fn visit_review_patches<'a>(
    repo: &Repo,
    checkout: &Checkout,
    origin: &DiffOrigin,
    paths: impl IntoIterator<Item = &'a str>,
    mut visit: impl FnMut(&str, Option<&str>),
) -> Result<(), String> {
    let within = GitReadBudget::default();
    let root = validated_checkout_root(repo, checkout, within)?;
    let default = match origin {
        DiffOrigin::WorkingTree | DiffOrigin::Staged => None,
        _ => checkout_default_ref(repo, &root, within)?,
    };
    let (base, resolved) = base_commit(
        &root,
        origin,
        default.as_ref().map(|(_, reference)| reference.as_str()),
        within,
    )?;
    if &resolved != origin {
        return Err("The comparison changed. Refresh the diff and retry.".into());
    }
    let files = changed_files(&root, &base, origin, within)?;
    let by_path = files
        .iter()
        .map(|file| (file.path.as_str(), file))
        .collect::<std::collections::HashMap<_, _>>();
    for path in paths {
        let relative = validated_relative_path(path)?;
        let Some(file) = by_path.get(path) else {
            visit(path, None);
            continue;
        };
        let diff = read_changed_file(
            &root,
            &relative,
            &base,
            origin,
            file,
            within,
            DiffRead {
                before_git: || {},
                images: None,
                revision_only: false,
            },
        )?;
        if diff.too_large {
            return Err(format!(
                "Cannot verify review lines in {path}: the patch is too large."
            ));
        }
        visit(path, Some(&diff.patch));
    }
    Ok(())
}

fn read_changed_file(
    root: &Path,
    relative: &Path,
    base: &str,
    origin: &DiffOrigin,
    changed: &ChangedFile,
    within: GitReadBudget,
    read: DiffRead<'_, impl FnOnce()>,
) -> Result<FileDiff, String> {
    let path = changed.path.as_str();
    // The staged change set is the index against the last commit. Its new side is the
    // blob the index holds and not the file on disk, so nothing is copied out of the
    // checkout and no working path is read at all.
    if matches!(origin, DiffOrigin::Staged) {
        return staged_file_diff(root, path, changed, within, read);
    }
    let DiffRead {
        before_git,
        images,
        revision_only,
    } = read;
    let snapshot = tempfile::Builder::new()
        .prefix("muster-diff-")
        .tempdir()
        .map_err(|error| format!("could not create diff snapshot: {error}"))?;
    // `None` is a file that is gone; `Some(empty)` is a present file with no bytes to
    // read, and the two are told apart because only the first may be named by its path.
    let mut header: Option<Vec<u8>> = None;
    match snapshot_file(root, relative, snapshot.path(), within)? {
        Snapshot::TooLarge => return Ok(too_large(path)),
        Snapshot::Link(target) => {
            return Ok(FileDiff {
                path: path.to_owned(),
                patch: String::new(),
                syntax_sources: None,
                revision: digest(target.as_bytes()),
                hunks: Vec::new(),
                total_lines: 0,
                is_binary: false,
                image: None,
                large: false,
                too_large: false,
                symlink_target: Some(target),
            })
        }
        Snapshot::Missing if changed.status == "??" => {
            return Err("changed file disappeared while opening it".into())
        }
        Snapshot::Missing => {}
        Snapshot::File(read) => {
            // Git is about to be asked for a diff of this file and will refuse to
            // print one, because its bytes are not text. Reading the header it is
            // about to refuse is what lets the reader be told *what* changed.
            header = Some(read);
        }
    }
    let untracked = changed.status == "??";
    // Keep the real repository/index for tracked comparisons, but never let Git
    // resolve a working-tree input from a mutable checkout pathname.
    let mut args = Vec::new();
    if !untracked {
        args.push(format!("--work-tree={}", snapshot.path().display()));
    }
    args.extend(
        [
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--find-renames",
            "--unified=3",
        ]
        .map(str::to_owned),
    );
    if untracked {
        args.extend(["--no-index", "--", "/dev/null", path].map(str::to_owned));
    } else {
        args.push(base.to_owned());
        args.push("--".into());
        if let Some(old) = &changed.old_path {
            args.push(literal_pathspec(old));
        }
        args.push(literal_pathspec(path));
    }
    before_git();
    let borrowed = args.iter().map(String::as_str).collect::<Vec<_>>();
    let cwd = if untracked { snapshot.path() } else { root };
    let output = match git_output(cwd, &borrowed, within) {
        Ok(output) => output,
        Err(error) if is_output_overflow(&error) => return Ok(too_large(path)),
        Err(error) => return Err(error),
    };
    if !(output.status.success() || untracked && output.status.code() == Some(1)) {
        return Err(git_error("Git could not diff this file", &output));
    }
    let mut diff = scan_patch(path.to_owned(), &output.stdout, revision_only)?;
    diff.image = image_format(header.as_deref(), path);
    if let Some(images) = images
        && diff.is_binary
        && !diff.too_large
        && (diff.image.is_some() || header.is_none())
    {
        let new = header
            .as_ref()
            .and_then(|_| fs::read(snapshot.path().join(relative)).ok());
        *images = comparison_images(root, base, changed, within, &output.stdout, new);
    }
    if !diff.is_binary && !diff.too_large && diff.total_lines != 0 {
        // Highlighting must read exactly the inputs Git compared, never reopen
        // the mutable checkout or resolve the merge base a second time.
        let sources = (|| {
            let old = if untracked
                || output
                    .stdout
                    .split(|byte| *byte == b'\n')
                    .any(|line| line == b"--- /dev/null")
            {
                Vec::new()
            } else {
                let old_path = changed.old_path.as_deref().unwrap_or(path);
                git_success(root, &["show", &format!("{base}:{old_path}")], within)
                    .ok()?
                    .stdout
            };
            let new = if header.is_some() {
                fs::read(snapshot.path().join(relative)).ok()?
            } else {
                Vec::new()
            };
            Some([old, new])
        })();
        if let Some(sources) = sources {
            attach_sources(&mut diff, sources, revision_only);
        }
    }
    Ok(diff)
}

// Only a missing side in Git's patch means an addition/deletion. If a required
// blob cannot be read or identified, keep the binary notice rather than showing
// a misleading one-sided comparison.
fn comparison_images(
    root: &Path,
    base: &str,
    changed: &ChangedFile,
    within: GitReadBudget,
    patch: &[u8],
    new: Option<Vec<u8>>,
) -> ImageSources {
    let mode = |prefix: &[u8]| {
        patch
            .split(|b| *b == b'\n')
            .any(|line| line.starts_with(prefix))
    };
    let old = if changed.status == "??" || mode(b"new file mode ") {
        None
    } else {
        let path = changed.old_path.as_deref().unwrap_or(&changed.path);
        let Ok(blob) = git_success(
            root,
            &["cat-file", "blob", &format!("{base}:{path}")],
            within,
        ) else {
            return [None, None];
        };
        if blob.stdout.len() > MAX_DIFF_BYTES || image_format(Some(&blob.stdout), path).is_none() {
            return [None, None];
        }
        Some(blob.stdout)
    };
    if mode(b"deleted file mode ") {
        return [old, None];
    }
    if new
        .as_deref()
        .and_then(|bytes| image_format(Some(bytes), &changed.path))
        .is_none()
    {
        return [None, None];
    }
    [old, new]
}

fn attach_sources(diff: &mut FileDiff, sources: [Vec<u8>; 2], revision_only: bool) {
    if sources.iter().any(|bytes| {
        bytes.len() > MAX_DIFF_BYTES
            || bytes.iter().filter(|byte| **byte == b'\n').count() > MAX_DIFF_LINES
    }) {
        return;
    }
    let [old, new] = sources.map(String::from_utf8);
    if let (Ok(old), Ok(new)) = (old, new) {
        // Changes outside the hunks can affect their parse context.
        diff.revision.push_str(&digest(old.as_bytes()));
        diff.revision.push_str(&digest(new.as_bytes()));
        if !revision_only {
            diff.syntax_sources = Some([old.into(), new.into()]);
        }
    }
}

/// One file's staged change: the index against the last commit.
///
/// The new side of this diff is the blob the index holds and not the file on disk: a file
/// that was staged and then edited again is compared as it was staged, and the edit that
/// came after it belongs to another change set. Nothing is copied out of the checkout,
/// because the index is not a path that can be pointed somewhere else.
fn staged_file_diff(
    root: &Path,
    path: &str,
    changed: &ChangedFile,
    within: GitReadBudget,
    read: DiffRead<'_, impl FnOnce()>,
) -> Result<FileDiff, String> {
    let DiffRead {
        before_git,
        images,
        revision_only,
    } = read;
    let base = "HEAD";
    let bytes = match index_content(root, path, within)? {
        IndexContent::Missing => Vec::new(),
        IndexContent::TooLarge => return Ok(too_large(path)),
        IndexContent::Bytes(bytes) => bytes,
    };
    let header = if bytes.is_empty() {
        None
    } else {
        Some(bytes[..HEADER_BYTES.min(bytes.len())].to_vec())
    };
    let mut args = vec![
        "diff".to_owned(),
        "--cached".to_owned(),
        "--no-ext-diff".to_owned(),
        "--no-textconv".to_owned(),
        "--no-color".to_owned(),
        "--find-renames".to_owned(),
        "--unified=3".to_owned(),
        base.to_owned(),
        "--".to_owned(),
    ];
    if let Some(old) = &changed.old_path {
        args.push(literal_pathspec(old));
    }
    args.push(literal_pathspec(path));
    before_git();
    let borrowed = args.iter().map(String::as_str).collect::<Vec<_>>();
    let output = match git_output(root, &borrowed, within) {
        Ok(output) => output,
        Err(error) if is_output_overflow(&error) => return Ok(too_large(path)),
        Err(error) => return Err(error),
    };
    if !output.status.success() {
        return Err(git_error("Git could not diff this file", &output));
    }
    let mut diff = scan_patch(path.to_owned(), &output.stdout, revision_only)?;
    diff.image = image_format(header.as_deref(), path);
    if let Some(images) = images
        && diff.is_binary
        && !diff.too_large
        && (diff.image.is_some() || header.is_none())
    {
        *images = comparison_images(root, base, changed, within, &output.stdout, Some(bytes));
    } else if !diff.is_binary && !diff.too_large && diff.total_lines != 0 {
        // Highlighting must read exactly the inputs Git compared: the commit the change
        // is measured from and the blob the index holds.
        let sources = (|| {
            let old = if output
                .stdout
                .split(|byte| *byte == b'\n')
                .any(|line| line == b"--- /dev/null")
            {
                Vec::new()
            } else {
                let old_path = changed.old_path.as_deref().unwrap_or(path);
                git_success(root, &["show", &format!("{base}:{old_path}")], within)
                    .ok()?
                    .stdout
            };
            Some([old, bytes])
        })();
        if let Some(sources) = sources {
            attach_sources(&mut diff, sources, revision_only);
        }
    }
    Ok(diff)
}

/// What the index holds for one path.
enum IndexContent {
    /// The index holds no blob for the path: a file that was staged as deleted, one that
    /// was never staged, or a submodule, which is a commit in the index and not a blob.
    Missing,
    /// The blob is larger than this build reads.
    TooLarge,
    /// The blob's own bytes.
    Bytes(Vec<u8>),
}

/// The bytes the index holds for one path, under the caps the working tree's copy is read under.
///
/// The index is read through Git rather than off the disk: the blob is named by the
/// index's own entry, and a path the index does not hold has no staged content at all.
fn index_content(root: &Path, path: &str, within: GitReadBudget) -> Result<IndexContent, String> {
    let reference = format!(":{path}");
    let kind = git_output(root, &["cat-file", "-t", &reference], within)?;
    if !kind.status.success() {
        // A path the index does not hold is not a failure here: it is a file that was
        // staged as deleted, or one that was never staged.
        return Ok(IndexContent::Missing);
    }
    if String::from_utf8_lossy(&kind.stdout).trim() != "blob" {
        // A submodule is a commit in the index, and it has no text to read.
        return Ok(IndexContent::Missing);
    }
    let size = git_output(root, &["cat-file", "-s", &reference], within)?;
    let size = String::from_utf8_lossy(&size.stdout)
        .trim()
        .parse::<u64>()
        .map_err(|_| "Git returned an invalid object size".to_owned())?;
    if size > MAX_DIFF_BYTES as u64 {
        return Ok(IndexContent::TooLarge);
    }
    let blob = git_output(root, &["show", &reference], within)?;
    if !blob.status.success() {
        return Ok(IndexContent::Missing);
    }
    Ok(IndexContent::Bytes(blob.stdout))
}

enum Snapshot {
    /// The file, and the first bytes of it: enough to say what it is to a reader
    /// who is about to be told there is no text diff of it.
    File(Vec<u8>),
    Missing,
    Link(String),
    TooLarge,
}

fn snapshot_file(
    root: &Path,
    relative: &Path,
    destination: &Path,
    within: GitReadBudget,
) -> Result<Snapshot, String> {
    use std::os::{fd::AsRawFd, unix::fs::PermissionsExt};
    let handle = crate::files::open_root(root).map_err(|e| e.to_string())?;
    let parent =
        match crate::files::open_directory(&handle, relative.parent().unwrap_or(Path::new(""))) {
            Ok(parent) => parent,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Snapshot::Missing)
            }
            Err(error) => return Err(format!("could not open changed directory: {error}")),
        };
    let name = crate::files::name_of(relative.file_name().ok_or("changed path is not a file")?)
        .map_err(|e| e.to_string())?;
    let mut target = [0u8; 4096];
    let length = unsafe {
        libc::readlinkat(
            parent.as_raw_fd(),
            name.as_ptr(),
            target.as_mut_ptr().cast(),
            target.len(),
        )
    };
    if length >= 0 {
        if length as usize == target.len() {
            return Err("symlink target exceeds preview limit".into());
        }
        return Ok(Snapshot::Link(
            String::from_utf8_lossy(&target[..length as usize]).into_owned(),
        ));
    }
    let error = std::io::Error::last_os_error();
    if error.kind() == std::io::ErrorKind::NotFound {
        return Ok(Snapshot::Missing);
    }
    if error.raw_os_error() != Some(libc::EINVAL) {
        return Err(error.to_string());
    }
    let mut file = match crate::files::open_file(&parent, &name) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Snapshot::Missing),
        Err(error) => return Err(format!("could not open changed file: {error}")),
    };
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() {
        return Err("changed path is not a regular file".into());
    }
    if metadata.len() > MAX_DIFF_BYTES as u64 {
        return Ok(Snapshot::TooLarge);
    }
    let target = destination.join(relative);
    fs::create_dir_all(target.parent().ok_or("changed path has no parent")?)
        .map_err(|e| e.to_string())?;
    let mut copy = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
        .map_err(|e| e.to_string())?;
    let mut total = 0;
    let mut header = Vec::with_capacity(HEADER_BYTES);
    let mut block = [0; 64 * 1024];
    loop {
        within.remaining()?;
        let count = file.read(&mut block).map_err(|e| e.to_string())?;
        total += count;
        if total > MAX_DIFF_BYTES {
            return Ok(Snapshot::TooLarge);
        }
        if header.len() < HEADER_BYTES {
            let take = block[..count]
                .iter()
                .take(HEADER_BYTES - header.len())
                .copied()
                .collect::<Vec<u8>>();
            header.extend_from_slice(&take);
        }
        if count == 0 {
            break;
        }
        copy.write_all(&block[..count]).map_err(|e| e.to_string())?;
    }
    copy.set_permissions(fs::Permissions::from_mode(metadata.permissions().mode()))
        .map_err(|e| e.to_string())?;
    Ok(Snapshot::File(header))
}

/// How much of a changed file is read to answer "what is this".
///
/// Every signature [`image_format`] knows is longer than a signature and shorter
/// than this, so the question is answered by a header rather than by a file.
const HEADER_BYTES: usize = 16;

/// A path Git is told about, spelled so Git cannot read it as a pattern.
///
/// A pathspec is a pattern by default: `a[1].txt` also selects `a1.txt`, and a path
/// beginning with `:` is pathspec magic rather than a filename at all. Either one turns
/// a request for one file into a request for several, so the file's own name is asked for
/// as a literal.
fn literal_pathspec(path: &str) -> String {
    format!(":(literal){path}")
}

/// Whether every part of `path` that exists is inside `root`.
///
/// The nearest existing ancestor is the part that carries the containment: a name that is
/// absent contributes nothing to escape through, and a deleted file's own entry is absent
/// on purpose. Walking up also refuses a link used as a parent directory, which is the one
/// way a checkout-relative path reaches outside the checkout without ever naming `..`.
#[cfg(test)]
pub(crate) fn contained_existing_ancestor(root: &Path, path: &Path) -> Result<(), String> {
    let outside = || "this path resolves outside the active checkout".to_owned();
    for candidate in path.ancestors() {
        match fs::canonicalize(candidate) {
            Ok(resolved) if resolved.starts_with(root) => return Ok(()),
            Ok(_) => return Err(outside()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("could not resolve changed path: {error}")),
        }
    }
    Err(outside())
}

fn too_large(path: &str) -> FileDiff {
    FileDiff {
        path: path.to_owned(),
        patch: String::new(),
        syntax_sources: None,
        revision: String::new(),
        hunks: Vec::new(),
        total_lines: 0,
        is_binary: false,
        image: None,
        large: false,
        too_large: true,
        symlink_target: None,
    }
}

pub(super) fn checkout_default_ref(
    repo: &Repo,
    root: &Path,
    within: GitReadBudget,
) -> Result<Option<(String, String)>, String> {
    let primary = repo
        .checkouts
        .iter()
        .find(|checkout| checkout.is_primary)
        .and_then(|checkout| checkout.branch.as_deref());
    super::default_ref_if_available(root, repo.default_branch.as_deref().or(primary), within)
}

/// The commit every change in this checkout is measured from.
///
/// The branch's own changes start at the merge base with the branch the origin names, and
/// a checkout without one has no base to measure them from. The working tree's changes
/// are measured from the last commit, so the merge base is not asked for there.
pub(super) fn base_commit(
    root: &Path,
    origin: &DiffOrigin,
    default_reference: Option<&str>,
    within: GitReadBudget,
) -> Result<(String, DiffOrigin), String> {
    match origin {
        DiffOrigin::WorkingTree => Ok(("HEAD".to_owned(), DiffOrigin::WorkingTree)),
        DiffOrigin::Staged => Ok(("HEAD".to_owned(), DiffOrigin::Staged)),
        DiffOrigin::DefaultBranch => {
            let reference =
                default_reference.ok_or("Git could not determine a valid default branch")?;
            Ok((
                merge_base(root, reference, within)?,
                DiffOrigin::DefaultBranch,
            ))
        }
        DiffOrigin::Branch(name) => {
            let (reference, origin) = branch_reference(root, name, default_reference, within)?;
            Ok((merge_base(root, &reference, within)?, origin))
        }
    }
}

/// The reference a named branch is measured from.
///
/// The local branch, when the repository holds one. A repository that holds no branch by
/// that name has no base to offer, so its change set is measured from its own default
/// branch instead.
fn branch_reference(
    root: &Path,
    name: &str,
    default_reference: Option<&str>,
    within: GitReadBudget,
) -> Result<(String, DiffOrigin), String> {
    let reference = format!("refs/heads/{name}");
    let valid = git_output(root, &["check-ref-format", &reference], within)?;
    if !valid.status.success() {
        if valid.status.code() != Some(1) || !valid.stderr.is_empty() {
            return Err(git_error("could not validate branch", &valid));
        }
        return default_reference
            .map(|reference| (reference.to_owned(), DiffOrigin::DefaultBranch))
            .ok_or_else(|| format!("Git does not hold branch {name:?} and has no default branch"));
    }
    let exists = optional_ref(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{reference}^{{commit}}"),
        ],
        within,
    )?;
    match exists {
        Some(_) => Ok((reference, DiffOrigin::Branch(name.to_owned()))),
        None => default_reference
            .map(|reference| (reference.to_owned(), DiffOrigin::DefaultBranch))
            .ok_or_else(|| format!("Git does not hold branch {name:?} and has no default branch")),
    }
}

/// The commit every change in this checkout is measured from.
///
/// The branch's own changes start at the merge base with the default branch, and a
/// checkout without one has no base to measure them from.
fn merge_base(root: &Path, reference: &str, within: GitReadBudget) -> Result<String, String> {
    let output = git_success(root, &["merge-base", reference, "HEAD"], within)?;
    Ok(output_text(&output)?.to_owned())
}

/// The merge base with the default branch, when there is one.
///
/// A branch with no common ancestor with the default branch has no merge base. The
/// working tree's changes are measured from the last commit and do not need one, and the
/// count the merge base would give is unknown rather than zero.
fn optional_merge_base(
    root: &Path,
    reference: &str,
    within: GitReadBudget,
) -> Result<Option<String>, String> {
    let output = git_output(root, &["merge-base", reference, "HEAD"], within)?;
    if output.status.success() {
        return Ok(Some(output_text(&output)?.to_owned()));
    }
    // Git says "there is no merge base" by failing without printing anything; what it
    // printed is a read that failed, and it is reported as one.
    if output.status.code() == Some(1) && output.stdout.is_empty() && output.stderr.is_empty() {
        return Ok(None);
    }
    Err(git_error("Git read failed", &output))
}

/// How far the branch is above the default branch, counted from the merge base.
fn count_ahead(root: &Path, merge_base: &str, within: GitReadBudget) -> Result<u64, String> {
    let ahead = git_success(
        root,
        &["rev-list", "--count", &format!("{merge_base}..HEAD")],
        within,
    )?;
    output_text(&ahead)?
        .parse()
        .map_err(|error| format!("Git returned an invalid ahead count: {error}"))
}

/// The worktree's dirty files and the commits it holds above the base, keyed by path so a
/// commit and a dirty edit of one file are one row and keep one old path.
///
/// The working tree's origin is `git status` and nothing else: a file it does not mention
/// has no uncommitted change, and the commits above the base belong to the other origin's
/// change set rather than to this one.
fn changed_files(
    root: &Path,
    base: &str,
    origin: &DiffOrigin,
    within: GitReadBudget,
) -> Result<Vec<ChangedFile>, String> {
    // The staged change set is the index against the last commit, and the index is the
    // only thing that answers it: `git status` reports the files on disk as well, and a
    // file that was staged and then edited again is one file with two changes in it.
    if matches!(origin, DiffOrigin::Staged) {
        let staged = git_success(
            root,
            &[
                "diff",
                "--cached",
                "--name-status",
                "-z",
                "--find-renames",
                base,
            ],
            within,
        )?;
        return parse_name_status(&staged.stdout);
    }
    let status = git_success(
        root,
        &["status", "--porcelain=v2", "-z", "--untracked-files=all"],
        within,
    )?;
    let mut files = parse_porcelain_v2(&status.stdout)?;
    if matches!(origin, DiffOrigin::WorkingTree) {
        return Ok(files.into_values().collect());
    }
    let committed = git_success(
        root,
        &[
            "diff",
            "--name-status",
            "-z",
            "--find-renames",
            base,
            "HEAD",
        ],
        within,
    )?;
    for file in parse_name_status(&committed.stdout)? {
        files
            .entry(file.path.clone())
            .and_modify(|current| {
                if current.old_path.is_none() {
                    current.old_path = file.old_path.clone();
                }
            })
            .or_insert(file);
    }
    Ok(files.into_values().collect())
}

/// The lines each changed file adds and removes.
///
/// The staged counts are the index against the last commit, and they are counted apart
/// from the files on disk: a file that was staged and then edited again has two changes
/// in it, and only one of them is staged.
fn numstat_counts(
    root: &Path,
    base: &str,
    origin: &DiffOrigin,
    within: GitReadBudget,
) -> Result<NumstatCounts, String> {
    let args: &[&str] = if matches!(origin, DiffOrigin::Staged) {
        &[
            "diff",
            "--cached",
            "--no-ext-diff",
            "--no-textconv",
            "--numstat",
            "-z",
            "--find-renames",
            base,
            "--",
        ]
    } else {
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--numstat",
            "-z",
            "--find-renames",
            base,
            "--",
        ]
    };
    let output = git_success(root, args, within)?;
    parse_numstat_by_path(&output.stdout)
}

/// Untracked files are not in `--numstat`, so their added lines are counted from disk
/// under the same shared read budget as everything else. A link is not counted: its lines
/// are not added lines, and counting them would answer for a file Git does not diff.
fn untracked_counts(
    root: &Path,
    files: &[ChangedFile],
    within: GitReadBudget,
) -> Result<BTreeMap<String, Option<u64>>, String> {
    let mut counts = BTreeMap::new();
    let untracked: Vec<&ChangedFile> = files.iter().filter(|file| file.status == "??").collect();
    if untracked.is_empty() {
        return Ok(counts);
    }
    let listed_bytes = git_success(
        root,
        &["ls-files", "--others", "--exclude-standard", "-z"],
        within,
    )?;
    if !listed_bytes.stdout.is_empty() && !listed_bytes.stdout.ends_with(&[0]) {
        return Err("Git returned an incomplete untracked listing".into());
    }
    let mut listed = HashSet::new();
    for name in listed_bytes
        .stdout
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
    {
        listed.insert(
            String::from_utf8(name.to_vec())
                .map_err(|_| "Git returned a non-UTF-8 untracked path".to_owned())?,
        );
    }
    let deadline = within.deadline();
    let mut budget = GIT_OUTPUT_CAP;
    for file in untracked {
        if !listed.contains(&file.path) {
            return Err("Git listed an untracked file it does not report".into());
        }
        let relative = validated_relative_path(&file.path)?;
        // Counts are optional per path; an unsupported, unreadable or oversized
        // entry must not hide the other Git rows or turn into a measured zero.
        counts.insert(
            file.path.clone(),
            untracked_lines(root, &relative, &mut budget, deadline).unwrap_or(None),
        );
    }
    Ok(counts)
}

/// A checkout-relative path with nothing above it and nothing Git owns in it.
///
/// `..` and `.` are not `Normal` components and absolutes are not relative at all, so one
/// component check refuses all three; `.git` is a normal component and is named here,
/// because the directory this app diffs is not Git's own bookkeeping.
fn validated_relative_path(path: &str) -> Result<PathBuf, String> {
    let relative = Path::new(path);
    if relative.as_os_str().is_empty()
        || relative.is_absolute()
        || relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
        || relative.components().any(|part| part.as_os_str() == ".git")
    {
        return Err("changed paths must be relative to the checkout and outside .git".into());
    }
    Ok(relative.to_path_buf())
}

fn parse_porcelain_v2(output: &[u8]) -> Result<BTreeMap<String, ChangedFile>, String> {
    let mut records = output.split(|byte| *byte == 0).peekable();
    let mut files = BTreeMap::new();
    while let Some(record) = records.next() {
        if record.is_empty() || record.starts_with(b"#") {
            continue;
        }
        let (path, old_path, status) = match record.first() {
            Some(b'?') => (porcelain_path(record, 1)?, None, "??".to_owned()),
            Some(b'1') => (
                porcelain_path(record, 8)?,
                None,
                xy_status(record.get(2..4)),
            ),
            Some(b'2') => {
                let path = porcelain_path(record, 9)?;
                let old_path = records
                    .next()
                    .filter(|path| !path.is_empty())
                    .ok_or("Git returned an incomplete rename status")?;
                (
                    path,
                    Some(
                        String::from_utf8(old_path.to_vec())
                            .map_err(|_| "Git returned a non-UTF-8 changed filename".to_owned())?,
                    ),
                    xy_status(record.get(2..4)),
                )
            }
            Some(b'u') => (
                porcelain_path(record, 10)?,
                None,
                xy_status(record.get(2..4)),
            ),
            _ => return Err("Git returned an unknown worktree status record".into()),
        };
        files.insert(
            path.clone(),
            ChangedFile {
                path,
                old_path,
                status,
                additions: None,
                deletions: None,
            },
        );
    }
    Ok(files)
}

/// Both columns, minus the half Git says is not there.
///
/// Porcelain v2 writes a period where the other implementations write a blank: a change
/// only in the worktree is `.M` and one only in the index is `M.`. Both are `M` to a
/// reader, and both halves are kept when both are real, so a file staged and then edited
/// again is the `MM` it is and a conflict is the `UU` it is.
fn xy_status(xy: Option<&[u8]>) -> String {
    let status = xy
        .unwrap_or_default()
        .iter()
        .copied()
        .filter(|byte| !matches!(byte, b' ' | b'.' | 0))
        .map(|byte| byte as char)
        .collect::<String>();
    if status.is_empty() {
        "M".to_owned()
    } else {
        status
    }
}

fn parse_name_status(output: &[u8]) -> Result<Vec<ChangedFile>, String> {
    let mut records = output.split(|byte| *byte == 0);
    let mut files = Vec::new();
    while let Some(record) = records.next() {
        if record.is_empty() {
            continue;
        }
        let status = String::from_utf8(record[..1].to_vec())
            .map_err(|_| "Git returned an invalid change status".to_owned())?;
        let renamed = matches!(status.as_str(), "R" | "C");
        let first = records
            .next()
            .filter(|path| !path.is_empty())
            .ok_or("Git returned an incomplete change status")?;
        let (old_path, path) = if renamed {
            let second = records
                .next()
                .filter(|path| !path.is_empty())
                .ok_or("Git returned an incomplete rename status")?;
            (Some(first), second)
        } else {
            (None, first)
        };
        let name = |bytes: &[u8]| {
            String::from_utf8(bytes.to_vec())
                .map_err(|_| "Git returned a non-UTF-8 changed filename".to_owned())
        };
        files.push(ChangedFile {
            path: name(path)?,
            old_path: old_path.map(name).transpose()?,
            status,
            additions: None,
            deletions: None,
        });
    }
    Ok(files)
}

/// Read one patch under the caps, deciding from the lines themselves what it is.
///
/// The revision is hashed from every line read, including the ones a cap then threw away,
/// because those are the lines a reader is shown and an identity that stopped looking at
/// them would be blind to exactly the changes that matter most.
#[cfg(test)]
pub(crate) fn scan(path: String, bytes: &[u8]) -> Result<FileDiff, String> {
    scan_patch(path, bytes, false)
}

fn scan_patch(path: String, bytes: &[u8], revision_only: bool) -> Result<FileDiff, String> {
    let mut patch_bytes = 0;
    let mut hunk_count = 0;
    let mut patch = String::new();
    let mut hunks = Vec::new();
    let mut total_lines = 0usize;
    let mut is_binary = false;
    let mut too_large = bytes.len() > MAX_DIFF_BYTES;
    if too_large {
        return Ok(FileDiff {
            path,
            patch,
            syntax_sources: None,
            revision: digest(bytes),
            hunks,
            total_lines: 0,
            is_binary: false,
            image: None,
            large: false,
            too_large: true,
            symlink_target: None,
        });
    }
    for line in bytes.split(|byte| *byte == b'\n') {
        if line.is_empty() {
            continue;
        }
        total_lines += 1;
        if line.len() > MAX_DIFF_LINE_BYTES || total_lines > MAX_DIFF_LINES {
            too_large = true;
        }
        if line.starts_with(b"@@") {
            if hunk_count >= MAX_DIFF_HUNKS {
                too_large = true;
            } else {
                let hunk = parse_hunk(line).ok_or_else(|| {
                    format!("Git printed an unreadable hunk header in the diff of {path}")
                })?;
                hunk_count += 1;
                if !revision_only {
                    hunks.push(hunk);
                }
            }
        }
        if line.starts_with(b"Binary files ") || line.starts_with(b"GIT binary patch") {
            is_binary = true;
        }
        if !too_large && !is_binary {
            let line = String::from_utf8_lossy(line);
            patch_bytes += line.len() + 1;
            if !revision_only {
                patch.push_str(&line);
                patch.push('\n');
            }
            if patch_bytes > MAX_DIFF_BYTES {
                too_large = true;
                patch.clear();
            }
        } else {
            patch.clear();
        }
    }
    let large = !is_binary
        && !too_large
        && (total_lines > SMALL_DIFF_LINES || patch.len() > SMALL_DIFF_BYTES);
    if is_binary || too_large {
        patch.clear();
    }
    Ok(FileDiff {
        path,
        patch,
        syntax_sources: None,
        revision: digest(bytes),
        hunks: if is_binary || too_large {
            Vec::new()
        } else {
            hunks
        },
        total_lines,
        is_binary,
        image: None,
        large,
        too_large,
        symlink_target: None,
    })
}

impl FileDiff {
    /// A display-only, continuous hunk for folding. Keep the sparse Git patch
    /// for review anchors and export. Never reopen the worktree: one side of
    /// this comparison may be the index or a merge base.
    pub fn context_patch(&self) -> Option<String> {
        let [before, after] = self.syntax_sources.as_ref()?;
        if self.too_large
            || self.is_binary
            || self.hunks.is_empty()
            || before.is_empty()
            || after.is_empty()
            || before.contains('\0')
            || after.contains('\0')
        {
            return None;
        }
        let (header, body) = self.patch.split_once("\n@@ ")?;
        let counts = [before, after].map(|s| s.lines().count());
        if counts.into_iter().max()? > MAX_DIFF_LINES || self.patch.len() > MAX_DIFF_BYTES {
            return None;
        }
        let mut old = before.split_inclusive('\n').peekable();
        let mut new = after.split_inclusive('\n').peekable();
        let mut output = String::new();
        let mut added = 0;
        let mut consumed = [0usize; 2];
        let mut remaining = [0usize; 2];

        // Validate every source row, including the ones omitted by Git. A
        // filter, encoding difference or stale snapshot keeps the sparse view.
        for section in body.split("\n@@ ") {
            let (metadata, rows) = section.split_once('\n')?;
            let mut fields = metadata.split_whitespace();
            let range = |field: &str, sign| {
                let field = field.strip_prefix(sign)?;
                let (start, count) = field.split_once(',').unwrap_or((field, "1"));
                let count = count.parse::<usize>().ok()?;
                let offset = start
                    .parse::<usize>()
                    .ok()?
                    .checked_sub(usize::from(count != 0))?;
                Some((offset, count))
            };
            let (a, deletes) = range(fields.next()?, '-')?;
            let (b, inserts) = range(fields.next()?, '+')?;
            if fields.next()? != "@@" || remaining != [0, 0] {
                return None;
            }
            if output.is_empty() {
                // A single hunk covering both snapshots leaves nothing to
                // reveal. Avoid copying and validating a patch we'd discard.
                if a == 0 && b == 0 && [deletes, inserts] == counts {
                    return None;
                }
                output = format!("{header}\n@@ -1,{} +1,{} @@\n", counts[0], counts[1]);
            }
            let gap = a.checked_sub(consumed[0])?;
            if gap != b.checked_sub(consumed[1])? {
                return None;
            }
            for _ in 0..gap {
                append_context(&mut output, old.next()?, new.next()?)?;
            }
            added += gap;
            consumed = [a, b];
            remaining = [deletes, inserts];
            for row in rows.split_terminator('\n') {
                let (mark, text) = row.split_at_checked(1)?;
                match mark {
                    "\\" => {}
                    " " | "+" | "-" => {
                        if mark != "+" {
                            remaining[0] = remaining[0].checked_sub(1)?;
                            consumed[0] += 1;
                            if old.next()?.trim_end_matches('\n') != text {
                                return None;
                            }
                        }
                        if mark != "-" {
                            remaining[1] = remaining[1].checked_sub(1)?;
                            consumed[1] += 1;
                            if new.next()?.trim_end_matches('\n') != text {
                                return None;
                            }
                        }
                    }
                    _ => return None,
                }
                output.push_str(row);
                output.push('\n');
            }
        }
        if remaining != [0, 0] {
            return None;
        }
        while old.peek().is_some() || new.peek().is_some() {
            append_context(&mut output, old.next()?, new.next()?)?;
            added += 1;
        }
        (added > 0 && output.len() <= MAX_DIFF_BYTES && output.lines().count() <= MAX_DIFF_LINES)
            .then_some(output)
    }
}

fn append_context(output: &mut String, old: &str, new: &str) -> Option<()> {
    if old != new
        || old.trim_end_matches('\n').len() >= MAX_DIFF_LINE_BYTES
        || output.len() + old.len() + 1 > MAX_DIFF_BYTES
    {
        return None;
    }
    output.push(' ');
    output.push_str(old);
    if !old.ends_with('\n') {
        output.push_str("\n\\ No newline at end of file\n");
    }
    Some(())
}

/// `@@ -old[,count] +new[,count] @@`: the new side's start, and its end by its length.
fn parse_hunk(header: &[u8]) -> Option<DiffHunk> {
    let text = std::str::from_utf8(header).ok()?;
    let plus = text.split_once(" +")?.1;
    let end = plus
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(plus.len());
    let start: u64 = plus[..end].parse().ok()?;
    let rest = plus[end..].strip_prefix(',').unwrap_or(&plus[end..]);
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let count: u64 = if digits.is_empty() {
        1
    } else {
        digits.parse().ok()?
    };
    Some(DiffHunk {
        start_line: start,
        end_line: start + count,
    })
}

/// FNV-1a, written out rather than taken from a hasher whose output is not a contract.
///
/// This value is compared against another value from the same build, so it has to be the
/// same number every time and across versions; `DefaultHasher` promises neither.
fn digest(bytes: &[u8]) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash = hash.wrapping_mul(0x100_0000_01b3) ^ u64::from(*byte);
    }
    format!("{hash:016x}")
}

#[cfg(test)]
mod context_tests {
    use super::*;

    fn sample(old: &str, new: &str, patch: &str) -> FileDiff {
        let mut diff = scan(
            "road".into(),
            format!("diff --git a/road b/road\n--- a/road\n+++ b/road\n{patch}").as_bytes(),
        )
        .unwrap();
        diff.syntax_sources = Some([old.into(), new.into()]);
        diff
    }

    #[test]
    fn context_reconciles_offsets_and_eof_without_rewriting_the_patch() {
        let patch = "@@ -2 +2,2 @@ scope\n-b\n+x\n+y\n@@ -4 +4,0 @@\n-d\n";
        let diff = sample("a\nb\nc\nd\ne", "a\nx\ny\nc\ne", patch);
        let full = diff.context_patch().unwrap();
        assert!(full.ends_with(
            "@@ -1,5 +1,5 @@\n a\n-b\n+x\n+y\n c\n-d\n e\n\\ No newline at end of file\n"
        ));
        assert_eq!(diff.hunks.len(), 2);
        assert!(!diff.patch.contains("\n c\n"));
        let crlf = sample(
            "a\r\nb\r\nc\r\n",
            "a\r\nx\r\nc\r\n",
            "@@ -2 +2 @@\n-b\r\n+x\r\n",
        );
        assert!(crlf
            .context_patch()
            .unwrap()
            .ends_with(" a\r\n-b\r\n+x\r\n c\r\n"));
        let insertion = sample("a\nb\n", "new\na\nb\n", "@@ -0,0 +1 @@\n+new\n");
        assert!(insertion
            .context_patch()
            .unwrap()
            .ends_with("+new\n a\n b\n"));
    }

    #[test]
    fn a_first_hunk_starting_at_one_can_still_have_trailing_context() {
        let patch = "@@ -1 +1,2 @@\n-old\n+new\n+extra\n";
        assert!(sample("old\n", "new\nextra\n", patch)
            .context_patch()
            .is_none());
        let partial = sample("old\ntail\n", "new\nextra\ntail\n", patch);
        assert!(partial
            .context_patch()
            .unwrap()
            .ends_with("+extra\n tail\n"));
    }

    #[test]
    fn context_falls_back_on_mismatches_missing_snapshots_and_limits() {
        let patch = "@@ -2 +2 @@\n-b\n+x\n";
        for new in ["wrong\nx\n", "a\nwrong\n", "a\nx\nextra\n", "a\nx\0\n", ""] {
            assert!(sample("a\nb\n", new, patch).context_patch().is_none());
        }
        let mut diff = sample("a\nb\n", "a\nx\n", patch);
        diff.syntax_sources = None;
        assert!(diff.context_patch().is_none());
        let huge = "z".repeat(MAX_DIFF_LINE_BYTES);
        assert!(
            sample(&format!("{huge}\nb\n"), &format!("{huge}\nx\n"), patch)
                .context_patch()
                .is_none()
        );
        assert!(sample("a\nb\n", "a\nx\n", "@@ -1,2 +1,2 @@\n a\n-b\n+x\n")
            .context_patch()
            .is_none());
    }
}
