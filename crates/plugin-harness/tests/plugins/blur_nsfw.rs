use phoenix_runtime::{
   discord,
   gateway,
};
use plugin_harness::{
   App,
   Change,
   Event,
   Message,
   scenario,
};
use serde_json::{
   Value,
   json,
};

fn post(channel: u64) -> Message {
   Message::new(900)
      .in_channel(channel)
      .file("photo.png")
      .file("clip.mp4")
      .file("notes.txt")
}

scenario!(spoilers_media_in_an_age_restricted_channel, |app| {
   app.change(Change::AgeRestricted { channel: 500 });

   let shown = app
      .receive(Event::MessageCreate, &post(500))
      .expect("Discord takes the message");

   assert_eq!(shown.spoilered(), ["photo.png", "clip.mp4"]);
});

scenario!(leaves_other_channels_alone, |app| {
   app.change(Change::AgeRestricted { channel: 500 });

   let shown = app
      .receive(Event::MessageCreate, &post(501))
      .expect("Discord takes the message");

   assert_eq!(shown.spoilered(), [""; 0]);
});

scenario!(leaves_the_kinds_that_are_switched_off, |app| {
   app.change(Change::AgeRestricted { channel: 500 });
   app.setting("blurVideos").switch(false);

   let shown = app
      .receive(Event::MessageCreate, &post(500))
      .expect("Discord takes the message");

   assert_eq!(shown.spoilered(), ["photo.png"]);
});

scenario!(spoilers_gifs_unless_switched_off, |app| {
   app.change(Change::AgeRestricted { channel: 500 });
   let message = post(500).file("party.gif");

   let blurred = app
      .receive(Event::MessageCreate, &message)
      .expect("Discord takes the message");
   assert_eq!(blurred.spoilered(), ["photo.png", "clip.mp4", "party.gif"]);

   app.setting("blurGifs").switch(false);
   let shown = app
      .receive(Event::MessageCreate, &message)
      .expect("Discord takes the message");
   assert_eq!(shown.spoilered(), ["photo.png", "clip.mp4"]);
});

scenario!(leaves_images_with_blur_images_off, |app| {
   app.change(Change::AgeRestricted { channel: 500 });
   app.setting("blurImages").switch(false);

   let shown = app
      .receive(Event::MessageCreate, &post(500))
      .expect("Discord takes the message");

   assert_eq!(shown.spoilered(), ["clip.mp4"]);
});

scenario!(leaves_the_accounts_own_media_when_set_to, |app| {
   app.change(Change::AgeRestricted { channel: 500 });
   app.setting("ignoreOwnMessages").switch(true);

   let own = app
      .receive(Event::MessageCreate, &post(500).by(app.me()))
      .expect("Discord takes the message");
   let theirs = app
      .receive(Event::MessageCreate, &post(500))
      .expect("Discord takes the message");

   assert_eq!(own.spoilered(), [""; 0]);
   assert_eq!(theirs.spoilered(), ["photo.png", "clip.mp4"]);
});

scenario!(hides_a_video_link_behind_a_spoiler, |app| {
   const LINK: &str = "https://example.com/clip.mp4";
   app.change(Change::AgeRestricted { channel: 500 });
   let message = Message::new(900)
      .in_channel(500)
      .saying(&format!("look {LINK}"))
      .video(LINK, "clip");

   let shown = app
      .receive(Event::MessageCreate, &message)
      .expect("Discord takes the message");

   assert_eq!(shown.content(), format!("look || {LINK} ||"));
});

scenario!(spoilers_media_in_an_edited_message, |app| {
   app.change(Change::AgeRestricted { channel: 500 });

   let shown = app
      .receive(Event::MessageUpdate, &post(500))
      .expect("Discord takes the message");

   assert_eq!(shown.spoilered(), ["photo.png", "clip.mp4"]);
});

/// The files hidden in a message that arrives in `channel`.
fn hidden_in(app: &App, channel: u64) -> usize {
   app.receive(Event::MessageCreate, &post(channel))
      .expect("Discord takes the message")
      .spoilered()
      .len()
}

scenario!(spoilers_media_in_a_restricted_channels_threads, |app| {
   app.change(Change::AgeRestricted { channel: 500 });
   // A thread names its channel and is not marked itself.
   let thread =
      |id: u64, parent: u64| json!({"id": id.to_string(), "parent_id": parent.to_string()});
   let told = |event: &str, data: &Value| {
      let id = gateway::event(event).expect("the Discord build has the event");
      let _ = gateway::intercept(id, &data.to_string());
      app.elapse(std::time::Duration::ZERO);
   };

   told(
      "READY",
      &json!({"guilds": [{"id": "10", "threads": [thread(601, 500)]}]}),
   );
   told(
      "INITIAL_GUILD",
      &json!({"id": "10", "threads": [thread(602, 500)]}),
   );
   told(
      "GUILD_CREATE",
      &json!({"id": "10", "threads": [thread(603, 500)]}),
   );
   told("THREAD_CREATE", &thread(604, 500));
   told(
      "THREAD_LIST_SYNC",
      &json!({"guild_id": "10", "threads": [thread(605, 500), thread(700, 501)]}),
   );
   let answered = |method: &str, path: &str, answer: &Value| {
      let url = format!("https://discord.com/api/v9{path}");
      if let Some(watched) = discord::watch_response(method, &url) {
         let _ = discord::run_response_hooks(watched, 200, answer.to_string().into_bytes());
      }
   };
   answered(
      "GET",
      "/channels/500/threads/search?archived=true",
      &json!({"threads": [thread(606, 500)]}),
   );
   answered(
      "GET",
      "/guilds/10/messages/search?content=hi",
      &json!({"messages": [], "threads": [thread(607, 500)]}),
   );
   answered(
      "POST",
      "/guilds/10/messages/search/tabs",
      &json!({"tabs": {"media": {"messages": [], "threads": [thread(608, 500)]}}}),
   );
   answered(
      "GET",
      "/channels/500/messages?limit=50",
      &json!([{"id": "609", "channel_id": "500", "thread": thread(609, 500)}]),
   );

   assert_eq!(
      [601, 602, 603, 604, 605, 606, 607, 608, 609].map(|id| hidden_in(app, id)),
      [2; 9]
   );
   assert_eq!(hidden_in(app, 700), 0);
});
