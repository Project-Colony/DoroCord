use phoenix_runtime::MountSlot;
use plugin_harness::{
   App,
   Change,
   scenario,
};
use serde_json::{
   Value,
   json,
};

scenario!(shows_whether_game_activity_is_shared, |app| {
   assert_eq!(
      app.button(MountSlot::AccountActions).label(),
      "Hide game activity"
   );

   app.hide_game_activity();
   app.change(Change::Settings);

   assert_eq!(
      app.button(MountSlot::AccountActions).label(),
      "Show game activity"
   );
});

scenario!(toggles_game_activity_through_discord_settings, |app| {
   app.button(MountSlot::AccountActions).press();
   assert!(!app.shows_game_activity());
   assert_eq!(
      app.button(MountSlot::AccountActions).label(),
      "Show game activity"
   );

   app.button(MountSlot::AccountActions).press();
   assert!(app.shows_game_activity());
   assert_eq!(
      app.button(MountSlot::AccountActions).label(),
      "Hide game activity"
   );
   assert!(app.requests().is_empty());
   assert!(app.toasts().is_empty());
});

fn presence() -> Value {
   json!({
      "since": null,
      "status": "online",
      "afk": false,
      "activities": [
         { "type": 4, "name": "Custom Status", "state": "hi" },
         { "type": 0, "name": "Half-Life 3", "application_id": "111111111111111111" },
         { "type": 0, "name": "An Editor", "application_id": "222222222222222222" },
         { "type": 2, "name": "Spotify", "details": "a song" },
      ],
   })
}

/// The names left in the status Discord sends for [`presence`].
fn shown(app: &App) -> Vec<String> {
   let sent = app
      .gateway_sends(3, &presence())
      .expect("the status still goes out");
   assert_eq!(sent["status"], "online");
   sent["activities"]
      .as_array()
      .expect("a list of activities")
      .iter()
      .map(|activity| activity["name"].as_str().unwrap_or_default().to_owned())
      .collect()
}

scenario!(leaves_the_status_alone_until_something_is_hidden, |app| {
   assert_eq!(app.gateway_sends(3, &presence()), Some(presence()));
});

scenario!(hides_the_games_and_apps_listed, |app| {
   app.setting("ignored")
      .text("  half-life 3 \n\n222222222222222222\nHalf");

   assert_eq!(shown(app), ["Custom Status", "Spotify"]);
});

scenario!(hides_kinds_of_activity_but_never_the_custom_status, |app| {
   app.setting("hidePlaying").switch(true);
   assert_eq!(shown(app), ["Custom Status", "Spotify"]);

   app.setting("hideListening").switch(true);
   app.setting("ignored").text("custom status");
   assert_eq!(shown(app), ["Custom Status"]);
});

scenario!(leaves_a_status_it_cannot_read, |app| {
   app.setting("hidePlaying").switch(true);
   for odd in [
      json!(null),
      json!({ "activities": null }),
      json!({ "status": "idle" }),
   ] {
      assert_eq!(app.gateway_sends(3, &odd), Some(odd));
   }
});
