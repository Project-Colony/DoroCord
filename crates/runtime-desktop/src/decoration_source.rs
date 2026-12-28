//! Avatar decorations from somewhere else than Discord's CDN, for
//! `appearance.set-decoration-source`.
//!
//! Discord draws the decoration a user object names by its asset, from
//! `<cdn>/avatar-decoration-presets/<asset>.png`, and fetches every picture
//! through `libdiscord_media::fetch`. The hook there sends the assets carrying
//! the plugin's prefix to the plugin's own address. Only the name behind the
//! prefix comes from the URL, letters, digits and `_`, so no message can make
//! Discord contact an address of its choice.
//!
//! Discord keeps the user objects a plugin named a decoration on, for longer
//! than the plugin is on. The hook stays in, and an asset with a prefix no
//! plugin has set goes nowhere, so Discord's CDN never gets a plugin's names.

use std::{
   borrow::Cow,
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
use phoenix_sigs::locate;

use crate::gpui;

const PRESETS: &str = "/avatar-decoration-presets/";
/// How Discord marks an animated asset, and asks for its still picture.
const ANIMATED: &str = "a_";
const STILL: &str = "passthrough=false";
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
   id:     u64,
   prefix: String,
   base:   String,
}

/// Where to load the picture at `url` from instead, when it is a decoration
/// Discord has not made: from `source` if it is one of its, else [`NOWHERE`].
fn elsewhere(url: &str, source: Option<&Source>) -> Option<Cow<'static, str>> {
   let (_, asset) = url.strip_prefix("https://")?.split_once(PRESETS)?;
   let (asset, query) = asset.split_once(['.', '?']).unwrap_or((asset, ""));
   let (animated, asset) = asset
      .strip_prefix(ANIMATED)
      .map_or((false, asset), |asset| (true, asset));
   // Discord's own are hashes, and every prefix ends in `_`.
   if !asset.contains('_') {
      return None;
   }
   let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
   let picture = source.and_then(|source| {
      let name = asset.strip_prefix(source.prefix.as_str())?;
      let mark = if animated && !query.contains(STILL) {
         ANIMATED
      } else {
         ""
      };
      (!name.is_empty() && name.bytes().all(plain))
         .then(|| format!("{}{mark}{name}.png", source.base))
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

/// Loads the decorations whose asset starts with `prefix` from `base`, for the
/// look `id`, in place of any other look's. False when this build's picture
/// fetch was not found.
pub fn set(id: u64, prefix: &str, base: &str) -> bool {
   if FETCH.get().is_none() {
      return false;
   }
   *SOURCE.lock().unwrap_or_else(PoisonError::into_inner) = Some(Source {
      id,
      prefix: prefix.to_owned(),
      base: base.to_owned(),
   });
   true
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
   use super::{
      NOWHERE,
      Source,
      elsewhere,
   };

   fn loads(asset: &str, on: bool) -> Option<String> {
      let source = Source {
         id:     1,
         prefix: "decor_".to_owned(),
         base:   "https://pictures.example/".to_owned(),
      };
      let url = format!("https://cdn.discordapp.com/avatar-decoration-presets/{asset}");
      elsewhere(&url, on.then_some(&source)).map(Into::into)
   }

   #[test]
   fn a_decoration_of_the_source_loads_from_it() {
      assert_eq!(
         loads("decor_0f3a.png?size=96&passthrough=true", true).as_deref(),
         Some("https://pictures.example/0f3a.png")
      );
      assert_eq!(
         loads("a_decor_0f3a.png?size=96&passthrough=true", true).as_deref(),
         Some("https://pictures.example/a_0f3a.png")
      );
      assert_eq!(
         loads("a_decor_0f3a.png?size=96&passthrough=false", true).as_deref(),
         Some("https://pictures.example/0f3a.png"),
         "the still picture"
      );
   }

   #[test]
   fn discords_cdn_never_gets_a_plugins_name() {
      for asset in ["decor_0f3a.png?size=96", "a_decor_0f3a.webp", "decor_0f3a"] {
         assert_eq!(loads(asset, false).as_deref(), Some(NOWHERE), "{asset}");
      }
      for asset in [
         "other_0f3a.png",
         "decor_.png",
         "decor_../x.png",
         "decor_a@b.png",
         "decor_a%2Fb.png",
      ] {
         assert_eq!(loads(asset, true).as_deref(), Some(NOWHERE), "{asset}");
      }
   }

   #[test]
   fn discords_own_pictures_stay_with_discord() {
      for on in [false, true] {
         assert_eq!(loads("0f3a.png?size=96&passthrough=true", on), None);
         assert_eq!(loads("a_0f3a.png?size=96&passthrough=true", on), None);
         assert_eq!(loads("a_0f3a.webp?keep_aspect_ratio=true", on), None);
      }
      for url in [
         "https://cdn.discordapp.com/emojis/decor_1.png",
         "https://media.discordapp.net/attachments/1/2/decor_1.png",
      ] {
         assert_eq!(elsewhere(url, None), None);
      }
   }
}
