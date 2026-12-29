//! The line under Discord's loading screen, for `appearance.set-loading-lines`.
//!
//! The screen has its line translated again on every draw, so the hooks on the
//! translates ([`phoenix_sigs::locate::loading_lines`]) answer with one of the
//! plugin's lines when the key is a loading line's. Every other text goes on to
//! Discord as it came, but for the GIF picker's search field
//! ([`crate::gif_picker`]).

use std::{
   collections::hash_map::RandomState,
   ffi::c_void,
   hash::BuildHasher,
   slice,
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::loading_lines;

use crate::gpui::SharedString;

/// `translate(out, key, key_len, hash, &default) -> out`.
type TranslateFn = unsafe extern "C" fn(
   *mut SharedString,
   *const u8,
   usize,
   u64,
   *const c_void,
) -> *mut SharedString;
/// `translate_with(out, key, key_len, hash, &default, &args, args_len) -> out`.
type TranslateWithFn = unsafe extern "C" fn(
   *mut SharedString,
   *const u8,
   usize,
   u64,
   *const c_void,
   *const c_void,
   usize,
) -> *mut SharedString;

/// How Discord names its lines, and the one it gave a name of its own.
const KEYS: [&[u8]; 4] = [
   b"LOADING_LINE_",
   b"LOADING_TIP_",
   b"LOADING_KEYBIND_TIP_",
   b"ACCESSIBILITY_LOADING_TIP_",
];
const POLLS_LINE: &[u8] = b"POLLS_MARKETING_EASTER_EGG_LOADING_LINE";

/// A loading screen not drawn for this long is another one when it comes back.
const SAME_SCREEN: Duration = Duration::from_secs(60);

static TRANSLATE: OnceLock<TranslateFn> = OnceLock::new();
static WITH_KEYS: OnceLock<TranslateWithFn> = OnceLock::new();
static WITH_MARKUP: OnceLock<TranslateWithFn> = OnceLock::new();
/// Whether [`SHOWN`] holds lines, read before every translation.
static ON: AtomicBool = AtomicBool::new(false);
static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);

struct Shown {
   /// The look that set them.
   id:     u64,
   lines:  Vec<String>,
   /// Half the screens keep Discord's own line.
   keep:   bool,
   screen: Option<Screen>,
}

/// The loading screen being drawn.
struct Screen {
   /// The key of the line Discord picked for it.
   key:   usize,
   drawn: Instant,
   /// Which of our lines it shows, `None` for Discord's.
   line:  Option<usize>,
}

impl Shown {
   /// The line for the screen Discord picked the line at `key` for, the same
   /// one until another screen comes. `None` keeps Discord's.
   fn line(&mut self, key: usize, now: Instant, random: impl Fn() -> u64) -> Option<&str> {
      let line = match &self.screen {
         Some(screen) if screen.key == key && now - screen.drawn < SAME_SCREEN => screen.line,
         before => {
            let last = before.as_ref().and_then(|screen| screen.line);
            self.pick(last, random())
         },
      };
      self.screen = Some(Screen {
         key,
         drawn: now,
         line,
      });
      line.and_then(|line| self.lines.get(line).map(String::as_str))
   }

   /// A line by chance, never the `last` one twice in a row when there is
   /// another.
   fn pick(&self, last: Option<usize>, random: u64) -> Option<usize> {
      let count = self.lines.len();
      if count == 0 || (self.keep && random & 1 == 1) {
         return None;
      }
      let pick = usize::try_from((random >> 1) % u64::try_from(count).ok()?).ok()?;
      if count > 1 && last == Some(pick) {
         return Some((pick + 1) % count);
      }
      Some(pick)
   }
}

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::get("loading_lines::loading_lines", || {
      loading_lines::loading_lines(ix)
   }) {
      Ok(found) => found,
      Err(err) => {
         crate::health::missed(
            crate::health::LINUX_X64,
            &format!(
               "loading lines: {err}, the loading screen and the GIF search field keep Discord's"
            ),
         );
         return;
      },
   };
   let what = "loading lines: hook failed";
   let [keys, markup] = found.with;
   // SAFETY: runs from `prepare` before Discord's threads, and the locator
   // checked that each function takes its detour's arguments, the return slot
   // first.
   unsafe {
      if let Some(orig) = crate::hook_sret::<TranslateFn>(
         image,
         found.translate,
         translate as *const () as usize,
         what,
      ) {
         let _ = TRANSLATE.set(orig);
      }
      if let Some(orig) =
         crate::hook_sret::<TranslateWithFn>(image, keys, with_keys as *const () as usize, what)
      {
         let _ = WITH_KEYS.set(orig);
      }
      if let Some(orig) =
         crate::hook_sret::<TranslateWithFn>(image, markup, with_markup as *const () as usize, what)
      {
         let _ = WITH_MARKUP.set(orig);
      }
   }
   if ready() {
      log::info!("loading lines: hooked @ {:#x}", found.translate);
   }
}

fn ready() -> bool {
   TRANSLATE.get().is_some() && WITH_KEYS.get().is_some() && WITH_MARKUP.get().is_some()
}

/// Shows `lines` for the look `id`, in place of any other look's. False when
/// this build's loading screen was not found.
pub fn set(id: u64, lines: &[String], keep: bool) -> bool {
   if !ready() {
      return false;
   }
   *SHOWN.lock().unwrap_or_else(PoisonError::into_inner) = Some(Shown {
      id,
      lines: lines.to_vec(),
      keep,
      screen: None,
   });
   ON.store(true, Ordering::Release);
   // The screen may be up already, with a line of Discord's.
   crate::accessories::invalidate_discord_windows();
   true
}

/// Brings Discord's lines back if the look `id` set the ones shown.
pub fn release(id: u64) {
   let mut shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
   if shown.as_ref().is_some_and(|shown| shown.id == id) {
      *shown = None;
      ON.store(false, Ordering::Release);
   }
   drop(shown);
}

fn is_line(key: &[u8]) -> bool {
   key == POLLS_LINE || KEYS.iter().any(|name| key.starts_with(name))
}

/// Our text for the `len` bytes of `key`, when it names a loading line.
///
/// # Safety
///
/// `key` holds `len` readable bytes, as Discord passes its own `&str`.
unsafe fn ours(key: *const u8, len: usize) -> Option<SharedString> {
   if !ON.load(Ordering::Acquire) || key.is_null() {
      return None;
   }
   // SAFETY: the caller's.
   let name = unsafe { slice::from_raw_parts(key, len) };
   if !is_line(name) {
      return None;
   }
   let mut shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
   let random = || RandomState::new().hash_one(0_u8);
   shown
      .as_mut()?
      .line(key.addr(), Instant::now(), random)
      .map(SharedString::from_str)
}

unsafe extern "C" fn translate(
   out: *mut SharedString,
   key: *const u8,
   len: usize,
   hash: u64,
   default: *const c_void,
) -> *mut SharedString {
   // SAFETY: the call's own key.
   if let Some(text) = unsafe { ours(key, len) } {
      // SAFETY: `out` is the caller's slot for the text, which it then owns.
      unsafe { out.write(text) };
      return out;
   }
   // SAFETY: the call's own arguments, then its own key and the text it made.
   unsafe {
      let made = TRANSLATE.wait()(out, key, len, hash, default);
      #[cfg(x86_desktop)]
      crate::gif_picker::name_provider(key, len, out);
      made
   }
}

/// # Safety
///
/// The arguments of a `translate_with`, whose original is `orig`.
unsafe fn with(
   orig: TranslateWithFn,
   out: *mut SharedString,
   (key, len, hash): (*const u8, usize, u64),
   default: *const c_void,
   args: *const c_void,
   count: usize,
) -> *mut SharedString {
   // SAFETY: the call's own key.
   if let Some(text) = unsafe { ours(key, len) } {
      // SAFETY: `out` is the caller's slot for the text, which it then owns.
      // The arguments are borrowed, so skipping the call leaks nothing.
      unsafe { out.write(text) };
      return out;
   }
   // SAFETY: the call's own arguments.
   unsafe { orig(out, key, len, hash, default, args, count) }
}

unsafe extern "C" fn with_keys(
   out: *mut SharedString,
   key: *const u8,
   len: usize,
   hash: u64,
   default: *const c_void,
   args: *const c_void,
   count: usize,
) -> *mut SharedString {
   // SAFETY: the call's own arguments.
   unsafe {
      with(
         *WITH_KEYS.wait(),
         out,
         (key, len, hash),
         default,
         args,
         count,
      )
   }
}

unsafe extern "C" fn with_markup(
   out: *mut SharedString,
   key: *const u8,
   len: usize,
   hash: u64,
   default: *const c_void,
   args: *const c_void,
   count: usize,
) -> *mut SharedString {
   // SAFETY: the call's own arguments.
   unsafe {
      with(
         *WITH_MARKUP.wait(),
         out,
         (key, len, hash),
         default,
         args,
         count,
      )
   }
}

#[cfg(test)]
mod tests {
   use std::time::{
      Duration,
      Instant,
   };

   use super::{
      SAME_SCREEN,
      Shown,
      is_line,
   };

   fn shown(lines: &[&str], keep: bool) -> Shown {
      Shown {
         id: 1,
         lines: lines.iter().map(|&line| line.to_owned()).collect(),
         keep,
         screen: None,
      }
   }

   #[test]
   fn only_the_lines_are_replaced() {
      assert!(is_line(b"LOADING_LINE_12"));
      assert!(is_line(b"ACCESSIBILITY_LOADING_TIP_1"));
      assert!(is_line(b"POLLS_MARKETING_EASTER_EGG_LOADING_LINE"));
      assert!(!is_line(b"LOADING_DID_YOU_KNOW"));
      assert!(!is_line(b"LOADING"));
   }

   #[test]
   fn a_screen_keeps_its_line_and_the_next_one_changes_it() {
      let mut shown = shown(&["a", "b"], false);
      let start = Instant::now();
      assert_eq!(shown.line(10, start, || 0), Some("a"));
      let later = start + Duration::from_secs(5);
      assert_eq!(shown.line(10, later, || 2), Some("a"), "the same screen");
      assert_eq!(
         shown.line(11, later, || 0),
         Some("b"),
         "never the same line twice"
      );
      let long = later + SAME_SCREEN;
      assert_eq!(shown.line(11, long, || 0), Some("a"), "another screen");
   }

   #[test]
   fn half_of_the_screens_can_stay_discords() {
      let mut shown = shown(&["a"], true);
      let now = Instant::now();
      assert_eq!(shown.line(10, now, || 1), None);
      assert_eq!(
         shown.line(10, now, || 0),
         None,
         "the same screen stays as it is"
      );
      assert_eq!(shown.line(11, now, || 0), Some("a"));
   }

   #[test]
   fn no_lines_leaves_discords() {
      assert_eq!(shown(&[], false).line(10, Instant::now(), || 0), None);
   }
}
