use plugin_harness::{
   App,
   Draft,
   Event,
   scenario,
};
use serde_json::json;

const KEK: &str = "<:kek:555555555555555555>";

fn without_nitro(app: &App) {
   app.cache_row(
      "meta",
      "me",
      &json!({"id": "1", "username": "me", "premium_type": 0}),
   );
}

/// Server 10 with emoji `kek` and server 11 with emoji `mem`, for an account
/// without Nitro.
fn servers(app: &App, threads: &[u64]) {
   without_nitro(app);
   app.gateway_json(Event::ReadySupplemental, "{}");
   let threads = threads
      .iter()
      .map(|id| json!({"id": id.to_string()}))
      .collect::<Vec<_>>();
   for guild in [
      json!({
         "id": "10", "threads": threads,
         "emojis": [{"id": "555555555555555555", "name": "kek"}],
      }),
      json!({"id": "11", "emojis": [{"id": "666666666666666666", "name": "mem"}]}),
   ] {
      app.gateway_json(Event::GuildCreate, &guild.to_string());
   }
}

fn sent(app: &App, text: &str) -> String {
   app.post(Draft::new(text))
      .expect("it is sent")
      .content()
      .to_owned()
}

// A DM stands in for a thread the cache holds under no server.
scenario!(leaves_the_servers_own_emoji_alone_in_a_thread, |app| {
   let thread = app.dm().open();
   servers(app, &[thread.id()]);
   assert_eq!(sent(app, KEK), KEK);
   assert!(sent(app, "<:mem:666666666666666666>").contains("/emojis/666666666666666666."));
});

scenario!(learns_a_threads_server_from_its_messages, |app| {
   let thread = app.dm().open();
   servers(app, &[]);
   assert!(sent(app, KEK).contains("/emojis/555555555555555555."));
   let message = json!({
      "id": "900", "channel_id": thread.id().to_string(), "guild_id": "10", "content": "hi",
   });
   app.gateway_json(Event::MessageCreate, &message.to_string());
   assert_eq!(sent(app, KEK), KEK);
});

scenario!(leaves_code_and_paths_alone, |app| {
   servers(app, &[]);
   for text in [
      "std::mem::swap(a, b)",
      "```rs\nstd::mem::swap(:mem:)\n```",
      "`:mem:` and `<:mem:666666666666666666>`",
   ] {
      assert_eq!(sent(app, text), text);
   }
   let two = sent(app, "`a`:mem::mem:");
   assert_eq!(
      two.matches("/emojis/666666666666666666.").count(),
      2,
      "{two}"
   );
});

// What a first login looks like: Discord has written no server to its cache.
scenario!(knows_the_emojis_ready_brings, |app| {
   without_nitro(app);
   let channel = app.dm().open();
   let ready = json!({
      "user": {"id": "1", "username": "me", "premium_type": 0},
      "guilds": [
         {
            "id": "10", "channels": [{"id": channel.id().to_string()}],
            "emojis": [{"id": "555555555555555555", "name": "kek"}],
         },
         {"id": "11", "emojis": [{"id": "666666666666666666", "name": "mem"}]},
      ],
   });
   app.gateway_json(Event::Ready, &ready.to_string());
   app.gateway_json(Event::ReadySupplemental, "{}");
   let linked = sent(app, "<:mem:666666666666666666>");
   assert!(linked.contains("/emojis/666666666666666666."), "{linked}");
   assert_eq!(sent(app, KEK), KEK);
});
