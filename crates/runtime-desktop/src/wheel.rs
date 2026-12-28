//! Wheel scrolling in the message and DM lists that follows Discord's zoom, for
//! the `wheel-line-height` tweak ([`phoenix_sigs::locate::wheel`]).
//!
//! GPUI scrolls Settings and its other boxes `Window::line_height()` px per
//! wheel line, which grows with Discord's zoom, while the message list and the
//! DM list (`wheel_glide`) scroll a fixed 53/3 px per line, at 150% zoom two
//! thirds as many messages as at 100%. While a plugin holds the tweak and
//! Discord is zoomed in, both handlers' detours store the 53/3 times the zoom
//! in the constant before running, and scale the list's other lines (not whole
//! notches) by the zoom too. Only the UI thread runs the handlers, so it alone
//! writes the constant, and puts 53/3 back on the first event at 100% or after
//! the last hold goes.

use std::sync::{
   Mutex,
   OnceLock,
   PoisonError,
   atomic::{
      AtomicBool,
      AtomicU64,
      Ordering,
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::wheel::{
   self,
   PER_LINE,
   Wheel,
};

/// `(self, &ScrollWheelEvent, phase, &mut Window, &mut App)`.
type HandlerFn = unsafe extern "C" fn(*mut u8, *const u8, u8, *mut u8, *mut u8);
/// `Window::line_height(&Window) -> Pixels`.
type LineHeightFn = unsafe extern "C" fn(*const u8) -> f32;

/// `ScrollWheelEvent`: `delta` is `ScrollDelta`, a `u32` tag (1 for lines)
/// then the `x` and `y` floats, and the rest copies through.
const EVENT_SIZE: usize = 0x1C;
const DELTA_LINES: u32 = 1;
const DELTA_X: usize = 4;
const DELTA_Y: usize = 8;

/// GPUI's line heights stay well inside this, at any zoom.
const SANE: std::ops::RangeInclusive<f32> = 1.0..=500.0;
/// GPUI's line height at 100% zoom, a 16 px rem by the golden ratio, rounded.
/// A notch, three of them, measured 78 px there.
const UNZOOMED: f32 = 26.0;

struct Hooked {
   found:       Wheel,
   line_height: LineHeightFn,
   list:        HandlerFn,
   glide:       Option<HandlerFn>,
}

static HOOKED: OnceLock<Hooked> = OnceLock::new();
static ON: AtomicBool = AtomicBool::new(false);
/// Plugins holding the tweak.
static HOLDERS: Mutex<usize> = Mutex::new(0);
/// The bits the constant holds now, [`PER_LINE`] as shipped.
static WRITTEN: AtomicU64 = AtomicU64::new(PER_LINE.to_bits());

/// Hooks both handlers from [`crate::prepare`], before Discord's threads run.
pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::get("wheel::wheel", || wheel::wheel(ix)) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("wheel line height: {err}, the message list keeps its wheel distance");
         return;
      },
   };
   // SAFETY: runs before Discord's threads, and each detour has its
   // handler's ABI.
   let list = match unsafe { image.hook_entry(found.list, list_detour as *const () as usize) } {
      Ok(trampoline) => trampoline,
      Err(err) => {
         log::warn!("wheel line height: {err}");
         return;
      },
   };
   let glide = found.glide.and_then(|glide| {
      // SAFETY: as above.
      match unsafe { image.hook_entry(glide, glide_detour as *const () as usize) } {
         Ok(trampoline) => Some(trampoline),
         Err(err) => {
            log::warn!("wheel line height: wheel glide: {err}");
            None
         },
      }
   });
   // SAFETY: the trampolines replay the displaced instructions and continue
   // in the handlers, and the locator found `line_height` by its body.
   let hooked = unsafe {
      Hooked {
         found,
         line_height: std::mem::transmute::<usize, LineHeightFn>(found.line_height),
         list: std::mem::transmute::<usize, HandlerFn>(list),
         glide: glide.map(|glide| std::mem::transmute::<usize, HandlerFn>(glide)),
      }
   };
   let _ = HOOKED.set(hooked);
   log::info!("wheel line height: hooked @ {:#x}", found.list);
}

/// Takes a hold, on from the next wheel event. False when this build's
/// handlers were not found.
pub fn acquire() -> bool {
   if HOOKED.get().is_none() {
      return false;
   }
   let mut holders = HOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
   *holders += 1;
   ON.store(true, Ordering::Release);
   drop(holders);
   true
}

/// Drops a hold [`acquire`] took, back to Discord's distances after the last.
pub fn release() {
   let mut holders = HOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
   *holders = holders.saturating_sub(1);
   if *holders == 0 {
      ON.store(false, Ordering::Release);
   }
   drop(holders);
}

/// Whether the handlers glide `lines`: a whole number of notches, as their
/// own test `|lines / 3| == round(|lines / 3|) >= 1` (within 0.001) reads it.
fn notch(lines: f32) -> bool {
   let notches = (lines / 3.0).abs();
   let whole = notches.round();
   whole >= 1.0 && (notches - whole).abs() <= 0.001
}

/// How far a window with lines of `height` is zoomed in, `None` at 100% and
/// below, where the lists scroll as Discord ships them.
fn zoom(height: f32) -> Option<f32> {
   (SANE.contains(&height) && height > UNZOOMED).then_some(height / UNZOOMED)
}

/// What to scale the shipped distances by now, `None` for nothing. Writes the
/// constant when that changes.
fn scale(hooked: &Hooked, window: *mut u8) -> Option<f32> {
   let scale = if ON.load(Ordering::Acquire) && !window.is_null() {
      // SAFETY: GPUI passes the handler its live window, which
      // `line_height` only reads.
      zoom(unsafe { (hooked.line_height)(window) })
   } else {
      None
   };
   let bits = (PER_LINE * scale.map_or(1.0, f64::from)).to_bits();
   if WRITTEN.load(Ordering::Relaxed) != bits && write(hooked, bits) {
      WRITTEN.store(bits, Ordering::Relaxed);
   }
   scale
}

fn write(hooked: &Hooked, bits: u64) -> bool {
   let Some(state) = phoenix_runtime::state() else {
      return false;
   };
   // SAFETY: an aligned `f64` only the two handlers read, both on this
   // thread, which runs no handler while it writes; the write is one word.
   match unsafe {
      state
         .image
         .write_code(hooked.found.per_line, &bits.to_le_bytes())
   } {
      Ok(()) => true,
      Err(err) => {
         log::error!("wheel line height: {err}");
         false
      },
   }
}

extern "C" fn list_detour(
   this: *mut u8,
   event: *const u8,
   phase: u8,
   window: *mut u8,
   app: *mut u8,
) {
   // The jump is written just before `HOOKED` is set, all before Discord runs.
   let hooked = HOOKED.wait();
   if let (Some(scale), Some(_)) = (scale(hooked, window), hooked.found.step)
      && !event.is_null()
   {
      // SAFETY: GPUI passes a live `ScrollWheelEvent`, EVENT_SIZE bytes.
      let mut copy = unsafe { std::ptr::read_unaligned(event.cast::<[u8; EVENT_SIZE]>()) };
      let read = |copy: &[u8; EVENT_SIZE], at: usize| {
         f32::from_le_bytes([copy[at], copy[at + 1], copy[at + 2], copy[at + 3]])
      };
      let tag = u32::from_le_bytes([copy[0], copy[1], copy[2], copy[3]]);
      let lines = read(&copy, DELTA_Y);
      if tag == DELTA_LINES && !notch(lines) {
         // The list scrolls these a fixed `step` px per line at once.
         let mut scaled = lines * scale;
         if notch(scaled) {
            // Off a whole notch, or the list would glide them zoomed twice.
            scaled += 0.01_f32.copysign(scaled);
         }
         let x = read(&copy, DELTA_X) * scale;
         copy[DELTA_X..DELTA_X + 4].copy_from_slice(&x.to_le_bytes());
         copy[DELTA_Y..DELTA_Y + 4].copy_from_slice(&scaled.to_le_bytes());
         // SAFETY: the original handler with the copy in place of the event.
         unsafe { (hooked.list)(this, copy.as_ptr(), phase, window, app) };
         return;
      }
   }
   // SAFETY: the original handler with GPUI's arguments.
   unsafe { (hooked.list)(this, event, phase, window, app) }
}

extern "C" fn glide_detour(
   this: *mut u8,
   event: *const u8,
   phase: u8,
   window: *mut u8,
   app: *mut u8,
) {
   let hooked = HOOKED.wait();
   scale(hooked, window);
   if let Some(glide) = hooked.glide {
      // SAFETY: the original handler with GPUI's arguments.
      unsafe { glide(this, event, phase, window, app) }
   }
}

#[cfg(test)]
mod tests {
   use super::{
      notch,
      zoom,
   };

   #[test]
   fn only_a_zoomed_in_discord_scrolls_further() {
      assert_eq!(zoom(26.0), None, "100%");
      assert_eq!(zoom(13.0), None, "50%");
      assert_eq!(zoom(39.0), Some(1.5), "150%");
      assert_eq!(zoom(52.0), Some(2.0), "200%");
      assert_eq!(zoom(0.0), None);
      assert_eq!(zoom(f32::NAN), None);
   }

   #[test]
   fn notches_are_whole_multiples_of_three() {
      assert!(notch(3.0));
      assert!(notch(-6.0));
      assert!(notch(3.002));
      assert!(!notch(1.5));
      assert!(!notch(4.5));
      assert!(!notch(0.0));
   }
}
