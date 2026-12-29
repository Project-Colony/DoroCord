//! Avatar decorations from somewhere else than Discord's CDN, for
//! `appearance.set-decoration-source`.
//!
//! Discord draws the decoration a user object names by its product number, from
//! `<cdn>/media/v1/collectibles-shop/<number>/static` and the same with
//! `animated`, skips one without a number, and fetches every picture through
//! `libdiscord_media::fetch`. The hook there knows the numbers
//! [`decoration_number`] makes and sends them to the plugin's own address. The
//! picture's name is one the plugin gave, so no message can make Discord
//! contact an address of its choice.
//!
//! Discord keeps the user objects a plugin named a decoration on, for longer
//! than the plugin is on. The hook stays in, and a number no plugin has named
//! goes nowhere, so Discord's CDN never gets one. [`crate::discord`] keeps them
//! from Discord's API, which opening the shop on a decoration asks about it.

use std::{
   borrow::Cow,
   collections::HashMap,
   ffi::c_void,
   slice,
   str,
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
   },
};

use phoenix_hook::image::Image;
use phoenix_runtime::decoration_number;
use phoenix_sigs::locate;

use crate::gpui;

/// What the name of an animated picture starts with.
const ANIMATED: &str = "a_";
/// How Discord asks for one, rather than for its still picture.
const MOVING: &str = "/animated";
/// Nothing can listen on port 0, so a fetch from here fails on this device, as
/// one of a missing picture does.
const NOWHERE: &str = "https://127.0.0.1:0/";

#[repr(C)]
#[derive(Clone, Copy)]
struct RawPinnedFuture {
   data:   *mut c_void,
   vtable: *const c_void,
}

/// `libdiscord_media::fetch(this, url, url_len, max_bytes, ..)`, Rust ABI.
/// Builds take four to seven words, and a build taking fewer ignores the rest.
type FetchFn =
   unsafe fn(*const c_void, *const u8, usize, usize, usize, usize, usize) -> RawPinnedFuture;

static FETCH: OnceLock<FetchFn> = OnceLock::new();
static SOURCE: Mutex<Option<Source>> = Mutex::new(None);

struct Source {
   /// The look that set it.
   id:    u64,
   base:  String,
   /// The pictures' names by the numbers that stand for them.
   names: HashMap<u64, String>,
}

/// Where to load the picture at `url` from instead, when it is a decoration
/// Discord has not made: from `source` if it is one of its, else [`NOWHERE`].
fn elsewhere(url: &str, source: Option<&Source>) -> Option<Cow<'static, str>> {
   let number = decoration_number::within(url.as_bytes())?;
   let picture = source.and_then(|source| {
      let name = source.names.get(&number)?;
      let file = name
         .strip_prefix(ANIMATED)
         .filter(|_| !url.contains(MOVING))
         .unwrap_or(name);
      Some(format!("{}{file}.png", source.base))
   });
   Some(picture.map_or(Cow::Borrowed(NOWHERE), Cow::Owned))
}

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let at = match crate::located::get("locate::picture_fetch", || locate::picture_fetch(ix)) {
      Ok(at) => at,
      Err(err) => {
         crate::health::missed(
            crate::health::LINUX_X64,
            &format!("decoration source: {err}, plugins can't add avatar decorations"),
         );
         return;
      },
   };
   // SAFETY: runs from `prepare` before Discord's threads, and the detour takes
   // and passes on as many words as the locator saw the fetch read.
   if let Some(orig) = unsafe {
      crate::hook::<FetchFn>(
         image,
         at,
         fetch as *const () as usize,
         "decoration source: hook failed",
      )
   } {
      let _ = FETCH.set(orig);
      log::info!("decoration source: hooked the picture fetch @ {at:#x}");
   }
}

/// Loads the decorations [`name`] names from `base`, for the look `id`, in place
/// of any other look's. False when this build's picture fetch was not found.
pub fn set(id: u64, base: &str) -> bool {
   if FETCH.get().is_none() {
      return false;
   }
   *SOURCE.lock().unwrap_or_else(PoisonError::into_inner) = Some(Source {
      id,
      base: base.to_owned(),
      names: HashMap::new(),
   });
   true
}

/// Has the number of `name` stand for that picture of the look `id`. False when
/// another look's source replaced it.
pub fn name(id: u64, name: &str) -> bool {
   SOURCE
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .as_mut()
      .filter(|source| source.id == id)
      .map(|source| {
         source
            .names
            .insert(decoration_number::of(name), name.to_owned())
      })
      .is_some()
}

/// Takes the source away if the look `id` set it.
pub fn release(id: u64) {
   let mut source = SOURCE.lock().unwrap_or_else(PoisonError::into_inner);
   if source.as_ref().is_some_and(|source| source.id == id) {
      *source = None;
   }
   drop(source);
}

unsafe fn fetch(
   this: *const c_void,
   url: *const u8,
   len: usize,
   max_bytes: usize,
   extra0: usize,
   extra1: usize,
   extra2: usize,
) -> RawPinnedFuture {
   let ours = (!url.is_null())
      .then(|| {
         // SAFETY: the caller's `&str`.
         let url = str::from_utf8(unsafe { slice::from_raw_parts(url, len) }).ok()?;
         let source = SOURCE.lock().unwrap_or_else(PoisonError::into_inner);
         let picture = elsewhere(url, source.as_ref());
         drop(source);
         // The future borrows the address for as long as it runs, so each is
         // kept: one per decoration seen.
         Some(match picture? {
            Cow::Borrowed(nowhere) => nowhere,
            Cow::Owned(picture) => gpui::intern_str(&picture),
         })
      })
      .flatten();
   let (url, len) = ours.map_or((url, len), |ours| (ours.as_ptr(), ours.len()));
   // SAFETY: the call's own arguments, or an address that lives forever.
   unsafe { FETCH.wait()(this, url, len, max_bytes, extra0, extra1, extra2) }
}

#[cfg(test)]
mod tests {
   use phoenix_runtime::decoration_number;

   use super::{
      NOWHERE,
      Source,
      elsewhere,
   };

   const SHOP: &str = "https://cdn.discordapp.com/media/v1/collectibles-shop/";

   /// Where Discord's request for a decoration loads from, with a source that
   /// named `0f3a` and `a_0f3a`, or without one.
   fn loads(number: u64, kind: &str, on: bool) -> Option<String> {
      let source = Source {
         id:    1,
         base:  "https://pictures.example/".to_owned(),
         names: ["0f3a", "a_0f3a"]
            .map(|name| (decoration_number::of(name), name.to_owned()))
            .into(),
      };
      elsewhere(&format!("{SHOP}{number}/{kind}"), on.then_some(&source)).map(Into::into)
   }

   #[test]
   fn a_decoration_of_the_source_loads_from_it() {
      let (still, moving) = (
         decoration_number::of("0f3a"),
         decoration_number::of("a_0f3a"),
      );
      for (number, kind, file) in [
         (still, "static", "0f3a.png"),
         (still, "animated", "0f3a.png"),
         (moving, "static", "0f3a.png"),
         (moving, "animated", "a_0f3a.png"),
      ] {
         assert_eq!(
            loads(number, kind, true),
            Some(format!("https://pictures.example/{file}")),
            "{number}/{kind}"
         );
      }
   }

   #[test]
   fn discords_cdn_never_gets_a_plugins_number() {
      let (known, other) = (
         decoration_number::of("0f3a"),
         decoration_number::of("no such picture"),
      );
      for kind in ["static", "animated", "video", ""] {
         assert_eq!(loads(known, kind, false).as_deref(), Some(NOWHERE));
         assert_eq!(loads(other, kind, true).as_deref(), Some(NOWHERE));
      }
      // As the asset of a user object, which a number stands for too.
      let preset = format!(
         "https://cdn.discordapp.com/avatar-decoration-presets/{known}.png?size=96&passthrough=true"
      );
      assert_eq!(elsewhere(&preset, None).as_deref(), Some(NOWHERE));
   }

   #[test]
   fn discords_own_pictures_stay_with_discord() {
      for on in [false, true] {
         assert_eq!(loads(1_144_058_844_004_233_369, "static", on), None);
         assert_eq!(loads(1_144_058_844_004_233_369, "animated", on), None);
      }
      for url in [
         "https://cdn.discordapp.com/avatar-decoration-presets/a_0f3a.png?size=96&passthrough=true",
         "https://cdn.discordapp.com/emojis/1144058844004233369.png",
         "https://media.discordapp.net/attachments/1/2/9223372036854775807.png",
      ] {
         assert_eq!(elsewhere(url, None), None);
      }
   }
}
