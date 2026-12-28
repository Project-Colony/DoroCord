//! The user's own mouse pointers.
//!
//! GPUI asks `NSCursor` for a pointer by class method and sets it when it
//! differs from the current one, so those methods answer with the user's
//! image. `AppKit` has no moving pointers: a timer puts each one's next image
//! up.

use std::{
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
   thread,
   time::{
      Duration,
      Instant,
   },
};

use super::{
   CStr,
   Id,
   Sel,
   class,
   input::Point,
   ns_string,
   objc_msgSend,
   on_main,
   ptr,
   sel,
   send,
   send_get_bool,
   send_id_unit,
   send_index,
   send_unit,
};
use crate::{
   POINTERS,
   PointerImage,
};

/// The class methods of `NSCursor` that answer each pointer, by its place in
/// Windows' list. The ones with an underscore are `AppKit`'s own, which GPUI
/// uses as well. One this macOS lacks is left out.
const METHODS: [&[&CStr]; POINTERS] = [
   &[c"arrowCursor", c"contextualMenuCursor", c"dragLinkCursor", c"dragCopyCursor"],
   &[c"_helpCursor"],
   &[c"busyButClickableCursor"],
   &[c"_waitCursor"],
   &[c"crosshairCursor"],
   &[c"IBeamCursor", c"IBeamCursorForVerticalLayout"],
   &[],
   &[c"operationNotAllowedCursor"],
   &[
      c"resizeUpDownCursor", c"resizeUpCursor", c"resizeDownCursor", c"rowResizeCursor",
   ],
   &[
      c"resizeLeftRightCursor", c"resizeLeftCursor", c"resizeRightCursor", c"columnResizeCursor",
   ],
   &[c"_windowResizeNorthWestSouthEastCursor"],
   &[c"_windowResizeNorthEastSouthWestCursor"],
   &[c"openHandCursor", c"closedHandCursor"],
   &[],
   &[c"pointingHandCursor"],
];

unsafe extern "C" {
   fn class_getClassMethod(class: Id, name: Sel) -> Id;
   fn method_setImplementation(method: Id, imp: *const std::ffi::c_void) -> *const std::ffi::c_void;
}

msg_send!(send_image(size: Point) -> Id);
msg_send!(send_hot(image: Id, hot: Point) -> Id);
msg_send!(send_point() -> Point);
msg_send!(send_window_at(at: Point, below: isize) -> isize);
msg_send!(send_bytes() -> *mut u8);
msg_send!(send_bitmap(
   planes: *const *const u8,
   width: isize,
   height: isize,
   bits: isize,
   samples: isize,
   alpha: bool,
   planar: bool,
   space: Id,
   row: isize,
   pixel: isize,
) -> Id);

/// A pointer's `NSCursor`s as addresses, each with when it ends in the loop.
struct Own(Vec<(usize, Duration)>);

impl Own {
   /// The image to show now. Every pointer runs on one clock, so what GPUI is
   /// answered is what already shows.
   fn now(&self) -> Id {
      static START: OnceLock<Instant> = OnceLock::new();

      let whole = self.0.last().map_or(Duration::ZERO, |&(_, end)| end);
      let at = START.get_or_init(Instant::now).elapsed().as_millis() % whole.as_millis().max(1);
      self
         .0
         .iter()
         .find(|(_, end)| at < end.as_millis())
         .map_or(ptr::null_mut(), |&(cursor, _)| cursor as Id)
   }
}

static IMAGES: Mutex<Option<[Option<PointerImage>; POINTERS]>> = Mutex::new(None);
static OWN: OnceLock<[Option<Own>; POINTERS]> = OnceLock::new();
/// Each method taken over: its selector, pointer and first implementation.
static TAKEN: OnceLock<Vec<(usize, usize, usize)>> = OnceLock::new();

/// Makes `image`'s cursors, which are kept for the life of the process.
///
/// # Safety
///
/// On the main thread.
unsafe fn make(image: &PointerImage) -> Option<Own> {
   let mut end = Duration::ZERO;
   let (width, height) = (
      isize::try_from(image.width).ok()?,
      isize::try_from(image.height).ok()?,
   );
   let size = Point {
      x: f64::from(u32::try_from(image.width).ok()?),
      y: f64::from(u32::try_from(image.height).ok()?),
   };
   let hot = Point {
      x: f64::from(image.hot[0]),
      y: f64::from(image.hot[1]),
   };
   let mut cursors = Vec::with_capacity(image.frames.len());
   for (pixels, shows) in &image.frames {
      // SAFETY: on the main thread; every object is checked for nil, and the
      // bitmap holds `height` rows of `width` pixels of 4 bytes, as many as
      // `pixels` has.
      let cursor = unsafe {
         let bitmap = send_bitmap(
            send(class(c"NSBitmapImageRep"), sel(c"alloc")),
            sel(
               c"initWithBitmapDataPlanes:pixelsWide:pixelsHigh:bitsPerSample:samplesPerPixel:hasAlpha:isPlanar:colorSpaceName:bytesPerRow:bitsPerPixel:",
            ),
            ptr::null(),
            width,
            height,
            8,
            4,
            true,
            false,
            ns_string("NSDeviceRGBColorSpace"),
            width * 4,
            32,
         );
         let bytes = send_bytes(bitmap, sel(c"bitmapData"));
         if bytes.is_null() || pixels.len() != image.width * image.height * 4 {
            return None;
         }
         for (at, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let &[blue, green, red, alpha] = pixel;
            bytes
               .add(at * 4)
               .cast::<[u8; 4]>()
               .write_unaligned([red, green, blue, alpha]);
         }
         let picture = send_image(
            send(class(c"NSImage"), sel(c"alloc")),
            sel(c"initWithSize:"),
            size,
         );
         send_id_unit(picture, sel(c"addRepresentation:"), bitmap);
         send_unit(bitmap, sel(c"release"));
         let cursor = send_hot(
            send(class(c"NSCursor"), sel(c"alloc")),
            sel(c"initWithImage:hotSpot:"),
            picture,
            hot,
         );
         send_unit(picture, sel(c"release"));
         cursor
      };
      if cursor.is_null() {
         return None;
      }
      end += *shows;
      cursors.push((cursor as usize, end));
   }
   (!cursors.is_empty()).then_some(Own(cursors))
}

/// The user's pointers, made when GPUI first asks for one.
fn own() -> &'static [Option<Own>; POINTERS] {
   OWN.get_or_init(|| {
      let images = IMAGES
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .take()
         .unwrap_or_default();
      // SAFETY: `NSCursor` is only asked on the main thread.
      let own = images.map(|image| unsafe { make(&image?) });
      if own.iter().flatten().any(|own| own.0.len() > 1) {
         thread::spawn(tick);
      }
      own
   })
}

/// Answers one of [`METHODS`].
extern "C" fn answer(class: Id, selector: Sel) -> Id {
   let Some(&(_, role, first)) = TAKEN
      .get()
      .and_then(|taken| taken.iter().find(|(name, ..)| *name == selector as usize))
   else {
      return ptr::null_mut();
   };
   if let Some(own) = &own()[role] {
      return own.now();
   }
   // SAFETY: the implementation this one replaced, of the same signature.
   unsafe {
      std::mem::transmute::<usize, extern "C" fn(Id, Sel) -> Id>(first)(class, selector)
   }
}

/// Wakes the main thread for each next image.
fn tick() {
   static WAITING: AtomicBool = AtomicBool::new(false);

   let shortest = own()
      .iter()
      .flatten()
      .flat_map(|own| {
         let mut last = Duration::ZERO;
         own.0
            .iter()
            .map(move |&(_, end)| end.saturating_sub(std::mem::replace(&mut last, end)))
      })
      .min()
      .unwrap_or(Duration::from_millis(100));
   loop {
      thread::sleep(shortest);
      if !WAITING.swap(true, Ordering::AcqRel) {
         on_main(|| {
            WAITING.store(false, Ordering::Release);
            // SAFETY: on the main thread, inside its autorelease pool.
            unsafe { step() };
         });
      }
   }
}

/// Puts up the next image of the pointer that shows, while it is over one of
/// Discord's windows: elsewhere it is another app's.
///
/// # Safety
///
/// On the main thread, inside its autorelease pool.
unsafe fn step() {
   // SAFETY: on the main thread; every object is checked for nil, and nil
   // answers 0 to a message.
   unsafe {
      let app = send(class(c"NSApplication"), sel(c"sharedApplication"));
      if app.is_null() || !send_get_bool(app, sel(c"isActive")) {
         return;
      }
      let at = send_point(class(c"NSEvent"), sel(c"mouseLocation"));
      let number = send_window_at(
         class(c"NSWindow"),
         sel(c"windowNumberAtPoint:belowWindowWithWindowNumber:"),
         at,
         0,
      );
      let window = send_index(
         app,
         sel(c"windowWithWindowNumber:"),
         number.cast_unsigned(),
      );
      if window.is_null() {
         return;
      }
      let shown = send(class(c"NSCursor"), sel(c"currentCursor")) as usize;
      let Some(own) = own()
         .iter()
         .flatten()
         .find(|own| own.0.iter().any(|&(cursor, _)| cursor == shown))
      else {
         return;
      };
      let next = own.now();
      if next as usize != shown {
         send_unit(next, sel(c"set"));
      }
   }
}

/// Takes over `NSCursor`'s methods for the pointers in `images`. Runs before
/// Discord's own code.
pub fn install(images: [Option<PointerImage>; POINTERS]) -> Result<(), String> {
   let cursor = class(c"NSCursor");
   if cursor.is_null() {
      return Err("AppKit is not loaded".to_owned());
   }
   let mut taken = Vec::new();
   for (role, names) in METHODS.iter().enumerate().filter(|&(role, _)| images[role].is_some()) {
      for name in *names {
         let name = sel(name);
         // SAFETY: looks a method up by name on a live class, nil when
         // missing. Discord's threads do not run yet, and `answer` has the
         // method's signature and finds the first implementation in `TAKEN`.
         unsafe {
            let method = class_getClassMethod(cursor, name);
            if !method.is_null() {
               let first = method_setImplementation(method, answer as *const _);
               taken.push((name as usize, role, first as usize));
            }
         }
      }
   }
   *IMAGES.lock().unwrap_or_else(PoisonError::into_inner) = Some(images);
   let _ = TAKEN.set(taken);
   Ok(())
}

#[cfg(test)]
mod tests {
   use super::*;

   #[link(name = "AppKit", kind = "framework")]
   unsafe extern "C" {}

   #[test]
   fn appkit_answers_with_the_users_moving_pointer() {
      let shows = Duration::from_millis(40);
      let mut images = [const { None }; POINTERS];
      images[14] = Some(PointerImage {
         width:  2,
         height: 2,
         hot:    [1, 0],
         frames: vec![(vec![255; 16], shows), (vec![0; 16], shows)],
      });
      let ask = |name: &CStr| {
         // SAFETY: class methods without arguments, on a live class.
         unsafe { send(class(c"NSCursor"), sel(name)) as usize }
      };
      let arrow = ask(c"arrowCursor");
      install(images).unwrap();

      assert_eq!(ask(c"arrowCursor"), arrow, "a pointer without a file stays");
      let mut seen = std::collections::BTreeSet::new();
      let start = Instant::now();
      while start.elapsed() < shows * 4 {
         seen.insert(ask(c"pointingHandCursor"));
         thread::sleep(Duration::from_millis(5));
      }
      assert_eq!(seen.len(), 2);
      assert!(!seen.contains(&0) && !seen.contains(&arrow));
      // SAFETY: `NSCursor.hotSpot` takes nothing and returns an `NSPoint`.
      let hot = unsafe { send_point(*seen.first().unwrap() as Id, sel(c"hotSpot")) };
      assert_eq!((hot.x, hot.y), (1.0, 0.0));
   }
}
