//! Process-wide storage namespace. Once a path has been resolved, no caller
//! can switch profiles underneath the instance lock or a background writer.
use std::{path::PathBuf, sync::OnceLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Profile {
    #[default]
    Standard,
    Dev,
}

static ACTIVE: OnceLock<Profile> = OnceLock::new();

impl Profile {
    /// Call before the first lock, logger or settings read. No environment
    /// override: child shells keep their real HOME and do not inherit Dev.
    pub fn activate(self) -> Result<(), &'static str> {
        if *ACTIVE.get_or_init(|| self) != self {
            return Err("Muster's storage profile is already in use by this process");
        }
        Ok(())
    }

    pub fn active() -> Self {
        *ACTIVE.get_or_init(Self::default)
    }

    pub(crate) fn storage_root(unavailable: &'static str) -> Result<PathBuf, String> {
        let home = PathBuf::from(std::env::var_os("HOME").ok_or(unavailable)?);
        if !home.is_absolute() {
            return Err("HOME must be an absolute directory".into());
        }
        Ok(home.join(Self::active().directory()))
    }

    pub const fn directory(self) -> &'static str {
        match self {
            Self::Standard => ".muster",
            Self::Dev => ".muster-dev",
        }
    }
}
