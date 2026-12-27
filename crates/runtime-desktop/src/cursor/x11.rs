//! Under X11 GPUI reads its pointers from a cursor theme, so the user's files
//! become one. Only Discord is pointed at it: `getenv` answers its question
//! for the theme, and the programs Discord starts keep the desktop's.

use std::{
   ffi::{
      CStr,
      CString,
      OsString,
      c_char,
      c_void,
   },
   fs,
   io,
   os::unix::{
      ffi::OsStringExt as _,
      fs::symlink,
   },
   path::Path,
   ptr::{
      self,
      NonNull,
   },
   sync::{
      OnceLock,
      atomic::{
         AtomicPtr,
         Ordering,
      },
   },
};

use phoenix_hook::Inline;

use super::{
   Cursor,
   ROLES,
};

const THEME: &str = "dorocord";

/// The names X11 programs know each pointer by, in Windows' list.
const NAMES: [&[&str]; ROLES] = [
   &["default", "left_ptr", "arrow", "context-menu", "alias", "copy"],
   &["help", "question_arrow", "whats_this"],
   &["progress", "left_ptr_watch", "half-busy"],
   &["wait", "watch"],
   &["crosshair", "cross", "tcross", "cell", "zoom-in", "zoom-out"],
   &["text", "xterm", "ibeam", "vertical-text"],
   &["pencil"],
   &["not-allowed", "crossed_circle", "forbidden", "no-drop"],
   &[
      "ns-resize", "sb_v_double_arrow", "row-resize", "n-resize", "s-resize", "top_side",
      "bottom_side", "size_ver", "v_double_arrow", "split_v",
   ],
   &[
      "ew-resize", "sb_h_double_arrow", "col-resize", "e-resize", "w-resize", "left_side",
      "right_side", "size_hor", "h_double_arrow", "split_h",
   ],
   &["nwse-resize", "size_fdiag", "bd_double_arrow", "nw-resize", "se-resize"],
   &["nesw-resize", "size_bdiag", "fd_double_arrow", "ne-resize", "sw-resize"],
   &[
      "move", "fleur", "all-scroll", "size_all", "grab", "openhand", "grabbing", "closedhand",
   ],
   &["up_arrow", "center_ptr"],
   &["pointer", "hand2", "hand", "hand1", "pointing_hand"],
];

/// `cursor` as an Xcursor file.
fn encode(cursor: &Cursor) -> Option<Vec<u8>> {
   const HEADER: usize = 16;
   const ENTRY: usize = 12;
   const IMAGE_HEADER: usize = 36;
   const IMAGE: u32 = 0xFFFD_0002;

   let word = |value: usize| u32::try_from(value).ok();
   let (width, height) = (word(cursor.width)?, word(cursor.height)?);
   let frame = IMAGE_HEADER + cursor.width * cursor.height * 4;
   let first = HEADER + ENTRY * cursor.frames.len();
   let mut words = vec![
      u32::from_le_bytes(*b"Xcur"),
      word(HEADER)?,
      0x1_0000,
      word(cursor.frames.len())?,
   ];
   for at in 0..cursor.frames.len() {
      words.extend([IMAGE, width.max(height), word(first + frame * at)?]);
   }
   let mut out: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
   for (pixels, shows) in &cursor.frames {
      let header = [
         word(IMAGE_HEADER)?,
         IMAGE,
         width.max(height),
         1,
         width,
         height,
         u32::from(cursor.hot[0]).min(width - 1),
         u32::from(cursor.hot[1]).min(height - 1),
         u32::try_from(shows.as_millis()).ok()?,
      ];
      out.extend(header.into_iter().flat_map(u32::to_le_bytes));
      out.extend(pixels);
   }
   Some(out)
}

/// Writes the theme into `folder`, on top of the user's `inherits` for the
/// pointers without a file.
fn write(folder: &Path, cursors: &[Option<Cursor>; ROLES], inherits: &str) -> io::Result<()> {
   match fs::remove_dir_all(folder) {
      Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
      _ => {},
   }
   let pointers = folder.join(THEME).join("cursors");
   fs::create_dir_all(&pointers)?;
   fs::write(
      folder.join(THEME).join("index.theme"),
      format!("[Icon Theme]\nName=DoroCord\nInherits={inherits}\n"),
   )?;
   for (cursor, names) in cursors.iter().zip(NAMES) {
      let (Some(bytes), Some((name, aliases))) =
         (cursor.as_ref().and_then(encode), names.split_first())
      else {
         continue;
      };
      fs::write(pointers.join(name), bytes)?;
      for alias in aliases {
         symlink(name, pointers.join(alias))?;
      }
   }
   Ok(())
}

type GetEnv = unsafe extern "C" fn(name: *const c_char) -> *mut c_char;

static GETENV: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
/// What Discord reads for `XCURSOR_THEME` and `XCURSOR_PATH`.
static ANSWERS: OnceLock<[(&CStr, CString); 2]> = OnceLock::new();

unsafe extern "C" fn getenv_detour(name: *const c_char) -> *mut c_char {
   if !name.is_null()
      && let Some(answers) = ANSWERS.get()
   {
      // SAFETY: `getenv` takes a NUL-terminated name.
      let asked = unsafe { CStr::from_ptr(name) };
      if let Some((_, answer)) = answers.iter().find(|(name, _)| *name == asked) {
         return answer.as_ptr().cast_mut();
      }
   }
   // SAFETY: sunhook stores the original before the jump goes in, and this
   // forwards the caller's argument.
   unsafe { std::mem::transmute::<*mut c_void, GetEnv>(GETENV.load(Ordering::Acquire))(name) }
}

/// Where cursor themes are, as libXcursor looks for them, after `folder`.
fn search_path(folder: &Path) -> OsString {
   let mut path = folder.as_os_str().to_owned();
   path.push(":");
   path.push(std::env::var_os("XCURSOR_PATH").filter(|set| !set.is_empty()).unwrap_or_else(|| {
      let home = std::env::var("HOME").unwrap_or_default();
      let data = std::env::var("XDG_DATA_HOME")
         .ok()
         .filter(|set| !set.is_empty())
         .unwrap_or_else(|| format!("{home}/.local/share"));
      format!(
         "{data}/icons:{home}/.icons:/usr/local/share/icons:/usr/share/icons:/usr/share/pixmaps"
      )
      .into()
   }));
   path
}

/// Writes the theme into `folder` and answers `getenv` with it.
pub fn install(folder: &Path, cursors: &[Option<Cursor>; ROLES]) -> Result<(), String> {
   let inherits = std::env::var("XCURSOR_THEME")
      .ok()
      .filter(|theme| !theme.is_empty())
      .unwrap_or_else(|| "default".to_owned());
   write(folder, cursors, &inherits).map_err(|err| format!("{}: {err}", folder.display()))?;
   let path = CString::new(search_path(folder).into_vec()).map_err(|err| err.to_string())?;
   let theme = CString::new(THEME).map_err(|err| err.to_string())?;
   let _ = ANSWERS.set([(c"XCURSOR_THEME", theme), (c"XCURSOR_PATH", path)]);
   // SAFETY: a NUL-terminated name.
   let target = NonNull::new(unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"getenv".as_ptr()) })
      .ok_or("no getenv")?;
   let detour = NonNull::new((getenv_detour as *const ()).cast_mut().cast())
      .ok_or("the detour has no address")?;
   // SAFETY: before Discord's `main`; the detour has getenv's signature and
   // reads the original from the slot sunhook fills first.
   unsafe { Inline::attach_into(target, detour, &GETENV) }
      .map(drop)
      .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
   use std::time::Duration;

   use super::*;

   #[test]
   fn writes_a_theme_with_every_name() {
      let folder = std::env::temp_dir().join(format!("sunbird-pointer-{}", std::process::id()));
      let mut cursors = [const { None }; ROLES];
      cursors[14] = Some(Cursor {
         width:  2,
         height: 1,
         hot:    [9, 0],
         frames: vec![
            (vec![1; 8], Duration::from_millis(100)),
            (vec![2; 8], Duration::from_millis(50)),
         ],
      });
      write(&folder, &cursors, "Adwaita").unwrap();
      let theme = folder.join(THEME);
      let index = fs::read_to_string(theme.join("index.theme")).unwrap();
      let linked = fs::read(theme.join("cursors/hand2")).unwrap();
      let missing = theme.join("cursors/left_ptr").exists();
      fs::remove_dir_all(&folder).unwrap();

      assert!(index.ends_with("Inherits=Adwaita\n"));
      assert!(!missing, "the arrow stays the desktop's");
      let words: Vec<u32> = linked
         .as_chunks()
         .0
         .iter()
         .map(|&word| u32::from_le_bytes(word))
         .collect();
      let image = 0xFFFD_0002;
      assert_eq!(words[1..10], [16, 0x1_0000, 2, image, 2, 40, image, 2, 84]);
      assert_eq!(words[10..19], [36, image, 2, 1, 2, 1, 1, 0, 100]);
      assert_eq!(words[19], 0x0101_0101);
      assert_eq!(words[29], 50, "the second frame's time");
      assert_eq!(linked.len(), 128);
   }
}
