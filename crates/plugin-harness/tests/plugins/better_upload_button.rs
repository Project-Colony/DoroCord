use phoenix_runtime::Tweak;
use plugin_harness::scenario;

scenario!(takes_over_the_plus_button, |app| {
   assert_eq!(app.tweaks(), [Tweak::UploadOnClick]);
});
