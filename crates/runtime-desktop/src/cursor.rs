//! The user's own mouse pointer over Discord's window.
//!
//! `stickers/cursor/` in the home holds a Windows cursor pack: `.ani` or
//! `.cur` files whose names end in their number in Windows' list of pointers,
//! from 1 to 15: normal, help, working, busy, precision, text, handwriting,
//! unavailable, vertical, horizontal, the two diagonals, move, alternate and
//! link. A pointer without a file stays the system's. Without that folder,
//! Doro's pointers ([`crate::doro_files`]) show when the user turned them on,
//! and else nothing is hooked.

#[cfg(target_os = "linux")] pub mod wayland;
#[cfg(windows)] mod windows;
#[cfg(target_os = "linux")] mod x11;

use std::path::{
   Path,
   PathBuf,
};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::time::Duration;

#[cfg(any(target_os = "linux", target_os = "macos"))]
use phoenix_ui_desktop::PointerImage as Cursor;

const FOLDER: &str = "stickers/cursor";
/// Windows lists 15 pointers.
const ROLES: usize = phoenix_ui_desktop::POINTERS;
#[cfg(any(target_os = "linux", target_os = "macos"))]
const MAX_FILE: u64 = 4 << 20;
#[cfg(any(target_os = "linux", target_os = "macos"))]
const MAX_SIDE: usize = 256;
#[cfg(any(target_os = "linux", target_os = "macos"))]
const MAX_FRAMES: usize = 128;

/// The cursor files in `folder`, by their place in Windows' list.
fn files(folder: &Path) -> [Option<PathBuf>; ROLES] {
   let mut files = [const { None }; ROLES];
   for path in std::fs::read_dir(folder)
      .into_iter()
      .flatten()
      .flatten()
      .map(|entry| entry.path())
   {
      let cursor = path
         .extension()
         .is_some_and(|ext| ext.eq_ignore_ascii_case("ani") || ext.eq_ignore_ascii_case("cur"));
      let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()).filter(|_| cursor) else {
         continue;
      };
      let number = &stem[stem.trim_end_matches(|c: char| c.is_ascii_digit()).len()..];
      match number
         .parse::<usize>()
         .ok()
         .and_then(|number| files.get_mut(number.checked_sub(1)?))
      {
         Some(slot) => *slot = Some(path),
         None => {
            log::info!(
               "cursor: {} has no number from 1 to {ROLES}, skipped",
               path.display()
            );
         },
      }
   }
   files
}

/// Puts the user's cursor files in `home`, or Doro's when `doro`, in place of
/// the system's pointers. Runs before Discord's own code.
pub fn install(home: &Path, doro: bool) {
   let mut folder = home.join(FOLDER);
   let mut files = files(&folder);
   if doro && files.iter().all(Option::is_none) {
      folder = home.join(crate::doro_files::CURSOR);
      files = self::files(&folder);
   }
   let found = files.iter().flatten().count();
   if found == 0 {
      return;
   }
   #[cfg(windows)]
   let done = windows::install(files);
   #[cfg(any(target_os = "linux", target_os = "macos"))]
   let cursors = files.map(|file| read(&file?));
   // Each file that can't be read was named in the log.
   #[cfg(any(target_os = "linux", target_os = "macos"))]
   if cursors.iter().all(Option::is_none) {
      return;
   }
   #[cfg(target_os = "macos")]
   let done = phoenix_ui_desktop::cursor::install(cursors);
   #[cfg(target_os = "linux")]
   let done = if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|name| !name.is_empty()) {
      wayland::install(cursors)
   } else {
      x11::install(&home.join("cache/pointer"), &cursors)
   };
   match done {
      Ok(()) => log::info!("cursor: {found} files from {}", folder.display()),
      Err(err) => log::warn!("cursor: {err}, the system's pointer stays"),
   }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn read(path: &Path) -> Option<Cursor> {
   // Follows links, as the read does.
   let small = std::fs::metadata(path)
      .is_ok_and(|meta| meta.is_file() && meta.len() <= MAX_FILE);
   let cursor = small
      .then(|| std::fs::read(path).ok())
      .flatten()
      .and_then(|bytes| parse(&bytes));
   if cursor.is_none() {
      log::info!(
         "cursor: {} is no cursor file DoroCord reads, skipped",
         path.display()
      );
   }
   cursor
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
   Some(u16::from_le_bytes(
      bytes.get(at..at.checked_add(2)?)?.try_into().ok()?,
   ))
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
   Some(u32::from_le_bytes(
      bytes.get(at..at.checked_add(4)?)?.try_into().ok()?,
   ))
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn usize_at(bytes: &[u8], at: usize) -> Option<usize> {
   usize::try_from(u32_at(bytes, at)?).ok()
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
/// The RIFF chunks in `bytes`, each its name and content.
fn chunks(bytes: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
   let mut at = 0;
   std::iter::from_fn(move || {
      let name = bytes.get(at..at + 4)?;
      let len = usize_at(bytes, at + 4)?;
      let start = at + 8;
      let content = bytes.get(start..start.checked_add(len)?)?;
      at = start + len + (len & 1);
      Some((name, content))
   })
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
/// Reads an `.ani` or `.cur` file, `None` when it is neither or holds PNG
/// images.
fn parse(bytes: &[u8]) -> Option<Cursor> {
   if bytes.starts_with(&[0, 0, 2, 0]) {
      let ([width, height], hot, pixels) = image(bytes)?;
      return Some(Cursor {
         width,
         height,
         hot,
         frames: vec![(pixels, Duration::from_secs(1))],
      });
   }
   if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"ACON" {
      return None;
   }
   let (mut icons, mut rates, mut order) = (Vec::new(), None, None);
   let (mut steps, mut rate) = (0, 0);
   for (name, content) in chunks(bytes.get(12..)?) {
      match name {
         b"anih" => {
            steps = usize_at(content, 8)?;
            rate = u32_at(content, 28)?;
         },
         b"rate" => rates = Some(content),
         b"seq " => order = Some(content),
         b"LIST" if content.starts_with(b"fram") => {
            icons.extend(
               chunks(content.get(4..)?)
                  .filter(|(name, _)| *name == b"icon")
                  .map(|(_, icon)| icon),
            );
         },
         _ => {},
      }
   }
   if !(1..=MAX_FRAMES).contains(&steps) {
      return None;
   }
   let mut cursor: Option<Cursor> = None;
   for step in 0..steps {
      let icon = match order {
         Some(order) => usize_at(order, step * 4)?,
         None => step,
      };
      let (size, hot, pixels) = image(icons.get(icon)?)?;
      let jiffies = match rates {
         Some(rates) => u32_at(rates, step * 4)?,
         None => rate,
      };
      // A jiffy is a 60th of a second. No screen shows more than one frame
      // in 10 ms.
      let shows = Duration::from_millis((u64::from(jiffies) * 1000 / 60).max(10));
      let cursor = cursor.get_or_insert_with(|| {
         Cursor {
            width: size[0],
            height: size[1],
            hot,
            frames: Vec::new(),
         }
      });
      if [cursor.width, cursor.height] != size {
         return None;
      }
      cursor.frames.push((pixels, shows));
   }
   cursor
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
/// The first image of a `.cur` file: its size, hot spot and pixels as
/// premultiplied BGRA.
fn image(icon: &[u8]) -> Option<([usize; 2], [u16; 2], Vec<u8>)> {
   let hot = [u16_at(icon, 10)?, u16_at(icon, 12)?];
   let bitmap = icon.get(usize_at(icon, 18)?..)?;
   let header = usize_at(bitmap, 0)?;
   // A PNG starts otherwise.
   if header < 40 {
      return None;
   }
   let width = usize_at(bitmap, 4)?;
   // The colors and the mask are stacked in one bitmap.
   let height = usize_at(bitmap, 8)? / 2;
   if !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
      return None;
   }
   let depth = usize::from(u16_at(bitmap, 14)?);
   let colors = match (depth, usize_at(bitmap, 32)?) {
      (1 | 4 | 8, 0) => 1 << depth,
      (1 | 4 | 8, used) if used <= 256 => used,
      (24 | 32, _) => 0,
      _ => return None,
   };
   let palette = bitmap.get(header..header + colors * 4)?;
   let row = |bits: usize| (width * bits).div_ceil(32) * 4;
   let pixels = bitmap.get(header + colors * 4..)?;
   let mask = pixels.get(row(depth) * height..)?;
   // Rows run from the bottom up.
   let line = |y: usize| height - 1 - y;
   let at = |x: usize, y: usize| -> Option<[u8; 4]> {
      let start = row(depth) * line(y);
      let index = match depth {
         32 => return pixels.get(start + x * 4..start + x * 4 + 4)?.try_into().ok(),
         24 => {
            let color = pixels.get(start + x * 3..start + x * 3 + 3)?;
            return Some([color[0], color[1], color[2], 0]);
         },
         8 => *pixels.get(start + x)?,
         4 => (pixels.get(start + x / 2)? >> (4 * (1 - x % 2))) & 0xF,
         _ => (pixels.get(start + x / 8)? >> (7 - x % 8)) & 1,
      };
      let index = usize::from(index) * 4;
      palette.get(index..index + 4)?.try_into().ok()
   };
   let hidden =
      |x: usize, y: usize| Some((mask.get(row(1) * line(y) + x / 8)? >> (7 - x % 8)) & 1 == 1);

   let mut colors = Vec::with_capacity(width * height);
   for y in 0..height {
      for x in 0..width {
         colors.push(at(x, y)?);
      }
   }
   // Only 32-bit images carry opacity, and older ones leave it empty.
   let opacity = depth == 32 && colors.iter().any(|color| color[3] != 0);
   let mut out = Vec::with_capacity(colors.len() * 4);
   for (place, [blue, green, red, alpha]) in colors.into_iter().enumerate() {
      let alpha = if opacity {
         alpha
      } else if hidden(place % width, place / width)? {
         0
      } else {
         u8::MAX
      };
      let scale = |color: u8| {
         u8::try_from(u16::from(color) * u16::from(alpha) / u16::from(u8::MAX)).unwrap_or(u8::MAX)
      };
      out.extend([scale(blue), scale(green), scale(red), alpha]);
   }
   Some(([width, height], hot, out))
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
   use super::*;

   fn chunk(name: [u8; 4], content: &[u8]) -> Vec<u8> {
      let mut out = name.to_vec();
      out.extend(u32::try_from(content.len()).unwrap().to_le_bytes());
      out.extend(content);
      out.resize(out.len().next_multiple_of(2), 0);
      out
   }

   /// A 2 by 2 cursor whose pixels are the palette's `index`, the top left
   /// one hidden, with its hot spot at 1, 0.
   fn icon(index: u8) -> Vec<u8> {
      let mut out = vec![0, 0, 2, 0, 1, 0, 2, 2, 0, 0, 1, 0, 0, 0];
      out.extend([0; 4]);
      out.extend(22u32.to_le_bytes());
      out.extend(40u32.to_le_bytes());
      out.extend(2u32.to_le_bytes());
      out.extend(4u32.to_le_bytes());
      out.extend([1, 0, 8, 0]);
      out.extend([0; 16]);
      out.extend(2u32.to_le_bytes());
      out.extend([0; 4]);
      out.extend([10, 20, 30, 0, 40, 50, 60, 0]);
      out.extend([index, index, 0, 0, index, index, 0, 0]);
      out.extend([0, 0, 0, 0, 0b1000_0000, 0, 0, 0]);
      out
   }

   fn ani(steps: u32, extra: &[u8]) -> Vec<u8> {
      let mut header = Vec::new();
      for value in [36, 2, steps, 0, 0, 0, 0, 6, 1] {
         header.extend(u32::to_le_bytes(value));
      }
      let mut frames = b"fram".to_vec();
      frames.extend(chunk(*b"icon", &icon(0)));
      frames.extend(chunk(*b"icon", &icon(1)));
      let mut body = b"ACON".to_vec();
      body.extend(chunk(*b"anih", &header));
      body.extend(extra);
      body.extend(chunk(*b"LIST", &frames));
      chunk(*b"RIFF", &body)
   }

   #[test]
   fn reads_frames_hot_spot_and_mask() {
      let cursor = parse(&ani(2, &[])).unwrap();
      assert_eq!((cursor.width, cursor.height, cursor.hot), (2, 2, [1, 0]));
      let shows = Duration::from_millis(100);
      assert_eq!(cursor.frames, [
         (
            vec![0, 0, 0, 0, 10, 20, 30, 255, 10, 20, 30, 255, 10, 20, 30, 255],
            shows
         ),
         (
            vec![0, 0, 0, 0, 40, 50, 60, 255, 40, 50, 60, 255, 40, 50, 60, 255],
            shows
         ),
      ]);
   }

   #[test]
   fn follows_the_files_own_order_and_rates() {
      let words = |values: [u32; 3]| values.map(u32::to_le_bytes).concat();
      let mut extra = chunk(*b"rate", &words([6, 12, 60]));
      extra.extend(chunk(*b"seq ", &words([1, 0, 1])));
      let cursor = parse(&ani(3, &extra)).unwrap();
      let frames: Vec<_> = cursor
         .frames
         .iter()
         .map(|(pixels, shows)| (pixels[4], shows.as_millis()))
         .collect();
      assert_eq!(frames, [(40, 100), (10, 200), (40, 1000)]);
   }

   #[test]
   fn a_cut_or_foreign_file_is_refused() {
      let whole = ani(2, &[]);
      for len in 0..whole.len() {
         let _ = parse(&whole[..len]);
      }
      assert!(parse(&whole[..whole.len() - 20]).is_none());
      assert!(parse(b"RIFF\x04\0\0\0WAVE").is_none());
      assert!(parse(&ani(3, &[])).is_none(), "three steps of two frames");
      assert!(parse(&ani(0, &[])).is_none());
   }

   #[test]
   fn reads_a_still_cursor() {
      let cursor = parse(&icon(1)).unwrap();
      assert_eq!((cursor.hot, cursor.frames.len()), ([1, 0], 1));
      assert_eq!(cursor.frames[0].0[4..8], [40, 50, 60, 255]);
   }

   #[test]
   fn files_go_by_their_number() {
      let dir = std::env::temp_dir().join(format!("sunbird-cursor-{}", std::process::id()));
      let _ = std::fs::remove_dir_all(&dir);
      std::fs::create_dir_all(&dir).unwrap();
      for name in ["doro_1.ani", "doro_15.ANI", "doro_16.ani", "doro_0.ani", "none.ani", "a2.txt"] {
         std::fs::write(dir.join(name), ani(2, &[])).unwrap();
      }
      std::fs::write(dir.join("doro_3.ani"), b"no cursor").unwrap();
      std::fs::write(dir.join("doro_4.cur"), icon(0)).unwrap();
      std::os::unix::fs::symlink("doro_1.ani", dir.join("linked7.ani")).unwrap();
      let named = files(&dir);
      let read = named.each_ref().map(|file| read(file.as_ref()?));
      std::fs::remove_dir_all(&dir).unwrap();

      let places = |found: Vec<bool>| -> Vec<usize> {
         found
            .into_iter()
            .enumerate()
            .filter_map(|(at, found)| found.then_some(at + 1))
            .collect()
      };
      assert_eq!(places(named.iter().map(Option::is_some).collect()), [1, 3, 4, 7, 15]);
      assert_eq!(places(read.iter().map(Option::is_some).collect()), [1, 4, 7, 15]);
   }
}
