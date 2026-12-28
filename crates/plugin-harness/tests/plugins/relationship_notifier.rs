use std::time::Duration;

use phoenix_runtime::discord::observe_request;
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

scenario!(names_a_server_only_ready_lists, |app| {
   let lost = |id: &str| {
      app.gateway_json(Event::GuildDelete, &json!({"id": id}).to_string());
      app.banners().pop().expect("a banner").body
   };
   app.cache_row("guilds", &format!("{:020}", 902), &json!({"id": "902"}));
   // The others are reconnects, which bring a server joined from a phone and
   // one the cache has without its name.
   for (id, name) in [("900", "Plum Court"), ("901", "Pear Yard"), ("902", "Fig Lane")] {
      let ready = json!({
         "user": {"id": app.me().to_string()},
         "relationships": [],
         "guilds": [{"id": id, "properties": {"name": name}}],
      });
      app.gateway_json(Event::Ready, &ready.to_string());
      app.change(Change::Presences);
      let body = lost(id);
      assert!(body.starts_with(&format!("{name} ")), "{body}");
   }
});

scenario!(tells_once_that_you_were_removed_from_a_group, |app| {
   let friend = app.user();
   let known = app.group_dm(&[friend]).id();
   app.change(Change::Presences);
   let deleted = |channel: serde_json::Value| {
      app.gateway_json(Event::ChannelDelete, &channel.to_string());
   };
   let recipient = |name: &str| json!({"id": "88", "username": name});

   deleted(json!({"id": known.to_string(), "type": 3}));
   app.gateway_json(
      Event::ChannelRecipientRemove,
      &json!({"channel_id": known.to_string(), "user": {"id": app.me().to_string()}}).to_string(),
   );
   // Made since Discord started, so not in the list from its cache.
   deleted(json!({"id": "901", "type": 3, "name": "Cider club"}));
   deleted(json!({"id": "902", "type": 3, "name": null, "recipients": [recipient("pixel")]}));
   // A closed DM and a deleted channel of a server.
   deleted(json!({"id": "903", "type": 1, "recipients": [recipient("pixel")]}));
   deleted(json!({"id": "904", "type": 0, "name": "general", "guild_id": "5"}));

   let gone = "is no longer in your groups. You were removed, or left it from another device.";
   let bodies = app.banners().into_iter().map(|banner| banner.body);
   assert_eq!(bodies.collect::<Vec<_>>(), [
      format!("group with @{} {gone}", friend.username()),
      format!("Cider club {gone}"),
      format!("group with @pixel {gone}"),
   ]);
});

scenario!(stays_silent_about_a_group_you_leave, |app| {
   let friend = app.user();
   for query in ["", "?silent=true"] {
      let group = app.group_dm(&[friend]).id();
      app.change(Change::Presences);
      let url = format!("https://discord.com/api/v9/channels/{group}{query}");
      drop(observe_request("DELETE", &url, &[], &[]));
      app.gateway_json(
         Event::ChannelDelete,
         &json!({"id": group.to_string(), "type": 3}).to_string(),
      );
   }
   assert!(app.banners().is_empty(), "{:?}", app.banners());
});

scenario!(leaves_out_a_group_only_another_account_was_removed_from, |app| {
   let group = app.group_dm(&[app.user()]).id().to_string();
   app.change(Change::Presences);
   app.accounts(app.me(), true);
   for (still_in, told) in [(app.me(), 0), (app.me() + 1, 1)] {
      let recipients = json!([{"id": still_in.to_string(), "username": "pixel"}]);
      app.gateway_json(
         Event::ChannelDelete,
         &json!({"id": group, "type": 3, "recipients": recipients}).to_string(),
      );
      assert_eq!(app.banners().len(), told, "{:?}", app.banners());
   }
});
