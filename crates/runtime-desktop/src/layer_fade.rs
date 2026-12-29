//! Opens and closes Discord's settings without their fade, for the
//! `no-animation-layer-fade` tweak ([`phoenix_sigs::locate::layer_fade`]).
//!
//! Every spring of Discord's goes through one Mana function. While the tweak is
//! held, the few named after the settings layer answer their target at once and
//! say they have come to rest, which is also what takes a closed layer down.
//! The spring itself still runs, so turning the tweak off needs nothing.
//!
//! The veil behind them has a spring of its own that dialogs share, so it is
//! settled where the layers' card is told how much of it shows. A dialog draws
//! its own veil and keeps its fade.

use std::{
   ffi::c_void,
   ptr,
   sync::{
      OnceLock,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::layer_fade::{
   self,
   LayerFade,
};

/// `animate(out, &id, &transition, from, to, _, window, cx, location) -> out`.
type AnimateFn = unsafe extern "C" fn(
   *mut u8,
   *const usize,
   *const c_void,
   f32,
   f32,
   u32,
   *mut c_void,
   *mut c_void,
   *const c_void,
) -> *mut u8;

/// `card(out, &layer, open, instant, window, cx, veil) -> out`.
#[cfg(all(target_os = "linux", x86_desktop))]
type CardFn =
   unsafe extern "C" fn(*mut u8, *const c_void, u32, u32, *mut c_void, *mut c_void, f32) -> *mut u8;

/// The words of a named `ElementId`: its tag, hash and `SharedString`.
const ID_WORDS: usize = 5;

static FOUND: OnceLock<LayerFade> = OnceLock::new();
static ANIMATE: OnceLock<AnimateFn> = OnceLock::new();
#[cfg(all(target_os = "linux", x86_desktop))]
static CARD: OnceLock<CardFn> = OnceLock::new();
static ON: AtomicBool = AtomicBool::new(false);

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::get("layer_fade::layer_fade", || layer_fade::layer_fade(ix)) {
      Ok(found) => found,
      Err(err) => {
         crate::health::missed(
            crate::health::LINUX_X64,
            &format!("layer fade: {err}, the settings keep fading"),
         );
         return;
      },
   };
   let at = found.animate;
   let _ = FOUND.set(found);
   // SAFETY: runs from `prepare` before Discord's threads, and the locator
   // checked `animate`'s arguments, which the detour takes with the return slot
   // first.
   let Some(orig) = (unsafe {
      crate::hook_sret::<AnimateFn>(
         image,
         at,
         animate as *const () as usize,
         "layer fade: hook failed",
      )
   }) else {
      return;
   };
   let _ = ANIMATE.set(orig);
   log::info!("layer fade: hooked @ {at:#x}");
   #[cfg(all(target_os = "linux", x86_desktop))]
   install_veil(image, ix);
}

#[cfg(all(target_os = "linux", x86_desktop))]
fn install_veil(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = crate::located::get("layer_fade::settings_veil", || {
      layer_fade::settings_veil(ix)
   });
   let at = match found {
      Ok(Some(at)) => at,
      Ok(None) => return,
      Err(err) => {
         log::warn!("layer fade: {err}, the veil behind the settings keeps fading");
         return;
      },
   };
   // SAFETY: as in `install`, the locator checked the card's arguments, and
   // that no stack holds more of them.
   let Some(orig) = (unsafe {
      crate::hook_sret::<CardFn>(
         image,
         at,
         card as *const () as usize,
         "layer fade: veil hook failed",
      )
   }) else {
      return;
   };
   let _ = CARD.set(orig);
   log::info!("layer fade: hooked the settings card @ {at:#x}");
}

pub fn ready() -> bool {
   ANIMATE.get().is_some()
}

pub fn enable(on: bool) {
   ON.store(on, Ordering::Release);
}

/// Whether the words of an id hold one of `names`, by the address and length
/// Discord's code gives it.
fn is_layer(id: &[usize], names: &[(usize, usize)]) -> bool {
   id.windows(2)
      .any(|words| names.contains(&(words[0], words[1])))
}

unsafe extern "C" fn animate(
   out: *mut u8,
   id: *const usize,
   transition: *const c_void,
   from: f32,
   to: f32,
   flag: u32,
   window: *mut c_void,
   app: *mut c_void,
   location: *const c_void,
) -> *mut u8 {
   let layer = FOUND.get().filter(|found| {
      ON.load(Ordering::Acquire) && !id.is_null() && {
         // SAFETY: the caller's `ElementId`, on its own frame, before the call
         // takes it.
         let id = unsafe { ptr::read_unaligned(id.cast::<[usize; ID_WORDS]>()) };
         is_layer(&id, &found.names)
      }
   });
   // SAFETY: the call's own arguments.
   let out = unsafe { ANIMATE.wait()(out, id, transition, from, to, flag, window, app, location) };
   if let Some(found) = layer
      && !out.is_null()
   {
      // SAFETY: the spring `animate` just wrote to `out`, whose `f32` value and
      // `bool` the locator read off the helper that reads them back.
      unsafe {
         out.add(found.value).cast::<f32>().write_unaligned(to);
         out.add(found.finished).write(1);
      }
   }
   out
}

/// How much of the veil to show behind settings that do not fade, for the
/// `veil` Discord would show: all of it while they are open, none once they
/// close. Where Discord shows none, a dialog over the settings draws it.
#[cfg(all(target_os = "linux", x86_desktop))]
fn settled(open: bool, veil: f32) -> f32 {
   if open && veil > 0.0 { 1.0 } else { 0.0 }
}

#[cfg(all(target_os = "linux", x86_desktop))]
unsafe extern "C" fn card(
   out: *mut u8,
   layer: *const c_void,
   open: u32,
   instant: u32,
   window: *mut c_void,
   app: *mut c_void,
   veil: f32,
) -> *mut u8 {
   let veil = if ON.load(Ordering::Acquire) {
      // A `bool`, so its low byte is all the caller has to set.
      settled(open & 0xFF != 0, veil)
   } else {
      veil
   };
   // SAFETY: the call's own arguments.
   unsafe { CARD.wait()(out, layer, open, instant, window, app, veil) }
}

#[cfg(test)]
mod tests {
   use super::is_layer;

   #[cfg(all(target_os = "linux", x86_desktop))]
   #[test]
   fn the_veil_stands_with_the_settings_and_goes_with_them() {
      use super::settled;

      assert_eq!([settled(true, 0.2), settled(true, 1.0)], [1.0; 2]);
      assert_eq!([settled(false, 1.0), settled(false, 0.2)], [0.0; 2]);
      // A dialog over the settings holds the veil.
      assert_eq!([settled(true, 0.0), settled(false, 0.0)], [0.0; 2]);
   }

   #[test]
   fn an_id_is_told_by_its_text_and_length() {
      let names = [(0x1000, 12), (0x2000, 26)];
      assert!(is_layer(&[5, 77, 0x18, 0x1000, 12], &names));
      assert!(!is_layer(&[5, 77, 0x18, 0x1000, 26], &names));
      assert!(!is_layer(&[0x1000, 77, 0x18, 0x3000, 12], &names));
   }
}
