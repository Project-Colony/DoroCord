//! Doro walking along the bottom of Discord's window: the frames of
//! `walker.gif`, which [`crate::vulkan`] draws over the UI at the end of the
//! window pass, entering at the left edge and leaving past the right one.
//!
//! Pressing the left button on her, or asking for a walk while one runs,
//! stops her where she stands to play `walker-react.gif` three times through.
//! She then walks on. Presses and asks during that change nothing. Each walk
//! reads both files again, so they can change without a restart.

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
   input::Input,
   picture::{
      self,
      Walker,
   },
   vulkan,
};

/// How fast Doro walks, in logical pixels a second.
const SPEED: f32 = 120.0;
/// What plays when she is clicked.
const REACT: &str = "walker-react.gif";
/// How many times through a reaction plays it.
const REACT_LOOPS: u32 = 3;

struct Walk {
   walker:     Arc<Walker>,
   started:    Instant,
   generation: u64,
   /// `walker-react.gif`'s frames once a reaction read them, or `Err` when
   /// they couldn't be read, which was logged.
   react:      Option<Result<Arc<Walker>, ()>>,
   timeline:   Timeline,
   /// Whether the left button was held at the last window draw, starting
   /// held so a press from before the walk doesn't count.
   held:       bool,
}

impl Walk {
   /// Starts a reaction `elapsed` into the walk, unless one plays, reading
   /// `walker-react.gif` the first time.
   fn react(&mut self, elapsed: Duration) {
      if self.timeline.at(elapsed).1.is_some() {
         return;
      }
      // shortcut: decodes under the walk's lock, which window draws wait on,
      // so a big GIF holds up a frame; decode on a thread if that shows.
      let react = self.react.get_or_insert_with(|| {
         // A window draw runs this inside a Vulkan hook, where a panic
         // unwinding into Discord's frames would end Discord.
         std::panic::catch_unwind(|| picture::walker(&background::stickers(), REACT))
            .unwrap_or_else(|_| Err(format!("reading {REACT} panicked")))
            .map(Arc::new)
            .map_err(|err| warn!("walker: {err}, Doro won't react during this walk"))
      });
      if let Ok(react) = react {
         let length = Duration::from_millis(react.length()) * REACT_LOOPS;
         self.timeline.react(elapsed, length);
      }
   }

   /// Notes the left button `input` reads `elapsed` into the walk, on a
   /// window of `size` pixels: a press on Doro starts her reaction.
   fn track(&mut self, elapsed: Duration, size: [u32; 2], input: &Input) {
      let pressed = input.down && !self.held;
      self.held = input.down;
      let (walked, reacting) = self.timeline.at(elapsed);
      if pressed
         && reacting.is_none()
         && let Some(placed) = place(&self.walker, walked, None, size, input.scale)
         && hit(placed.rect, input.mouse)
      {
         self.react(elapsed);
      }
   }

   /// What a window of `size` pixels with `scale` pixels a logical pixel
   /// draws `elapsed` into the walk.
   fn shot(&self, elapsed: Duration, size: [u32; 2], scale: f32) -> Shot {
      let (walked, into) = self.timeline.at(elapsed);
      let react = into.zip(self.react.as_ref().and_then(|react| react.as_ref().ok()));
      Shot {
         generation: self.generation,
         walker:     Arc::clone(&self.walker),
         react:      react.map(|(_, react)| Arc::clone(react)),
         placed:     place(
            &self.walker,
            walked,
            react.map(|(into, react)| (&**react, into)),
            size,
            scale,
         ),
      }
   }
}

/// When a walk's reactions play, as times into the walk.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Timeline {
   /// How long the reactions before the last one took together.
   paused:   Duration,
   /// When the last reaction began, and how long it plays.
   reaction: Option<(Duration, Duration)>,
}

impl Timeline {
   /// How long Doro has walked `elapsed` into the walk, and how far into a
   /// reaction playing then.
   fn at(&self, elapsed: Duration) -> (Duration, Option<Duration>) {
      match self.reaction {
         Some((since, length)) if elapsed < since + length => {
            (
               since.saturating_sub(self.paused),
               Some(elapsed.saturating_sub(since)),
            )
         },
         Some((_, length)) => (elapsed.saturating_sub(self.paused + length), None),
         None => (elapsed.saturating_sub(self.paused), None),
      }
   }

   /// Starts a reaction playing for `length` `elapsed` into the walk, unless
   /// one plays.
   fn react(&mut self, elapsed: Duration, length: Duration) {
      match self.reaction {
         Some((since, last)) if elapsed < since + last => return,
         Some((_, last)) => self.paused += last,
         None => {},
      }
      self.reaction = Some((elapsed, length));
   }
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

/// What a window pass draws of the walk.
pub struct Shot {
   pub generation: u64,
   pub walker:     Arc<Walker>,
   /// `walker-react.gif`'s frames while Doro reacts, which `placed` reads.
   pub react:      Option<Arc<Walker>>,
   /// Where it draws, or `None` once Doro walked past the right edge.
   pub placed:     Option<Placed>,
}

/// The walk running, as a window pass of `size` pixels draws it, with what
/// `input` reads of the window's pointer. A press on Doro starts her
/// reaction.
pub fn current(size: [u32; 2], input: &Input) -> Option<Shot> {
   let mut walk = walk();
   let walk = walk.as_mut()?;
   let elapsed = walk.started.elapsed();
   walk.track(elapsed, size, input);
   Some(walk.shot(elapsed, size, input.scale))
}

/// Starts a walk, or a reaction while one runs. Says why no walk can start.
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
      if let Some(walk) = walk().as_mut() {
         let elapsed = walk.started.elapsed();
         walk.react(elapsed);
      }
      return Ok(());
   }
   let walker = picture::walker(&background::stickers(), "walker.gif")?;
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
      react:      None,
      timeline:   Timeline::default(),
      held:       true,
   });
   WALKING.store(true, Ordering::Release);
   drop(walk);
   info!("walker: walking a {width}x{height} GIF of {frames} frames");
   if !background::changed() {
      stop();
      return Err("DoroCord can't keep frames running on this Discord build".to_owned());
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

/// Where a walk draws on a window of `size` pixels with `scale` pixels a
/// logical pixel once Doro has walked for `walked`: at the bottom edge, the
/// GIF's size in logical pixels, its right edge at the window's left edge
/// when she starts. While `react` plays, its frame `into` it draws instead,
/// on the same bottom edge and centred where she stands. `None` once she has
/// walked past the right edge.
#[expect(
   clippy::cast_precision_loss,
   reason = "windows and GIFs are far below 2^24 pixels wide"
)]
pub fn place(
   walker: &Walker,
   walked: Duration,
   react: Option<(&Walker, Duration)>,
   size: [u32; 2],
   scale: f32,
) -> Option<Placed> {
   let [window_width, window_height] = size.map(|side| side as f32);
   let width = walker.frame[0] as f32 * scale;
   // Whole pixels, so the frame's texels don't shimmer as it moves.
   let x = (SPEED * scale * walked.as_secs_f32()).round() - width;
   if x >= window_width {
      return None;
   }
   let (shown, into, left) = match react {
      Some((react, into)) => {
         let react_width = react.frame[0] as f32 * scale;
         (react, into, (x + (width - react_width) / 2.0).round())
      },
      None => (walker, walked, x),
   };
   let [frame_width, frame_height] = shown.frame.map(|side| side as f32);
   let height = frame_height * scale;
   let ms = u64::try_from(into.as_millis()).unwrap_or(u64::MAX);
   let [cell_x, cell_y] = shown.cell(shown.frame_at(ms)).map(|side| side as f32);
   Some(Placed {
      rect: [left, window_height - height, frame_width * scale, height],
      cell: [cell_x, cell_y, frame_width, frame_height],
   })
}

/// Whether `mouse` is over `rect`, a left, top, width and height, both in
/// the window's pixels.
fn hit(rect: [f32; 4], mouse: Option<[f32; 2]>) -> bool {
   let [left, top, width, height] = rect;
   mouse.is_some_and(|[x, y]| (left..left + width).contains(&x) && (top..top + height).contains(&y))
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::picture::Picture;

   const WINDOW: [u32; 2] = [2560, 1440];

   /// The owner's walker.gif: 7 frames of 200x196, 60 ms each.
   fn doro() -> Walker {
      Walker {
         atlas:   Picture::missing(),
         frame:   [200, 196],
         columns: 7,
         delays:  vec![60; 7],
      }
   }

   /// The owner's walker-react.gif: 8 frames of 160x160, 500 ms in all.
   fn startled() -> Walker {
      Walker {
         atlas:   Picture::missing(),
         frame:   [160, 160],
         columns: 8,
         delays:  vec![50, 50, 100, 50, 50, 50, 50, 100],
      }
   }

   /// A walk of [`doro`] whose reaction already read `react`.
   fn walk_with(react: Result<Walker, ()>) -> Walk {
      Walk {
         walker:     Arc::new(doro()),
         started:    Instant::now(),
         generation: 1,
         react:      Some(react.map(Arc::new)),
         timeline:   Timeline::default(),
         held:       true,
      }
   }

   fn pointer(mouse: Option<[f32; 2]>, down: bool) -> Input {
      Input {
         mouse,
         down,
         focused: true,
         scale: 1.0,
      }
   }

   fn ms(ms: u64) -> Duration {
      Duration::from_millis(ms)
   }

   #[test]
   fn walks_in_from_the_left_along_the_bottom() {
      let walker = doro();
      let at = |elapsed, scale| place(&walker, elapsed, None, WINDOW, scale);
      let start = at(Duration::ZERO, 1.0).expect("enters");
      assert_eq!(start.rect, [-200.0, 1244.0, 200.0, 196.0]);
      assert_eq!(start.cell, [0.0, 0.0, 200.0, 196.0]);
      let second = at(Duration::from_secs(1), 1.0).expect("walks");
      assert_eq!(second.rect, [-80.0, 1244.0, 200.0, 196.0]);
      let doubled = at(Duration::from_secs(1), 2.0).expect("walks");
      assert_eq!(doubled.rect, [-160.0, 1048.0, 400.0, 392.0]);
      let later = at(ms(70), 1.0).expect("walks");
      assert_eq!(later.cell, [200.0, 0.0, 200.0, 196.0]);
      // 2560 + 200 px to walk at 120 px a second.
      assert!(at(ms(22_900), 1.0).is_some());
      assert!(at(Duration::from_secs(23), 1.0).is_none());
   }

   #[test]
   fn reactions_stand_on_her_bottom_edge_centred_on_her() {
      let (walker, react) = (doro(), startled());
      for scale in [1.0, 1.25, 2.0] {
         let walking = place(&walker, ms(1000), None, WINDOW, scale).expect("walks");
         let reacting =
            place(&walker, ms(1000), Some((&react, ms(600))), WINDOW, scale).expect("reacts");
         let [left, top, width, height] = reacting.rect;
         let [walking_left, walking_top, walking_width, walking_height] = walking.rect;
         assert_eq!(top + height, walking_top + walking_height, "at {scale}");
         assert_eq!(top + height, 1440.0);
         let centre = left + width / 2.0;
         assert!((centre - (walking_left + walking_width / 2.0)).abs() <= 0.5);
         assert_eq!([width, height], [160.0 * scale, 160.0 * scale]);
      }
      let reacting =
         place(&walker, ms(1000), Some((&react, ms(600))), WINDOW, 1.0).expect("reacts");
      assert_eq!(reacting.rect, [-60.0, 1280.0, 160.0, 160.0]);
      // 100 ms into its second time through: the third frame.
      assert_eq!(reacting.cell, [320.0, 0.0, 160.0, 160.0]);
   }

   #[test]
   fn presses_hit_her_drawn_rectangle() {
      let rect = [-80.0, 1244.0, 200.0, 196.0];
      assert!(hit(rect, Some([0.0, 1244.0])));
      assert!(hit(rect, Some([119.5, 1439.5])));
      assert!(!hit(rect, Some([120.0, 1300.0])), "past her right edge");
      assert!(!hit(rect, Some([20.0, 1243.0])), "above her");
      assert!(!hit(rect, None));
   }

   #[test]
   fn a_press_on_her_stops_her_for_three_times_through() {
      let mut walk = walk_with(Ok(startled()));
      // At 1 s she covers x -80 to 120 over the bottom 196 px.
      let on_her = Some([20.0, 1300.0]);
      walk.track(ms(1000), WINDOW, &pointer(on_her, false));
      walk.track(ms(1000), WINDOW, &pointer(on_her, true));
      assert_eq!(walk.timeline.at(ms(1700)), (ms(1000), Some(ms(700))));
      let shot = walk.shot(ms(1700), WINDOW, 1.0);
      assert!(shot.react.is_some());
      assert_eq!(shot.placed.expect("drawn").rect, [
         -60.0, 1280.0, 160.0, 160.0
      ]);
      // Presses during it change nothing.
      walk.track(ms(1800), WINDOW, &pointer(on_her, false));
      walk.track(ms(1900), WINDOW, &pointer(Some([0.0, 1300.0]), true));
      walk.react(ms(2000));
      assert_eq!(walk.timeline, Timeline {
         paused:   Duration::ZERO,
         reaction: Some((ms(1000), ms(1500))),
      });
      // After 1.5 s she walks on from where she stopped.
      assert_eq!(walk.timeline.at(ms(2499)).0, ms(1000));
      assert_eq!(walk.timeline.at(ms(2500)), (ms(1000), None));
      let shot = walk.shot(ms(3500), WINDOW, 1.0);
      assert!(shot.react.is_none());
      assert_eq!(shot.placed.expect("drawn").rect, [
         40.0, 1244.0, 200.0, 196.0
      ]);
   }

   #[test]
   fn only_a_fresh_press_on_her_counts() {
      let mut walk = walk_with(Ok(startled()));
      let on_her = Some([20.0, 1300.0]);
      // Held since before the walk.
      walk.track(ms(1000), WINDOW, &pointer(on_her, true));
      for off in [Some([20.0, 1200.0]), Some([120.0, 1300.0]), None] {
         walk.track(ms(1000), WINDOW, &pointer(off, false));
         walk.track(ms(1000), WINDOW, &pointer(off, true));
      }
      assert_eq!(walk.timeline, Timeline::default());
      let mut broken = walk_with(Err(()));
      broken.track(ms(1000), WINDOW, &pointer(on_her, false));
      broken.track(ms(1000), WINDOW, &pointer(on_her, true));
      broken.react(ms(1000));
      assert_eq!(broken.timeline, Timeline::default(), "no walker-react.gif");
      assert!(broken.shot(ms(1000), WINDOW, 1.0).react.is_none());
   }

   #[test]
   fn the_button_during_a_walk_starts_one_reaction() {
      let mut walk = walk_with(Ok(startled()));
      walk.react(ms(1000));
      walk.react(ms(1200));
      assert_eq!(walk.timeline.reaction, Some((ms(1000), ms(1500))));
      // Once it ends, the button starts another from where she stands.
      walk.react(ms(3000));
      assert_eq!(walk.timeline, Timeline {
         paused:   ms(1500),
         reaction: Some((ms(3000), ms(1500))),
      });
      assert_eq!(walk.timeline.at(ms(3500)), (ms(1500), Some(ms(500))));
      assert_eq!(walk.timeline.at(ms(5000)), (ms(2000), None));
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
