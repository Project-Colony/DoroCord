//! Avatar decorations from somewhere else than Discord's CDN, for
//! `appearance.set-decoration-source`.
//!
//! Discord draws the decoration a user object names by its asset, from
//! `<cdn>/avatar-decoration-presets/<asset>.png`, and fetches every picture
//! through `libdiscord_media::fetch`. The hook there sends the assets carrying
//! the plugin's prefix to the plugin's own address. Only the name behind the
//! prefix comes from the URL, letters, digits and `_`, so no message can make
//! Discord contact an address of its choice.

use std::{
   ffi::c_void,
   slice,
   str,
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate;

use crate::gpui;

const PRESETS: &str = "/avatar-decoration-presets/";
/// How Discord marks an animated asset, and asks for its still picture.
const ANIMATED: &str = "a_";
const STILL: &str = "passthrough=false";
/// No CDN address of a decoration is longer.
const URL_MAX: usize = 1024;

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
/// Whether [`SOURCE`] holds one, read before every fetch.
static ON: AtomicBool = AtomicBool::new(false);
static SOURCE: Mutex<Option<Source>> = Mutex::new(None);

struct Source {
   /// The look that set it.
   id:     u64,
   prefix: String,
   base:   String,
}

impl Source {
   /// Where the picture at `url` is, when it is a decoration of this source.
   fn picture(&self, url: &str) -> Option<String> {
      let (_, asset) = url.strip_prefix("https://")?.split_once(PRESETS)?;
      let (asset, query) = asset.split_once(".png")?;
      let (animated, asset) = asset
         .strip_prefix(ANIMATED)
         .map_or((false, asset), |asset| (true, asset));
      let name = asset.strip_prefix(self.prefix.as_str())?;
      let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
      if name.is_empty() || !name.bytes().all(plain) {
         return None;
      }
      let mark = if animated && !query.contains(STILL) {
         ANIMATED
      } else {
         ""
      };
      Some(format!("{}{mark}{name}.png", self.base))
   }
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
   ON.store(true, Ordering::Release);
   true
}

/// Leaves every decoration to Discord again if the look `id` set the source.
pub fn release(id: u64) {
   let mut source = SOURCE.lock().unwrap_or_else(PoisonError::into_inner);
   if source.as_ref().is_some_and(|source| source.id == id) {
      *source = None;
      ON.store(false, Ordering::Release);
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
   let ours = (ON.load(Ordering::Acquire) && !url.is_null() && len <= URL_MAX)
      .then(|| {
         // SAFETY: the caller's `&str`.
         let url = str::from_utf8(unsafe { slice::from_raw_parts(url, len) }).ok()?;
         let source = SOURCE.lock().unwrap_or_else(PoisonError::into_inner);
         let picture = source.as_ref()?.picture(url);
         drop(source);
         // The future borrows the address for as long as it runs, so each is
         // kept: one per decoration seen.
         Some(gpui::intern_str(&picture?))
      })
      .flatten();
   let (url, len) = ours.map_or((url, len), |ours| (ours.as_ptr(), ours.len()));
   // SAFETY: the call's own arguments, or an address that lives forever.
   unsafe { FETCH.wait()(this, url, len, max_bytes, extra0, extra1, extra2) }
}

#[cfg(test)]
mod tests {
   use super::Source;

   fn picture(asset: &str) -> Option<String> {
      let source = Source {
         id:     1,
         prefix: "decor_".to_owned(),
         base:   "https://pictures.example/".to_owned(),
      };
      source.picture(&format!(
         "https://cdn.discordapp.com/avatar-decoration-presets/{asset}"
      ))
   }

   #[test]
   fn a_decoration_of_the_source_loads_from_it() {
      assert_eq!(
         picture("decor_0f3a.png?size=96&passthrough=true").as_deref(),
         Some("https://pictures.example/0f3a.png")
      );
      assert_eq!(
         picture("a_decor_0f3a.png?size=96&passthrough=true").as_deref(),
         Some("https://pictures.example/a_0f3a.png")
      );
      assert_eq!(
         picture("a_decor_0f3a.png?size=96&passthrough=false").as_deref(),
         Some("https://pictures.example/0f3a.png"),
         "the still picture"
      );
   }

   #[test]
   fn nothing_else_leaves_discord() {
      assert_eq!(picture("a_0f3a.png?size=96"), None);
      assert_eq!(picture("decor_.png"), None);
      assert_eq!(picture("decor_../x.png"), None);
      assert_eq!(picture("decor_a@b.png"), None);
      assert_eq!(picture("decor_a%2Fb.png"), None);
      let source = Source {
         id:     1,
         prefix: "decor_".to_owned(),
         base:   "https://pictures.example/".to_owned(),
      };
      assert_eq!(
         source.picture("https://cdn.discordapp.com/emojis/decor_1.png"),
         None
      );
   }
}
