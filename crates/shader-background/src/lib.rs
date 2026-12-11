//! Draws a theme's `@shader background { ... }` behind Discord's window, as a
//! Sunbird native library the `shader-background` plugin loads.
//!
//! Linux draws inside GPUI's render pass and follows the active theme in
//! Sunbird's themes folder. When the plugin asks, it also walks the frames of
//! `walker.gif` along the window's bottom edge, and plays `walker-react.gif`
//! when she is clicked. Other targets build a stub whose
//! `sunbird_native_init` logs a warning and returns -1.
//!
//! Vendored from <https://github.com/sunbird-tools/plugins>, tag v0.3.0,
//! commit 607fefecdb8dbab504bfb9e9d729ae5d55192232, path
//! `shader-background/native`. Written by acasamit and mantikafasi and
//! released under the European Union Public Licence 1.2. The upstream
//! LICENSE is identical to the LICENSE at the root of this repository.
//!
//! Removed from the upstream copy:
//! - Windows drawing (`d3d11.rs`, `locate.rs`, `window.rs`) and its git
//!   dependencies `phoenix-hook` and `phoenix-sigs`.
//! - Metal drawing on macOS (`metal.rs`).
//! - The audio input (`audio.rs`, `audio/`) and the hooks it put into Discord's
//!   sound code. `sunbird.audio` stays zero.
//! - The KWin blur (`blur.rs`). `@backdrop blur` draws as `clear`.
//! - The crate's own `[workspace]`, `[profile]`, `Cargo.lock`, `.cargo/` and
//!   `.rustfmt.toml`. It builds as a member of this workspace.

use std::{
   ffi::c_void,
   panic::AssertUnwindSafe,
   sync::{
      PoisonError,
      RwLock,
   },
};

/// Logs through Sunbird as the plugin, at info level.
#[cfg(target_os = "linux")]
macro_rules! info {
   ($($arg:tt)*) => {
      $crate::log($crate::Level::Info, &format!($($arg)*))
   };
}

/// Logs through Sunbird as the plugin, at warn level.
macro_rules! warn {
   ($($arg:tt)*) => {
      $crate::log($crate::Level::Warn, &format!($($arg)*))
   };
}

#[cfg(target_os = "linux")] mod background;
#[cfg(target_os = "linux")] mod clock;
#[cfg(target_os = "linux")] mod css;
#[cfg(target_os = "linux")] mod events;
#[cfg(target_os = "linux")] mod input;
#[cfg(target_os = "linux")] mod picture;
#[cfg(target_os = "linux")] mod shader;
#[cfg(target_os = "linux")] mod theme;
#[cfg(target_os = "linux")] mod vulkan;
#[cfg(target_os = "linux")] mod walker;

/// The [`Api`] version this library reads.
const ABI_VERSION: u32 = 1;

/// What `sunbird_native_init` receives, laid out as Sunbird's
/// `phoenix_runtime::native::Api`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Api {
   pub version:      u32,
   pub context:      usize,
   pub log:          unsafe extern "C" fn(context: usize, level: u32, text: *const u8, len: usize),
   pub hook: unsafe extern "C" fn(
      context: usize,
      target: *mut c_void,
      detour: *mut c_void,
      original: *mut *mut c_void,
   ) -> i32,
   pub unhook:       unsafe extern "C" fn(context: usize, target: *mut c_void) -> i32,
   pub query: unsafe extern "C" fn(
      context: usize,
      what: *const u8,
      len: usize,
      reply: Reply,
      slot: *mut c_void,
   ) -> i32,
   pub observe_draw: unsafe extern "C" fn(context: usize, callback: Option<DrawCallback>) -> i32,
   pub redraw:       unsafe extern "C" fn(context: usize),
   pub index:        unsafe extern "C" fn(context: usize) -> *const c_void,
   pub cached: unsafe extern "C" fn(
      context: usize,
      name: *const u8,
      len: usize,
      reply: Reply,
      slot: *mut c_void,
   ) -> i32,
   pub cache: unsafe extern "C" fn(
      context: usize,
      name: *const u8,
      len: usize,
      value: *const u8,
      value_len: usize,
   ) -> i32,
   pub keep_frames:   unsafe extern "C" fn(context: usize, on: i32) -> i32,
   pub present_again: unsafe extern "C" fn(context: usize, pace_with_display: i32),
}

/// What newer Sunbird builds put after [`Api`], read only once
/// `query("backdrop")` says it is there.
#[repr(C)]
struct ApiWithBackdrop {
   api:      Api,
   backdrop: BackdropFn,
}

/// Sunbird's `Api::backdrop`.
type BackdropFn =
   unsafe extern "C" fn(context: usize, drawing: i32, reason: *const u8, len: usize) -> i32;

/// How Sunbird and this library answer: `reply(slot, bytes, len)` copies the
/// bytes.
pub type Reply = unsafe extern "C" fn(slot: *mut c_void, bytes: *const u8, len: usize);

/// What [`Api::observe_draw`] runs: GPUI's renderer, then 1 before a draw and
/// 0 after it.
pub type DrawCallback = unsafe extern "C" fn(renderer: usize, entering: i32);

/// Sunbird's API, kept from the last `sunbird_native_init`. Its functions
/// live in Sunbird, which outlives this library's use.
static API: RwLock<Option<Api>> = RwLock::new(None);

fn api() -> Option<Api> {
   *API.read().unwrap_or_else(PoisonError::into_inner)
}

/// Sunbird's `backdrop`, when this Sunbird has it.
static BACKDROP: RwLock<Option<BackdropFn>> = RwLock::new(None);

/// Tells Sunbird whether this library draws behind Discord's window, or why
/// it stopped, so it shows a shader theme's surfaces opaque while it doesn't.
#[cfg(target_os = "linux")]
fn backdrop(drawing: bool, reason: Option<&str>) {
   let (Some(api), Some(backdrop)) = (
      api(),
      *BACKDROP.read().unwrap_or_else(PoisonError::into_inner),
   ) else {
      return;
   };
   let (text, len) = reason.map_or((std::ptr::null(), 0), |reason| {
      (reason.as_ptr(), reason.len())
   });
   // SAFETY: Sunbird reads `len` bytes of `text`, which outlives the call.
   unsafe { backdrop(api.context, i32::from(drawing), text, len) };
}

#[derive(Clone, Copy)]
enum Level {
   Warn = 1,
   #[cfg(target_os = "linux")]
   Info = 2,
}

fn log(level: Level, text: &str) {
   let Some(api) = api() else {
      #[cfg(test)]
      eprintln!("{text}");
      return;
   };
   // SAFETY: `log` reads `len` bytes of `text`, which outlives the call.
   unsafe { (api.log)(api.context, level as u32, text.as_ptr(), text.len()) };
}

/// Runs `f`, or gives `fallback` when it panics: a panic unwinding into
/// Discord's frames would end Discord.
fn guard<T>(fallback: T, f: impl FnOnce() -> T) -> T {
   std::panic::catch_unwind(AssertUnwindSafe(f)).unwrap_or(fallback)
}

/// Takes a reply from Sunbird into the `Option<Vec<u8>>` at `slot`.
unsafe extern "C" fn take_reply(slot: *mut c_void, bytes: *const u8, len: usize) {
   if slot.is_null() || bytes.is_null() {
      return;
   }
   // SAFETY: `slot` is the `Option<Vec<u8>>` the caller passed, and Sunbird
   // passes `len` readable bytes.
   unsafe {
      *slot.cast::<Option<Vec<u8>>>() = Some(std::slice::from_raw_parts(bytes, len).to_vec());
   }
}

/// What Sunbird's `query` answers for `what`.
#[cfg(target_os = "linux")]
fn query(what: &str) -> Option<String> {
   query_any(what)
}

fn query_any(what: &str) -> Option<String> {
   let api = api()?;
   let mut answer = None::<Vec<u8>>;
   // SAFETY: `what` and `answer` outlive the call, and `take_reply` writes
   // the type `answer` has.
   let known = unsafe {
      (api.query)(
         api.context,
         what.as_ptr(),
         what.len(),
         take_reply,
         (&raw mut answer).cast(),
      )
   };
   (known == 0)
      .then_some(answer)
      .flatten()
      .and_then(|bytes| String::from_utf8(bytes).ok())
}

/// Asks every visible window for a frame.
#[cfg(target_os = "linux")]
fn redraw() {
   if let Some(api) = api() {
      // SAFETY: no preconditions beyond a live API.
      unsafe { (api.redraw)(api.context) };
   }
}

/// Registers `callback` around GPUI's draws, or stops it with `None`.
#[cfg(target_os = "linux")]
fn observe_draw(callback: Option<DrawCallback>) -> bool {
   api().is_some_and(|api| {
      // SAFETY: `callback`, when given, stays mapped with this library.
      unsafe { (api.observe_draw)(api.context, callback) == 0 }
   })
}

#[cfg(target_os = "linux")]
fn keep_frames(on: bool) -> bool {
   api().is_some_and(|api| {
      // SAFETY: the context belongs to this library.
      unsafe { (api.keep_frames)(api.context, i32::from(on)) == 0 }
   })
}

#[cfg(target_os = "linux")]
fn present_again(pace_with_display: bool) {
   if let Some(api) = api() {
      // SAFETY: the renderer calls this after drawing on the window's render thread.
      unsafe { (api.present_again)(api.context, i32::from(pace_with_display)) };
   }
}

/// The draw callback Sunbird runs around each GPUI draw.
#[cfg(target_os = "linux")]
unsafe extern "C" fn draw_callback(renderer: usize, entering: i32) {
   guard((), || background::on_draw(renderer, entering != 0));
}

/// Starts the library: keeps `api`, then reads the active theme and draws
/// its background shader. Returns 0 when it started. Called again after
/// [`sunbird_native_unload`] when the plugin loads again.
///
/// # Safety
///
/// `api` is null or points to Sunbird's `Api` for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sunbird_native_init(api: *const Api) -> i32 {
   // SAFETY: Sunbird supplies the versioned table for this call.
   guard(-1, || unsafe { with_api(api, start) })
}

/// Registers the Vulkan layer before Discord creates its instance.
///
/// # Safety
///
/// Sunbird passes its API during early startup, before Discord uses the environment.
#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sunbird_native_early(api: *const Api) -> i32 {
   // SAFETY: Sunbird supplies the versioned table and calls before Vulkan initialization.
   guard(-1, || unsafe {
      with_api(api, || {
         let Some(home) = query("home") else {
            return -1;
         };
         vulkan::register(std::path::Path::new(&home));
         vulkan::enable();
         full_redraws();
         0
      })
   })
}

/// With damage tracking on, GPUI's partial redraws begin no pass into the
/// window's swapchain, so a static background never finds one to draw under.
/// `off` makes each GPUI draw a full one without asking for extra frames.
/// Phoenix reads the variable on first use, after the loader's constructor.
#[cfg(target_os = "linux")]
fn full_redraws() {
   if std::env::var_os("DISCORD_GPUI_DAMAGE").is_none() {
      // SAFETY: early startup, before Discord uses the environment (see above).
      unsafe { std::env::set_var("DISCORD_GPUI_DAMAGE", "off") };
   }
}

unsafe fn with_api(api: *const Api, start: impl FnOnce() -> i32) -> i32 {
   if api.is_null() {
      return -2;
   }
   // SAFETY: every host table begins with the version.
   if unsafe { (*api).version } != ABI_VERSION {
      return -3;
   }
   // SAFETY: a version 1 `Api`, copied since it only lives for this call.
   *API.write().unwrap_or_else(PoisonError::into_inner) = Some(unsafe { *api });
   // Sunbird answers this only when its table goes on with `backdrop`.
   let backdrop = (query_any("backdrop").as_deref() == Some("1"))
      // SAFETY: Sunbird said its table ends in `backdrop`, laid out as here.
      .then(|| unsafe { (*api.cast::<ApiWithBackdrop>()).backdrop });
   *BACKDROP.write().unwrap_or_else(PoisonError::into_inner) = backdrop;
   start()
}

#[cfg(target_os = "linux")]
fn start() -> i32 {
   background::start();
   0
}

#[cfg(not(target_os = "linux"))]
fn start() -> i32 {
   warn!("background shaders are unsupported on this platform");
   -1
}

/// Stops drawing, puts back what drawing changed in Discord and drops the GPU
/// objects.
#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
pub extern "C" fn sunbird_native_unload() {
   guard((), background::stop);
}

/// Darkens the drawn background toward black: `arg` is the share in percent,
/// as decimal text from 0 to 90. Replies "ok", or why `arg` was refused.
///
/// # Safety
///
/// `arg` is null or points to `len` readable bytes, and `reply` and `slot`
/// are Sunbird's for this call.
#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sunbird_set_dim(arg: *const u8, len: usize, reply: Reply, slot: *mut c_void) {
   let bytes = if arg.is_null() {
      &[][..]
   } else {
      // SAFETY: Sunbird passes `len` readable bytes that outlive the call.
      unsafe { std::slice::from_raw_parts(arg, len) }
   };
   let answer = guard("setting the dimming panicked", || {
      match std::str::from_utf8(bytes).map_err(|_| DIM_REFUSED).and_then(parse_dim) {
         Ok(percent) => {
            background::set_dim(percent);
            "ok"
         },
         Err(err) => err,
      }
   });
   // SAFETY: forwarded from the caller.
   unsafe { reply_text(reply, slot, answer) };
}

/// Sends Doro walking along the bottom of the window, over Discord's UI.
///
/// The frames come from `walker.gif` in the stickers folder. Replies "ok",
/// or why no walk started. A call while Doro walks plays her reaction to a
/// click, unless one plays already, and replies "ok".
///
/// # Safety
///
/// `reply` and `slot` are Sunbird's for this call.
#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sunbird_walk(
   _arg: *const u8,
   _len: usize,
   reply: Reply,
   slot: *mut c_void,
) {
   let started = guard(Err("starting the walk panicked".to_owned()), walker::start);
   let answer = started.as_ref().map_or_else(String::as_str, |()| "ok");
   // SAFETY: forwarded from the caller.
   unsafe { reply_text(reply, slot, answer) };
}

#[cfg(target_os = "linux")]
const DIM_REFUSED: &str = "the dimming must be a number from 0 to 90";

/// The dimming `text` asks for, in percent: a finite number, clamped from 0
/// to 90.
#[cfg(target_os = "linux")]
fn parse_dim(text: &str) -> Result<f32, &'static str> {
   text
      .trim()
      .parse::<f32>()
      .ok()
      .filter(|percent| percent.is_finite())
      .map(|percent| percent.clamp(0.0, 90.0))
      .ok_or(DIM_REFUSED)
}

/// Answers `text` through `reply`.
///
/// # Safety
///
/// `reply` and `slot` are Sunbird's for the call being answered.
#[cfg(target_os = "linux")]
unsafe fn reply_text(reply: Reply, slot: *mut c_void, text: &str) {
   // SAFETY: `reply` copies `len` bytes of `text`, which outlives the call.
   unsafe { reply(slot, text.as_ptr(), text.len()) };
}

/// Hands a gateway event to the shader's inputs: `arg` is the event's name, a
/// newline, then its JSON. Nothing is answered.
///
/// # Safety
///
/// `arg` is null or points to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sunbird_shader_event(
   arg: *const u8,
   len: usize,
   _reply: Reply,
   _slot: *mut c_void,
) {
   if arg.is_null() {
      return;
   }
   // SAFETY: Sunbird passes `len` readable bytes that outlive the call.
   let bytes = unsafe { std::slice::from_raw_parts(arg, len) };
   #[cfg(target_os = "linux")]
   guard((), || {
      let Ok(text) = std::str::from_utf8(bytes) else {
         return;
      };
      let (name, data) = text.split_once('\n').unwrap_or((text, ""));
      events::record(name, &|| Some(data));
   });
   #[cfg(not(target_os = "linux"))]
   let _ = bytes;
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
   use super::parse_dim;

   #[test]
   fn reads_the_dimming_in_percent() {
      assert_eq!(parse_dim("40"), Ok(40.0));
      assert_eq!(parse_dim(" 12.5 "), Ok(12.5));
      assert_eq!(parse_dim("150"), Ok(90.0));
      assert_eq!(parse_dim("-3"), Ok(0.0));
      for refused in ["abc", "NaN", "", "inf"] {
         assert!(parse_dim(refused).is_err(), "{refused:?}");
      }
   }
}
