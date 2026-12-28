use std::time::Duration;

use phoenix_runtime::{
   CommandOutcome,
   arguments::{
      Argument,
      Value as Given,
   },
};
use plugin_harness::{
   Api,
   App,
   Method,
   scenario,
};
use serde_json::{
   Value,
   json,
};

const PLAYER: &str = "https://api.spotify.com/v1/me/player";
/// Longer than a press waits before it asks Spotify again.
const SETTLED: Duration = Duration::from_millis(1500);

fn song(playing: bool) -> Value {
   json!({
      "is_playing": playing,
      "progress_ms": 61_000,
      "shuffle_state": false,
      "repeat_state": "context",
      "device": { "volume_percent": 40, "supports_volume": true },
      "item": {
         "name": "A Song",
         "duration_ms": 200_000,
         "external_urls": { "spotify": "https://open.spotify.com/track/1" },
         "artists": [
            { "name": "One", "external_urls": { "spotify": "https://open.spotify.com/artist/1" } },
            { "name": "Two", "external_urls": { "spotify": "https://open.spotify.com/artist/2" } },
         ],
         "album": {
            "name": "An Album",
            "external_urls": { "spotify": "https://open.spotify.com/album/1" },
            "images": [
               { "url": "https://i.scdn.co/image/large" },
               { "url": "https://i.scdn.co/image/small" },
            ],
         },
      },
   })
}

fn connections() -> Api {
   Api::Other {
      method: Method::Get,
      path:   "/users/@me/connections".to_owned(),
   }
}

/// Links a Spotify account that plays `playing`, and starts the plugin anew.
fn link(app: &App, playing: &Value) {
   app.reply_with(
      connections(),
      200,
      &json!([
         { "type": "github", "id": "octocat" },
         { "type": "spotify", "id": "me", "access_token": "first" },
      ]),
   );
   app.web(PLAYER, 200, playing);
   app.restart();
}

/// Every request to Spotify since the start, as its method and what follows
/// the player's address, reads left out.
fn orders(app: &App) -> Vec<String> {
   app.raw_requests()
      .into_iter()
      .filter_map(|request| {
         let path = request.url.strip_prefix(PLAYER)?.to_owned();
         (request.method != "GET").then(|| format!("{} {path}", request.method))
      })
      .collect()
}

/// The contents of the messages the plugin asked Discord to post.
fn posted(app: &App) -> Vec<String> {
   app.raw_requests()
      .into_iter()
      .filter(|request| request.url.ends_with("/messages"))
      .map(|request| {
         let body = serde_json::from_slice::<Value>(&request.body).expect("JSON");
         body["content"].as_str().expect("content").to_owned()
      })
      .collect()
}

/// Why `/track` sent nothing.
fn refused(app: &App) -> String {
   let _ = app.server().channel().open();
   assert_eq!(app.command("track", ""), CommandOutcome::Nothing);
   assert_eq!(posted(app), [""; 0]);
   app.toasts().pop().expect("a reason")
}

scenario!(shows_what_plays_above_the_account, |app| {
   assert_eq!(app.panel(), None);
   link(app, &song(true));

   let panel = app.panel().expect("a player");
   assert_eq!(panel.title, "A Song");
   assert_eq!(panel.subtitle, "One, Two\nAn Album");
   assert_eq!(
      app.panel_times(),
      Some(("1:01".to_owned(), "3:20".to_owned()))
   );
   let labels = app.panel_buttons();
   assert_eq!(
      labels
         .iter()
         .map(|(label, lit)| (label.as_str(), *lit))
         .collect::<Vec<_>>(),
      [
         ("Shuffle", false),
         ("Previous", false),
         ("Pause", false),
         ("Next", false),
         ("Repeat", true),
         ("More", false),
      ]
   );
});

scenario!(shows_what_plays_as_soon_as_the_account_is_known, |app| {
   // The plugin started, and asked once, before Discord had a session.
   app.reply_with(
      connections(),
      200,
      &json!([{ "type": "spotify", "id": "me", "access_token": "first" }]),
   );
   app.web(PLAYER, 200, &song(true));
   app.wait_until("the player shows", |app| app.panel().is_some());
});

scenario!(names_neither_itself_nor_dorocord_to_spotify, |app| {
   link(app, &song(true));
   app.press_panel("Next");

   let sent = app
      .raw_requests()
      .into_iter()
      .filter(|request| request.url.starts_with("https://"))
      .collect::<Vec<_>>();
   assert!(sent.len() >= 2);
   for request in sent {
      assert!(request.url.starts_with(PLAYER), "{}", request.url);
      let header = |name: &str| {
         request
            .headers
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, value)| value.as_str())
      };
      assert_eq!(header("Authorization"), Some("Bearer first"));
      assert_eq!(header("User-Agent"), Some("Mozilla/5.0"));
   }
});

scenario!(controls_the_player, |app| {
   link(app, &song(true));
   for label in ["Shuffle", "Pause", "Next", "Repeat", "Previous"] {
      app.press_panel(label);
   }

   assert_eq!(orders(app), [
      "PUT /shuffle?state=true",
      "PUT /pause",
      "POST /next",
      "PUT /repeat?state=track",
      // More than 3 seconds in, it starts the song over.
      "PUT /seek?position_ms=0",
   ]);
   assert!(app.toasts().is_empty());
});

scenario!(shows_a_press_before_spotify_reports_it, |app| {
   link(app, &song(true));
   app.press_panel("Shuffle");
   app.press_panel("Pause");
   assert_eq!(app.panel_buttons()[0], ("Shuffle".to_owned(), true));
   assert_eq!(app.panel_buttons()[2].0, "Play");

   // Spotify still says otherwise, and has the last word.
   app.elapse(SETTLED);
   assert_eq!(app.panel_buttons()[0], ("Shuffle".to_owned(), false));
   assert_eq!(app.panel_buttons()[2].0, "Pause");
});

scenario!(says_why_a_press_did_nothing, |app| {
   link(app, &song(true));
   app.web(
      &format!("{PLAYER}/next"),
      403,
      &json!({
         "error": { "status": 403, "reason": "PREMIUM_REQUIRED" },
      }),
   );
   app.web(&format!("{PLAYER}/pause"), 404, &json!({}));
   app.press_panel("Next");
   app.press_panel("Pause");

   assert_eq!(app.toasts(), [
      "Spotify lets only Premium accounts control playback",
      "Spotify is not open on any device. Start a song there first",
   ]);
   assert_eq!(app.panel_buttons()[2].0, "Pause");
});

scenario!(renews_a_token_spotify_refuses_once, |app| {
   app.reply_with(
      connections(),
      200,
      &json!([
         { "type": "spotify", "id": "me", "access_token": "old" },
      ]),
   );
   app.reply_with(
      Api::Other {
         method: Method::Get,
         path:   "/users/@me/connections/spotify/me/access-token".to_owned(),
      },
      200,
      &json!({ "access_token": "new" }),
   );
   app.web(PLAYER, 401, &json!({}));
   app.restart();

   let tokens = app
      .raw_requests()
      .into_iter()
      .filter(|request| request.url.starts_with(PLAYER))
      .map(|request| request.headers[0].1.clone())
      .collect::<Vec<_>>();
   assert_eq!(tokens, ["Bearer old", "Bearer new"]);
   assert_eq!(app.panel(), None);
});

scenario!(asks_nothing_of_spotify_without_a_linked_account, |app| {
   app.reply_with(
      connections(),
      200,
      &json!([{ "type": "github", "id": "octocat" }]),
   );
   app.restart();

   assert!(app.fetched().is_empty());
   assert_eq!(app.panel(), None);
   assert_eq!(
      refused(app),
      "Link your Spotify account under Connections in Discord's settings first"
   );
});

scenario!(sends_the_links_of_what_plays, |app| {
   let links = [
      "https://open.spotify.com/track/2",
      "https://open.spotify.com/album/1",
      "listen to https://open.spotify.com/artist/1",
   ];
   link(app, &song(true));
   let channel = app.server().channel().open().id();
   for content in links {
      let content = content.to_owned();
      app.reply(Api::SendMessage { channel, content }, 200);
   }
   // Another song, started elsewhere since the panel last asked.
   let mut next = song(true);
   next["item"]["external_urls"]["spotify"] = json!(links[0]);
   app.web(PLAYER, 200, &next);

   assert_eq!(app.command("track", ""), CommandOutcome::Nothing);
   assert_eq!(app.command("album", ""), CommandOutcome::Nothing);
   assert_eq!(
      app.command_with("artist", vec![Argument {
         name:  "message".to_owned(),
         value: Given::Text("listen to".to_owned()),
      }]),
      CommandOutcome::Nothing
   );
   assert_eq!(posted(app), links);
   assert_eq!(app.toasts(), [""; 0]);
});

scenario!(says_why_a_link_was_not_sent, |app| {
   link(app, &song(true));
   let channel = app.server().channel().open().id();
   app.reply_with(
      Api::SendMessage {
         channel,
         content: "https://open.spotify.com/track/1".to_owned(),
      },
      403,
      &json!({ "message": "Missing Permissions" }),
   );
   assert_eq!(app.command("track", ""), CommandOutcome::Nothing);
   app.web(PLAYER, 429, &json!({}));
   assert_eq!(app.command("track", ""), CommandOutcome::Nothing);

   assert_eq!(posted(app).len(), 1);
   assert_eq!(app.toasts(), [
      "Discord refused it: Missing Permissions",
      "Spotify is getting too many requests. Try again in a moment",
   ]);
});

scenario!(says_when_there_is_nothing_to_share, |app| {
   let mut file = song(true);
   file["item"]["external_urls"] = json!({});
   link(app, &file);
   assert_eq!(
      refused(app),
      "That is a file of yours, which has no page on Spotify"
   );

   // Spotify's answer with no device open has no body.
   app.page_at(PLAYER, "");
   app.restart();
   assert_eq!(app.panel(), None);
   assert_eq!(refused(app), "Nothing is playing on Spotify");
});

scenario!(opens_the_sliders_and_links, |app| {
   link(app, &song(false));
   app.press_panel("More");
   let page = app.page();
   assert_eq!(page.title(), "A Song");
   assert_eq!(page.images(), ["https://i.scdn.co/image/large"]);
   assert_eq!(page.buttons(), [
      "Open on Spotify",
      "Copy Song Link",
      "Copy Album Link",
      "Copy Artist Links",
      "View Cover",
   ]);

   page.press(3);
   assert_eq!(app.copied(), [
      "https://open.spotify.com/artist/1\nhttps://open.spotify.com/artist/2"
   ]);

   // Only where a drag stops goes to Spotify.
   for at in [10.0, 90.0, 120.0] {
      page.slide(0, at);
   }
   app.elapse(SETTLED);
   page.slide(1, 55.0);
   app.elapse(SETTLED);
   assert_eq!(orders(app), [
      "PUT /seek?position_ms=120000",
      "PUT /volume?volume_percent=55",
   ]);
});

scenario!(keeps_the_dialogs_links_after_spotify_closes, |app| {
   link(app, &song(true));
   app.press_panel("More");
   let page = app.page();
   app.page_at(PLAYER, "");
   assert_eq!(refused(app), "Nothing is playing on Spotify");

   for button in [0, 1, 2] {
      page.press(button);
   }
   assert_eq!(app.copied(), [
      "https://open.spotify.com/track/1",
      "https://open.spotify.com/album/1",
   ]);
   assert_eq!(app.opened(), ["https://open.spotify.com/track/1"]);
});

scenario!(moves_the_position_slider_with_the_song, |app| {
   let position = |app: &App| app.page().sliders()[0];
   link(app, &song(true));
   app.press_panel("More");
   let opened = position(app);
   app.wait_until("the slider follows", |app| position(app) >= opened + 2.0);

   // Not while it is dragged, which takes longer than a second here.
   let held = position(app);
   for at in 100_u8..130 {
      app.page().slide(0, at.into());
      app.elapse(Duration::from_millis(50));
   }
   assert_eq!((position(app), orders(app)), (held, Vec::new()));
   app.wait_until("Spotify is told", |app| !orders(app).is_empty());
   assert_eq!(orders(app), ["PUT /seek?position_ms=129000"]);
   app.wait_until("the slider follows from there", |app| {
      position(app) >= 129.0
   });

   // Another song is not this dialog's.
   let mut next = song(true);
   next["item"]["name"] = json!("Another Song");
   app.web(PLAYER, 200, &next);
   app.press_panel("Next");
   app.elapse(SETTLED);
   let left = position(app);
   app.elapse(SETTLED);
   assert_eq!((position(app), app.page().title()), (left, "A Song"));
});

scenario!(leaves_the_position_slider_to_a_drag_that_goes_on, |app| {
   link(app, &song(true));
   app.press_panel("More");
   // The hand rests, which sends the first place, and moves on before
   // Spotify has answered.
   app.page().slide(0, 100.0);
   app.page().slide_on_fetch(0, 150.0);
   app.wait_until("Spotify is told", |app| !orders(app).is_empty());
   app.elapse(Duration::from_millis(100));
   let shown = app.page().sliders()[0];
   assert!(shown < 100.0, "{shown}");
   app.wait_until("Spotify is told again", |app| orders(app).len() == 2);
   assert_eq!(orders(app), [
      "PUT /seek?position_ms=100000",
      "PUT /seek?position_ms=150000"
   ]);
});
