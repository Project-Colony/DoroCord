use plugin_harness::{
   Api,
   App,
   Message,
   Method,
   scenario,
};
use serde_json::json;

const CDN: &str = "https://cdn.discordapp.com/emojis/";
const WAVE: &str = "hi <:wave:111> <a:dance:222> <:wave:111> <#5>";

fn servers() -> Api {
   Api::Other {
      method: Method::Get,
      path:   "/users/@me/guilds".to_owned(),
   }
}

const fn adding() -> &'static str {
   "/guilds/12/emojis"
}

fn add() -> Api {
   Api::Other {
      method: Method::Post,
      path:   adding().to_owned(),
   }
}

/// In a member's server, one the account owns, and one where a role of its
/// may create expressions.
fn joined(app: &App) {
   app.reply_with(servers(), 200, &json!([
      { "id": "10", "name": "Members", "owner": false, "permissions": "2048" },
      { "id": "11", "name": "zebra", "owner": true, "permissions": "0" },
      { "id": "12", "name": "Artists", "owner": false, "permissions": (1_u64 << 43).to_string() },
   ]));
   app.page_at(CDN, "a picture");
   app.reply_with(add(), 201, &json!({}));
}

/// The bodies of the emojis the plugin asked Discord to create.
fn created(app: &App) -> Vec<serde_json::Value> {
   app.raw_requests()
      .into_iter()
      .filter(|request| request.method == "POST")
      .inspect(|request| assert_eq!(request.url, adding()))
      .map(|request| serde_json::from_slice(&request.body).expect("JSON"))
      .collect()
}

scenario!(shows_only_on_messages_with_custom_emojis, |app| {
   let row = app.action();

   assert!(row.shown_on(&Message::new(1).saying(WAVE)));
   assert!(row.shown_on(&Message::new(1).reacted("party", Some(333), 2)));
   assert!(row.shown_on(&Message::new(1).forwarding(Message::new(2).saying(WAVE))));
   assert!(!row.shown_on(&Message::new(1).saying("a < b, <@1> and \u{1F44B} at <t:1:R>")));
   assert!(!row.shown_on(&Message::new(1).reacted("\u{1F44D}", None, 2)));
});

scenario!(creates_nothing_before_the_second_press, |app| {
   joined(app);
   app.action()
      .press(&Message::new(1).saying(WAVE).reacted("party", Some(333), 1));
   assert_eq!(app.page().buttons(), ["Clone", "Clone", "Clone"]);
   app.page().press(0);
   assert_eq!(app.toasts(), ["Pick a server first"]);

   app.page().pick(0, "12");
   app.page().press(1);
   assert_eq!(app.page().buttons(), ["Clone", "Add to Artists", "Clone"]);
   // What the press named changed, so it has to be pressed again.
   app.page().pick(0, "11");
   assert_eq!(app.page().buttons(), ["Clone", "Clone", "Clone"]);
   app.page().pick(0, "12");
   app.page().press(1);
   assert!(created(app).is_empty());
   assert!(app.fetched().is_empty());

   app.page().press(1);
   assert_eq!(app.page().buttons(), ["Clone", "Added", "Clone"]);
   assert_eq!(created(app), [json!({
      "name": "dance",
      "image": "data:image/gif;base64,YSBwaWN0dXJl",
   })]);
   assert_eq!(app.fetched(), [format!("{CDN}222.gif?size=128")]);
   assert_eq!(
      app.toasts().last().map(String::as_str),
      Some("Added :dance: to Artists")
   );
});

scenario!(adds_nothing_when_enter_ends_a_name, |app| {
   joined(app);
   app.action().press(&Message::new(1).saying(WAVE));
   app.page().pick(0, "12");
   app.page().press(0);
   app.page().type_text(1, "party");
   assert_eq!(app.page().buttons(), ["Add to Artists", "Clone"]);

   assert!(!app.page().enter());
   assert!(created(app).is_empty());
});

scenario!(adds_one_emoji_to_several_servers, |app| {
   joined(app);
   app.action().press(&Message::new(1).saying(WAVE));
   app.page().pick(0, "12");
   app.page().press(0);
   app.page().press(0);
   assert_eq!(app.page().buttons(), ["Added", "Clone"]);

   app.page().pick(0, "11");
   assert_eq!(app.page().buttons(), ["Clone", "Clone"]);
});

scenario!(takes_another_name, |app| {
   joined(app);
   app.action().press(&Message::new(1).saying(WAVE));
   app.page().pick(0, "12");
   app.page().type_text(0, "no spaces");
   app.page().press(0);
   assert_eq!(app.toasts().len(), 1);
   app.page().type_text(0, ":hello_2:");
   app.page().press(0);
   app.page().press(0);

   assert_eq!(created(app)[0]["name"], "hello_2");
});

scenario!(
   offers_only_servers_where_the_account_may_add_emojis,
   |app| {
      app.reply_with(
         servers(),
         200,
         &json!([
            { "id": "10", "name": "Members", "owner": false, "permissions": "2048" },
         ]),
      );
      app.action().press(&Message::new(1).saying(WAVE));

      assert_eq!(
         app.toasts(),
         ["There is no server where you may add emojis"]
      );
   }
);

scenario!(passes_on_why_discord_refused, |app| {
   joined(app);
   app.reply_with(
      add(),
      400,
      &json!({ "message": "Maximum number of emojis reached (50)" }),
   );
   app.action().press(&Message::new(1).saying(WAVE));
   app.page().pick(0, "12");
   app.page().press(0);
   app.page().press(0);

   assert_eq!(app.toasts(), [
      "Discord refused it: Maximum number of emojis reached (50)"
   ]);
   assert_eq!(app.page().buttons(), ["Clone", "Clone"]);
});
