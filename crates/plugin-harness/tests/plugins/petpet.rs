use phoenix_runtime::{
   CommandOutcome,
   arguments::{
      Argument,
      Attachment,
      Value,
   },
};
use plugin_harness::{
   Api,
   App,
   Channel,
   Method,
   scenario,
};
use serde_json::json;

const UPLOAD: &str = "https://uploads.example/petpet.gif?upload_id=secret";
/// One red pixel.
const DOT: &[u8] =
   b"GIF89a\x01\0\x01\0\x80\0\0\xff\0\0\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";

fn argument(name: &str, value: Value) -> Argument {
   Argument {
      name: name.to_owned(),
      value,
   }
}

fn image(bytes: &[u8]) -> Argument {
   argument(
      "image",
      Value::Attachment(Attachment {
         filename:     "dot.gif".to_owned(),
         content_type: "image/gif".to_owned(),
         bytes:        bytes.to_vec(),
      }),
   )
}

/// An open channel where Discord takes the upload and answers the message
/// with `status`.
fn accepting(app: &App, status: u16) -> Channel {
   let channel = app.server().channel().open();
   app.reply_with(
      Api::Other {
         method: Method::Post,
         path:   format!("/channels/{}/attachments", channel.id()),
      },
      200,
      &json!({ "attachments": [{ "upload_url": UPLOAD, "upload_filename": "a/petpet.gif" }] }),
   );
   app.web(UPLOAD, 200, &"");
   app.reply(
      Api::SendMessage {
         channel: channel.id(),
         content: String::new(),
      },
      status,
   );
   channel
}

/// Runs `/petpet` on what the first of `options` holds.
fn pet(app: &App, options: Vec<Argument>) {
   let command = format!("petpet {}", options[0].name);
   assert_eq!(app.command_with(&command, options), CommandOutcome::Nothing);
}

/// Runs `/petpet` and waits for `requests` requests, since it sleeps between
/// frames.
fn pet_until(app: &App, options: Vec<Argument>, requests: usize) {
   pet(app, options);
   app.wait_until("the GIF being sent", |app| {
      app.raw_requests().len() >= requests
   });
}

/// The GIF that went to Discord's storage.
fn uploaded(app: &App) -> Vec<u8> {
   app.raw_requests()
      .into_iter()
      .find(|request| request.url == UPLOAD)
      .expect("an upload")
      .body
}

/// A GIF's width, height, frames and the delay of the first.
fn measured(gif: &[u8]) -> (u16, u16, usize, u16) {
   assert!(gif.starts_with(b"GIF89a"));
   let number = |at: usize| u16::from_le_bytes([gif[at], gif[at + 1]]);
   // Each frame's control block: its id, size, flags, delay.
   let blocks = gif
      .windows(4)
      .enumerate()
      .filter(|(_, bytes)| bytes.starts_with(&[0x21, 0xF9, 0x04]))
      .map(|(at, _)| at)
      .collect::<Vec<_>>();
   (number(6), number(8), blocks.len(), number(blocks[0] + 4))
}

scenario!(sends_a_gif_of_the_picture, |app| {
   let channel = accepting(app, 200);
   pet_until(
      app,
      vec![
         image(DOT),
         argument("delay", Value::Integer(70)),
         argument("resolution", Value::Integer(48)),
      ],
      3,
   );

   assert_eq!(measured(&uploaded(app)), (48, 48, 10, 7));
   assert_eq!(app.toasts(), [""; 0]);
   let requests = app.raw_requests();
   assert_eq!(
      requests
         .iter()
         .map(|request| (request.method.as_str(), request.url.as_str()))
         .collect::<Vec<_>>(),
      [
         ("POST", &*format!("/channels/{}/attachments", channel.id())),
         ("PUT", UPLOAD),
         ("POST", &*format!("/channels/{}/messages", channel.id())),
      ]
   );
   assert_eq!(
      serde_json::from_slice::<serde_json::Value>(&requests[2].body).expect("JSON"),
      json!({
         "content": "",
         "attachments": [{
            "id": "0",
            "filename": "petpet.gif",
            "uploaded_filename": "a/petpet.gif",
         }],
      })
   );
});

scenario!(pets_the_avatar_someone_has_in_the_server, |app| {
   let _ = app.server().channel().open();
   let user = app.user().id();
   app.reply_with(
      Api::Profile { user },
      200,
      &json!({
         "user": { "avatar": "own" },
         "guild_member": { "avatar": "here" },
      }),
   );
   app.web("https://cdn.discordapp.com/", 200, &"no picture");
   pet(app, vec![argument("user", Value::User(user))]);
   pet(app, vec![
      argument("user", Value::User(user)),
      argument("no-server-pfp", Value::Boolean(true)),
      argument("resolution", Value::Integer(200)),
   ]);

   let fetched = app.fetched();
   assert!(fetched[0].ends_with(&format!("/users/{user}/avatars/here.png?size=128")));
   assert_eq!(
      fetched[1],
      format!("https://cdn.discordapp.com/avatars/{user}/own.png?size=256")
   );
   assert_eq!(
      app.toasts(),
      ["That is no PNG, JPEG, WebP or GIF picture"; 2]
   );
});

scenario!(pets_a_linked_picture, |app| {
   accepting(app, 200);
   let link = "https://example.com/cat.gif";
   app.page_at(link, "no picture");
   pet(app, vec![argument("url", Value::Text(link.to_owned()))]);

   assert_eq!(app.fetched(), [link]);
   assert_eq!(app.toasts(), ["That is no PNG, JPEG, WebP or GIF picture"]);
});

scenario!(deletes_an_upload_discord_refuses_to_post, |app| {
   accepting(app, 403);
   pet_until(app, vec![image(DOT)], 4);

   assert_eq!(app.toasts(), ["Discord refused it (403)"]);
   assert_eq!(
      app.raw_requests()
         .last()
         .map(|request| (request.method.clone(), request.url.clone())),
      Some((
         "DELETE".to_owned(),
         "/attachments/a%2Fpetpet.gif".to_owned()
      ))
   );
});
