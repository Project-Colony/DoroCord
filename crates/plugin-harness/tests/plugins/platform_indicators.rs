use std::path::Path;

use phoenix_runtime::permissions::badge_target;
use plugin_harness::{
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

scenario!(loads_every_badge_icon_from_this_repository, |app| {
   let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
   let user = app.user();
   for status in ["online", "idle", "dnd"] {
      app.gateway_json(
         Event::ReadySupplemental,
         &serde_json::json!({"merged_presences": {"friends": [{
            "user_id": user.id().to_string(),
            "status": status,
            "client_status": {
               "desktop": status, "mobile": status, "web": status, "embedded": status, "vr": status
            },
         }]}})
         .to_string(),
      );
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
