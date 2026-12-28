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
use sunbird_sdk::Tweak;

thread_local! {
   static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
}

struct BetterGifPicker;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [],
   description: "Opens the GIF picker on your favorites. The back arrow still leads to the categories. \
                 Without favorites the page is empty. Made for Linux x64, may do nothing on other \
                 systems",
   version: "0.1.0",
   min_sunbird: "2026.12.28.1300",
   author: "MotherSphere, after Vencord's BetterGifPicker",
)]
impl Plugin for BetterGifPicker {
   async fn init() -> Result<(), String> {
      match take(Tweak::GifFavoritesFirst.name()) {
         Ok(held) => HELD.set(Some(held)),
         Err(err) => {
            write(
               Level::Warn,
               &format!(
                  "the GIF picker opens on its categories here: {}",
                  err.name()
               ),
            )
         },
      }
      Ok(())
   }
}
