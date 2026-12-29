use phoenix_runtime::Decoration;
use plugin_harness::{
   App,
   scenario,
};

fn tooltip(app: &App, server: u64) -> Vec<String> {
   app.decorations(Decoration::ServerTooltip, server)
      .iter()
      .map(|drawn| drawn.text())
      .collect()
}

scenario!(draws_who_is_online_and_how_many_members, |app| {
   let server = app.server().population(12_345, 678);
   let empty = app.server();

   assert_eq!(tooltip(app, server.id()), ["678  12,345"]);
   assert_eq!(tooltip(app, empty.id()), ["0  0"]);
});

scenario!(groups_digits_the_way_the_language_does, |app| {
   app.language("de");
   let server = app.server().population(12_345, 678);

   assert_eq!(tooltip(app, server.id()), ["678  12.345"]);
});

scenario!(groups_digits_by_language_without_its_region, |app| {
   app.language("pt-BR");
   let server = app.server().population(12_345, 678);

   assert_eq!(tooltip(app, server.id()), ["678  12.345"]);
});

scenario!(keeps_the_counts_it_read_for_five_minutes, |app| {
   let server = app.server().population(12_345, 678);
   assert_eq!(tooltip(app, server.id()), ["678  12,345"]);

   let recounted = server.population(99_999, 999);

   assert_eq!(tooltip(app, recounted.id()), ["678  12,345"]);
});

scenario!(says_when_invites_are_paused, |app| {
   // Send Messages, then Manage Server, whose holders Discord tells itself.
   let server = app
      .server()
      .population(5, 1)
      .invites_paused()
      .allowing(1 << 11);
   let managed = app
      .server()
      .population(5, 1)
      .invites_paused()
      .allowing(1 << 5);

   // A row of its own: one too long for the tooltip breaks and leaves it wide.
   assert_eq!(tooltip(app, server.id()), ["1  5", "Invites paused"]);
   assert_eq!(tooltip(app, managed.id()), ["1  5"]);
});

scenario!(starts_the_line_about_paused_invites_without_a_gap, |app| {
   let server = app
      .server()
      .population(5, 1)
      .invites_paused()
      .allowing(1 << 11);

   let drawn = app.decorations(Decoration::ServerTooltip, server.id());

   let line = drawn.last().expect("the tooltip has rows");
   assert_eq!(line.pieces[0].text, "Invites paused");
});

scenario!(asks_again_for_a_server_joined_since, |app| {
   let server = app.server().population(12_345, 678);
   assert_eq!(tooltip(app, server.id()), ["678  12,345"]);

   let joined = app.server().population(50, 5);

   assert_eq!(tooltip(app, joined.id()), ["5  50"]);
});

scenario!(asks_once_for_a_server_discord_does_not_list, |app| {
   assert!(tooltip(app, 70).is_empty());
   assert!(tooltip(app, 70).is_empty());

   assert_eq!(app.raw_requests().len(), 1);
});
