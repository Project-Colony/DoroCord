use std::time::Duration;

use phoenix_runtime::{
   Decoration,
   RoleColorPlace,
   Tweak,
};
use plugin_harness::{
   App,
   Event,
   Host,
   Message,
   scenario,
};
use serde_json::json;

scenario!(switches_are_independent_of_message_tint, |app| {
   if !matches!(app.host(), Host::Windows | Host::Linux) {
      assert!(app.tweaks().is_empty());
      return;
   }
   let labels = [
      ("chatMentions", RoleColorPlace::Mentions),
      ("memberList", RoleColorPlace::MemberList),
      ("voiceUsers", RoleColorPlace::VoiceUsers),
      ("reactorsList", RoleColorPlace::Reactors),
      ("pollResults", RoleColorPlace::PollVoters),
   ];
   let mut all = labels.map(|(_, place)| Tweak::RoleColors(place));
   all.sort_by_key(|tweak| format!("{tweak:?}"));
   assert_eq!(app.tweaks(), all);
   app.setting("colorChatMessages").switch(false);
   app.setting("messageSaturation").number(75.0);
   for (key, place) in labels {
      app.setting(key).switch(false);
      let mut expected = all.to_vec();
      expected.retain(|&held| held != Tweak::RoleColors(place));
      assert_eq!(app.tweaks(), expected, "{key}");
      app.setting(key).switch(true);
      assert_eq!(app.tweaks(), all, "{key}");
   }
});

scenario!(keeps_the_tint_until_the_author_gets_another_color, |app| {
   let (server, user) = (app.server(), app.user());
   let guild = format!("{:020}", server.id());
   let holds = |role: &str| {
      let member = json!({"user_id": user.id().to_string(), "roles": [role]});
      app.cache_row("members", &format!("{guild}:{:020}", user.id()), &member);
   };
   app.cache_row(
      "guilds",
      &guild,
      &json!({"properties": {}, "roles": [
         {"id": "5", "position": 1, "color": 0xFF_0000},
         {"id": "6", "position": 2, "color": 0x00_FF00},
      ]}),
   );
   holds("5");
   app.cache_message(
      &Message::new(900)
         .in_server(server)
         .by(user.id())
         .saying("hi"),
   );
   let tint = |app: &App| {
      let spot = if app.host().desktop() {
         Decoration::MessageText
      } else {
         Decoration::MessageContent
      };
      app.decorations(spot, 900)
         .first()
         .and_then(|rendered| rendered.tint)
         .map(|tint| tint & 0xFF_FFFF)
   };
   app.wait_until("the first tint", |app| tint(app) == Some(0xFF_0000));

   let update = |guild: u64| {
      let member = json!({"guild_id": guild.to_string(), "user": {"id": user.id().to_string()}});
      app.gateway_json(Event::GuildMemberUpdate, &member.to_string());
   };
   update(server.id() + 1);
   app.elapse(Duration::from_millis(6200));
   assert_eq!(tint(app), Some(0xFF_0000));

   holds("6");
   update(server.id());
   app.elapse(Duration::from_millis(6200));
   assert_eq!(tint(app), Some(0x00_FF00));
});
