//! Under X11 GPUI reads its pointers from a cursor theme, so the user's files
//! become one. Only Discord is pointed at it: `getenv` answers its question
//! for the theme, and the programs Discord starts keep the desktop's.

use std::{
   ffi::{
      CStr,
      CString,
      OsStr,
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

/// The theme the user's desktop sets, as `libXcursor` and Discord find it: the
/// variable, else the X server's resources, where GNOME, Xfce and others put
/// it.
fn desktop_theme() -> Option<String> {
   type Open = unsafe extern "C" fn(*const c_char) -> *mut c_void;
   type Resources = unsafe extern "C" fn(*mut c_void) -> *const c_char;
   type Close = unsafe extern "C" fn(*mut c_void) -> i32;

   if let Ok(theme) = std::env::var("XCURSOR_THEME")
      && !theme.is_empty()
   {
      return Some(theme);
   }
   // SAFETY: each symbol is read with its type from X11/Xlib.h, and the
   // resources are copied before their connection closes.
   let resources = unsafe {
      let lib = libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_NOW);
      if lib.is_null() {
         return None;
      }
      let find = |name: &CStr| NonNull::new(libc::dlsym(lib, name.as_ptr()));
      let open = std::mem::transmute::<NonNull<c_void>, Open>(find(c"XOpenDisplay")?);
      let read = std::mem::transmute::<NonNull<c_void>, Resources>(find(c"XResourceManagerString")?);
      let close = std::mem::transmute::<NonNull<c_void>, Close>(find(c"XCloseDisplay")?);
      let display = open(ptr::null());
      if display.is_null() {
         return None;
      }
      let text = read(display);
      let resources =
         (!text.is_null()).then(|| CStr::from_ptr(text).to_string_lossy().into_owned());
      close(display);
      resources?
   };
   theme_in(&resources)
}

/// `Xcursor.theme` in the X server's `resources`.
fn theme_in(resources: &str) -> Option<String> {
   resources.lines().find_map(|line| {
      let (name, theme) = line.split_once(':')?;
      let theme = theme.trim();
      (matches!(name.trim(), "Xcursor.theme" | "Xcursor*theme" | "*Xcursor.theme")
         && !theme.is_empty())
      .then(|| theme.to_owned())
   })
}

/// What the theme in `folder` can inherit `theme` by. An index file ends a
/// name at a space or comma, so a theme with one goes by a link.
fn inherited(folder: &Path, theme: &str, path: &OsStr) -> io::Result<String> {
   const LINK: &str = "desktop";

   if !theme.contains(|c: char| c.is_whitespace() || matches!(c, ',' | ';')) {
      return Ok(theme.to_owned());
   }
   let found = std::env::split_paths(path)
      .map(|base| base.join(theme))
      .find(|dir| dir.is_dir());
   Ok(match found {
      Some(dir) => {
         symlink(dir, folder.join(LINK))?;
         LINK.to_owned()
      },
      None => "default".to_owned(),
   })
}

/// Writes the theme into `folder`, on top of the desktop's `theme` for the
/// pointers without a file.
fn write(
   folder: &Path,
   cursors: &[Option<Cursor>; ROLES],
   theme: &str,
   path: &OsStr,
) -> io::Result<()> {
   match fs::remove_dir_all(folder) {
      Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
      _ => {},
   }
   let pointers = folder.join(THEME).join("cursors");
   fs::create_dir_all(&pointers)?;
   let inherits = inherited(folder, theme, path)?;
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

/// `folder`, then where Discord looks for cursor themes without
/// `XCURSOR_PATH`, in its order.
fn search_path(folder: &Path) -> OsString {
   let set = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
   let mut path = folder.as_os_str().to_owned();
   path.push(":");
   path.push(set("XCURSOR_PATH").unwrap_or_else(|| {
      let home = set("HOME").unwrap_or_default();
      let own = set("XDG_DATA_HOME").unwrap_or_else(|| format!("{home}/.local/share"));
      let shared = set("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
      let mut bases = vec![format!("{own}/icons"), format!("{home}/.icons")];
      bases.extend(
         shared
            .split(':')
            .filter(|base| !base.is_empty())
            .map(|base| format!("{base}/icons")),
      );
      bases.extend([
         "/usr/share/pixmaps".to_owned(),
         format!("{home}/.cursors"),
         "/usr/share/cursors/xorg-x11".to_owned(),
      ]);
      bases.join(":")
   }));
   path
}

/// Writes the theme into `folder` and answers `getenv` with it.
pub fn install(folder: &Path, cursors: &[Option<Cursor>; ROLES]) -> Result<(), String> {
   let desktop = desktop_theme().unwrap_or_else(|| "default".to_owned());
   let path = search_path(folder);
   write(folder, cursors, &desktop, &path)
      .map_err(|err| format!("{}: {err}", folder.display()))?;
   let path = CString::new(path.into_vec()).map_err(|err| err.to_string())?;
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
      write(&folder, &cursors, "Adwaita", OsStr::new("")).unwrap();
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
   #[test]
   fn a_desktop_theme_with_a_space_goes_by_a_link() {
      let folder = std::env::temp_dir().join(format!("sunbird-inherit-{}", std::process::id()));
      let base = folder.join("themes");
      fs::create_dir_all(base.join("Capitaine Cursors/cursors")).unwrap();
      let path = base.as_os_str();
      let plain = inherited(&folder, "Bibata-Modern-Ice", path).unwrap();
      let linked = inherited(&folder, "Capitaine Cursors", path).unwrap();
      let followed = folder.join(&linked).join("cursors").is_dir();
      let gone = inherited(&folder, "No Such Theme", path).unwrap();
      fs::remove_dir_all(&folder).unwrap();

      assert_eq!((plain.as_str(), linked.as_str()), ("Bibata-Modern-Ice", "desktop"));
      assert!(followed);
      assert_eq!(gone, "default");
   }

   #[test]
   fn reads_the_theme_from_the_servers_resources() {
      let resources = "Xft.dpi:\t96\nXcursor.size:\t24\nXcursor.theme:\tCapitaine Cursors\n";
      assert_eq!(theme_in(resources).as_deref(), Some("Capitaine Cursors"));
      assert_eq!(theme_in("Xcursor.size: 24\nXcursor.theme:\n"), None);
   }
}
