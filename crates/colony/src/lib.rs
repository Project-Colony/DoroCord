//! Where this fork's releases live: the only Rust file that names the
//! repository. scripts/sunbird-linux.sh and scripts/install-discord.sh repeat
//! the base in their `site=` default; colony/guard.sh fails CI when they drift.

/// The repository, ending in `/`. A macro so `concat!` can use it.
#[macro_export]
macro_rules! repo {
   () => {
      "https://github.com/Project-Colony/DoroCord/"
   };
}

/// The latest release's download base, ending in `/`.
#[macro_export]
macro_rules! releases {
   () => {
      concat!($crate::repo!(), "releases/latest/download/")
   };
}

pub const REPO: &str = repo!();
pub const STABLE: &str = releases!();
