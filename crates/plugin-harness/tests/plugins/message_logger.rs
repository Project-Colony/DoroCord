use phoenix_runtime::{
   Chosen,
   Decoration,
   discord,
   gateway,
};
use plugin_harness::{
   App,
   Event,
   Message,
   scenario,
};

/// What the logger draws under message `id`, wherever this client takes it.
fn under(app: &App, id: u64) -> Vec<String> {
   [
      Decoration::MessageContentMarkup,
      Decoration::MessageContent,
      Decoration::MessageEdits,
   ]
   .into_iter()
   .flat_map(|spot| app.decorations(spot, id))
   .map(|rendered| rendered.text())
   .collect()
}

scenario!(saves_new_edits_and_keeps_unchanged_history, |app| {
   app.setting("keepAcrossRestarts").switch(true);
   for id in [900, 901] {
      let _ = app.receive(Event::MessageCreate, &Message::new(id).saying("first"));
      let _ = app.receive(Event::MessageUpdate, &Message::new(id).saying("second"));
   }
   let _ = app.receive(Event::MessageUpdate, &Message::new(900).saying("third"));
   app.restart();
   let changed = under(app, 900).join("");
   assert!(changed.contains("first") && changed.contains("second"));
   assert!(under(app, 901).iter().any(|text| text.contains("first")));
});

scenario!(keeps_a_message_a_placeholder_reuses_the_id_of, |app| {
   assert!(app.receive(Event::MessageCreate, &Message::new(900).saying("secret")).is_some());

   let placeholder = Message::new(901).saying("** **").nonce(900).silent();
   assert!(app.receive(Event::MessageCreate, &placeholder).is_none());
   assert!(app.receive(Event::MessageDelete, &Message::new(901)).is_none());
   let _ = app.receive(Event::MessageDelete, &Message::new(900));

   assert!(under(app, 900).iter().any(|text| text.starts_with("Silently deleted")));
   assert!(app.toasts().iter().any(|toast| toast.contains("silent delete")));
});

scenario!(drops_a_placeholder_for_a_message_it_never_saw, |app| {
   // A 2018 snowflake, long before the send.
   let placeholder = Message::new(901).saying("*_~`").nonce(100_000_000_000 << 22).silent();
   assert!(app.receive(Event::MessageCreate, &placeholder).is_none());
});

scenario!(keeps_ordinary_and_switched_off_sends, |app| {
   assert!(app.receive(Event::MessageCreate, &Message::new(900).saying("secret")).is_some());
   // Text after a stale nonce is a real message, not a placeholder.
   let old = Message::new(902).saying("hi").nonce(100_000_000_000 << 22).silent();
   assert!(app.receive(Event::MessageCreate, &old).is_some());

   app.setting("blockSilent").switch(false);
   let placeholder = Message::new(901).saying("** **").nonce(900).silent();
   assert!(app.receive(Event::MessageCreate, &placeholder).is_some());
   let _ = app.receive(Event::MessageDelete, &Message::new(900));
   assert!(under(app, 900).iter().all(|text| !text.starts_with("Silently")));
});

// The external plugin pin can still be the JSON-only version during rollout.
fn uses_database() -> bool {
   let logger = phoenix_runtime::plugins()
      .into_iter()
      .find(|plugin| plugin.name == "message-logger")
      .unwrap();
   if logger
      .header
      .version
      .as_deref()
      .is_some_and(|version| version.starts_with("0.4.") || version.starts_with("0.5."))
   {
      return false;
   }
   assert!(logger.permissions.contains(&phoenix_runtime::permissions::Permission::Database));
   true
}

fn legacy() -> String {
   let row = |id: u64, text: &str| {
      serde_json::json!({
         "id": id, "channel": 1, "author": 2, "content": "after", "attachments": [],
         "changes": [{"text": text, "removed": false, "at": 1}],
      })
   };
   serde_json::json!({"history:1": [row(900, "initial")], "history:3": [row(900, "other")]})
      .to_string()
}

scenario!(
   migrates_edit_history_and_expires_old_rows,
   storage = Some(&legacy()),
   settings = &[
      ("keepAcrossRestarts", Chosen::Switch(true)),
      ("daysToKeep", Chosen::Number(0.0))
   ],
   |app| {
      if !uses_database() {
         return;
      }
      assert!(under(app, 900).join("").contains("initial"));
      app.restart();
      assert!(under(app, 900).join("").contains("initial"));
      app.accounts(3, false);
      let other = under(app, 900).join("");
      assert!(other.contains("other") && !other.contains("initial"));
      app.setting("daysToKeep").number(1.0);
      app.setting("daysToKeep").number(0.0);
      app.accounts(1, false);
      app.restart();
      assert!(under(app, 900).is_empty());
   }
);

scenario!(keeps_history_past_the_old_row_and_byte_limits, |app| {
   if !uses_database() {
      return;
   }
   app.setting("keepAcrossRestarts").switch(true);
   app.setting("daysToKeep").number(0.0);
   let text = "x".repeat(1900);
   for id in 1000..1530 {
      let _ = app.receive(Event::MessageCreate, &Message::new(id).saying(&text));
      let _ = app.receive(Event::MessageUpdate, &Message::new(id).saying("changed"));
   }
   app.restart();
   for id in [1000, 1529] {
      assert!(under(app, id).join("").contains(&text));
   }
   app.setting("clearSaved").press();
   app.restart();
   assert!(under(app, 1000).is_empty());
   assert!(under(app, 1150).is_empty());
});

scenario!(turning_off_storage_erases_unloaded_history, |app| {
   app.setting("keepAcrossRestarts").switch(true);
   let _ = app.receive(Event::MessageCreate, &Message::new(900).saying("old"));
   let _ = app.receive(Event::MessageUpdate, &Message::new(900).saying("new"));
   app.restart();
   app.setting("keepAcrossRestarts").switch(false);
   app.restart();
   app.setting("keepAcrossRestarts").switch(true);
   app.restart();
   assert!(under(app, 900).is_empty());
});

scenario!(
   retains_the_original_when_a_legacy_row_is_malformed,
   storage = Some(
      r#"{"history:1":[{"id":900,"content":"one","changes":[{"text":"zero","removed":false,"at":1}],"attachments":[]},{"id":901,"changes":"bad"}]}"#
   ),
   settings = &[
      ("keepAcrossRestarts", Chosen::Switch(true)),
      ("daysToKeep", Chosen::Number(0.0))
   ],
   |app| {
      if !uses_database() {
         return;
      }
      assert!(under(app, 900).is_empty());
      app.restart();
      assert!(under(app, 900).is_empty());
      let path = phoenix_runtime::state()
         .unwrap()
         .storage_path("message-logger");
      let original = std::fs::read_to_string(path).unwrap();
      assert!(original.contains("history:1") && original.contains("zero"));
   }
);

scenario!(an_edit_before_the_first_draw_keeps_older_edits, |app| {
   if !uses_database() {
      return;
   }
   app.setting("keepAcrossRestarts").switch(true);
   let _ = app.receive(Event::MessageCreate, &Message::new(900).saying("first"));
   let _ = app.receive(Event::MessageUpdate, &Message::new(900).saying("second"));
   app.restart();
   let _ = app.receive(Event::MessageUpdate, &Message::new(900).saying("third"));
   app.restart();
   let history = under(app, 900).join("");
   assert!(history.contains("first") && history.contains("second"));
});

scenario!(lets_silent_files_through, |app| {
   // Uploads can take longer than the nonce's grace period.
   let old = |id| Message::new(id).nonce(100_000_000_000 << 22).silent();
   for message in [
      old(900).file("a.mp4"),
      old(901).sticker(),
      old(902).forwarding(Message::new(1).saying("hi")),
   ] {
      assert!(app.receive(Event::MessageCreate, &message).is_some());
   }
   assert!(app.toasts().is_empty());
});

scenario!(
   turning_it_off_hands_discord_the_deletes_it_held_back,
   |app| {
      let message = Message::new(900).saying("secret");
      assert!(app.receive(Event::MessageCreate, &message).is_some());
      assert!(app.receive(Event::MessageDelete, &message).is_none());
      assert!(app.edited().is_none());
      app.turn(false);
      assert!(app.edited().is_some());
   }
);

scenario!(
   puts_back_a_picture_an_edit_removed_but_not_one_another_plugin_hid,
   |app| {
      let (shown, bare) = (
         Message::new(900).saying("one").file("a.png"),
         Message::new(900).saying("two"),
      );
      let _ = app.receive(Event::MessageCreate, &shown);
      app.draw_message(&shown);
      let edited = app.receive(Event::MessageUpdate, &bare).unwrap();
      assert_eq!(edited.files(), ["a.png"]);
      assert!(under(app, 900).join("").contains("Removed"));

      if !app.host().desktop() {
         return;
      }
      let hidden = |text| Message::new(901).saying(text);
      let _ = app.receive(Event::MessageCreate, &hidden("one").file("b.png"));
      app.draw_message(&hidden("one"));
      let edited = app.receive(Event::MessageUpdate, &hidden("two")).unwrap();
      assert!(edited.files().is_empty());
      assert!(!under(app, 901).join("").contains("Removed"));
   }
);

scenario!(keeps_a_message_deleted_while_it_reads_a_channel, |app| {
   let message = Message::new(900).saying("secret");
   assert!(app.receive(Event::MessageCreate, &message).is_some());
   let embed = serde_json::json!({
      "title": "A page", "fields": vec![serde_json::json!({"name": "a", "value": "b"}); 20],
   });
   let page = (1000..1050)
      .map(|id: u64| {
         serde_json::json!({
            "id": id.to_string(), "channel_id": "1", "content": "hi",
            "timestamp": "2026-01-01T00:00:00.000000+00:00",
            "author": {"id": "2", "username": "someone"},
            "embeds": [embed, embed],
         })
      })
      .collect::<serde_json::Value>()
      .to_string()
      .into_bytes();
   let url = "https://discord.com/api/v9/channels/1/messages?limit=50";
   let watched = discord::watch_response("GET", url).expect("it reads channels");
   let reading = std::thread::spawn(move || discord::run_response_hooks(watched, 200, page));
   // The page keeps the plugin busy longer than other hooks wait for it.
   while !reading.is_finished() {
      assert!(gateway::check_optimistic_delete(1, 900), "Discord took the delete");
   }
});
