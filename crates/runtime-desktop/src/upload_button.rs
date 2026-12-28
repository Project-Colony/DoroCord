//! One press on the message box's + button opens the file picker and a right
//! press opens the button's menu, for the `upload-on-click` tweak.
//!
//! The button is the same component as the channel header's, and Discord adds
//! both to their row with the `append` that [`crate::toolbar`] hooks. As the +
//! button comes by, its click handler gets a vtable of ours, so a click lands
//! here first, and its wrapper a mouse listener.
//!
//! Discord's handler opens the menu on one click and the file picker on the
//! second of a double click, both for the pane the button belongs to: the main
//! chat, or a thread or chat beside it. It reads the click from a thread-local
//! that the button fills first. So a left press marks the click that follows,
//! and that click runs Discord's handler with its count there at 2. A right
//! press runs the handler with no click there, which opens the menu. A click
//! from the keyboard, or one the listener never saw, does what it always did.

use std::{
   cell::Cell,
   ffi::c_void,
   panic::{
      self,
      AssertUnwindSafe,
   },
   ptr,
   sync::{
      OnceLock,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use phoenix_sigs::locate::{
   channel,
   composer::{
      self,
      AttachButton,
   },
};

use crate::{
   double_click::{
      BUTTON,
      LEFT,
      RIGHT,
   },
   gpui::RcFnVtbl,
   modal,
};

/// A click handler's `Fn::call(&self, &event, window, app)`.
type CallFn = unsafe extern "C" fn(*const u8, *const c_void, *mut c_void, *mut c_void);
/// The function in a `LocalKey`, which takes an `Option<&mut Option<T>>` and
/// returns where this thread keeps the value, null once it is gone.
type LocalFn = unsafe extern "C" fn(*mut c_void) -> *mut u8;

static FOUND: OnceLock<AttachButton> = OnceLock::new();
static HANDLER: OnceLock<Handler> = OnceLock::new();
static ON: AtomicBool = AtomicBool::new(false);

thread_local! {
   /// Whether the left button went down on the + button last.
   static PRESSED: Cell<bool> = const { Cell::new(false) };
}

/// The click handler Discord gives the + button: an `Rc<dyn Fn>` of one type.
struct Handler {
   /// The function in Discord's vtable for it that runs a click.
   call: CallFn,
   /// A copy that runs [`click`], and drops and frees the handler the same way.
   ours: RcFnVtbl,
}

/// The counts in front of an `Rc`'s value.
const COUNTS: usize = 2 * size_of::<usize>();

pub fn install(ix: &crate::located::LazyIndex<'_>) {
   let found = crate::located::get("composer::attach_button", || {
      composer::attach_button(ix, channel::channel_toolbar(ix)?.append)
   });
   match found {
      Ok(found) => {
         let _ = FOUND.set(found);
      },
      Err(err) => {
         crate::health::missed(
            crate::health::LINUX_X64,
            &format!("upload button: {err}, the + button keeps opening its menu"),
         );
      },
   }
}

/// Whether both presses can be taken over on this build.
pub fn ready() -> bool {
   FOUND.get().is_some()
      && crate::toolbar::ready()
      && crate::toolbar::wraps_in_div()
      && modal::listens()
      && crate::discord::host_allocator().1.is_some()
}

pub fn enable(on: bool) {
   if ON.swap(on, Ordering::AcqRel) != on {
      crate::accessories::invalidate_discord_windows();
   }
}

/// Whether the words of a button hold `id`, a text's address and length.
fn holds(button: &[usize], id: (usize, usize)) -> bool {
   button.windows(2).any(|words| (words[0], words[1]) == id)
}

/// Takes over the click of the button at `button`, `size` bytes that `append`
/// is about to move, when it is the message box's + button. Returns the
/// handler's `Rc`, counted once more, for [`listen`].
///
/// # Safety
///
/// `button` is a whole live button with its `Option<Rc<dyn Fn>>` click handler
/// at `on_click`, on GPUI's thread.
#[expect(clippy::cast_ptr_alignment, reason = "the component is word aligned")]
pub unsafe fn take_over(button: *mut u8, size: usize, on_click: usize) -> Option<*mut u8> {
   if !ON.load(Ordering::Acquire) || !crate::composer::buttons::in_box() {
      return None;
   }
   let found = FOUND.get()?;
   // SAFETY: the caller's button.
   let words = unsafe { std::slice::from_raw_parts(button.cast::<usize>(), size / 8) };
   if !holds(words, found.id) {
      return None;
   }
   // SAFETY: as above, the two words of its handler.
   let slot = unsafe { button.add(on_click).cast::<[usize; 2]>() };
   // SAFETY: as above.
   let [rc, vtable] = unsafe { slot.read() };
   // Another type of handler is not the one the locator followed.
   if rc == 0 || vtable != found.handler {
      return None;
   }
   if HANDLER.get().is_none() {
      // SAFETY: a live handler's vtable.
      let _ = HANDLER.set(unsafe { Handler::of(vtable) }?);
   }
   let handler = HANDLER.get()?;
   let rc = ptr::with_exposed_provenance_mut::<u8>(rc);
   // SAFETY: the button's own `Rc`, alive while the button holds it, whose
   // strong count comes first. GPUI counts it on this thread only.
   unsafe {
      *rc.cast::<usize>() += 1;
      slot.write([rc.expose_provenance(), ptr::from_ref(&handler.ours).addr()]);
   }
   Some(rc)
}

/// Listens on `wrapper`, the div the button was added to, and gives it `rc` to
/// drop with it.
///
/// # Safety
///
/// `wrapper` is the live div `append` returned, on GPUI's thread, and `rc` came
/// from [`take_over`].
pub unsafe fn listen(wrapper: *mut u8, rc: *mut u8) {
   // SAFETY: the caller's div.
   let listening = unsafe {
      modal::interactivity_at(wrapper)
         .is_some_and(|at| modal::listen_mouse_down_at(at, rc, &PRESS_VTBL))
   };
   if !listening {
      // SAFETY: the count `take_over` added, which nothing else holds.
      unsafe { release(rc) };
   }
}

impl Handler {
   /// # Safety
   ///
   /// `vtable` is the vtable of a live `Rc<dyn Fn>`.
   unsafe fn of(vtable: usize) -> Option<Self> {
      // SAFETY: the caller's: drop, size, align and the three `Fn*` calls.
      let [drop, size, align, once, _, call] =
         unsafe { ptr::with_exposed_provenance::<[usize; 6]>(vtable).read() };
      // The counts and the value, both word aligned, which `release` frees.
      if call == 0 || align > align_of::<usize>() || size > 0x1000 {
         log::warn!("upload button: the + button's handler is not one this knows");
         return None;
      }
      let code = ptr::with_exposed_provenance::<c_void>;
      let ours = click as *const c_void;
      Some(Self {
         // SAFETY: the `Fn::call` of a click handler, which takes these four.
         call: unsafe { std::mem::transmute::<usize, CallFn>(call) },
         ours: RcFnVtbl {
            drop_in_place: code(drop),
            size,
            align,
            call_once: code(once),
            call_mut: ours,
            call: ours,
            extra: ptr::null(),
         },
      })
   }
}

/// Where Discord keeps the click count of the mouse click it is handling.
/// `None` for a click from the keyboard.
///
/// # Safety
///
/// `cell` is this thread's `RefCell<Option<ClickEvent>>` that `found` tells of.
#[expect(
   clippy::cast_ptr_alignment,
   reason = "the cell and the count in it are words"
)]
unsafe fn mouse_clicks(cell: *mut u8, found: &AttachButton) -> Option<*mut usize> {
   // SAFETY: the caller's cell, whose borrow count comes first.
   let mouse = unsafe { cell.cast::<usize>().read() == 0 && cell.add(found.kind).read() <= 1 };
   // SAFETY: as above.
   mouse.then(|| unsafe { cell.add(found.count).cast() })
}

/// A click on the + button.
unsafe extern "C" fn click(
   handler: *const u8,
   event: *const c_void,
   window: *mut c_void,
   app: *mut c_void,
) {
   let (Some(discord), Some(found)) = (HANDLER.get(), FOUND.get()) else {
      return;
   };
   // SAFETY: Discord's own handler, with the click's own arguments.
   let run = || unsafe { (discord.call)(handler, event, window, app) };
   if !PRESSED.take() || !ON.load(Ordering::Acquire) {
      return run();
   }
   // SAFETY: the located `LocalKey`, whose function gives a thread its cell.
   let cell =
      unsafe { ptr::with_exposed_provenance::<LocalFn>(found.click).read()(ptr::null_mut()) };
   if cell.is_null() {
      return run();
   }
   // SAFETY: this thread's cell.
   let Some(clicks) = (unsafe { mouse_clicks(cell, found) }) else {
      return run();
   };
   // SAFETY: the count in the cell, which stays where it is for as long as the
   // thread runs. Nothing borrows the cell between these calls.
   unsafe {
      let count = clicks.read();
      // The first click of a double click opened the picker already.
      if count > 1 {
         return;
      }
      clicks.write(2);
      run();
      clicks.write(count);
   }
}

/// The wrapper's listener. It is zero-sized, so the handler's `Rc` rides in its
/// data pointer, and dropping it lets that go.
static PRESS_VTBL: RcFnVtbl = RcFnVtbl {
   drop_in_place: release as *const c_void,
   ..RcFnVtbl::zst(press as *const c_void)
};

/// Rust ABI like the `Fn::call` slot it fills, see `modal::scrim_press`.
unsafe fn press(
   rc: *const u8,
   event: *mut u8,
   phase: u8,
   hitbox: *const c_void,
   window: *mut c_void,
   app: *mut u8,
) {
   /// A click for a handler that reads one, more than any of GPUI's.
   static NO_CLICK: [u64; 0x40] = [0; 0x40];
   let _ = panic::catch_unwind(AssertUnwindSafe(|| {
      // Ahead of the button, which may keep the press to itself.
      if phase != modal::PHASE_CAPTURE || event.is_null() {
         return;
      }
      let over = modal::hovered(hitbox, window);
      // SAFETY: GPUI passes the live `MouseDownEvent`.
      let button = unsafe { event.add(BUTTON).read() };
      if button == LEFT {
         PRESSED.set(over);
      }
      if button != RIGHT || !over || !ON.load(Ordering::Acquire) {
         return;
      }
      if let Some(discord) = HANDLER.get() {
         // SAFETY: the handler this listener keeps alive, past its counts, with
         // the live window and app a click would lend it.
         unsafe {
            (discord.call)(rc.add(COUNTS), NO_CLICK.as_ptr().cast(), window, app.cast());
            modal::stop_propagation(app);
         }
      }
   }));
}

/// Drops one count of a handler's `Rc`, and with the last one the handler.
///
/// # Safety
///
/// `rc` is a live `Rc` of [`HANDLER`]'s type with a count that is the caller's.
#[expect(
   clippy::cast_ptr_alignment,
   reason = "an `Rc`'s counts are word aligned"
)]
unsafe extern "C" fn release(rc: *mut u8) {
   type DropFn = unsafe extern "C" fn(*mut u8);
   let counts = rc.cast::<[usize; 2]>();
   // SAFETY: the caller's `Rc`, whose strong and weak counts come first, used
   // on GPUI's thread only. The last strong count drops the value, and the weak
   // one all strong ones share frees the memory it was allocated with.
   unsafe {
      (*counts)[0] -= 1;
      if (*counts)[0] != 0 {
         return;
      }
      let Some(Handler { ours, .. }) = HANDLER.get() else {
         return;
      };
      if !ours.drop_in_place.is_null() {
         std::mem::transmute::<*const c_void, DropFn>(ours.drop_in_place)(rc.add(COUNTS));
      }
      (*counts)[1] -= 1;
      if (*counts)[1] == 0
         && let (_, Some(dealloc)) = crate::discord::host_allocator()
      {
         dealloc(
            rc,
            (COUNTS + ours.size).next_multiple_of(align_of::<usize>()),
            align_of::<usize>(),
         );
      }
   }
}

#[cfg(test)]
mod tests {
   use phoenix_sigs::locate::composer::AttachButton;

   use super::{
      Handler,
      holds,
      mouse_clicks,
   };

   #[test]
   fn the_button_is_told_by_its_id() {
      let id = (0x1000, 6);
      assert!(holds(&[0, 2, 0x18, 0x1000, 6, 9], id));
      assert!(!holds(&[0, 2, 0x18, 0x1000, 7, 6], id));
      assert!(!holds(&[], id));
   }

   #[test]
   fn only_a_mouse_click_has_a_count() {
      let found = AttachButton {
         id:      (0, 0),
         handler: 0,
         click:   0,
         count:   0x10,
         kind:    0x36,
      };
      let count = |borrows: usize, kind: u8| {
         let mut cell = [borrows, 0, 1, 0, 0, 0, usize::from(kind) << 48];
         // SAFETY: a cell as long as the one `found` tells of.
         let at = unsafe { mouse_clicks(cell.as_mut_ptr().cast(), &found) };
         // SAFETY: a word of `cell`.
         at.map(|at| unsafe { at.read() })
      };
      assert_eq!([count(0, 0), count(0, 1)], [Some(1); 2]);
      assert_eq!([count(0, 2), count(0, 0xFF), count(1, 0)], [None; 3]);
   }

   #[test]
   fn a_handler_keeps_how_it_is_dropped() {
      let vtable: [usize; 6] = [11, 0x20, 8, 22, 33, 44];
      // SAFETY: six words, as a vtable holds; none is called.
      let handler = unsafe { Handler::of(vtable.as_ptr().expose_provenance()) }.unwrap();
      assert_eq!(handler.ours.drop_in_place.addr(), 11);
      assert_eq!((handler.ours.size, handler.ours.align), (0x20, 8));
      assert_eq!(handler.ours.call_once.addr(), 22);
      assert_eq!(handler.ours.call, super::click as *const _);
      assert_eq!(handler.call as usize, 44);

      let wide: [usize; 6] = [11, 0x20, 16, 22, 33, 44];
      // SAFETY: as above.
      assert!(unsafe { Handler::of(wide.as_ptr().expose_provenance()) }.is_none());
   }
}
