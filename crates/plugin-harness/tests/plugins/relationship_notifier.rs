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

// Right after READY, DoroCord has seen no request of Discord's to take a
// session from.
scenario!(
   asks_again_about_a_lost_friend_until_discord_answers,
   storage = Some(r#"{"snapshot:1":{"friends":{"77":"@lost","1125899906842624":"@kept"}}}"#),
   |app| {
      let kept = app.user();
      kept.befriend();
      app.change(Change::Presences);
      assert!(app.banners().is_empty(), "{:?}", app.banners());

      app.reply_with(
         list("/users/@me/relationships"),
         200,
         &json!([{"id": kept.id().to_string(), "type": 1}]),
      );
      app.wait_until("the lost friend is told", |app| !app.banners().is_empty());
      app.elapse(Duration::from_secs(3));
      app.change(Change::Presences);
      app.restart();
      app.change(Change::Presences);
      assert_eq!(app.banners().len(), 1, "{:?}", app.banners());
   }
);

scenario!(
   compares_with_the_lists_ready_brings_while_the_cache_is_old,
   storage = Some(
      r#"{"snapshot:1":{"friends":{"77":"@lost","1125899906842624":"@kept"},"servers":{"900":"Left","901":"Here"}}}"#
   ),
   |app| {
      let kept = app.user();
      kept.befriend();
      app.cache_row(
         "relationships",
         &format!("{:020}", 77),
         &json!({"id": "77", "type": 1}),
      );
      app.reply_with(
         list("/users/@me/relationships"),
         200,
         &json!([{"id": kept.id().to_string(), "type": 1}, {"id": "88", "type": 1}]),
      );
      app.reply_with(
         list("/users/@me/guilds?limit=200"),
         200,
         &json!([{"id": "901"}]),
      );
      let ready = json!({
         "user": {"id": app.me().to_string()},
         "users": [{"id": "88", "username": "new"}],
         "relationships": [
            {"id": kept.id().to_string(), "type": 1},
            {"id": "88", "type": 1},
         ],
         "guilds": [{"id": "901", "properties": {"name": "Here"}}],
      });
      for _ in 0..2 {
         app.gateway_json(Event::Ready, &ready.to_string());
         app.change(Change::Presences);
         let bodies = app.banners().into_iter().map(|banner| banner.body);
         assert_eq!(bodies.collect::<Vec<_>>(), [
            "@lost left your friends list while Discord was closed.",
            "Left left your servers while Discord was closed.",
         ]);
         app.restart();
      }

      app.gateway_json(Event::Ready, &ready.to_string());
      app.change(Change::Presences);
      app.gateway_json(Event::RelationshipRemove, r#"{"id": "88", "type": 1}"#);
      let banner = app.banners().pop().expect("a banner");
      assert!(banner.body.starts_with("@new "), "{}", banner.body);
   }
);

scenario!(
   waits_for_the_front_accounts_own_lists,
   storage = Some(r#"{"snapshot:1":{"friends":{"77":"@lost","1125899906842624":"@kept"}}}"#),
   |app| {
      let kept = app.user();
      kept.befriend();
      app.cache_row(
         "relationships",
         &format!("{:020}", 77),
         &json!({"id": "77", "type": 1}),
      );
      let friends = json!([{"id": kept.id().to_string(), "type": 1}]);
      app.reply_with(list("/users/@me/relationships"), 200, &friends);
      app.accounts(app.me(), true);
      for (user, friends) in [(app.me() + 1, json!([])), (app.me(), friends)] {
         assert!(app.banners().is_empty(), "{:?}", app.banners());
         let ready = json!({
            "user": {"id": user.to_string()},
            "relationships": friends,
            "guilds": [],
         });
         app.gateway_json(Event::Ready, &ready.to_string());
         app.change(Change::Presences);
      }
      assert_eq!(app.banners().len(), 1);
   }
);

scenario!(tells_at_the_next_start_who_was_lost_before_a_reconnect, |app| {
   let kept = app.user();
   kept.befriend();
   app.cache_row(
      "relationships",
      &format!("{:020}", 77),
      &json!({"id": "77", "type": 1}),
   );
   let kept = json!({"id": kept.id().to_string(), "type": 1});
   app.reply_with(list("/users/@me/relationships"), 200, &json!([kept]));
   let ready = |friends| {
      let ready = json!({
         "user": {"id": app.me().to_string()},
         "relationships": friends,
         "guilds": [],
      });
      app.gateway_json(Event::Ready, &ready.to_string());
      app.change(Change::Presences);
   };
   ready(json!([kept, {"id": "77", "type": 1}]));
   ready(json!([kept]));
   app.restart();
   ready(json!([kept]));
   assert_eq!(app.banners().len(), 1, "{:?}", app.banners());
});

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
