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

struct BetterUploadButton;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [],
   description: "One click on the + button of a message box opens the file picker. A right click \
                 opens its menu, with polls, threads and apps. The + of a new forum post keeps \
                 opening its menu. Made for Linux x64, may do nothing on other systems",
   version: "0.1.0",
   min_sunbird: "2026.12.28.1300",
   author: "MotherSphere, after Vencord's BetterUploadButton",
)]
impl Plugin for BetterUploadButton {
   async fn init() -> Result<(), String> {
      match take(Tweak::UploadOnClick.name()) {
         Ok(held) => HELD.set(Some(held)),
         Err(err) => {
            write(
               Level::Warn,
               &format!("the + button keeps opening its menu here: {}", err.name()),
            );
         },
      }
      Ok(())
   }
}
