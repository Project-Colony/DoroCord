use phoenix_runtime::{
   FolderAct,
   Tweak,
};
use plugin_harness::{
   Change,
   scenario,
};
use serde_json::json;

scenario!(keeps_the_folder_switches_as_pictures_change, |app| {
   assert_eq!(app.tweaks(), [Tweak::FolderColumn]);
   app.setting("plainFolderIcons").switch(true);
   app.folders(&[42, 43]);
   app.change(Change::Settings);

   let link = app.setting("folder-42");
   let url = "https://example.org/icon.png";
   link.text(url);
   assert_eq!(app.folder_icon(42).as_deref(), Some(url));
   assert_eq!(app.folder_icon(43), None);
   assert_eq!(app.tweaks(), [Tweak::FolderColumn, Tweak::PlainFolderIcons]);

   link.text("");
   assert_eq!(app.folder_icon(42), None);
   assert_eq!(app.tweaks(), [Tweak::FolderColumn, Tweak::PlainFolderIcons]);

   link.text(url);
   app.folders(&[43]);
   app.change(Change::Settings);
   assert_eq!(app.folder_icon(42), None);
   app.folders(&[42]);
   app.change(Change::Presences);
   assert_eq!(app.folder_icon(42).as_deref(), Some(url));

   app.setting("plainFolderIcons").switch(false);
   app.setting("forceOpen").switch(true);
   assert_eq!(app.tweaks(), [
      Tweak::FolderColumn,
      Tweak::Folders(FolderAct::ForceOpen)
   ]);
   assert_eq!(app.folder_icon(42).as_deref(), Some(url));
});

scenario!(finds_a_folder_written_after_its_event, |app| {
   app.folders(&[42]);
   app.change(Change::Settings);
   app.setting("folder-42")
      .text("https://example.org/icon.png");
   app.folders(&[]);
   app.change(Change::Settings);
   assert_eq!(app.folder_icon(42), None);

   app.change(Change::Settings);
   app.folders(&[42]);
   app.wait_until("the picture shows", |app| app.folder_icon(42).is_some());
});

scenario!(
   reads_the_folders_of_a_build_that_keeps_them_as_json,
   |app| {
      let settings = json!({"guild_folders": {"folders": [
         {"guild_ids": ["7"]},
         {"guild_ids": ["8", "9"], "id": {"value": "42"}, "name": {"value": "Fruit"}},
      ]}});
      app.cache_row("user_settings_proto", "settings.v2", &settings);
      app.change(Change::Settings);
      let url = "https://example.org/icon.png";
      app.setting("folder-42").text(url);
      assert_eq!(app.folder_icon(42).as_deref(), Some(url));
   }
);

scenario!(switches_folder_behaviors_independently, |app| {
   assert_eq!(app.tweaks(), [Tweak::FolderColumn]);
   app.setting("sidebar").switch(false);
   assert!(app.tweaks().is_empty());

   for (name, action) in [
      ("closeAllFolders", FolderAct::CloseOutside),
      ("closeAllHomeButton", FolderAct::CloseOnHome),
      ("closeOthers", FolderAct::CloseOthers),
      ("closeServerFolder", FolderAct::CloseSelected),
      ("forceOpen", FolderAct::ForceOpen),
   ] {
      app.setting(name).switch(true);
      assert_eq!(app.tweaks(), [Tweak::Folders(action)]);
      app.setting(name).switch(false);
      assert!(app.tweaks().is_empty());
   }
});

scenario!(restores_the_sidebar_and_auto_open_together, |app| {
   app.setting("forceOpen").switch(true);
   app.restart();
   assert_eq!(app.tweaks(), [
      Tweak::FolderColumn,
      Tweak::Folders(FolderAct::ForceOpen)
   ]);
});
