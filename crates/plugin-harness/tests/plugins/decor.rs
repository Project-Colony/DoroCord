use std::collections::BTreeMap;

use phoenix_runtime::Look;
use plugin_harness::{
   App,
   Channel,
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

/// The picture of Decor's on `user` in a message the gateway brings to
/// `channel`.
fn worn(app: &App, channel: Channel, user: User) -> Option<String> {
   let message = Message::new(900)
      .in_channel(channel.id())
      .by(user.id())
      .saying("hi");
   let shown = app
      .receive(Event::MessageCreate, &message)
      .expect("the message is kept");
   picture(app, &shown)
}

/// The picture of Decor's on the author of `shown`, which Discord draws by its
/// product number and is told nothing else about.
fn picture(app: &App, shown: &Received) -> Option<String> {
   let number = shown.decoration_number()?;
   let picture = app.named_decoration(number)?;
   assert_eq!(shown.decoration(), Some(&*number.to_string()));
   Some(picture)
}

/// How many requests named `user`.
fn asked(app: &App, user: User) -> usize {
   let id = format!("%22{}%22", user.id());
   app.fetched().iter().filter(|url| url.contains(&id)).count()
}

scenario!(loads_decors_pictures_from_decor_alone, |app| {
   let looks = app.looks();
   let [Look::DecorationSource { base }] = &looks[..] else {
      panic!("one source of decorations, not {looks:?}");
   };
   assert_eq!(base, "https://ugc.decor.fieryflames.dev/");
});

scenario!(dresses_an_author_once_decor_answered, |app| {
   let chat = app.dm().open();
   let (user, other) = (app.user(), app.user());
   wears(app, user, "0f3a");

   assert_eq!(worn(app, chat, user), None);
   worn(app, chat, other);
   app.wait_until("the answer", |app| worn(app, chat, user).is_some());

   assert_eq!(worn(app, chat, user).as_deref(), Some("0f3a"));
   assert_eq!(worn(app, chat, other), None);
   assert_eq!((asked(app, user), asked(app, other)), (1, 1));
});

scenario!(names_an_animated_decoration, |app| {
   let chat = app.dm().open();
   let user = app.user();
   wears(app, user, "a_0f3a");

   worn(app, chat, user);
   app.wait_until("the answer", |app| worn(app, chat, user).is_some());

   assert_eq!(worn(app, chat, user).as_deref(), Some("a_0f3a"));
});

scenario!(dresses_the_history_a_channel_loads, |app| {
   let chat = app.dm().open();
   let user = app.user();
   wears(app, user, "0f3a");
   worn(app, chat, user);
   app.wait_until("the answer", |app| worn(app, chat, user).is_some());

   let history: Vec<Received> = app.reads(Read::Messages { channel: 1 }, &[
      Message::new(900).by(user.id()).decorated(),
      Message::new(901).by(app.user().id()).decorated(),
   ]);

   assert_eq!(picture(app, &history[0]).as_deref(), Some("0f3a"));
   assert_eq!(
      history[1].decoration(),
      Some("a_sparkles"),
      "Discord's own decoration stays"
   );
});

scenario!(takes_only_plain_names, |app| {
   let chat = app.dm().open();
   let user = app.user();
   wears(app, user, "../x");

   worn(app, chat, user);
   app.wait_until("the answer", |app| asked(app, user) == 1);
   app.elapse(std::time::Duration::from_millis(100));

   assert_eq!(worn(app, chat, user), None);
});

scenario!(remembers_answers_across_a_restart, |app| {
   let chat = app.dm().open();
   let user = app.user();
   wears(app, user, "0f3a");
   worn(app, chat, user);
   app.wait_until("the answer", |app| worn(app, chat, user).is_some());

   let shown = app
      .receive(Event::MessageCreate, &Message::new(901).by(user.id()))
      .expect("the message is kept");

   app.restart();

   // Discord kept `shown` and may draw it before the next message.
   assert_eq!(picture(app, &shown).as_deref(), Some("0f3a"));
   assert_eq!(worn(app, chat, user).as_deref(), Some("0f3a"));
   assert_eq!(asked(app, user), 1);
});

scenario!(leaves_decor_alone_after_an_error, |app| {
   let chat = app.dm().open();
   let (user, later) = (app.user(), app.user());
   app.web(USERS, 503, &());
   worn(app, chat, user);
   app.wait_until("the request", |app| asked(app, user) == 1);
   app.elapse(std::time::Duration::from_millis(100));

   worn(app, chat, later);
   app.elapse(std::time::Duration::from_secs(2));

   assert_eq!(asked(app, later), 0);
});

scenario!(asks_about_no_one_in_a_closed_channel, |app| {
   let (chat, closed) = (app.dm().open(), app.dm());
   let (user, stranger) = (app.user(), app.user());

   worn(app, closed, stranger);
   worn(app, chat, user);
   app.wait_until("the request", |app| asked(app, user) == 1);

   assert_eq!(asked(app, stranger), 0);
});

scenario!(asks_about_who_wrote_in_a_channel_once_it_is_read, |app| {
   let chat = app.dm().open();
   let (user, stranger) = (app.user(), app.user());
   let cached = |id: u64, channel: Channel, user: User| {
      app.cache_message(&Message::new(id).in_channel(channel.id()).by(user.id()));
   };
   cached(900, chat, user);
   cached(901, app.dm(), stranger);

   app.gateway_json(
      Event::MessageAck,
      &format!(r#"{{"channel_id":"{}","message_id":"900"}}"#, chat.id()),
   );
   app.wait_until("the request", |app| asked(app, user) == 1);

   assert_eq!(asked(app, stranger), 0);
});
