use std::time::Duration;

use phoenix_runtime::Look;
use plugin_harness::{
   App,
   Host,
   scenario,
};

/// Longer than the plugin waits for another letter.
const TYPED: Duration = Duration::from_millis(1200);

/// The main and code fonts that are on. The harness has Inter, Inter Display
/// and JetBrains Mono installed.
fn fonts(app: &App) -> (String, String) {
   let looks = app.looks();
   let [Look::Fonts { main, mono }] = &looks[..] else {
      panic!("one pair of fonts is on, not {looks:?}");
   };
   (main.clone(), mono.clone())
}

scenario!(sets_the_one_font_a_search_matches, |app| {
   // Phones pick a face from a list instead.
   if matches!(app.host(), Host::Android) {
      return;
   }

   app.setting("mono").text("jetbrains");
   app.elapse(TYPED);

   assert_eq!(fonts(app), (String::new(), "JetBrains Mono".to_owned()));
});

scenario!(asks_which_font_when_a_search_matches_two, |app| {
   if matches!(app.host(), Host::Android) {
      return;
   }
   app.pick(1);

   app.setting("main").text("int");

   assert_eq!(fonts(app).0, "Inter Display");
});

scenario!(keeps_the_fonts_when_nothing_matches, |app| {
   if matches!(app.host(), Host::Android) {
      return;
   }
   app.setting("main").text("inter display");
   app.elapse(TYPED);

   app.setting("main").text("comic sans");
   app.elapse(TYPED);

   assert_eq!(fonts(app).0, "Inter Display");
});

// The settings page hands over the text at every letter. The first two match
// Inter Display alone and the third no font.
scenario!(searches_once_a_name_is_typed, |app| {
   if matches!(app.host(), Host::Android) {
      return;
   }

   for text in ["d", "di", "did", "didot"] {
      app.setting("main").text(text);
   }
   app.elapse(TYPED);

   assert_eq!(fonts(app).0, "");
});

// Two lists would open if the first "int" still counted after the third text.
scenario!(searches_once_when_a_letter_is_taken_back, |app| {
   if matches!(app.host(), Host::Android) {
      return;
   }

   for text in ["int", "inte", "int"] {
      app.setting("main").text(text);
   }
   app.pick(1);
   app.pick(0);
   app.elapse(TYPED);

   assert_eq!(fonts(app).0, "Inter Display");
});
