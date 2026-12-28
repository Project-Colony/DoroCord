use phoenix_runtime::{
   discord,
   gateway,
};
use plugin_harness::{
   App,
   Event,
   Message,
   scenario,
};
use serde_json::{
   Value,
   json,
};

/// Someone with a decoration, as Discord's `user` objects carry one.
fn person(id: u64) -> Value {
   json!({"id": id.to_string(), "avatar_decoration_data": {"asset": "a_sparkles"}})
}

/// `event` with `data` as the plugin leaves it for Discord.
fn told(event: &str, data: &Value) -> Value {
   let id = gateway::event(event).expect("the Discord build has the event");
   gateway::intercept(id, &data.to_string()).map_or_else(
      || data.clone(),
      |left| serde_json::from_str(&left).expect("the plugin leaves JSON"),
   )
}

/// Discord's answer to the client's own read of `path` as the plugin leaves
/// it.
fn answered(app: &App, path: &str, answer: &Value) -> Value {
   let url = format!("https://discord.com/api/v9{path}");
   let body = answer.to_string().into_bytes();
   let left = match discord::watch_response("GET", &url) {
      Some(watched) => discord::run_response_hooks(watched, 200, body).1,
      None => body,
   };
   app.elapse(std::time::Duration::ZERO);
   serde_json::from_slice(&left).expect("the plugin leaves JSON")
}

scenario!(strips_the_decoration_from_someone_else, |app| {
   let shown = app
      .receive(Event::MessageCreate, &Message::new(900).decorated())
      .expect("Discord takes the message");

   assert!(!shown.decorated());
});

scenario!(keeps_my_own_decoration_unless_switched_off, |app| {
   let mine = Message::new(900).by(app.me()).decorated();

   let kept = app
      .receive(Event::MessageCreate, &mine)
      .expect("Discord takes the message");
   assert!(kept.decorated());

   app.setting("keepOwn").switch(false);
   let stripped = app
      .receive(Event::MessageCreate, &mine)
      .expect("Discord takes the message");
   assert!(!stripped.decorated());
});

scenario!(strips_friends_when_discord_starts, |app| {
   let friend = app.user().id();
   // READY's memberships are the account's own, by `user_id`.
   let ready = json!({
      "user": person(app.me()),
      "users": [person(friend)],
      "merged_members": [[{
         "user_id": app.me().to_string(),
         "avatar_decoration_data": {"asset": "a_sparkles"},
      }]],
   });

   let left = told("READY", &ready);

   assert_eq!(left["users"], json!([{"id": friend.to_string()}]));
   assert_eq!(left["user"], ready["user"]);
   assert_eq!(left["merged_members"], ready["merged_members"]);

   app.setting("keepOwn").switch(false);
   let left = told("READY", &ready);
   assert_eq!(left["user"], json!({"id": app.me().to_string()}));
});

scenario!(strips_pins_and_search_results, |app| {
   let author = app.user().id();
   let message = json!({"id": "900", "channel_id": "1", "author": person(author)});
   let bare = json!({"id": author.to_string()});

   let pins = answered(
      app,
      "/channels/1/messages/pins",
      &json!({"items": [{"message": message}]}),
   );
   assert_eq!(pins["items"][0]["message"]["author"], bare);

   let found = answered(
      app,
      "/guilds/10/messages/search?content=hi",
      &json!({"messages": [[message]]}),
   );
   assert_eq!(found["messages"][0][0]["author"], bare);
});

scenario!(keeps_my_decoration_for_one_server, |app| {
   let member = json!({"nick": "me", "avatar_decoration_data": {"asset": "a_sparkles"}});
   let message = |author: u64| json!({"id": "900", "author": person(author), "member": member});

   let mine = told("MESSAGE_CREATE", &message(app.me()));
   let theirs = told("MESSAGE_CREATE", &message(app.user().id()));

   assert_eq!(mine["member"], member);
   assert_eq!(theirs["member"], json!({"nick": "me"}));
});
