use phoenix_runtime::{
   MountSlot,
   Tweak,
};
use plugin_harness::{
   Keys,
   scenario,
};

scenario!(collapses_the_channel_list_and_brings_it_back, |app| {
   let button = || app.button(MountSlot::HeaderActions);
   assert_eq!(button().label(), "Hide Channel List");

   button().press();
   assert_eq!(app.tweaks(), [Tweak::CollapseChannels]);
   assert_eq!(button().label(), "Show Channel List");

   button().press();
   assert_eq!(app.tweaks(), []);
});

scenario!(stays_collapsed_after_a_restart, |app| {
   app.button(MountSlot::HeaderActions).press();

   app.restart();

   assert_eq!(app.tweaks(), [Tweak::CollapseChannels]);
   assert_eq!(app.button(MountSlot::HeaderActions).label(), "Show Channel List");
});

scenario!(opens_again_after_a_restart_once_remember_is_off, |app| {
   app.button(MountSlot::HeaderActions).press();
   app.setting("remember").switch(false);

   app.restart();

   assert_eq!(app.tweaks(), []);
   assert_eq!(app.button(MountSlot::HeaderActions).label(), "Hide Channel List");
});

scenario!(offers_the_list_back_where_no_header_does, |app| {
   assert!(!app.has_button(MountSlot::ServerList));
   app.button(MountSlot::HeaderActions).press();

   // Friends, where Discord opens, has no channel header.
   app.restart();
   app.button(MountSlot::ServerList).press();

   assert_eq!(app.tweaks(), []);
   assert_eq!(app.button(MountSlot::HeaderActions).label(), "Hide Channel List");
   assert!(!app.has_button(MountSlot::ServerList));
});

scenario!(adds_no_button_for_who_wants_the_shortcut_alone, |app| {
   app.setting("button").switch(false);
   app.press(&Keys::new("B").ctrl().shift());

   assert_eq!(app.tweaks(), [Tweak::CollapseChannels]);
   assert!(!app.has_button(MountSlot::ServerList));

   app.setting("button").switch(true);
   assert!(app.has_button(MountSlot::ServerList));
});
