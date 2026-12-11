//! Doro walking along the bottom of Discord's window: the frames of
//! `walker.gif`, which [`crate::vulkan`] draws over the UI at the end of the
//! window pass, entering at the left edge and leaving past the right one.
//!
//! A walk asked for while one runs is ignored. Each walk reads the file
//! again, so it can change without a restart.

use std::{
   sync::{
      Arc,
      Mutex,
      MutexGuard,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicU64,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use crate::{
   background,
   picture::{
      self,
      Walker,
   },
   vulkan,
};

/// How fast Doro walks, in logical pixels a second.
const SPEED: f32 = 120.0;

struct Walk {
   walker:     Arc<Walker>,
   started:    Instant,
   generation: u64,
}

static WALK: Mutex<Option<Walk>> = Mutex::new(None);
/// Whether a walk runs, which every draw reads without the lock. Only
/// changed under it.
static WALKING: AtomicBool = AtomicBool::new(false);
/// Bumped by each walk, so the end of one can't end the next.
static WALKS: AtomicU64 = AtomicU64::new(0);

fn walk() -> MutexGuard<'static, Option<Walk>> {
   WALK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether Doro walks.
pub fn walking() -> bool {
   WALKING.load(Ordering::Acquire)
}

/// The walk running: its frames, how long it has run and its number.
pub fn current() -> Option<(Arc<Walker>, Duration, u64)> {
   walk().as_ref().map(|walk| {
      (
         Arc::clone(&walk.walker),
         walk.started.elapsed(),
         walk.generation,
      )
   })
}

/// Starts a walk, or does nothing while one runs. Says why none can start.
pub fn start() -> Result<(), String> {
   if !background::running() {
      return Err("the shader-background library isn't running".to_owned());
   }
   if !vulkan::loaded() {
      return Err("the Vulkan layer isn't loaded, restart Discord".to_owned());
   }
   if let Some(reason) = background::undrawable_reason() {
      return Err(reason);
   }
   if walking() {
      return Ok(());
   }
   let walker = picture::walker(&background::stickers())?;
   let [width, height] = walker.frame;
   let frames = walker.delays.len();
   let mut walk = walk();
   if walk.is_some() {
      return Ok(());
   }
   *walk = Some(Walk {
      walker:     Arc::new(walker),
      started:    Instant::now(),
      generation: WALKS.fetch_add(1, Ordering::Relaxed) + 1,
   });
   WALKING.store(true, Ordering::Release);
   drop(walk);
   info!("walker: walking a {width}x{height} GIF of {frames} frames");
   if !background::changed() {
      stop();
      return Err("Sunbird can't keep frames running on this Discord build".to_owned());
   }
   crate::redraw();
   Ok(())
}

/// Ends walk number `generation`, unless another one runs since.
pub fn finish(generation: u64) {
   let mut walk = walk();
   if walk
      .as_ref()
      .is_none_or(|walk| walk.generation != generation)
   {
      return;
   }
   *walk = None;
   WALKING.store(false, Ordering::Release);
   drop(walk);
   background::changed();
}

/// Ends any walk.
pub fn stop() {
   let mut walk = walk();
   let had = walk.take().is_some();
   WALKING.store(false, Ordering::Release);
   drop(walk);
   if had {
      background::changed();
   }
}

/// Where a walk draws its frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
   /// Left, top, width and height in the window's pixels.
   pub rect: [f32; 4],
   /// The frame's left, top, width and height in the atlas.
   pub cell: [f32; 4],
}

/// Where a walk `elapsed` in draws on a window of `size` pixels with `scale`
/// pixels a logical pixel: at the bottom edge, the GIF's size in logical
/// pixels, its right edge at the window's left edge when it starts. `None`
/// once it has walked past the right edge.
#[expect(
   clippy::cast_precision_loss,
   reason = "windows and GIFs are far below 2^24 pixels wide"
)]
pub fn place(walker: &Walker, elapsed: Duration, size: [u32; 2], scale: f32) -> Option<Placed> {
   let [window_width, window_height] = size.map(|side| side as f32);
   let [frame_width, frame_height] = walker.frame.map(|side| side as f32);
   let [width, height] = [frame_width * scale, frame_height * scale];
   // Whole pixels, so the frame's texels don't shimmer as it moves.
   let x = (SPEED * scale * elapsed.as_secs_f32()).round() - width;
   if x >= window_width {
      return None;
   }
   let ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
   let [cell_x, cell_y] = walker.cell(walker.frame_at(ms)).map(|side| side as f32);
   Some(Placed {
      rect: [x, window_height - height, width, height],
      cell: [cell_x, cell_y, frame_width, frame_height],
   })
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::picture::Picture;

   /// The owner's walker.gif: 7 frames of 200x196, 60 ms each.
   fn doro() -> Walker {
      Walker {
         atlas:   Picture::missing(),
         frame:   [200, 196],
         columns: 7,
         delays:  vec![60; 7],
      }
   }

   #[test]
   fn walks_in_from_the_left_along_the_bottom() {
      let walker = doro();
      let at = |elapsed, scale| place(&walker, elapsed, [2560, 1440], scale);
      let start = at(Duration::ZERO, 1.0).expect("enters");
      assert_eq!(start.rect, [-200.0, 1244.0, 200.0, 196.0]);
      assert_eq!(start.cell, [0.0, 0.0, 200.0, 196.0]);
      let second = at(Duration::from_secs(1), 1.0).expect("walks");
      assert_eq!(second.rect, [-80.0, 1244.0, 200.0, 196.0]);
      let doubled = at(Duration::from_secs(1), 2.0).expect("walks");
      assert_eq!(doubled.rect, [-160.0, 1048.0, 400.0, 392.0]);
      let later = at(Duration::from_millis(70), 1.0).expect("walks");
      assert_eq!(later.cell, [200.0, 0.0, 200.0, 196.0]);
      // 2560 + 200 px to walk at 120 px a second.
      assert!(at(Duration::from_millis(22_900), 1.0).is_some());
      assert!(at(Duration::from_secs(23), 1.0).is_none());
   }

   #[test]
   fn no_walk_starts_while_the_library_is_stopped() {
      assert_eq!(
         start(),
         Err("the shader-background library isn't running".to_owned())
      );
      assert!(!walking());
   }
}
