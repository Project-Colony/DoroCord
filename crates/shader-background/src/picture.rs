//! The picture a theme's `@image` or `--backdrop-image` names, which its
//! background shader reads with `sunbird_image`. It comes from a file in the
//! stickers folder or a `data:` URL, is decoded from PNG, JPEG, WebP or the
//! first frame of a GIF to RGBA, and shrinks to fit what every GPU can read.
//! Also every frame of `walker.gif`, which walks along the window's bottom,
//! and of `walker-react.gif`, which plays when she is clicked.

use std::{
   fs,
   io::{
      Cursor,
      Read,
   },
   path::{
      Component,
      Path,
   },
};

use base64::{
   Engine as _,
   alphabet,
   engine::{
      DecodePaddingMode,
      GeneralPurpose,
      GeneralPurposeConfig,
   },
};
use zune_core::{
   colorspace::ColorSpace,
   options::DecoderOptions,
};

/// A decoded picture: rows of RGBA bytes from the top left.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
   pub width:  u32,
   pub height: u32,
   pub rgba:   Vec<u8>,
}

impl std::fmt::Debug for Picture {
   fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
      write!(f, "Picture({}x{})", self.width, self.height)
   }
}

/// The longest side a picture keeps, which every Vulkan device can sample.
const MAX_SIDE: u32 = 4096;
/// The longest side a picture file may have; longer ones aren't decoded.
const MAX_DECODE_SIDE: u32 = 8192;
/// The largest picture file read.
const MAX_BYTES: u64 = 32 * 1024 * 1024;
/// The most pixels decoded, a bit more than an 8K photo.
const MAX_PIXELS: u64 = 40_000_000;

impl Picture {
   /// What a shader reads when its picture can't be loaded: one opaque
   /// black pixel, so a broken theme never shows the desktop.
   pub fn missing() -> Self {
      Self {
         width:  1,
         height: 1,
         rgba:   vec![0, 0, 0, 255],
      }
   }
}

/// Loads what `image` names: a `data:` URL, or a file in `dir` that doesn't
/// lead out of it.
pub fn load(image: &str, dir: &Path) -> Result<Picture, String> {
   let bytes = match image.strip_prefix("data:") {
      Some(url) => from_data_url(url)?,
      None => read_contained(dir, image)?,
   };
   decode(&bytes).map(shrink)
}

fn from_data_url(url: &str) -> Result<Vec<u8>, String> {
   let (kind, data) = url.split_once(',').ok_or("a data: URL needs a comma")?;
   if !kind.ends_with(";base64") {
      return Err("only base64 data: URLs hold pictures".to_owned());
   }
   if data.len() as u64 > MAX_BYTES / 3 * 4 + 4 {
      return Err("the data: URL is over 32 MB".to_owned());
   }
   let lenient = GeneralPurpose::new(
      &alphabet::STANDARD,
      GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
   );
   lenient
      .decode(data.trim())
      .map_err(|err| format!("decoding the data: URL: {err}"))
}

/// Where crates/runtime-desktop/src/doro_files.rs writes DoroCord's own
/// pictures, in the stickers folder.
const BUILT_IN: &str = "built-in";

fn read_contained(dir: &Path, name: &str) -> Result<Vec<u8>, String> {
   let missing = || format!("no {name} in the stickers folder");
   // Anything but plain names could lead out before the check below, and
   // Windows signs in to a network share just to look at a path on it.
   let plain = !name.contains(':')
      && Path::new(name)
         .components()
         .all(|part| matches!(part, Component::Normal(_)));
   if !plain {
      return Err(missing());
   }
   // The user's own file, then the one DoroCord brings.
   let file = [dir.to_path_buf(), dir.join(BUILT_IN)]
      .into_iter()
      .find_map(|dir| {
         let dir = fs::canonicalize(dir).ok()?;
         let file = fs::canonicalize(dir.join(name)).ok()?;
         (file.starts_with(&dir) && file.is_file()).then_some(file)
      })
      .ok_or_else(missing)?;
   // Capped while reading, so a file growing after the checks above can't pass it.
   let mut bytes = Vec::new();
   fs::File::open(&file)
      .and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut bytes))
      .map_err(|err| format!("reading {name}: {err}"))?;
   if bytes.len() as u64 > MAX_BYTES {
      return Err(format!("{name} is over 32 MB"));
   }
   Ok(bytes)
}

fn decode(bytes: &[u8]) -> Result<Picture, String> {
   if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
      decode_png(bytes)
   } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
      decode_jpeg(bytes)
   } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
      decode_webp(bytes)
   } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
      decode_gif(bytes)
   } else {
      Err("it isn't a PNG, JPEG, WebP or GIF picture".to_owned())
   }
}

/// Refuses sizes no picture should have, before any pixel is allocated.
fn check_size(width: u32, height: u32) -> Result<(), String> {
   if width == 0
      || height == 0
      || width > MAX_DECODE_SIDE
      || height > MAX_DECODE_SIDE
      || u64::from(width) * u64::from(height) > MAX_PIXELS
   {
      return Err(format!("a {width}x{height} picture is too big"));
   }
   Ok(())
}

fn decode_png(bytes: &[u8]) -> Result<Picture, String> {
   let limits = png::Limits {
      bytes: 256 * 1024 * 1024,
   };
   let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), limits);
   decoder.set_transformations(png::Transformations::normalize_to_color8());
   let mut reader = decoder
      .read_info()
      .map_err(|err| format!("reading the PNG: {err}"))?;
   let (width, height) = (reader.info().width, reader.info().height);
   check_size(width, height)?;
   let size = reader.output_buffer_size().ok_or("the PNG is too big")?;
   let mut pixels = vec![0; size];
   let out = reader
      .next_frame(&mut pixels)
      .map_err(|err| format!("decoding the PNG: {err}"))?;
   if out.bit_depth != png::BitDepth::Eight {
      return Err("the PNG didn't decode to 8-bit samples".to_owned());
   }
   let channels = match out.color_type {
      png::ColorType::Grayscale => 1,
      png::ColorType::GrayscaleAlpha => 2,
      png::ColorType::Rgb => 3,
      png::ColorType::Rgba => 4,
      png::ColorType::Indexed => return Err("the PNG's palette wasn't expanded".to_owned()),
   };
   pixels.truncate(out.buffer_size());
   to_rgba(&pixels, channels, out.width, out.height)
}

fn decode_jpeg(bytes: &[u8]) -> Result<Picture, String> {
   let options = DecoderOptions::default()
      .jpeg_set_out_colorspace(ColorSpace::RGBA)
      .set_max_width(16_384)
      .set_max_height(16_384);
   let mut decoder = zune_jpeg::JpegDecoder::new_with_options(Cursor::new(bytes), options);
   decoder
      .decode_headers()
      .map_err(|err| format!("reading the JPEG: {err}"))?;
   let info = decoder.info().ok_or("the JPEG has no header")?;
   let (width, height) = (u32::from(info.width), u32::from(info.height));
   check_size(width, height)?;
   let pixels = decoder
      .decode()
      .map_err(|err| format!("decoding the JPEG: {err}"))?;
   let channels = decoder
      .output_colorspace()
      .map_or(4, |space| space.num_components());
   to_rgba(&pixels, channels, width, height)
}

/// Reads a WebP picture, or the first frame of an animated one.
fn decode_webp(bytes: &[u8]) -> Result<Picture, String> {
   let mut decoder = image_webp::WebPDecoder::new(Cursor::new(bytes))
      .map_err(|err| format!("reading the WebP: {err}"))?;
   let (width, height) = decoder.dimensions();
   check_size(width, height)?;
   let size = decoder.output_buffer_size().ok_or("the WebP is too big")?;
   let mut pixels = vec![0; size];
   decoder
      .read_image(&mut pixels)
      .map_err(|err| format!("decoding the WebP: {err}"))?;
   let channels = if decoder.has_alpha() { 4 } else { 3 };
   to_rgba(&pixels, channels, width, height)
}

/// Reads the first frame of a GIF, placed where it sits on the GIF's screen
/// and transparent around it.
fn decode_gif(bytes: &[u8]) -> Result<Picture, String> {
   let mut options = gif::DecodeOptions::new();
   options.set_color_output(gif::ColorOutput::RGBA);
   let mut decoder = options
      .read_info(bytes)
      .map_err(|err| format!("reading the GIF: {err}"))?;
   let (width, height) = (u32::from(decoder.width()), u32::from(decoder.height()));
   check_size(width, height)?;
   let frame = decoder
      .next_frame_info()
      .map_err(|err| format!("reading the GIF: {err}"))?
      .ok_or("the GIF has no frame")?;
   let (left, top) = (usize::from(frame.left), usize::from(frame.top));
   let (frame_width, frame_height) = (u32::from(frame.width), u32::from(frame.height));
   check_size(frame_width, frame_height)?;
   let mut pixels = vec![0; decoder.buffer_size()];
   decoder
      .read_into_buffer(&mut pixels)
      .map_err(|err| format!("decoding the GIF: {err}"))?;
   let (screen_width, screen_height) = (width as usize, height as usize);
   let mut rgba = vec![0; screen_width * screen_height * 4];
   // Rows and columns past the screen's edge are dropped.
   let span = (frame_width as usize).min(screen_width.saturating_sub(left)) * 4;
   let rows = if span == 0 {
      0
   } else {
      screen_height.saturating_sub(top)
   };
   let frame_rows = pixels.chunks_exact(frame_width as usize * 4).take(rows);
   for (y, row) in frame_rows.enumerate() {
      let at = ((top + y) * screen_width + left) * 4;
      rgba[at..at + span].copy_from_slice(&row[..span]);
   }
   Ok(Picture {
      width,
      height,
      rgba,
   })
}

/// Spreads `channels` samples a pixel (gray, gray and alpha, RGB or RGBA) to
/// RGBA.
fn to_rgba(pixels: &[u8], channels: usize, width: u32, height: u32) -> Result<Picture, String> {
   let count = width as usize * height as usize;
   let pixels = pixels
      .get(..count * channels)
      .ok_or("the picture decoded short")?;
   let rgba = match channels {
      4 => pixels.to_vec(),
      3 => {
         let (rgb, _) = pixels.as_chunks::<3>();
         rgb.iter()
            .flat_map(|&[r, g, b]| [r, g, b, u8::MAX])
            .collect()
      },
      2 => {
         let (gray, _) = pixels.as_chunks::<2>();
         gray.iter().flat_map(|&[g, a]| [g, g, g, a]).collect()
      },
      1 => pixels.iter().flat_map(|&g| [g, g, g, u8::MAX]).collect(),
      _ => return Err(format!("{channels} samples a pixel")),
   };
   Ok(Picture {
      width,
      height,
      rgba,
   })
}

/// Shrinks `picture` by a whole factor until its longest side fits
/// [`MAX_SIDE`], each pixel the mean of the block it stands for.
fn shrink(picture: Picture) -> Picture {
   let longest = picture.width.max(picture.height);
   if longest <= MAX_SIDE {
      return picture;
   }
   let factor = longest.div_ceil(MAX_SIDE) as usize;
   let (from_width, from_height) = (picture.width as usize, picture.height as usize);
   let (width, height) = ((from_width / factor).max(1), (from_height / factor).max(1));
   let mut rgba = Vec::with_capacity(width * height * 4);
   for y in 0..height {
      for x in 0..width {
         let mut sum = [0_u32; 4];
         let mut count = 0;
         for sy in (y * factor..(y + 1) * factor).take_while(|&sy| sy < from_height) {
            for sx in (x * factor..(x + 1) * factor).take_while(|&sx| sx < from_width) {
               let at = (sy * from_width + sx) * 4;
               for (total, &sample) in sum.iter_mut().zip(&picture.rgba[at..at + 4]) {
                  *total += u32::from(sample);
               }
               count += 1;
            }
         }
         rgba.extend(sum.map(|total| u8::try_from(total / count.max(1)).unwrap_or(u8::MAX)));
      }
   }
   Picture {
      width: u32::try_from(width).unwrap_or(1),
      height: u32::try_from(height).unwrap_or(1),
      rgba,
   }
}

/// The longest side of a walker GIF's screen and of each of its frames.
const WALKER_SIDE: u32 = 512;
/// The most frames a walker GIF may have.
const WALKER_FRAMES: usize = 64;
/// The most RGBA bytes its composited frames may take together.
const WALKER_BYTES: usize = 64 * 1024 * 1024;
/// The shortest a frame shows, in milliseconds, as browsers stretch shorter
/// GIF delays.
const WALKER_MIN_DELAY: u32 = 20;

/// Every frame of a walker GIF, each composited onto the GIF's screen, packed
/// left to right then top to bottom into one picture.
#[derive(Debug)]
pub struct Walker {
   pub atlas:   Picture,
   /// One frame's width and height: the GIF's screen.
   pub frame:   [u32; 2],
   pub columns: u32,
   /// How long each frame shows, in milliseconds.
   pub delays:  Vec<u32>,
}

impl Walker {
   /// How long all frames take once through, in milliseconds.
   pub fn length(&self) -> u64 {
      self.delays.iter().map(|&delay| u64::from(delay)).sum()
   }

   /// The frame showing `ms` milliseconds in, looping over all of them.
   pub fn frame_at(&self, ms: u64) -> usize {
      let mut left = ms % self.length().max(1);
      for (at, &delay) in self.delays.iter().enumerate() {
         if left < u64::from(delay) {
            return at;
         }
         left -= u64::from(delay);
      }
      0
   }

   /// The top left corner of frame `at` in the atlas.
   pub fn cell(&self, at: usize) -> [u32; 2] {
      let at = u32::try_from(at).unwrap_or(0);
      let [width, height] = self.frame;
      [at % self.columns * width, at / self.columns * height]
   }
}

/// Reads every frame of the GIF `name` in `dir`, `walker.gif` or
/// `walker-react.gif`, which mustn't lead out of it.
pub fn walker(dir: &Path, name: &str) -> Result<Walker, String> {
   let bytes = read_contained(dir, name)?;
   if !(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
      return Err(format!("{name} isn't a GIF"));
   }
   decode_walker(&bytes, name)
}

/// Refuses a screen or frame of `width` by `height` in the GIF `name`, named
/// `what`, outside 1 to [`WALKER_SIDE`] pixels a side.
fn walker_side(name: &str, what: &str, width: u32, height: u32) -> Result<(), String> {
   let fits = |side| (1..=WALKER_SIDE).contains(&side);
   if fits(width) && fits(height) {
      Ok(())
   } else {
      Err(format!(
         "{name}'s {what} is {width}x{height}, outside 1 to 512 px a side"
      ))
   }
}

fn decode_walker(bytes: &[u8], name: &str) -> Result<Walker, String> {
   let failed = |err: gif::DecodingError| format!("reading {name}: {err}");
   let mut options = gif::DecodeOptions::new();
   options.set_color_output(gif::ColorOutput::RGBA);
   let mut decoder = options.read_info(bytes).map_err(failed)?;
   let (width, height) = (u32::from(decoder.width()), u32::from(decoder.height()));
   walker_side(name, "screen", width, height)?;
   let (screen_width, screen_height) = (width as usize, height as usize);
   let mut canvas = vec![0_u8; screen_width * screen_height * 4];
   let mut frames = Vec::new();
   let mut delays = Vec::new();
   while let Some(frame) = decoder.next_frame_info().map_err(failed)? {
      let (left, top) = (usize::from(frame.left), usize::from(frame.top));
      let (frame_width, frame_height) = (frame.width, frame.height);
      let (delay, dispose) = (frame.delay, frame.dispose);
      if frames.len() == WALKER_FRAMES {
         return Err(format!("{name} has over 64 frames"));
      }
      if (frames.len() + 1) * canvas.len() > WALKER_BYTES {
         return Err(format!("{name}'s frames are over 64 MB"));
      }
      walker_side(
         name,
         "frame",
         u32::from(frame_width),
         u32::from(frame_height),
      )?;
      let (frame_width, frame_height) = (usize::from(frame_width), usize::from(frame_height));
      let mut pixels = vec![0; decoder.buffer_size()];
      decoder.read_into_buffer(&mut pixels).map_err(failed)?;
      let before = (dispose == gif::DisposalMethod::Previous).then(|| canvas.clone());
      // Pixels past the screen's edge are dropped, and transparent ones leave
      // what the frames before drew.
      let span = frame_width.min(screen_width.saturating_sub(left));
      let rows = frame_height.min(screen_height.saturating_sub(top));
      for y in 0..rows {
         for x in 0..span {
            let from = (y * frame_width + x) * 4;
            let pixel = &pixels[from..from + 4];
            if pixel[3] != 0 {
               let to = ((top + y) * screen_width + left + x) * 4;
               canvas[to..to + 4].copy_from_slice(pixel);
            }
         }
      }
      frames.push(canvas.clone());
      delays.push((u32::from(delay) * 10).max(WALKER_MIN_DELAY));
      match (dispose, before) {
         // A frame wholly past the right edge has nothing to clear, and its
         // offset would index past the canvas.
         (gif::DisposalMethod::Background, _) if span > 0 => {
            for y in 0..rows {
               let at = ((top + y) * screen_width + left) * 4;
               canvas[at..at + span * 4].fill(0);
            }
         },
         (_, Some(before)) => canvas = before,
         _ => {},
      }
   }
   if frames.is_empty() {
      return Err(format!("{name} has no frame"));
   }
   Ok(pack(&frames, [width, height], delays))
}

/// Packs `frames` of `frame` pixels into as few rows as fit [`MAX_SIDE`].
fn pack(frames: &[Vec<u8>], frame: [u32; 2], delays: Vec<u32>) -> Walker {
   let [width, height] = frame;
   let count = u32::try_from(frames.len()).unwrap_or(u32::MAX);
   // At least 8 columns of 512 px frames, so 64 of them fit in 4096x4096.
   let columns = count.min(MAX_SIDE / width).max(1);
   let atlas = Picture {
      width:  columns * width,
      height: count.div_ceil(columns) * height,
      rgba:   Vec::new(),
   };
   let mut walker = Walker {
      atlas,
      frame,
      columns,
      delays,
   };
   let atlas_width = walker.atlas.width as usize;
   let mut rgba = vec![0; atlas_width * walker.atlas.height as usize * 4];
   let row = width as usize * 4;
   for (at, pixels) in frames.iter().enumerate() {
      let [x, y] = walker.cell(at).map(|side| side as usize);
      for (line, pixels) in pixels.chunks_exact(row).enumerate() {
         let to = ((y + line) * atlas_width + x) * 4;
         rgba[to..to + row].copy_from_slice(pixels);
      }
   }
   walker.atlas.rgba = rgba;
   walker
}

#[cfg(test)]
mod tests {
   use super::*;

   /// A PNG of `width` by `height` RGB pixels, red growing to the right.
   fn png(width: u32, height: u32) -> Vec<u8> {
      let mut out = Vec::new();
      let mut encoder = png::Encoder::new(&mut out, width, height);
      encoder.set_color(png::ColorType::Rgb);
      encoder.set_depth(png::BitDepth::Eight);
      let mut writer = encoder.write_header().expect("header");
      let row = (0..width).flat_map(|x| [u8::try_from(x % 256).unwrap_or(0), 10, 20]);
      let data = (0..height).flat_map(|_| row.clone()).collect::<Vec<u8>>();
      writer.write_image_data(&data).expect("pixels");
      writer.finish().expect("finish");
      out
   }

   #[test]
   fn a_png_reads_as_rgba() {
      let picture = decode(&png(3, 2)).expect("decodes");
      assert_eq!((picture.width, picture.height), (3, 2));
      assert_eq!(&picture.rgba[..8], &[0, 10, 20, 255, 1, 10, 20, 255]);
   }

   #[test]
   fn a_data_url_holds_a_picture() {
      let url = format!(
         "data:image/png;base64,{}",
         base64::engine::general_purpose::STANDARD.encode(png(2, 2))
      );
      let picture = load(&url, Path::new(".")).expect("loads");
      assert_eq!((picture.width, picture.height), (2, 2));
      assert!(load("data:image/png,raw", Path::new(".")).is_err());
   }

   /// A fresh folder for one test, with a `stickers` folder in it.
   fn scratch(test: &str) -> (std::path::PathBuf, std::path::PathBuf) {
      let root = std::env::temp_dir().join(format!("sunbird-{test}-{}", std::process::id()));
      let _ = fs::remove_dir_all(&root);
      let dir = root.join("stickers");
      fs::create_dir_all(dir.join("pics")).expect("stickers dir");
      (root, dir)
   }

   #[test]
   fn files_stay_in_the_stickers_folder() {
      let (root, dir) = scratch("picture");
      fs::write(dir.join("in.png"), png(2, 1)).expect("write");
      fs::write(dir.join("pics").join("in.png"), png(2, 1)).expect("write");
      fs::write(root.join("out.png"), png(2, 1)).expect("write");
      assert!(load("in.png", &dir).is_ok());
      assert!(load("pics/in.png", &dir).is_ok());
      assert!(load("../out.png", &dir).is_err());
      assert!(load("pics/../in.png", &dir).is_err());
      assert!(load(&root.join("out.png").to_string_lossy(), &dir).is_err());
      assert!(load("nope.png", &dir).is_err());
      for name in [
         r"\\host\share\a.png",
         "//host/share/a.png",
         "C:/a.png",
         "in.png:zone",
      ] {
         assert!(read_contained(&dir, name).is_err(), "{name}");
      }
      let _ = fs::remove_dir_all(&root);
   }

   #[test]
   fn symlinks_may_not_lead_out() {
      let (root, dir) = scratch("picture-links");
      fs::write(dir.join("in.png"), png(2, 1)).expect("write");
      fs::write(root.join("out.png"), png(2, 1)).expect("write");
      std::os::unix::fs::symlink(root.join("out.png"), dir.join("out.png")).expect("link out");
      std::os::unix::fs::symlink(dir.join("in.png"), dir.join("pics").join("in.png"))
         .expect("link in");
      assert!(load("out.png", &dir).is_err());
      assert!(load("pics/in.png", &dir).is_ok());
      let _ = fs::remove_dir_all(&root);
   }

   #[test]
   fn files_over_32_mb_are_refused() {
      let (root, dir) = scratch("picture-big");
      let file = fs::File::create(dir.join("big.png")).expect("create");
      file.set_len(MAX_BYTES + 1).expect("grow");
      let err = load("big.png", &dir).expect_err("refused");
      assert!(err.contains("over 32 MB"), "{err}");
      let _ = fs::remove_dir_all(&root);
   }

   #[test]
   fn sides_over_8192_are_refused() {
      let err = decode(&png(MAX_DECODE_SIDE + 1, 1)).expect_err("refused");
      assert!(err.contains("too big"), "{err}");
      assert!(check_size(MAX_DECODE_SIDE, 1).is_ok());
   }

   #[test]
   fn a_webp_reads_as_rgba() {
      let rgba = [255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 64];
      let mut file = Vec::new();
      image_webp::WebPEncoder::new(&mut file)
         .encode(&rgba, 3, 1, image_webp::ColorType::Rgba8)
         .expect("encode");
      let picture = decode(&file).expect("decodes");
      assert_eq!((picture.width, picture.height), (3, 1));
      assert_eq!(picture.rgba, rgba);
      let mut opaque = Vec::new();
      image_webp::WebPEncoder::new(&mut opaque)
         .encode(&[1, 2, 3, 4, 5, 6], 2, 1, image_webp::ColorType::Rgb8)
         .expect("encode");
      let picture = decode(&opaque).expect("decodes");
      assert_eq!(picture.rgba, [1, 2, 3, 255, 4, 5, 6, 255]);
   }

   #[test]
   fn a_gif_reads_its_first_frame_where_it_sits() {
      let palette = [0, 0, 0, 255, 0, 0, 0, 255, 0];
      let mut file = Vec::new();
      {
         let mut encoder = gif::Encoder::new(&mut file, 4, 4, &palette).expect("header");
         let mut first = gif::Frame::from_indexed_pixels(2, 2, vec![1, 1, 1, 1], None);
         (first.left, first.top) = (1, 1);
         encoder.write_frame(&first).expect("first frame");
         let second = gif::Frame::from_indexed_pixels(4, 4, vec![2; 16], None);
         encoder.write_frame(&second).expect("second frame");
      }
      let picture = decode(&file).expect("decodes");
      assert_eq!((picture.width, picture.height), (4, 4));
      for y in 0..4 {
         for x in 0..4 {
            let at = (y * 4 + x) * 4;
            let expected = if (1..3).contains(&x) && (1..3).contains(&y) {
               [255, 0, 0, 255]
            } else {
               [0, 0, 0, 0]
            };
            assert_eq!(picture.rgba[at..at + 4], expected, "pixel {x},{y}");
         }
      }
   }

   #[test]
   fn other_files_are_refused() {
      assert!(decode(b"BM......").is_err());
      assert!(decode(b"GIF89a....").is_err());
      assert!(decode(b"RIFF....WEBP broken").is_err());
      assert!(decode(b"\x89PNG\r\n\x1a\n broken").is_err());
   }

   /// Black, red and green: index 0 is transparent in [`gif_frame`]s.
   const PALETTE: [u8; 9] = [0, 0, 0, 255, 0, 0, 0, 255, 0];

   /// A frame at `left`, `top`, `width` pixels wide, of palette indexes.
   fn gif_frame(
      (left, top, width): (u16, u16, u16),
      pixels: &[u8],
      delay: u16,
      dispose: gif::DisposalMethod,
   ) -> gif::Frame<'static> {
      let height = u16::try_from(pixels.len()).expect("small frame") / width;
      let mut frame = gif::Frame::from_indexed_pixels(width, height, pixels.to_vec(), Some(0));
      (frame.left, frame.top, frame.delay, frame.dispose) = (left, top, delay, dispose);
      frame
   }

   /// A GIF of a `width` by `height` screen holding `frames`.
   fn animated(width: u16, height: u16, frames: &[gif::Frame<'_>]) -> Vec<u8> {
      let mut file = Vec::new();
      {
         let mut encoder = gif::Encoder::new(&mut file, width, height, &PALETTE).expect("header");
         for frame in frames {
            encoder.write_frame(frame).expect("frame");
         }
      }
      file
   }

   #[test]
   fn walker_frames_build_on_each_other() {
      use gif::DisposalMethod::{
         Background,
         Keep,
         Previous,
      };
      const RED: [u8; 4] = [255, 0, 0, 255];
      const GREEN: [u8; 4] = [0, 255, 0, 255];
      const CLEAR: [u8; 4] = [0; 4];
      let file = animated(3, 1, &[
         gif_frame((0, 0, 3), &[1, 1, 1], 0, Keep),
         gif_frame((1, 0, 1), &[2], 6, Background),
         gif_frame((2, 0, 1), &[2], 6, Previous),
         gif_frame((0, 0, 1), &[0], 6, Keep),
      ]);
      let walker = decode_walker(&file, "walker.gif").expect("decodes");
      assert_eq!(walker.frame, [3, 1]);
      assert_eq!(walker.delays, [20, 60, 60, 60]);
      let frame = |at| {
         let [x, y] = walker.cell(at);
         let start = ((y * walker.atlas.width + x) * 4) as usize;
         walker.atlas.rgba[start..start + 12].to_vec()
      };
      assert_eq!(frame(0), [RED, RED, RED].concat());
      assert_eq!(frame(1), [RED, GREEN, RED].concat(), "drawn over frame 0");
      assert_eq!(frame(2), [RED, CLEAR, GREEN].concat(), "frame 1 cleared");
      assert_eq!(frame(3), [RED, CLEAR, RED].concat(), "frame 2 taken back");
   }

   #[test]
   fn walker_frames_off_the_screen_draw_nothing() {
      use gif::DisposalMethod::{
         Background,
         Keep,
      };
      let file = animated(3, 1, &[
         gif_frame((0, 0, 3), &[1, 1, 1], 6, Keep),
         gif_frame((5, 0, 1), &[2], 6, Background),
         gif_frame((0, 4, 1), &[2], 6, Background),
      ]);
      let walker = decode_walker(&file, "walker.gif").expect("decodes");
      let red = [255, 0, 0, 255].repeat(3);
      for at in 0..3 {
         let [x, y] = walker.cell(at);
         let start = ((y * walker.atlas.width + x) * 4) as usize;
         assert_eq!(walker.atlas.rgba[start..start + 12], red, "frame {at}");
      }
   }

   #[test]
   fn walker_frames_loop() {
      let walker = Walker {
         atlas:   Picture::missing(),
         frame:   [1, 1],
         columns: 3,
         delays:  vec![20, 60, 60],
      };
      let shown = [0, 19, 20, 79, 80, 139, 140, 160].map(|ms| walker.frame_at(ms));
      assert_eq!(shown, [0, 0, 1, 1, 2, 2, 0, 1]);
   }

   #[test]
   fn walker_frames_pack_into_rows_of_4096_px() {
      let frames = (0..9)
         .map(|_| gif_frame((0, 0, 512), &[1; 512], 6, gif::DisposalMethod::Keep))
         .collect::<Vec<_>>();
      let walker = decode_walker(&animated(512, 1, &frames), "walker.gif").expect("decodes");
      assert_eq!(walker.columns, 8);
      assert_eq!((walker.atlas.width, walker.atlas.height), (4096, 2));
      assert_eq!((walker.cell(7), walker.cell(8)), ([3584, 0], [0, 1]));
      let alpha = |x: usize, y: usize| walker.atlas.rgba[(y * 4096 + x) * 4 + 3];
      assert_eq!(
         (alpha(4095, 0), alpha(511, 1), alpha(512, 1)),
         (255, 255, 0)
      );
   }

   #[test]
   fn walker_gifs_past_the_caps_are_refused() {
      let one = || gif_frame((0, 0, 1), &[1], 0, gif::DisposalMethod::Keep);
      let err = decode_walker(&animated(513, 1, &[one()]), "walker.gif").expect_err("too wide");
      assert!(err.contains("screen is 513x1"), "{err}");
      let wide = gif_frame((0, 0, 513), &[1; 513], 0, gif::DisposalMethod::Keep);
      let err = decode_walker(&animated(1, 1, &[wide]), "walker.gif").expect_err("frame too wide");
      assert!(err.contains("frame is 513x1"), "{err}");
      let many = (0..65).map(|_| one()).collect::<Vec<_>>();
      let err = decode_walker(&animated(1, 1, &many), "walker-react.gif").expect_err("too many");
      assert_eq!(err, "walker-react.gif has over 64 frames");
      assert!(decode_walker(&animated(1, 1, &many[..64]), "walker.gif").is_ok());
      assert!(decode_walker(&animated(1, 1, &[]), "walker.gif").is_err());
   }

   #[test]
   fn walker_gif_stays_in_the_stickers_folder() {
      let (root, dir) = scratch("walker");
      let missing = "no walker.gif in the stickers folder";
      assert_eq!(walker(&dir, "walker.gif").expect_err("missing"), missing);
      fs::write(dir.join("walker.gif"), png(2, 1)).expect("write");
      assert_eq!(
         walker(&dir, "walker.gif").expect_err("a PNG"),
         "walker.gif isn't a GIF"
      );
      fs::remove_file(dir.join("walker.gif")).expect("remove");
      let gif = animated(1, 1, &[gif_frame(
         (0, 0, 1),
         &[1],
         0,
         gif::DisposalMethod::Keep,
      )]);
      fs::write(root.join("out.gif"), &gif).expect("write");
      std::os::unix::fs::symlink(root.join("out.gif"), dir.join("walker.gif")).expect("link out");
      assert_eq!(walker(&dir, "walker.gif").expect_err("leads out"), missing);
      fs::remove_file(dir.join("walker.gif")).expect("remove");
      fs::write(dir.join("walker.gif"), &gif).expect("write");
      assert!(walker(&dir, "walker.gif").is_ok());
      let _ = fs::remove_dir_all(&root);
   }

   #[test]
   fn big_pictures_shrink_by_whole_steps() {
      let picture = Picture {
         width:  MAX_SIDE * 2 + 1,
         height: 2,
         rgba:   vec![200; (MAX_SIDE as usize * 2 + 1) * 2 * 4],
      };
      let small = shrink(picture);
      assert_eq!((small.width, small.height), (2731, 1));
      assert_eq!(small.rgba.len(), 2731 * 4);
      assert!(small.rgba.iter().all(|&sample| sample == 200));
   }

   #[test]
   fn the_users_picture_comes_before_the_built_in_one() {
      let dir = std::env::temp_dir().join(format!("shader-built-in-{}", std::process::id()));
      let built_in = dir.join(BUILT_IN);
      fs::create_dir_all(&built_in).unwrap();
      fs::write(built_in.join("a.gif"), "ours").unwrap();
      let ours = read_contained(&dir, "a.gif");
      fs::write(dir.join("a.gif"), "mine").unwrap();
      let mine = read_contained(&dir, "a.gif");
      let missing = read_contained(&dir, "b.gif");
      let out = read_contained(&built_in, "../a.gif");
      fs::remove_dir_all(&dir).unwrap();

      assert_eq!(ours.as_deref(), Ok(b"ours".as_slice()));
      assert_eq!(mine.as_deref(), Ok(b"mine".as_slice()));
      assert_eq!(missing, Err("no b.gif in the stickers folder".to_owned()));
      assert!(out.is_err());
   }
}
