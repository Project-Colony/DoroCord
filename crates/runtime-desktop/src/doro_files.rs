//! The Doro pictures that come with `DoroCord`: her walk, the wallpaper of the
//! Doro · Wallpaper theme and a set of mouse pointers. They are written to
//! `stickers/built-in/` in the home at each start, when they changed. A file of
//! the same name in `stickers/` is the user's and comes first.

use std::path::Path;

use phoenix_runtime::atomic_file;

/// Where they go in the home. crates/shader-background reads the same folder.
const FOLDER: &str = "stickers/built-in";
/// The pointers' folder in the home, used while the user has none of their own.
pub const CURSOR: &str = "stickers/built-in/cursor";

macro_rules! files {
   ($($name:literal),* $(,)?) => {
      [$(($name, include_bytes!(concat!("../../../colony/stickers/", $name)).as_slice())),*]
   };
}

const FILES: [(&str, &[u8]); 18] = files![
   "background.webp",
   "walker.gif",
   "walker-react.gif",
   "cursor/doro_1.ani",
   "cursor/doro_2.ani",
   "cursor/doro_3.ani",
   "cursor/doro_4.ani",
   "cursor/doro_5.ani",
   "cursor/doro_6.ani",
   "cursor/doro_7.ani",
   "cursor/doro_8.ani",
   "cursor/doro_9.ani",
   "cursor/doro_10.ani",
   "cursor/doro_11.ani",
   "cursor/doro_12.ani",
   "cursor/doro_13.ani",
   "cursor/doro_14.ani",
   "cursor/doro_15.ani",
];

/// Writes the pictures that are missing or differ, before anything reads them.
pub fn install(home: &Path) {
   let folder = home.join(FOLDER);
   let written = std::fs::create_dir_all(folder.join("cursor")).and_then(|()| {
      FILES
         .iter()
         .try_for_each(|(name, bytes)| atomic_file::write_if_changed(&folder.join(name), bytes))
   });
   if let Err(err) = written {
      log::warn!("built-in pictures: {}: {err}", folder.display());
   }
}

#[cfg(test)]
mod tests {
   use std::fs;

   #[test]
   fn writes_what_is_missing_or_changed_and_nothing_of_the_users() {
      let home = std::env::temp_dir().join(format!("sunbird-doro-{}", std::process::id()));
      let (own, ours) = (home.join("stickers/walker.gif"), home.join(super::FOLDER));
      fs::create_dir_all(&ours).unwrap();
      fs::write(&own, "mine").unwrap();
      fs::write(ours.join("walker.gif"), "old").unwrap();
      super::install(&home);
      let result = super::FILES
         .iter()
         .all(|(name, bytes)| fs::read(ours.join(name)).is_ok_and(|on_disk| on_disk == *bytes));
      let kept = fs::read_to_string(&own).unwrap();
      fs::remove_dir_all(&home).unwrap();

      assert!(result);
      assert_eq!(kept, "mine");
   }
}
