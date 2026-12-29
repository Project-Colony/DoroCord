use std::path::Path;

use phoenix_runtime::{
   Decoration,
   permissions::badge_target,
};
use plugin_harness::{
   App,
   Event,
   Read,
   scenario,
};
use serde::{
   Deserialize,
   Serialize,
};

/// A profile as far as its badges go.
#[derive(Deserialize, Serialize)]
struct Profile {
   badges: Vec<Badge>,
}

#[derive(Deserialize, Serialize)]
struct Badge {
   icon:            String,
   simple_icon_url: String,
}

const ICONS: &str = "web/plugins/platform-indicators/";

/// `READY_SUPPLEMENTAL` with `user` as the one friend who is on, everywhere.
fn online(app: &App, user: u64, status: &str) {
   app.gateway_json(
      Event::ReadySupplemental,
      &serde_json::json!({"merged_presences": {"friends": [{
         "user_id": user.to_string(),
         "status": status,
         "client_status": {
            "desktop": status, "mobile": status, "web": status, "embedded": status, "vr": status
         },
      }]}})
      .to_string(),
   );
}

// DoroCord's desktop runtime does not turn `phx_u_` icons back into their
// address, so Discord's CDN would get it instead.
scenario!(leaves_profiles_alone_on_desktop, |app| {
   if !app.host().desktop() {
      return;
   }
   let user = app.user();
   online(app, user.id(), "online");
   let none = Profile { badges: Vec::new() };
   let profile = app.reads::<Profile>(Read::Profile { user: user.id() }, &none);
   assert!(profile.badges.is_empty());
   let settings = phoenix_runtime::plugins()
      .into_iter()
      .find(|plugin| plugin.name == "platform-indicators")
      .expect("the plugin is listed")
      .settings;
   assert_eq!(settings.len(), 4);
   assert!(
      settings
         .iter()
         .all(|setting| setting.key != "profileBadges")
   );
});

scenario!(
   keeps_the_front_accounts_friends_when_another_signs_in,
   |app| {
      let (first, second) = (app.user().id(), app.user().id());
      online(app, first, "online");
      app.accounts(app.me(), true);
      online(app, second, "online");
      for user in [first, second] {
         assert!(!app.decorations(Decoration::MemberName, user).is_empty());
      }
      app.accounts(app.me(), false);
      online(app, second, "online");
      assert!(app.decorations(Decoration::MemberName, first).is_empty());
   }
);

scenario!(loads_every_badge_icon_from_this_repository, |app| {
   if app.host().desktop() {
      return;
   }
   let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
   let user = app.user();
   for status in ["online", "idle", "dnd"] {
      online(app, user.id(), status);
      let none = Profile { badges: Vec::new() };
      let badges = app
         .reads::<Profile>(Read::Profile { user: user.id() }, &none)
         .badges;
      assert_eq!(badges.len(), 5);
      for badge in badges {
         let file = badge
            .simple_icon_url
            .strip_prefix("https://raw.githubusercontent.com/Project-Colony/DoroCord/main/")
            .expect("an icon of this repository");
         assert!(file.starts_with(ICONS) && file.contains(&format!("-{status}.")));
         assert!(root.join(file).is_file(), "{file}");
         let drawn = badge.icon.strip_prefix("phx_u_").and_then(badge_target);
         assert_eq!(drawn, Some(badge.simple_icon_url));
      }
   }
});

scenario!(shows_the_accounts_own_devices_from_the_start, |app| {
   app.gateway_json(
      Event::Ready,
      &serde_json::json!({
         "user": {"id": app.me().to_string()},
         "sessions": [{
            "session_id": "a",
            "status": "online",
            "client_info": {"client": "desktop", "os": "linux"},
         }],
      })
      .to_string(),
   );

   assert_eq!(app.decorations(Decoration::MemberName, app.me()).len(), 1);
});
