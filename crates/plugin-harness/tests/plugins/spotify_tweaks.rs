use phoenix_runtime::Tweak;
use plugin_harness::scenario;

scenario!(holds_both_tweaks_until_one_is_switched_off, |app| {
   assert_eq!(app.tweaks(), [
      Tweak::SpotifyKeepActivityWhenIdle,
      Tweak::SpotifyKeepPlayingInVoice
   ]);

   app.setting("keepPlayingInVoice").switch(false);

   assert_eq!(app.tweaks(), [Tweak::SpotifyKeepActivityWhenIdle]);
});

scenario!(free_listen_along_is_off_until_switched_on, |app| {
   app.setting("freeListenAlong").switch(true);

   assert_eq!(app.tweaks(), [
      Tweak::SpotifyFreeListenAlong,
      Tweak::SpotifyKeepActivityWhenIdle,
      Tweak::SpotifyKeepPlayingInVoice
   ]);
});

scenario!(turns_embeds_down_only_below_full_volume, |app| {
   let volume = |app: &plugin_harness::App| {
      app.tweaks().into_iter().find_map(|tweak| {
         if let Tweak::SpotifyEmbedVolume(percent) = tweak {
            Some(percent)
         } else {
            None
         }
      })
   };
   assert_eq!(volume(app), None);

   app.setting("embedVolume").number(9.6);
   assert_eq!(volume(app), Some(10));

   app.restart();
   assert_eq!(volume(app), Some(10));

   app.setting("embedVolume").number(100.0);
   assert_eq!(volume(app), None);
});
