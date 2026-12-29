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

   assert_eq!(sent.content(), "||the|| ||butler|| ||did it||");
   let sent = app.post(Draft::new("||all||  ||of it||"));
   assert_eq!(
      sent.expect("the message is sent").content(),
      "||all||  ||of it||"
   );
});

scenario!(hides_bars_that_are_no_spoiler, |app| {
   app.setting("enabled").switch(true);

   for (typed, hidden) in [
      ("a || b", r"||a \|\| b||"),
      ("a ||| b", r"||a \|\|\| b||"),
      ("what||", r"||what\|\| ||"),
      ("one | two", "||one | two||"),
      ("`a || b || c`", r"||`a \|\| b \|\| c`||"),
      ("||`a || b`||", r"||\|\|`a \|\| b`\|\| ||"),
   ] {
      let sent = app.post(Draft::new(typed)).expect("the message is sent");
      assert_eq!(sent.content(), hidden);
   }
});

scenario!(hides_a_link, |app| {
   app.setting("enabled").switch(true);

   for (typed, hidden) in [
      ("https://a.example", "||https://a.example ||"),
      (
         "see https://a.example/b?c=d.",
         "||see https://a.example/b?c=d. ||",
      ),
      (
         "[here](https://a.example)",
         "||[here](https://a.example) ||",
      ),
      (
         "or ||https://a.example|| b",
         "||or|| ||https://a.example|| ||b||",
      ),
      ("read http:", "||read http: ||"),
      (
         r#"{"at":"https://a.example","b":1}"#,
         r#"||{"at":"https://a.example","b":1} ||"#,
      ),
   ] {
      let sent = app
         .post(Draft::new(typed).attachment("cat.png"))
         .expect("the message is sent");
      assert_eq!(sent.content(), hidden);
      assert_eq!(sent.attachments(), ["SPOILER_cat.png"]);
   }
   assert!(app.toasts().is_empty());
});

scenario!(holds_back_a_link_it_cannot_hide, |app| {
   app.setting("enabled").switch(true);

   // Bars inside a link's own text, or where the runtime looks for its host.
   for typed in [
      "https://a.example/b||c",
      "https://a.example||b||c",
      "https:\t||@",
   ] {
      // Not on to other plugins' hooks either, which could change it.
      assert!(app.send(typed).is_none(), "{typed}");
      assert!(app.post(Draft::new(typed)).is_none(), "{typed}");
   }
   assert!(app.toasts()[0].starts_with("Not sent: a link in it can't be hidden as a spoiler"));

   assert!(app.post(Draft::new("hello")).is_some());
});

scenario!(counts_characters_and_not_bytes, |app| {
   app.setting("enabled").switch(true);
   let longest = "\u{e9}".repeat(1996);

   let sent = app.post(Draft::new(&longest)).expect("the message is sent");

   assert_eq!(sent.content(), format!("||{longest}||"));
   assert!(app.toasts().is_empty());

   let longer = format!("{longest}\u{e9}");
   assert!(app.post(Draft::new(&longer)).is_none());
});

scenario!(holds_back_a_message_too_long_to_hide, |app| {
   app.setting("enabled").switch(true);
   let long = "a".repeat(1999);

   assert!(app.post(Draft::new(&long).attachment("cat.png")).is_none());

   // Phones empty the message box of a send that is dropped.
   if app.host().desktop() {
      assert_eq!(app.toasts(), ["Not sent: too long to hide as a spoiler"]);
      assert!(app.copied().is_empty());
   } else {
      assert_eq!(app.toasts(), [
         "Not sent: too long to hide as a spoiler. The text is copied"
      ]);
      assert_eq!(app.copied(), [long]);
   }

   app.setting("enabled").switch(false);
   assert!(app.post(Draft::new("hello")).is_some());
});

scenario!(hides_what_only_nitro_can_send, |app| {
   app.setting("enabled").switch(true);
   let long = "a".repeat(3996);

   let sent = app.post(Draft::new(&long)).expect("the message is sent");
   assert_eq!(sent.content(), format!("||{long}||"));

   assert!(app.post(Draft::new(&format!("{long}a"))).is_none());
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
