use phoenix_runtime::{
   Chosen,
   MountSlot,
};
use plugin_harness::{
   Draft,
   scenario,
};

scenario!(leaves_messages_alone_while_off, |app| {
   let sent = app
      .post(Draft::new("secret").attachment("cat.png"))
      .expect("the message is sent");

   assert_eq!(sent.content(), "secret");
   assert_eq!(sent.attachments(), ["cat.png"]);
});

scenario!(spoilers_text_and_files_while_on, |app| {
   app.setting("enabled").switch(true);

   let sent = app
      .post(Draft::new("secret").attachment("cat.png"))
      .expect("the message is sent");

   assert_eq!(sent.content(), "||secret||");
   assert_eq!(sent.attachments(), ["SPOILER_cat.png"]);
});

scenario!(a_rehearsed_message_is_spoilered_and_not_sent, |app| {
   app.setting("enabled").switch(true);

   assert_eq!(app.rehearse("secret").as_deref(), Some("||secret||"));
   assert!(app.requests().is_empty());
});

scenario!(keeps_spoilers_the_user_wrote, |app| {
   app.setting("enabled").switch(true);

   let sent = app
      .post(Draft::new("the ||butler|| did it"))
      .expect("the message is sent");

   assert_eq!(sent.content(), "the ||butler|| did it");
});

scenario!(counts_characters_and_not_bytes, |app| {
   app.setting("enabled").switch(true);
   let longest = "\u{e9}".repeat(1996);

   let sent = app.post(Draft::new(&longest)).expect("the message is sent");

   assert_eq!(sent.content(), format!("||{longest}||"));
   assert!(app.toasts().is_empty());

   let longer = format!("{longest}\u{e9}");
   let sent = app.post(Draft::new(&longer)).expect("the message is sent");

   assert_eq!(sent.content(), longer);
});

scenario!(stays_off_after_a_restart_once_pressed_off, |app| {
   app.setting("enabled").switch(true);
   app.button(MountSlot::ComposerActions).press();

   app.restart();

   assert_eq!(
      app.button(MountSlot::ComposerActions).label(),
      "Spoiler mode (off)"
   );
   let sent = app.post(Draft::new("hello")).expect("the message is sent");
   assert_eq!(sent.content(), "hello");
});

scenario!(follows_a_setting_changed_while_the_plugin_is_off, |app| {
   app.setting("enabled").switch(true);
   app.setting("enabled").switch(false);

   app.turn(false);
   app.setting("enabled").switch(true);
   app.turn(true);

   let sent = app.post(Draft::new("hello")).expect("the message is sent");
   assert_eq!(sent.content(), "||hello||");
});

scenario!(
   stays_on_for_a_setting_an_older_version_kept_a_press_beside,
   storage = Some(r#"{"enabled":false}"#),
   settings = &[("enabled", Chosen::Switch(true))],
   |app| {
      let sent = app.post(Draft::new("hello")).expect("the message is sent");
      assert_eq!(sent.content(), "||hello||");

      app.button(MountSlot::ComposerActions).press();
      app.restart();

      let sent = app.post(Draft::new("hello")).expect("the message is sent");
      assert_eq!(sent.content(), "hello");
   }
);

scenario!(
   stays_on_for_a_button_an_older_version_left_on,
   storage = Some(r#"{"enabled":true}"#),
   |app| {
      app.restart();

      let sent = app.post(Draft::new("hello")).expect("the message is sent");
      assert_eq!(sent.content(), "||hello||");
   }
);
