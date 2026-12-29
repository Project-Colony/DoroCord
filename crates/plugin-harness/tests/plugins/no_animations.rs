use phoenix_runtime::Tweak;
use plugin_harness::{
   Host,
   scenario,
};

scenario!(typing_dots_are_opt_in_and_independent_of_fade, |app| {
   // The harness's Mac is arm64, where only the settings fade can go.
   if matches!(app.host(), Host::Macos) {
      assert!(app.tweaks().is_empty());
   } else {
      assert_eq!(app.tweaks(), [Tweak::NoAnimationMessageFade]);
   }
   app.setting("messageFade").switch(false);
   assert!(app.tweaks().is_empty());

   app.setting("typingDots").switch(true);
   if matches!(app.host(), Host::Windows) {
      assert_eq!(app.tweaks(), [Tweak::NoAnimationTypingDots]);
   } else {
      assert!(app.tweaks().is_empty());
   }
   app.setting("typingDots").switch(false);
   assert!(app.tweaks().is_empty());
});

scenario!(settings_fade_is_opt_in, |app| {
   assert!(!app.tweaks().contains(&Tweak::NoAnimationLayerFade));
   app.setting("settingsFade").switch(true);
   assert!(app.tweaks().contains(&Tweak::NoAnimationLayerFade));
});
