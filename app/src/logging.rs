//! Where this crate's log records actually go.
//!
//! `log` is a facade. Until something implements [`Log`] and is installed,
//! every `warn!` the terminal and the window emit is discarded on the floor —
//! and nothing installed one, so a refused paste, a grid that would not resize
//! and a font that would not load were all silent. A refusal the window now
//! shows in its banner is still worth a record, because the banner is gone
//! after the person dismisses it and the log is not.
//!
//! `MUSTER_LOG` defaults to `info`. Only the instance holding the workspace
//! lock also writes to disk. Logging failures must never prevent startup.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

use log::{Level, LevelFilter, Log, Metadata, Record};

const MAX_BYTES: u64 = 1024 * 1024;
static FILE_LOG: OnceLock<Mutex<FileLog>> = OnceLock::new();

struct FileLog {
    path: PathBuf,
    file: File,
}

fn private_directory(path: &Path) -> io::Result<()> {
    let dir = File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)?;
    require_private(&dir.metadata()?)
}

fn require_private(meta: &fs::Metadata) -> io::Result<()> {
    // SAFETY: geteuid has no arguments or preconditions.
    if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

impl FileLog {
    fn open(root: &Path) -> io::Result<Self> {
        private_directory(root)?;
        let logs = root.join("logs");
        match fs::DirBuilder::new().mode(0o700).create(&logs) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            result => result?,
        }
        private_directory(&logs)?;
        let path = logs.join("muster.log");
        let file = Self::open_file(&path)?;
        Ok(Self { path, file })
    }

    fn open_file(path: &Path) -> io::Result<File> {
        let file = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let meta = file.metadata()?;
        require_private(&meta)?;
        if !meta.is_file() || meta.nlink() != 1 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(file)
    }

    fn append(&mut self, line: &str) -> io::Result<()> {
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let prefix = format!("{seconds} {} ", env!("CARGO_PKG_VERSION"));
        let limit = MAX_BYTES as usize - prefix.len();
        let line = if line.len() > limit {
            "[oversized log record omitted]\n"
        } else {
            line
        };
        if self.file.metadata()?.len() > (limit - line.len()) as u64 {
            fs::rename(&self.path, self.path.with_extension("log.1"))?;
            self.file = Self::open_file(&self.path)?;
        }
        self.file.write_all(prefix.as_bytes())?;
        self.file.write_all(line.as_bytes())
    }
}

/// Enable private diagnostics after acquiring the single-instance lock.
pub fn enable_file_log(_instance: &muster_core::navigation::NativeInstanceLock) {
    if log::max_level() == LevelFilter::Off {
        return;
    }
    let Ok(state) = muster_core::navigation::state_path() else {
        return;
    };
    let Some(root) = state.parent() else { return };
    let log = match FileLog::open(root) {
        Ok(log) => log,
        Err(error) => {
            eprintln!("muster: cannot open the diagnostic log: {error}");
            return;
        }
    };
    if FILE_LOG.set(Mutex::new(log)).is_err() {
        return;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // A panic inside the logger must not wait on its own lock.
        if let Some(log) = FILE_LOG.get()
            && let Ok(mut log) = log.try_lock()
        {
            let _ = log.append(&format!("[PANIC] {info}\n"));
        }
        previous(info);
    }));
}

struct Diagnostics;

impl Log for Diagnostics {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!(
            "[{:<5} {}] {}\n",
            level_name(record.level()),
            record.target(),
            record.args()
        );
        // One write, so two records cannot interleave mid-line, and a failed
        // write is not worth a second warning about the warning channel.
        let _ = std::io::stderr().write_all(line.as_bytes());
        if let Some(log) = FILE_LOG.get()
            && let Ok(mut log) = log.lock()
        {
            let _ = log.append(&line);
        }
    }

    fn flush(&self) {
        let _ = std::io::stderr().flush();
    }
}

fn level_name(level: Level) -> &'static str {
    match level {
        Level::Error => "ERROR",
        Level::Warn => "WARN",
        Level::Info => "INFO",
        Level::Debug => "DEBUG",
        Level::Trace => "TRACE",
    }
}

/// Install the sink, once, at whatever `MUSTER_LOG` asks for.
///
/// Returns the requested level. A process that already had a logger keeps it:
/// this is a floor, not a takeover, because a host embedding this crate may
/// have installed its own.
pub fn install() -> LevelFilter {
    let level = std::env::var("MUSTER_LOG")
        .ok()
        .as_deref()
        .and_then(parse_level)
        .unwrap_or(LevelFilter::Info);
    if log::set_boxed_logger(Box::new(Diagnostics)).is_ok() {
        log::set_max_level(level);
    }
    level
}

/// The level `MUSTER_LOG` names, or `None` when it names nothing usable.
///
/// Case and surrounding space do not matter, because it is typed by a person
/// into a terminal. Unrecognised values use the default level.
fn parse_level(text: &str) -> Option<LevelFilter> {
    match text.trim().to_ascii_lowercase().as_str() {
        "off" | "none" => Some(LevelFilter::Off),
        "error" => Some(LevelFilter::Error),
        "warn" | "warning" => Some(LevelFilter::Warn),
        "info" => Some(LevelFilter::Info),
        "debug" => Some(LevelFilter::Debug),
        "trace" => Some(LevelFilter::Trace),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace() -> tempfile::TempDir {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        root
    }

    #[test]
    fn diagnostics_capture_panics_and_preserve_stderr() {
        // Isolate the process-wide logger and panic hook from other tests.
        const CHILD: &str = "MUSTER_TEST_PANIC_LOG";
        if std::env::var_os(CHILD).is_some() {
            install();
            let instance = muster_core::navigation::NativeInstanceLock::acquire().unwrap();
            enable_file_log(&instance);
            log::warn!("diagnostic test warning");
            panic!("diagnostic test panic");
        }
        let home = workspace();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "logging::tests::diagnostics_capture_panics_and_preserve_stderr",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("HOME", home.path())
            .env("MUSTER_LOG", "warn")
            .output()
            .unwrap();
        assert!(!output.status.success());
        let file = fs::read_to_string(home.path().join(".muster/logs/muster.log")).unwrap();
        assert!(file.contains("[PANIC]"));
        for output in [file.as_str(), &String::from_utf8_lossy(&output.stderr)] {
            assert!(output.contains("diagnostic test warning"));
            assert!(output.contains("diagnostic test panic"));
            assert!(output.contains("logging.rs:"));
        }
    }

    #[test]
    fn diagnostics_rotate_and_keep_only_the_last_backup() {
        let root = workspace();
        let mut log = FileLog::open(root.path()).unwrap();
        let backup = log.path.with_extension("log.1");
        log.append("first\n").unwrap();
        for next in ["second\n", "third\n"] {
            log.file.set_len(MAX_BYTES).unwrap();
            log.append(next).unwrap();
            assert!(fs::read_to_string(&log.path).unwrap().ends_with(next));
        }
        assert!(fs::read_to_string(backup).unwrap().contains("second\n"));
        assert_eq!(log.file.metadata().unwrap().mode() & 0o777, 0o600);
    }

    #[test]
    fn diagnostics_refuse_linked_files_and_directories() {
        use std::os::unix::fs::symlink;
        let root = workspace();
        let other = workspace();
        symlink(other.path(), root.path().join("logs")).unwrap();
        assert!(FileLog::open(root.path()).is_err());
        let logs = other.path().join("logs");
        fs::DirBuilder::new().mode(0o700).create(&logs).unwrap();
        symlink(root.path().join("target"), logs.join("muster.log")).unwrap();
        assert!(FileLog::open(other.path()).is_err());
        assert!(!root.path().join("target").exists());
    }

    #[test]
    fn a_level_is_named_by_the_word_a_person_would_type() {
        for (text, level) in [
            ("off", LevelFilter::Off),
            ("NONE", LevelFilter::Off),
            ("error", LevelFilter::Error),
            (" Warn ", LevelFilter::Warn),
            ("warning", LevelFilter::Warn),
            ("info", LevelFilter::Info),
            ("debug", LevelFilter::Debug),
            ("TRACE", LevelFilter::Trace),
        ] {
            assert_eq!(parse_level(text), Some(level), "{text:?}");
        }
    }

    #[test]
    fn a_level_it_cannot_read_is_not_a_reason_to_log_everything() {
        for text in ["", "verbose", "9", "warn "] {
            assert!(
                parse_level(text).is_none() || parse_level(text) == Some(LevelFilter::Warn),
                "{text:?} was read as a level"
            );
        }
        assert_eq!(parse_level("verbose"), None);
        assert_eq!(parse_level(""), None);
    }
}
