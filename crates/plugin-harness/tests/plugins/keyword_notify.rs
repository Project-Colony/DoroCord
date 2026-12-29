use phoenix_runtime::Chosen;
use plugin_harness::{
   Api,
   Event,
   Method,
   scenario,
};

scenario!(
   watches_a_server_only_ready_names,
   storage = None,
   settings = &[
      ("keywords", Chosen::Text("pear".to_owned())),
      ("server-70", Chosen::Switch(true)),
   ],
   |app| {
      app.reply_with(
         Api::Other {
            method: Method::Get,
            path:   "/channels/500".to_owned(),
         },
         200,
         &serde_json::json!({"name": "general"}),
      );
      app.gateway_json(
         Event::Ready,
         &serde_json::json!({
            "user": {"id": app.me().to_string()},
            "guilds": [
               {"id": "70", "properties": {"id": "70", "name": "Pear Yard"}},
               {"id": "71", "unavailable": true},
            ],
         })
         .to_string(),
      );

      app.gateway_json(
         Event::MessageCreate,
         &serde_json::json!({
            "id": "900",
            "channel_id": "500",
            "guild_id": "70",
            "author": {"id": "7", "username": "ada"},
            "content": "one pear left",
         })
         .to_string(),
      );

      assert_eq!(app.setting("history").title(), "Matches (1)");
      assert_eq!(
         app.setting("match-0").title(),
         "\"pear\" in Pear Yard \u{b7} #general"
      );
      assert_eq!(
         app.setting("scope").description(),
         "Watching 1 of your 1 servers."
      );
   }
);

scenario!(
   leaves_out_the_servers_of_an_account_in_the_background,
   |app| {
      let ready = |user: u64, server: &str, name: &str| {
         app.gateway_json(
            Event::Ready,
            &serde_json::json!({
               "user": {"id": user.to_string()},
               "guilds": [{"id": server, "properties": {"id": server, "name": name}}],
            })
            .to_string(),
         );
      };

      ready(app.me(), "70", "Pear Yard");
      ready(app.me() + 1, "71", "Elsewhere");

      assert_eq!(
         app.setting("scope").description(),
         "Watching 0 of your 1 servers."
      );
   }
);
