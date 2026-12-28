use phoenix_runtime::Decoration;
use plugin_harness::{
   App,
   Event,
   User,
   scenario,
};

/// What the plugin writes after `user`'s name in the member list.
fn after_name(app: &App, user: User) -> Vec<String> {
   app.decorations(Decoration::MemberName, user.id())
      .iter()
      .map(|piece| piece.text().to_owned())
      .collect()
}

scenario!(shows_the_username_of_someone_with_a_nickname, |app| {
   let user = app.user();
   app.server().member(user).nickname("Nick");

   assert_eq!(after_name(app, user), [user.username()]);
});

scenario!(shows_the_username_of_someone_with_a_display_name, |app| {
   let user = app.user();
   user.display_name("Someone Else");

   assert_eq!(after_name(app, user), [user.username()]);
});

scenario!(shows_a_matching_username_only_when_set_to, |app| {
   let user = app.user();
   user.display_name(&user.username().to_uppercase());
   assert!(after_name(app, user).is_empty());

   app.setting("always").switch(true);

   assert_eq!(after_name(app, user), [user.username()]);
});

scenario!(writes_the_username_in_the_style_picked, |app| {
   let user = app.user();
   user.display_name("Someone Else");

   app.setting("style").pick("at");

   assert_eq!(after_name(app, user), [format!("@{}", user.username())]);
});

scenario!(leaves_the_member_list_alone_when_switched_off, |app| {
   let user = app.user();
   user.display_name("Someone Else");

   app.setting("memberList").switch(false);

   assert!(after_name(app, user).is_empty());
});

scenario!(finds_a_nickname_stored_after_the_first_look, |app| {
   let (first, later) = (app.user(), app.user());
   let server = app.server();
   server.member(first).nickname("Nick");
   assert_eq!(after_name(app, first), [first.username()]);

   server.member(later).nickname("Late");

   assert_eq!(after_name(app, later), [later.username()]);
});

scenario!(finds_a_nickname_stored_after_they_were_drawn, |app| {
   let user = app.user();
   let member = app.server().member(user);
   assert!(after_name(app, user).is_empty());

   member.nickname("Nick");

   app.wait_until("another look", |app| !after_name(app, user).is_empty());
   assert_eq!(after_name(app, user), [user.username()]);
});

scenario!(shows_the_username_once_someone_gets_a_nickname, |app| {
   let user = app.user();
   let server = app.server();
   server.member(user);
   assert!(after_name(app, user).is_empty());

   app.gateway_json(
      Event::GuildMemberUpdate,
      &format!(
         r#"{{"guild_id":"{}","nick":"Nick","user":{{"id":"{}"}}}}"#,
         server.id(),
         user.id()
      ),
   );

   assert_eq!(after_name(app, user), [user.username()]);
});

scenario!(drops_the_username_once_the_nickname_is_taken_away, |app| {
   let user = app.user();
   let (server, other) = (app.server(), app.server());
   server.member(user).nickname("Nick");
   other.member(user).nickname("Other");
   assert_eq!(after_name(app, user), [user.username()]);

   // Discord's cache still holds the nickname when the event comes.
   let taken = |server: u64| {
      app.gateway_json(
         Event::GuildMemberUpdate,
         &format!(
            r#"{{"guild_id":"{server}","nick":null,"user":{{"id":"{}"}}}}"#,
            user.id()
         ),
      );
   };
   taken(server.id());
   assert_eq!(after_name(app, user), [user.username()], "one is left");
   taken(other.id());

   assert!(after_name(app, user).is_empty());
});
