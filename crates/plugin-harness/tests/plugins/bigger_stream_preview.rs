use plugin_harness::{
   Api,
   App,
   Change,
   Event,
   User,
   scenario,
};

const SERVER: u64 = 40;
const STAGE: u64 = 41;

fn streams(app: &App, user: User) {
   app.change(Change::Streaming {
      user:    user.id(),
      server:  Some(SERVER),
      channel: STAGE,
   });
}

fn preview(user: User) -> Api {
   Api::StreamPreview {
      user:    user.id(),
      server:  Some(SERVER),
      channel: STAGE,
   }
}

scenario!(shows_its_row_only_on_someone_streaming, |app| {
   let user = app.user();
   let row = app.user_action();
   assert_eq!(row.label(), "View Stream Preview");
   assert!(!row.shown_on(user));

   streams(app, user);
   assert!(row.shown_on(user));

   app.change(Change::Voice {
      user:    user.id(),
      channel: Some(STAGE),
   });
   assert!(!row.shown_on(user));
});

scenario!(opens_the_frame_discord_keeps_of_the_stream, |app| {
   let user = app.user();
   streams(app, user);
   app.reply(preview(user), 200);

   app.user_action().press(user);

   let page = app.page();
   assert_eq!(page.title(), "Stream Preview");
   assert_eq!(page.images(), [user.stream_frame()]);
});

scenario!(shows_the_whole_frame_in_its_page, |app| {
   let user = app.user();
   streams(app, user);
   app.reply(preview(user), 200);

   app.user_action().press(user);

   let page = app.page();
   let [(width, height)] = page.image_sizes()[..] else {
      panic!("one picture");
   };
   // Measured on Linux: a page's Close button fills its inside, 910 pixels.
   assert!(width <= 910, "a page cuts off a picture {width} pixels wide");
   assert_eq!(width * 9, height * 16, "a stream is 16:9");
});

scenario!(reads_a_call_without_a_server, |app| {
   let user = app.user();
   app.change(Change::Streaming {
      user:    user.id(),
      server:  None,
      channel: STAGE,
   });

   app.user_action().press(user);

   assert_eq!(app.requests(), [Api::StreamPreview {
      user:    user.id(),
      server:  None,
      channel: STAGE,
   }]);
});

scenario!(says_when_a_stream_has_no_preview_yet, |app| {
   let user = app.user();
   streams(app, user);
   app.reply(preview(user), 404);

   app.user_action().press(user);

   assert_eq!(app.toasts(), ["This stream has no preview yet"]);
});

scenario!(reads_starts_and_ends_told_in_a_batch, |app| {
   let user = app.user();
   let batch = |streams: bool| {
      let id = user.id();
      app.gateway_json(
         Event::VoiceStateUpdateBatch,
         &format!(
            r#"[{{"user_id":"{id}","guild_id":"{SERVER}","channel_id":"{STAGE}","self_stream":{streams}}}]"#
         ),
      );
   };

   batch(true);
   assert!(app.user_action().shown_on(user));

   batch(false);
   assert!(!app.user_action().shown_on(user));
});
