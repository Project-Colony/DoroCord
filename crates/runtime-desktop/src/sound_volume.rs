//! The in-app sound volume the `sound-volume-<n>` tweak sets. The sound
//! player's entry goes through a shim that multiplies the volume argument by
//! the lowest volume any plugin holds, then jumps to the player with every
//! other register as Discord passed it. The ringtone has a command of its own,
//! whose volume is multiplied on its way to the audio thread. Voice, video and
//! the media engine's sounds keep their level.

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::{
   ffi::c_void,
   sync::OnceLock,
};
use std::sync::atomic::{
   AtomicBool,
   AtomicU32,
   AtomicUsize,
   Ordering,
};

use phoenix_hook::image::Image;

/// The factor as `f32` bits, which the shim reads. 1.0 while no plugin holds
/// one, which leaves every volume exact.
static FACTOR: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());
static PLAY: AtomicUsize = AtomicUsize::new(0);
static HOOKED: AtomicBool = AtomicBool::new(false);

/// Hooks the sound player from [`crate::prepare`], before Discord's threads
/// run.
pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   match crate::located::get("sounds::play", || phoenix_sigs::locate::sounds::play(ix)) {
      Ok(play) => {
         // SAFETY: runs before Discord's threads, and the shim keeps the
         // player's ABI.
         let hooked =
            unsafe { crate::hook::<usize>(image, play, shim as *const () as usize, "sounds") };
         if let Some(trampoline) = hooked {
            PLAY.store(trampoline, Ordering::Release);
            HOOKED.store(true, Ordering::Release);
            log::info!("sound volume: hooked @ {play:#x}");
         }
      },
      Err(err) => log::warn!("sound volume: {err}, sounds keep their volume"),
   }
   #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
   install_ringtone(image, ix);
}

/// Hands a command, by its address, to the audio thread.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
type SendFn = unsafe fn(*mut c_void);

/// Where the ringtone's command keeps its volume, and the call that sent it.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
static RINGTONE: OnceLock<(isize, SendFn)> = OnceLock::new();

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn install_ringtone(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::get("sounds::ringtone", || {
      phoenix_sigs::locate::sounds::ringtone(ix)
   }) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("sound volume: {err}, the ringtone keeps its volume");
         return;
      },
   };
   // SAFETY: runs before Discord's threads, and the call passes the command's
   // address alone.
   let hooked = unsafe {
      crate::hook_call::<SendFn>(
         image,
         found.site,
         ring as *const () as usize,
         "sound volume: the ringtone",
      )
   };
   if let Some(send) = hooked {
      let _ = RINGTONE.set((found.volume, send));
      log::info!("sound volume: hooked the ringtone @ {:#x}", found.site);
   }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
unsafe fn ring(command: *mut c_void) {
   let &(volume, send) = RINGTONE.wait();
   // SAFETY: the command is the caller's own, which keeps an `f32` there.
   unsafe {
      let volume = command.byte_offset(volume).cast::<f32>();
      let scaled = volume.read_unaligned() * f32::from_bits(FACTOR.load(Ordering::Acquire));
      volume.write_unaligned(scaled);
      send(command);
   }
}

pub fn ready() -> bool {
   HOOKED.load(Ordering::Acquire)
}

/// Plays sounds at the lowest of `held`, each a percentage, or as Discord
/// does when it is empty.
pub fn set(held: impl IntoIterator<Item = u8>) {
   let lowest = held
      .into_iter()
      .min()
      .map_or(1.0, |percent| f32::from(percent.min(100)) / 100.0);
   FACTOR.store(lowest.to_bits(), Ordering::Release);
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[unsafe(naked)]
extern "C" fn shim() {
   core::arch::naked_asm!(
      "mulss xmm3, dword ptr [rip + {factor}]",
      "jmp qword ptr [rip + {play}]",
      factor = sym FACTOR,
      play = sym PLAY,
   );
}

#[cfg(all(not(windows), target_arch = "x86_64"))]
#[unsafe(naked)]
extern "C" fn shim() {
   core::arch::naked_asm!(
      "mulss xmm0, dword ptr [rip + {factor}]",
      "jmp qword ptr [rip + {play}]",
      factor = sym FACTOR,
      play = sym PLAY,
   );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[unsafe(naked)]
extern "C" fn shim() {
   core::arch::naked_asm!(
      "adrp x16, {factor}@PAGE",
      "ldr s16, [x16, {factor}@PAGEOFF]",
      "fmul s0, s0, s16",
      "adrp x16, {play}@PAGE",
      "ldr x16, [x16, {play}@PAGEOFF]",
      "br x16",
      factor = sym FACTOR,
      play = sym PLAY,
   );
}

#[cfg(all(any(target_os = "linux", windows), target_arch = "aarch64"))]
#[unsafe(naked)]
extern "C" fn shim() {
   core::arch::naked_asm!(
      "adrp x16, {factor}",
      "ldr s16, [x16, :lo12:{factor}]",
      "fmul s0, s0, s16",
      "adrp x16, {play}",
      "ldr x16, [x16, :lo12:{play}]",
      "br x16",
      factor = sym FACTOR,
      play = sym PLAY,
   );
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod tests {
   use super::*;

   #[test]
   fn the_ringtone_follows_the_volume_and_discords_own() {
      const unsafe fn sent(_: *mut c_void) {}
      let _ = RINGTONE.set((24, sent));
      let rung = |held: Option<u8>, own: f32| {
         set(held);
         // The tag, the name's two words, and the volume.
         let mut command = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, own];
         // SAFETY: the command keeps its volume where `RINGTONE` says.
         unsafe { ring(command.as_mut_ptr().cast()) };
         set(None);
         command.map(f32::to_bits)
      };
      let left = |volume: f32| [0, 0, 0, 0, 0, 0, volume.to_bits()];
      assert_eq!(rung(Some(25), 0.5), left(0.125));
      assert_eq!(
         rung(Some(25), 0.0),
         left(0.0),
         "Discord's own volume mutes it"
      );
      assert_eq!(rung(Some(0), 1.0), left(0.0));
      assert_eq!(rung(None, 0.3), left(0.3));
   }
}
