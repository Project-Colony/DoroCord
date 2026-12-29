//! Staying in the current channel after forwarding a message to one
//! destination, for `phoenix.ui.stayAfterForward`.

use std::sync::{
   Mutex,
   OnceLock,
   PoisonError,
};

use phoenix_sigs::locate::{
   CodePatch,
   apply_all,
   forward,
};

static PATCHES: OnceLock<Vec<CodePatch>> = OnceLock::new();
/// Plugins holding the patches in.
static HOLDERS: Mutex<usize> = Mutex::new(0);

pub fn install(ix: &crate::located::LazyIndex<'_>) {
   match crate::located::get("forward::stay_after_forward", || {
      forward::stay_after_forward(ix)
   }) {
      Ok(patches) => {
         if patches.len() == 1 {
            log::warn!(
               "stay after forward: only the switch as Send is pressed is known here, Discord may \
                open the channel once the forward is sent"
            );
         }
         let _ = PATCHES.set(patches);
      },
      Err(err) => log::warn!("stay after forward: {err}, forwards open their channel"),
   }
}

pub fn ready() -> bool {
   PATCHES.get().is_some()
}

/// Takes a hold, patching on the first one. False when this build's
/// switches were not found or not writable.
pub fn acquire() -> bool {
   let Some(patches) = PATCHES.get() else {
      return false;
   };
   let mut holders = HOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
   if *holders == 0 && !write(patches, true) {
      // The first may be in when the second could not be written.
      write(patches, false);
      return false;
   }
   *holders += 1;
   true
}

/// Drops a hold [`acquire`] took, restoring Discord's code after the last.
pub fn release() {
   let Some(patches) = PATCHES.get() else {
      return;
   };
   let mut holders = HOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
   *holders = holders.saturating_sub(1);
   if *holders == 0 {
      write(patches, false);
   }
   // Held through the write, so an acquire cannot patch in between.
   drop(holders);
}

fn write(patches: &[CodePatch], on: bool) -> bool {
   let Some(state) = phoenix_runtime::state() else {
      return false;
   };
   // SAFETY: the locator patches x86 bytes of one instruction that share an
   // aligned word or one aligned arm64 instruction, so a thread running it
   // runs the old or the new instruction whole, and each switch is skipped
   // whether or not the other is.
   unsafe { apply_all(&state.image, patches, on) }
      .inspect_err(|err| log::error!("stay after forward: {err}"))
      .is_ok()
}
