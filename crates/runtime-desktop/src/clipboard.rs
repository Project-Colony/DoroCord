//! Copying text.

use phoenix_ui_desktop::Error;

/// Copies `text` to the system clipboard: on Linux through Discord's own,
/// which needs no other program, and through one where this build's was not
/// found, Discord has drawn nothing yet or Wayland, which lets only the window
/// in use have the clipboard, would refuse it.
pub fn copy(text: &str) -> Result<(), Error> {
   #[cfg(all(target_os = "linux", x86_desktop))]
   if (crate::os::on_x11() || crate::shortcuts::linux::on_discord()) && discord::copy(text) {
      return Ok(());
   }
   phoenix_ui_desktop::copy(text)
}

#[cfg(all(target_os = "linux", x86_desktop))]
pub use discord::install;

#[cfg(all(target_os = "linux", x86_desktop))]
mod discord {
   use std::{
      ffi::c_void,
      ptr,
      sync::OnceLock,
   };

   /// `fn(text: &String, _, _, cx: &mut App)`, a click listener of Discord's.
   type CopyFn = unsafe extern "C" fn(*const Text, *const c_void, *const c_void, *mut c_void);

   /// A borrowed `String` as Discord lays it out.
   #[repr(C)]
   struct Text {
      capacity: usize,
      ptr:      *const u8,
      len:      usize,
   }

   static COPY: OnceLock<CopyFn> = OnceLock::new();

   pub fn install(ix: &crate::located::LazyIndex<'_>) {
      match crate::located::TEXT_COPY.get(ix) {
         Ok(copy) => {
            // SAFETY: `sigs` matched the listener's arguments and every call it
            // makes on this build.
            let _ = COPY.set(unsafe { std::mem::transmute::<usize, CopyFn>(copy) });
         },
         Err(err) => log::warn!("clipboard: {err}, copying runs wl-copy, xclip or xsel"),
      }
   }

   /// Has Discord copy `text` on its UI thread. False when it can't be asked.
   pub fn copy(text: &str) -> bool {
      let Some(&copy) = COPY.get() else {
         return false;
      };
      let text = text.to_owned();
      crate::redraw::with_app(Box::new(move |app| {
         let text = Text {
            capacity: text.len(),
            ptr:      text.as_ptr(),
            len:      text.len(),
         };
         // SAFETY: the listener clones the text, which outlives the call, and
         // reads neither the event nor the window. The task runs in an App
         // update, as a click does.
         unsafe { copy(&raw const text, ptr::null(), ptr::null(), app) };
      }))
   }
}
