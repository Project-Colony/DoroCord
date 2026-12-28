//! The drawing: a face that a gloved hand presses down and lets go of, all of
//! it made here from a few rounded shapes.

use std::{
   borrow::Cow,
   io::Cursor,
};

use gif::{
   DisposalMethod,
   Encoder,
   Frame,
   Repeat,
};
use image::{
   ImageError,
   ImageReader,
   Limits,
   Rgba,
   RgbaImage,
   imageops::{
      self,
      FilterType,
   },
};

pub const FRAMES: u8 = 10;
/// Room for a picture of 16 megapixels. A plugin's memory never shrinks.
const MEMORY: u64 = 64 << 20;

const GLOVE: [f32; 3] = [255.0, 255.0, 255.0];
const INK: [f32; 3] = [43.0, 43.0, 51.0];
/// How wide the outline is, in parts of the picture.
const STROKE: f32 = 0.014;

/// A line with round ends: from, to and how thick on each side. The hand's
/// middle is at 0, 0, on top of the head.
type Capsule = ([f32; 2], [f32; 2], f32);

const PALM: [Capsule; 2] = [
   ([-0.04, -0.06], [0.12, -0.07], 0.115),
   // The arm, out of the picture.
   ([0.12, -0.08], [0.60, -0.36], 0.085),
];
const FINGERS: [Capsule; 5] = [
   ([-0.02, -0.12], [-0.27, -0.10], 0.046),
   ([-0.02, -0.06], [-0.32, -0.01], 0.050),
   ([-0.02, -0.01], [-0.29, 0.08], 0.050),
   ([0.00, 0.02], [-0.19, 0.14], 0.045),
   ([0.10, 0.00], [0.07, 0.13], 0.048),
];

/// How far `at` is from the edge of `capsule`, negative inside.
fn distance(at: [f32; 2], (from, to, radius): Capsule) -> f32 {
   let [dx, dy] = [to[0] - from[0], to[1] - from[1]];
   let [px, py] = [at[0] - from[0], at[1] - from[1]];
   let along = (dx.mul_add(px, dy * py) / dx.mul_add(dx, dy * dy)).clamp(0.0, 1.0);
   (along.mul_add(-dx, px)).hypot(along.mul_add(-dy, py)) - radius
}

/// The hand at `at`: how much of the pixel it covers and its color. `pixel` is
/// one pixel's width.
fn hand(at: [f32; 2], pixel: f32) -> (f32, [f32; 3]) {
   let palm = PALM
      .iter()
      .map(|&part| distance(at, part))
      .fold(f32::MAX, f32::min);
   let (mut nearest, mut second) = (f32::MAX, f32::MAX);
   for finger in FINGERS {
      let away = distance(at, finger);
      if away < nearest {
         (nearest, second) = (away, nearest);
      } else {
         second = second.min(away);
      }
   }
   let edge = palm.min(nearest);
   // Ink along the outside, and between two fingers past the palm.
   let outside = edge + STROKE;
   let between = (STROKE - (second - nearest)).min(palm);
   let ink = (outside.max(between) / pixel + 0.5).clamp(0.0, 1.0);
   let color = std::array::from_fn(|at| (INK[at] - GLOVE[at]).mul_add(ink, GLOVE[at]));
   ((0.5 - edge / pixel).clamp(0.0, 1.0), color)
}

/// The first picture in `bytes`, a square no larger than `size` pixels.
pub fn open(bytes: Vec<u8>, size: u32) -> Result<RgbaImage, &'static str> {
   let mut limits = Limits::default();
   limits.max_alloc = Some(MEMORY);
   let mut reader = ImageReader::new(Cursor::new(bytes))
      .with_guessed_format()
      .map_err(|_| "That is no picture")?;
   reader.limits(limits);
   let opened = reader.decode().map_err(|err| {
      match err {
         ImageError::Limits(_) => "That picture is too large to open",
         _ => "That is no PNG, JPEG, WebP or GIF picture",
      }
   })?;
   // Once, since every frame shrinks it again.
   let square = size.min(opened.width().max(opened.height()));
   Ok(opened
      .resize_exact(square, square, FilterType::Triangle)
      .into_rgba8())
}

/// Frame `index` of [`FRAMES`], `size` pixels wide and tall.
#[expect(
   clippy::cast_precision_loss,
   clippy::cast_possible_truncation,
   clippy::cast_sign_loss,
   reason = "sizes in pixels, and colors from 0 to 255"
)]
pub fn frame(face: &RgbaImage, size: u32, index: u8) -> RgbaImage {
   let whole = size as f32;
   let turn = f32::from(index) / f32::from(FRAMES) * std::f32::consts::TAU;
   let pressed = 0.5 - turn.cos() / 2.0;
   let (width, height) = (
      0.10f32.mul_add(pressed, 0.76),
      (-0.20f32).mul_add(pressed, 0.80),
   );
   let top = 1.0 - height;
   let face = imageops::resize(
      face,
      ((width * whole) as u32).max(1),
      ((height * whole) as u32).max(1),
      FilterType::Triangle,
   );
   let mut out = RgbaImage::new(size, size);
   imageops::replace(
      &mut out,
      &face,
      ((0.5 - width / 2.0) * whole) as i64,
      i64::from(size - face.height()),
   );
   let middle = [0.52, 0.02f32.mul_add(-pressed, top + 0.05)];
   for (x, y, Rgba([r, g, b, a])) in out.enumerate_pixels_mut() {
      let at = [
         (x as f32 + 0.5) / whole - middle[0],
         (y as f32 + 0.5) / whole - middle[1],
      ];
      let (cover, color) = hand(at, 1.0 / whole);
      if cover > 0.0 {
         // Over nothing, the hand's own color shows and alpha tells how much.
         let under = if *a == 0 { 0.0 } else { 1.0 - cover };
         for (channel, hand) in [&mut *r, &mut *g, &mut *b].into_iter().zip(color) {
            *channel = (f32::from(*channel) - hand).mul_add(under, hand) as u8;
         }
         *a = (255.0 - f32::from(*a)).mul_add(cover, f32::from(*a)) as u8;
      }
      // A GIF's pixel is there or not.
      *a = if *a < 128 { 0 } else { 255 };
   }
   out
}

/// A GIF being written.
pub struct Animation {
   encoder: Encoder<Vec<u8>>,
   /// In hundredths of a second.
   delay:   u16,
}

impl Animation {
   pub fn new(size: u32, delay: u16) -> Result<Self, gif::EncodingError> {
      let size = u16::try_from(size).unwrap_or(u16::MAX);
      let mut encoder = Encoder::new(Vec::new(), size, size, &[])?;
      encoder.set_repeat(Repeat::Infinite)?;
      Ok(Self { encoder, delay })
   }

   pub fn push(&mut self, frame: RgbaImage) -> Result<(), gif::EncodingError> {
      let size = |side: u32| u16::try_from(side).unwrap_or(u16::MAX);
      let (width, height) = (size(frame.width()), size(frame.height()));
      let mut pixels = frame.into_raw();
      let mut frame = Frame::from_rgba_speed(width, height, &mut pixels, 10);
      frame.buffer = Cow::Owned(frame.buffer.into_owned());
      frame.delay = self.delay;
      frame.dispose = DisposalMethod::Background;
      self.encoder.write_frame(&frame)
   }

   pub fn finish(self) -> Result<Vec<u8>, gif::EncodingError> {
      self.encoder.into_inner()
   }
}
