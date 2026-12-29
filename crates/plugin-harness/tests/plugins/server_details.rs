use phoenix_runtime::Decoration;
use plugin_harness::scenario;
use serde_json::json;

scenario!(draws_in_the_theme_colors_on_hover, |app| {
   let server = app.server();
   app.setting("showOnHover").switch(true);

   let rows = app.decorations(Decoration::ServerTooltip, server.id());

   assert!(!rows.is_empty());
   assert!(
      rows
         .iter()
         .flat_map(|row| &row.pieces)
         .all(|piece| piece.color.is_none())
   );
});

scenario!(counts_channels_without_their_categories, |app| {
   let server = app.server();
   let (_channel, category) = (server.channel(), server.channel());
   app.cache_row(
      "channels",
      &format!("{:020}:{:020}", server.id(), category.id()),
      &json!({ "id": category.id().to_string(), "type": 4 }),
   );
   app.setting("showOnHover").switch(true);

   let rows = app.decorations(Decoration::ServerTooltip, server.id());

   assert!(rows.iter().any(|row| row.text() == "Channels: 1"));
});
