use std::cell::RefCell;

use sunbird::plugin::{
   log::{
      Level,
      write,
   },
   tweaks::{
      Held,
      take,
   },
};

const FULL: u8 = 100;

#[derive(sunbird_sdk::Settings)]
#[expect(dead_code, reason = "the host reads the switches itself")]
struct Options {
   #[setting(
      key = "keepPlayingInVoice",
      title = "No auto-pause",
      description = "Keep Spotify playing after 30 seconds of talking in voice",
      default = true,
      tweak = SpotifyKeepPlayingInVoice
   )]
   keep_playing_in_voice:   bool,
   #[setting(
      key = "keepActivityWhenIdle",
      title = "Keep activity while idle",
      description = "Keep showing what you listen to when you go idle",
      default = true,
      tweak = SpotifyKeepActivityWhenIdle
   )]
   keep_activity_when_idle: bool,
   #[setting(
      key = "freeListenAlong",
      title = "Free Listen Along",
      description = "Offer Listen Along without Spotify Premium, from Discord's next start",
      default = false,
      tweak = SpotifyFreeListenAlong
   )]
   free_listen_along:       bool,
   #[setting(
      key = "embedVolume",
      title = "Embed volume",
      description = "How loud Spotify players in messages play, from 0 to 100 percent. A new \
                     value counts from the next player you open. It may do nothing on macOS and \
                     arm64, where nobody has tried it",
      min = 0.0,
      max = 100.0,
      step = 1.0,
      default = 100.0
   )]
   embed_volume:            f64,
}

thread_local! {
   static VOLUME: RefCell<Option<Held>> = const { RefCell::new(None) };
}

fn set_volume(volume: f64) {
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "clamped to 0..=100 first"
   )]
   let percent = volume.round().clamp(0.0, f64::from(FULL)) as u8;
   if percent == FULL {
      VOLUME.set(None);
      return;
   }
   match take(&sunbird_sdk::spotify_embed_volume(percent)) {
      Ok(held) => VOLUME.set(Some(held)),
      Err(err) => {
         write(
            Level::Warn,
            &format!("Spotify embed volume: {}", err.name()),
         )
      },
   }
}

struct SpotifyTweaks;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Keeps Spotify playing while you talk in voice, keeps its activity while you are idle, sets the volume of its players in messages, and can offer Listen Along without Premium",
   version: "0.4.0",
   min_sunbird: "2026.12.28.1300",
   author: "spikers, embed volume after Vencord's FixSpotifyEmbeds",
)]
impl Plugin for SpotifyTweaks {
   async fn init() -> Result<(), String> {
      set_volume(Options::load().embed_volume);
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      set_volume(options.embed_volume);
   }
}
