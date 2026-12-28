use phoenix_runtime::CommandOutcome;
use plugin_harness::{
   App,
   Event,
   Message,
   Read,
   Received,
   User,
   scenario,
};

/// The name `user` shows under in a message the gateway brings.
fn shown(app: &App, user: User) -> Option<String> {
   let message = Message::new(900).by(user.id()).saying("hi");
   app.receive(Event::MessageCreate, &message)
      .expect("the message is kept")
      .author_name()
      .map(str::to_owned)
}

/// Runs `/name typed` and returns its reply.
fn reply(app: &App, name: &str, typed: &str) -> String {
   assert_eq!(app.command(name, typed), CommandOutcome::Nothing);
   app.toasts().pop().expect("the command replies")
}

scenario!(renames_someone_until_their_name_is_reset, |app| {
   let (user, other) = (app.user(), app.user());

   assert_eq!(
      reply(app, "editname", &format!("<@{}> Boss", user.id())),
      "You now see them as Boss"
   );
   assert_eq!(shown(app, user).as_deref(), Some("Boss"));
   assert_eq!(shown(app, other), None);

   reply(app, "resetname", &format!("<@{}>", user.id()));
   assert_eq!(shown(app, user), None);
});

scenario!(renames_the_history_a_channel_loads, |app| {
   let (user, other) = (app.user(), app.user());
   reply(app, "editname", &format!("<@{}> Boss", user.id()));

   let history: Vec<Received> = app.reads(Read::Messages { channel: 1 }, &[
      Message::new(900).by(user.id()),
      Message::new(901).by(other.id()),
   ]);

   assert_eq!(history[0].author_name(), Some("Boss"));
   assert_eq!(history[1].author_name(), None);
});

scenario!(keeps_names_across_a_restart, |app| {
   let user = app.user();
   reply(app, "editname", &format!("<@{}> Boss", user.id()));

   app.restart();

   assert_eq!(shown(app, user).as_deref(), Some("Boss"));
});

scenario!(renames_someone_who_wrote_nothing, |app| {
   let (server, user) = (app.server(), app.user());
   user.display_name("Real");
   server.member(user).nickname("Nick");

   reply(app, "editname", &format!("<@{}> Boss", user.id()));
   let member = app.edited_member().expect("Discord takes the member");
   assert_eq!(member["user"]["id"], user.id().to_string());
   assert_eq!(member["user"]["global_name"], "Boss");
   assert_eq!(member["guild_id"], server.id().to_string());
   assert_eq!(member["nick"], "Nick");

   reply(app, "resetname", &format!("<@{}>", user.id()));
   let member = app.edited_member().expect("Discord takes the member");
   assert_eq!(member["user"]["global_name"], "Real");
});

scenario!(has_the_member_list_follow_a_name, |app| {
   let (wrote, silent) = (app.user(), app.user());
   app.cache_message(&Message::new(900).by(wrote.id()).saying("hi"));
   let _ = app.server().member(silent);

   for user in [wrote, silent] {
      for (command, typed) in [("editname", " Boss"), ("resetname", "")] {
         let before = app.member_redraws();
         reply(app, command, &format!("<@{}>{typed}", user.id()));
         app.wait_until("the redraw", |app| app.member_redraws() > before);
      }
   }
});

scenario!(renames_from_the_menu_on_someone, |app| {
   let user = app.user();
   // Not every client has a menu on people that plugins can add to.
   let Some(edit) = app.user_actions().pop() else {
      return;
   };
   assert!(edit.shown_on(user));

   edit.press(user);
   app.page().type_text(0, "  Boss  ");
   app.page().press(1);
   assert_eq!(shown(app, user).as_deref(), Some("Boss"));

   edit.press(user);
   app.page().press(0);
   assert_eq!(shown(app, user), None);
});
