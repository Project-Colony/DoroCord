use phoenix_runtime::{
   Decoration,
   Gesture,
};
use plugin_harness::{
   App,
   Channel,
   Event,
   Keys,
   Message,
   scenario,
};

fn up() -> Keys {
   Keys::new("up").ctrl()
}

fn down() -> Keys {
   Keys::new("down").ctrl()
}

/// Has Discord draw `message` in `channel`.
fn draw(app: &App, channel: Channel, id: u64, message: Message) {
   app.draw_message(&message.in_channel(channel.id()));
   assert!(app.decorations(Decoration::MessageContent, id).is_empty());
}

/// Three messages of someone else around two of the account's in the open
/// channel, and a newer one elsewhere.
fn chat(app: &App) -> Channel {
   let server = app.server();
   let (open, other) = (server.channel().open(), server.channel());
   for id in [900, 902, 904] {
      draw(app, open, id, Message::new(id));
   }
   for id in [901, 903] {
      draw(app, open, id, Message::new(id).by(app.me()));
   }
   draw(app, other, 990, Message::new(990));
   open
}

/// The messages the last `presses` went to.
fn went(app: &App, gesture: Gesture) -> Vec<u64> {
   app.gestures()
      .into_iter()
      .inspect(|(_, started)| assert_eq!(*started, gesture))
      .map(|(message, _)| message)
      .collect()
}

scenario!(replies_up_and_down_the_open_channel, |app| {
   chat(app);
   for keys in [up(), up(), up(), down()] {
      app.press(&keys);
   }

   assert_eq!(went(app, Gesture::Reply), [904, 903, 902, 903]);
});

scenario!(edits_only_the_accounts_own_messages, |app| {
   chat(app);
   let (older, newer) = (Keys::new("pageup").ctrl(), Keys::new("pagedown").ctrl());
   for keys in [&older, &older, &newer] {
      app.press(keys);
   }

   assert_eq!(went(app, Gesture::Edit), [903, 901, 903]);
});

scenario!(starts_over_past_the_newest_message, |app| {
   chat(app);
   for keys in [down(), up(), down(), up()] {
      app.press(&keys);
   }

   assert_eq!(went(app, Gesture::Reply), [904, 904]);
   assert!(app.toasts().is_empty());
});

scenario!(starts_over_once_the_reply_is_sent, |app| {
   let open = chat(app);
   app.press(&up());
   app.press(&up());
   draw(app, open, 991, Message::new(991).by(app.me()));
   app.press(&up());

   assert_eq!(went(app, Gesture::Reply), [904, 903, 991]);
});

scenario!(says_when_there_is_nothing_older, |app| {
   let open = app.server().channel().open();
   draw(app, open, 900, Message::new(900));
   app.press(&up());
   app.press(&up());
   app.press(&up());

   assert_eq!(went(app, Gesture::Reply), [900]);
   assert_eq!(app.toasts().len(), 2);
});

scenario!(passes_over_deleted_messages, |app| {
   chat(app);
   app.gateway(Event::MessageDelete, &Message::new(904));
   app.press(&up());

   assert_eq!(went(app, Gesture::Reply), [903]);
});

scenario!(forgets_the_copy_drawn_while_a_message_is_sent, |app| {
   let open = chat(app);
   // Discord's clock is behind the computer's, so the copy sorts as newer.
   let copy = Message::new(995).by(app.me()).nonce(995);
   draw(app, open, 995, copy);
   let sent = || Message::new(991).by(app.me()).nonce(995);
   app.gateway(Event::MessageCreate, &sent().in_channel(open.id()));
   draw(app, open, 991, sent());
   app.press(&up());
   app.press(&up());

   assert_eq!(went(app, Gesture::Reply), [991, 904]);
});

scenario!(starts_over_once_an_edit_is_saved, |app| {
   let open = chat(app);
   let older = Keys::new("pageup").ctrl();
   let update = |message: Message| {
      app.gateway(Event::MessageUpdate, &message.in_channel(open.id()));
   };
   app.press(&older);
   // A link's preview came in, which is no edit.
   update(Message::new(903).by(app.me()));
   app.press(&older);
   update(
      Message::new(901)
         .by(app.me())
         .edited("2026-01-01T00:01:00.000000+00:00"),
   );
   app.press(&older);

   assert_eq!(went(app, Gesture::Edit), [903, 901, 903]);
});

scenario!(says_when_it_can_read_no_message, |app| {
   let _ = app.server().channel().open();
   // Drawn, but the runtime has nothing to show for it.
   assert!(app.decorations(Decoration::MessageContent, 900).is_empty());
   app.press(&up());
   app.press(&down());

   assert_eq!(went(app, Gesture::Reply), [0; 0]);
   assert_eq!(
      app.toasts(),
      ["Quick Reply can't read messages in this version of Discord"; 2]
   );
});
