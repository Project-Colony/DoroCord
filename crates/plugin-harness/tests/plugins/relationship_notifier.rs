use std::time::Duration;

use plugin_harness::{
   Api,
   Change,
   Event,
   Method,
   scenario,
};
use serde_json::json;

fn list(path: &str) -> Api {
   Api::Other {
      method: Method::Get,
      path:   path.to_owned(),
   }
}

scenario!(
   reports_a_friend_lost_while_closed,
   storage = Some(r#"{"snapshot:1":{"friends":{"77":"@lost","1125899906842624":"@kept"}}}"#),
   |app| {
      let kept = app.user();
      assert_eq!(kept.id(), 1 << 50);
      kept.befriend();
      app.reply_with(
         list("/users/@me/relationships"),
         200,
         &json!([{"id": kept.id().to_string(), "type": 1}]),
      );
      app.change(Change::Presences);
      let bodies = app.banners().into_iter().map(|banner| banner.body);
      assert_eq!(bodies.collect::<Vec<_>>(), ["@lost left your friends \
                                               list while Discord was \
                                               closed."]);
   }
);

scenario!(
   names_a_friend_among_more_cached_users_than_one_query_returns,
   |app| {
      for id in 1000..11_050_u64 {
         let user = json!({"id": id.to_string(), "username": "someone"});
         app.cache_row("users", &format!("{id:020}"), &user);
      }
      let friend = app.user();
      friend.befriend();
      app.change(Change::Presences);
      app.gateway_json(
         Event::RelationshipRemove,
         &json!({"id": friend.id().to_string(), "type": 1}).to_string(),
      );
      let banner = app.banners().pop().expect("a banner");
      assert!(
         banner.body.starts_with(&format!("@{} ", friend.username())),
         "{}",
         banner.body
      );
   }
);

scenario!(
   keeps_another_accounts_servers_out_of_the_front_ones,
   |app| {
      let server = app.server();
      app.change(Change::Presences);
      app.accounts(app.me(), true);
      app.gateway_json(
         Event::GuildCreate,
         r#"{"id": "900", "properties": {"name": "Theirs"}}"#,
      );
      app.elapse(Duration::from_millis(6200));
      app.accounts(app.me(), false);
      app.restart();
      app.reply_with(
         list("/users/@me/guilds?limit=200"),
         200,
         &json!([{"id": server.id().to_string()}]),
      );
      app.change(Change::Presences);
      assert!(app.banners().is_empty(), "{:?}", app.banners());
   }
);

scenario!(saves_the_list_only_for_the_check_at_start, |app| {
   app.user().befriend();
   app.change(Change::Presences);
   let saved = || {
      let state = phoenix_runtime::state().expect("started");
      std::fs::read_to_string(state.storage_path("relationship-notifier")).unwrap_or_default()
   };
   app.wait_until("the list is saved", |_| saved().contains("snapshot:1"));
   app.setting("offline").switch(false);
   app.wait_until("the list is deleted", |_| !saved().contains("snapshot:1"));
});
