use std::cell::RefCell;

use sunbird::plugin::{
   appearance::{
      Look,
      LookError,
      set_loading_lines,
   },
   log::{
      Level,
      write,
   },
};

const DORO: [&str; 14] = [
   "Doro is looking for her orange.",
   "Doro found the orange. It was in the other room.",
   "Doro walks as fast as her legs allow. They are short.",
   "Doro is peeling an orange. This may take a while.",
   "Doro waved at the server. It has not waved back yet.",
   "Doro is carrying your messages one at a time.",
   "Doro sat on the keyboard. jjjjjjjjk",
   "Doro counted your servers twice and got two answers.",
   "Doro asks if you drank some water today.",
   "Doro saved you half an orange.",
   "Doro pressed every button. One of them was the right one.",
   "Doro is guarding the unread messages.",
   "Doro fell asleep on the loading bar.",
   "Doro says hi.",
];

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "own",
      title = "Your lines",
      description = "One per line. One of them shows each time Discord's loading screen comes up",
      default = "",
      multiline
   )]
   own:     String,
   #[setting(
      key = "doro",
      title = "Doro's lines",
      description = "Adds the fourteen lines about Doro that come with this plugin",
      default = true
   )]
   doro:    bool,
   #[setting(
      key = "discord",
      title = "Keep Discord's lines",
      description = "About every other loading screen shows one of Discord's own tips",
      default = false
   )]
   discord: bool,
}

thread_local! {
   static SHOWN: RefCell<Option<Look>> = const { RefCell::new(None) };
}

fn lines(options: &Options) -> Vec<String> {
   let doro = if options.doro { &DORO[..] } else { &[] };
   options
      .own
      .lines()
      .map(str::trim)
      .filter(|line| !line.is_empty())
      .chain(doro.iter().copied())
      .map(str::to_owned)
      .collect()
}

/// Shows the lines of `options`, then drops the look they replace. Without any
/// line Discord's own stay.
fn apply(options: &Options) {
   let lines = lines(options);
   if lines.is_empty() {
      SHOWN.set(None);
      return;
   }
   match set_loading_lines(&lines, options.discord) {
      Ok(look) => SHOWN.set(Some(look)),
      Err(err) => {
         SHOWN.set(None);
         let why = match err {
            LookError::NotOnThisPlatform => "not on this platform".to_owned(),
            LookError::Failed(why) => why,
         };
         write(
            Level::Warn,
            &format!("the loading screen keeps Discord's lines: {why}"),
         );
      },
   }
}

struct LoadingQuotes;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Puts your own lines, or lines about Doro, on Discord's loading screen. The first one \
                 after a start may still be Discord's. Made for Linux x64, may do nothing on other \
                 systems",
   version: "0.1.0",
   min_sunbird: "2026.12.28.1300",
   author: "MotherSphere, after Vencord's LoadingQuotes",
)]
impl Plugin for LoadingQuotes {
   async fn init() -> Result<(), String> {
      apply(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      apply(&options);
   }
}
