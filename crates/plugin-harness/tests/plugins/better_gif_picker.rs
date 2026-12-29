use phoenix_runtime::Tweak;
use plugin_harness::scenario;

scenario!(opens_the_picker_on_the_favorites, |app| {
   assert_eq!(app.tweaks(), [Tweak::GifFavoritesFirst]);
});
