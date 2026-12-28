//! Lets plugins add to the script Phoenix runs in its embeds' web views, for
//! the `youtube-embed-ads`, `youtube-embed-unblock` and
//! `spotify-embed-volume-<n>` tweaks.
//!
//! Phoenix plays `YouTube` embeds in a `WebView2` on Windows and in CEF on
//! Linux, and both run its own script before each page's
//! ([`phoenix_sigs::locate::embed_script`]). The one call that adds it is
//! pointed here, which passes Discord's script with ours after it while a tweak
//! is held. arm64 calls can't be pointed elsewhere, so there the builder method
//! itself is hooked, and any other script goes through as it came. The builder
//! keeps the `&'static str`, so each combination is leaked once. A change
//! reaches the next embed that opens.

use std::{
   collections::BTreeMap,
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicU8,
         Ordering,
      },
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::embed_script::{
   self,
   EmbedScript,
};

/// `with_initialization_script(out, builder, script, len) -> out`.
type AddFn = unsafe extern "C" fn(usize, usize, *const u8, usize) -> usize;

static FOUND: OnceLock<EmbedScript> = OnceLock::new();
static ORIG: OnceLock<AddFn> = OnceLock::new();
/// The tweaks held, [`ADS`] and [`UNBLOCK`].
static HELD: AtomicU8 = AtomicU8::new(0);
/// The percentage of their volume Spotify embeds play at.
static SPOTIFY: AtomicU8 = AtomicU8::new(FULL);
/// Discord's script with ours after it, by [`HELD`] and [`SPOTIFY`].
static SCRIPTS: Mutex<BTreeMap<(u8, u8), &'static str>> = Mutex::new(BTreeMap::new());

const ADS: u8 = 1;
const UNBLOCK: u8 = 2;
const FULL: u8 = 100;

/// Strips the ad fields from the player's responses in `YouTube`'s embed
/// frames before the player reads them: the player response parsed from
/// the page and the ones fetched from `/youtubei/v1/`.
const ADS_SCRIPT: &str = r"
(function () {
  if (!/^www\.youtube(-nocookie)?\.com$/.test(location.hostname)) return;
  if (location.pathname.indexOf('/embed/') !== 0) return;
  var fields = ['adPlacements', 'playerAds', 'adSlots', 'adBreakHeartbeatParams'];
  function clean(target) {
    if (!target || typeof target !== 'object') return;
    for (var i = 0; i < fields.length; i++) {
      if (Object.prototype.hasOwnProperty.call(target, fields[i])) delete target[fields[i]];
    }
  }
  function strip(data) {
    if (!data || typeof data !== 'object') return data;
    clean(data);
    clean(data.playerResponse);
    var watch = data.endpoint && data.endpoint.watchEndpoint;
    clean(watch && watch.unserializedPrefetchData && watch.unserializedPrefetchData.playerResponse);
    return data;
  }
  var parse = JSON.parse;
  JSON.parse = function () { return strip(parse.apply(this, arguments)); };
  var json = Response.prototype.json;
  Response.prototype.json = function () {
    return json.apply(this, arguments).then(strip);
  };
  var text = Response.prototype.text;
  Response.prototype.text = function () {
    var url = this.url || '';
    return text.apply(this, arguments).then(function (body) {
      if (url.indexOf('/youtubei/v1/') < 0) return body;
      try { return JSON.stringify(strip(parse(body))); } catch (_) { return body; }
    });
  };
})();";

/// Moves an embed `YouTube` refuses to play on other sites, such as a label's
/// music video, to `youtube-nocookie.com`, which plays it.
const UNBLOCK_SCRIPT: &str = r"
(function () {
  if (location.hostname !== 'www.youtube.com') return;
  if (location.pathname.indexOf('/embed/') !== 0) return;
  addEventListener('DOMContentLoaded', function () {
    var vars = window.ytcfg && typeof window.ytcfg.get === 'function' && window.ytcfg.get('PLAYER_VARS');
    var raw = vars && vars.embedded_player_response;
    if (typeof raw !== 'string') return;
    var status;
    try { status = JSON.parse(raw).previewPlayabilityStatus; } catch (_) { return; }
    if (!status) return;
    var denied = status.errorCode === 'PLAYABILITY_ERROR_CODE_EMBEDDER_IDENTITY_DENIED';
    var refused = status.status === 'UNPLAYABLE' && JSON.stringify(status).indexOf('emb_err_woyt') >= 0;
    if (!denied && !refused) return;
    var url = new URL(location.href);
    url.hostname = 'www.youtube-nocookie.com';
    location.replace(url.href);
  });
})();";

/// Turns Spotify's embed player down: every media element of the page plays at
/// `GAIN` of the volume the page asks for, and reads back what it asked, so the
/// page can't tell and its own changes still count.
const SPOTIFY_SCRIPT: &str = r"
(function () {
  if (location.hostname !== 'open.spotify.com') return;
  if (location.pathname.indexOf('/embed') !== 0) return;
  var media = HTMLMediaElement.prototype;
  var real = Object.getOwnPropertyDescriptor(media, 'volume');
  if (!real || !real.get || !real.set) return;
  var asked = new WeakMap();
  Object.defineProperty(media, 'volume', {
    configurable: true,
    enumerable: real.enumerable,
    get: function () { return asked.has(this) ? asked.get(this) : real.get.call(this); },
    set: function (volume) {
      real.set.call(this, volume * GAIN);
      asked.set(this, volume);
    }
  });
  var play = media.play;
  media.play = function () {
    if (!asked.has(this)) this.volume = real.get.call(this);
    return play.apply(this, arguments);
  };
})();";

/// `discord`'s script with those of the tweaks `held` after it, and Spotify
/// turned down to `spotify` percent.
fn combined(discord: &str, held: u8, spotify: u8) -> String {
   let mut combined = discord.to_owned();
   if held & ADS != 0 {
      combined.push_str(ADS_SCRIPT);
   }
   if held & UNBLOCK != 0 {
      combined.push_str(UNBLOCK_SCRIPT);
   }
   if spotify < FULL {
      let gain = format!("{:.2}", f32::from(spotify) / f32::from(FULL));
      combined.push_str(&SPOTIFY_SCRIPT.replace("GAIN", &gain));
   }
   combined
}

/// Points the call adding the embed script here, or on arm64 the builder
/// method it calls.
pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::get("embed_script::embed_script", || {
      embed_script::embed_script(ix)
   }) {
      Ok(found) => found,
      Err(err) => {
         crate::health::missed(
            cfg!(all(x86_desktop, any(windows, target_os = "linux"))),
            &format!("embed script: {err}, YouTube and Spotify embeds keep Discord's script"),
         );
         return;
      },
   };
   let detour = add as *const () as usize;
   let failed = "embed script: hook failed";
   // SAFETY: runs from `prepare` before Discord's threads, and the locator
   // checked that the call at `site` passes `add` its return slot, the builder
   // and the script's pointer and length.
   let Some(orig) = (unsafe {
      if crate::X86_CODE {
         crate::hook_call::<AddFn>(image, found.site, detour, failed)
      } else {
         crate::hook_sret::<AddFn>(image, found.add, detour, failed)
      }
   }) else {
      return;
   };
   let _ = ORIG.set(orig);
   let _ = FOUND.set(found);
   log::info!("embed script: hooked the call @ {:#x}", found.site);
}

/// Whether the call is hooked.
pub fn hooked() -> bool {
   FOUND.get().is_some()
}

/// Which tweaks are held and the lowest Spotify volume of `volumes`, for the
/// next embed that opens.
pub fn set(ads: bool, unblock: bool, volumes: impl Iterator<Item = u8>) {
   HELD.store(
      (u8::from(ads) * ADS) | (u8::from(unblock) * UNBLOCK),
      Ordering::Release,
   );
   SPOTIFY.store(volumes.min().unwrap_or(FULL), Ordering::Release);
}

unsafe extern "C" fn add(out: usize, builder: usize, script: *const u8, len: usize) -> usize {
   let orig = *ORIG.wait();
   let key = (
      HELD.load(Ordering::Acquire),
      SPOTIFY.load(Ordering::Acquire),
   );
   let ours = FOUND
      .get()
      .filter(|found| key != (0, FULL) && script.addr() == found.script && len == found.len)
      .and_then(|_| {
         // SAFETY: the located script's text, `len` bytes in the image.
         let discord = unsafe { std::slice::from_raw_parts(script, len) };
         let discord = std::str::from_utf8(discord).ok()?;
         let mut scripts = SCRIPTS.lock().unwrap_or_else(PoisonError::into_inner);
         Some(
            *scripts
               .entry(key)
               .or_insert_with(|| Box::leak(combined(discord, key.0, key.1).into_boxed_str())),
         )
      });
   let (script, len) = ours.map_or((script, len), |ours| (ours.as_ptr(), ours.len()));
   // SAFETY: Discord's own arguments, or ours in place of its script, which
   // is leaked, so the builder can borrow it for good.
   unsafe { orig(out, builder, script, len) }
}

#[cfg(test)]
mod tests {
   use super::{
      ADS,
      FULL,
      combined,
   };

   #[test]
   fn spotify_is_turned_down_only_below_full() {
      let script = combined("discord();", 0, 7);
      assert!(script.starts_with("discord();\n(function () {"));
      assert!(script.contains("volume * 0.07"));
      assert!(!script.contains("GAIN"));

      assert_eq!(combined("discord();", 0, FULL), "discord();");
      assert!(!combined("discord();", ADS, FULL).contains("spotify"));
   }
}
