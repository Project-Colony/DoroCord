use std::collections::BTreeMap;

use phoenix_runtime::Look;
use plugin_harness::{
   App,
   Event,
   Message,
   Read,
   Received,
   User,
   scenario,
};

const USERS: &str = "https://decor.fieryflames.dev/api/users";

/// Has Decor answer that `user` wears `asset`.
fn wears(app: &App, user: User, asset: &str) {
   app.web(
      USERS,
      200,
      &BTreeMap::from([(user.id().to_string(), Some(asset))]),
   );
}

/// The asset on `user` in a message the gateway brings.
fn worn(app: &App, user: User) -> Option<String> {
   let message = Message::new(900).by(user.id()).saying("hi");
   app.receive(Event::MessageCreate, &message)
      .expect("the message is kept")
      .decoration()
      .map(str::to_owned)
}

/// How many requests named `user`.
fn asked(app: &App, user: User) -> usize {
   let id = format!("%22{}%22", user.id());
   app.fetched().iter().filter(|url| url.contains(&id)).count()
}

scenario!(loads_decors_pictures_from_decor_alone, |app| {
   let looks = app.looks();
   let [Look::DecorationSource { prefix, base }] = &looks[..] else {
      panic!("one source of decorations, not {looks:?}");
   };
   assert_eq!(prefix, "decor_");
   assert_eq!(base, "https://ugc.decor.fieryflames.dev/");
});

scenario!(dresses_an_author_once_decor_answered, |app| {
   let (user, other) = (app.user(), app.user());
   wears(app, user, "0f3a");

   assert_eq!(worn(app, user), None);
   worn(app, other);
   app.wait_until("the answer", |app| worn(app, user).is_some());

   assert_eq!(worn(app, user).as_deref(), Some("decor_0f3a"));
   assert_eq!(worn(app, other), None);
   assert_eq!((asked(app, user), asked(app, other)), (1, 1));
});

scenario!(marks_an_animated_decoration_as_discord_does, |app| {
   let user = app.user();
   wears(app, user, "a_0f3a");

   worn(app, user);
   app.wait_until("the answer", |app| worn(app, user).is_some());

   assert_eq!(worn(app, user).as_deref(), Some("a_decor_0f3a"));
});

scenario!(dresses_the_history_a_channel_loads, |app| {
   let user = app.user();
   wears(app, user, "0f3a");
   worn(app, user);
   app.wait_until("the answer", |app| worn(app, user).is_some());

   let history: Vec<Received> = app.reads(Read::Messages { channel: 1 }, &[
      Message::new(900).by(user.id()).decorated(),
      Message::new(901).by(app.user().id()).decorated(),
   ]);

   assert_eq!(history[0].decoration(), Some("decor_0f3a"));
   assert!(history[1].decorated(), "Discord's own decoration stays");
   assert_ne!(history[1].decoration(), Some("decor_0f3a"));
});

scenario!(takes_only_plain_names, |app| {
   let user = app.user();
   wears(app, user, "../x");

   worn(app, user);
   app.wait_until("the answer", |app| asked(app, user) == 1);
   app.elapse(std::time::Duration::from_millis(100));

   assert_eq!(worn(app, user), None);
});

scenario!(remembers_answers_across_a_restart, |app| {
   let user = app.user();
   wears(app, user, "0f3a");
   worn(app, user);
   app.wait_until("the answer", |app| worn(app, user).is_some());

   app.restart();

   assert_eq!(worn(app, user).as_deref(), Some("decor_0f3a"));
   assert_eq!(asked(app, user), 1);
});

scenario!(leaves_decor_alone_after_an_error, |app| {
   let (user, later) = (app.user(), app.user());
   app.web(USERS, 503, &());
   worn(app, user);
   app.wait_until("the request", |app| asked(app, user) == 1);
   app.elapse(std::time::Duration::from_millis(100));

   worn(app, later);
   app.elapse(std::time::Duration::from_secs(2));

   assert_eq!(asked(app, later), 0);
});
