//! `/petpet` sends a GIF of a hand petting a person's avatar or any picture:
//! it draws the GIF here, uploads it and posts the message that uses it.

mod draw;

use std::{
   cell::RefCell,
   collections::VecDeque,
   iter,
};

use sunbird::plugin::{
   commands::{
      Branch,
      Command,
      CommandOption,
      CommandShape,
      Invocation,
      OptionKind,
      OptionValue,
      Outcome,
      Subcommand,
      declare_command,
   },
   discord::{
      Response,
      get,
   },
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::{
      current_user,
      defer,
      sleep,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   types::Place,
   ui::toast,
};

const GIF: &str = "image/gif";
const NAME: &str = "petpet.gif";

/// Milliseconds a frame shows: the least, without the option, and the most.
/// Browsers show a GIF that asks for less than 20 at 100.
const DELAY: (f64, i64, f64) = (20.0, 20, 60_000.0);
/// Pixels a side, the same way. Other plugins wait while a frame is drawn, 0.1
/// seconds at 512 and four times that at 1024.
const RESOLUTION: (f64, i64, f64) = (16.0, 128, 1024.0);

#[derive(sunbird_sdk::FromJson)]
struct Profile {
   user:         Avatar,
   guild_member: Option<Avatar>,
}

/// Someone's avatar, their own or the one they have in a server.
#[derive(sunbird_sdk::FromJson)]
struct Avatar {
   avatar: Option<String>,
}

#[derive(sunbird_sdk::ToJson)]
struct Reservation<'a> {
   files: Vec<Reserved<'a>>,
}

#[derive(sunbird_sdk::ToJson)]
struct Reserved<'a> {
   filename:              &'a str,
   file_size:             usize,
   original_content_type: &'a str,
}

#[derive(sunbird_sdk::FromJson)]
struct Slots {
   attachments: Vec<Slot>,
}

/// Where Discord takes a reserved upload, and its name for it.
#[derive(sunbird_sdk::FromJson)]
struct Slot {
   upload_url:      String,
   upload_filename: String,
}

#[derive(sunbird_sdk::ToJson)]
struct Message<'a> {
   content:     &'a str,
   attachments: Vec<Attached<'a>>,
}

#[derive(sunbird_sdk::ToJson)]
struct Attached<'a> {
   id:                &'a str,
   filename:          &'a str,
   uploaded_filename: &'a str,
}

#[derive(sunbird_sdk::FromJson)]
struct Refusal {
   message: String,
}

/// What to pet.
enum Face {
   Picture(Vec<u8>),
   Url(String),
   Person { user: u64, guild: Option<u64> },
}

/// One `/petpet`, for `channel`, sent as account `me`.
struct Job {
   face:    Face,
   size:    u16,
   delay:   u16,
   channel: u64,
   me:      u64,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   /// What `deferred` has yet to send.
   static JOBS: RefCell<VecDeque<Job>> = const { RefCell::new(VecDeque::new()) };
}

/// The body of an answer that took the request, else why Discord didn't.
fn accepted(response: Response) -> Result<String, String> {
   if (200..300).contains(&response.status) {
      return Ok(response.body);
   }
   Err(match Refusal::parse(&response.body) {
      Some(refusal) => format!("Discord refused it: {}", refusal.message),
      None => format!("Discord refused it ({})", response.status),
   })
}

/// Where `user`'s avatar is, at least `size` pixels wide where Discord has it.
async fn avatar(user: u64, guild: Option<u64>, size: u16) -> Result<String, String> {
   // Discord answers `/users/{id}` with a 403 for a user account.
   let place = guild.map_or_else(String::new, |guild| format!("&guild_id={guild}"));
   let profile = get(format!(
      "/users/{user}/profile?with_mutual_guilds=false{place}"
   ))
   .await
   .map_err(|_| "Could not reach Discord".to_owned())
   .and_then(accepted)?;
   let profile = Profile::parse(&profile).ok_or("Discord sent no avatar for them")?;
   // Discord only takes powers of two.
   let size = size.next_power_of_two();
   let theirs = guild.zip(profile.guild_member.and_then(|member| member.avatar));
   Ok(match (theirs, profile.user.avatar) {
      (Some((guild, hash)), _) => {
         format!(
            "https://cdn.discordapp.com/guilds/{guild}/users/{user}/avatars/{hash}.png?size={size}"
         )
      },
      (None, Some(hash)) => {
         format!("https://cdn.discordapp.com/avatars/{user}/{hash}.png?size={size}")
      },
      (None, None) => {
         format!(
            "https://cdn.discordapp.com/embed/avatars/{}.png",
            (user >> 22) % 6
         )
      },
   })
}

async fn download(url: String) -> Result<Vec<u8>, String> {
   let response = fetch(Request {
      method: Method::Get,
      url,
      // Without one the request would name DoroCord.
      headers: vec![("User-Agent".to_owned(), "Mozilla/5.0".to_owned())],
      body: None,
   })
   .await
   .map_err(|_| "Could not download that picture".to_owned())?;
   match response.status {
      200 => Ok(response.body),
      status => Err(format!("Could not download that picture ({status})")),
   }
}

/// Draws `job`'s GIF, letting other plugins run between its frames.
async fn drawn(face: Face, size: u16, delay: u16) -> Result<Vec<u8>, String> {
   let bytes = match face {
      Face::Picture(bytes) => bytes,
      Face::Url(url) => download(url).await?,
      Face::Person { user, guild } => download(avatar(user, guild, size).await?).await?,
   };
   let size = u32::from(size);
   let face = draw::open(bytes, size)?;
   let failed = |err| format!("Could not write the GIF: {err}");
   let mut animation = draw::Animation::new(size, delay).map_err(failed)?;
   for index in 0..draw::FRAMES {
      sleep(1).await;
      animation
         .push(draw::frame(&face, size, index))
         .map_err(failed)?;
   }
   animation.finish().map_err(failed)
}

async fn write(method: WriteMethod, path: String, body: Option<String>) -> Result<String, String> {
   send(Write { method, path, body })
      .await
      .map_err(|_| "Discord didn't answer".to_owned())
      .and_then(accepted)
}

/// Requests go out as whichever account is in front, which has to be `me`
/// still.
fn same(me: u64) -> Result<(), String> {
   (current_user() == Some(me))
      .then_some(())
      .ok_or_else(|| "You switched accounts, so nothing was sent".to_owned())
}

/// `text` as one segment of a path.
fn segment(text: &str) -> String {
   text
      .bytes()
      .map(|byte| {
         if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            char::from(byte).to_string()
         } else {
            format!("%{byte:02X}")
         }
      })
      .collect()
}

/// Uploads `gif` and posts it in `channel` as account `me`.
async fn post(gif: Vec<u8>, channel: u64, me: u64) -> Result<(), String> {
   same(me)?;
   let reservation = Reservation {
      files: vec![Reserved {
         filename:              NAME,
         file_size:             gif.len(),
         original_content_type: GIF,
      }],
   };
   let slots = write(
      WriteMethod::Post,
      format!("/channels/{channel}/attachments"),
      Some(reservation.to_json()),
   )
   .await?;
   let slot = Slots::parse(&slots)
      .and_then(|slots| slots.attachments.into_iter().next())
      .ok_or("Discord gave the GIF no place to upload to")?;
   let sent = deliver(gif, &slot, channel, me).await;
   if sent.is_err() && same(me).is_ok() {
      // An upload no message uses is the client's to delete.
      let path = format!("/attachments/{}", segment(&slot.upload_filename));
      let _ = write(WriteMethod::Delete, path, None).await;
   }
   sent
}

/// Uploads `gif` to `slot`, then posts the message that uses it.
async fn deliver(gif: Vec<u8>, slot: &Slot, channel: u64, me: u64) -> Result<(), String> {
   let put = fetch(Request {
      method:  Method::Put,
      url:     slot.upload_url.clone(),
      headers: vec![
         ("Content-Type".to_owned(), GIF.to_owned()),
         ("User-Agent".to_owned(), "Mozilla/5.0".to_owned()),
      ],
      body:    Some(gif),
   })
   .await;
   // The error quotes the upload URL, which lets anyone write to it.
   if !put.is_ok_and(|response| (200..300).contains(&response.status)) {
      return Err("The upload failed, so nothing was sent".to_owned());
   }
   same(me)?;
   let message = Message {
      content:     "",
      attachments: vec![Attached {
         id:                "0",
         filename:          NAME,
         uploaded_filename: &slot.upload_filename,
      }],
   };
   write(
      WriteMethod::Post,
      format!("/channels/{channel}/messages"),
      Some(message.to_json()),
   )
   .await
   .map(drop)
}

async fn run(job: Job) -> Result<(), String> {
   let gif = drawn(job.face, job.size, job.delay).await?;
   post(gif, job.channel, job.me).await
}

/// The job `invocation` asks for, else what it lacks.
fn job(invocation: Invocation, place: Place) -> Result<Job, String> {
   let channel = place.channel.ok_or("Open a channel to send it in")?;
   let me = current_user().ok_or("Discord has not signed in yet")?;
   let (mut face, mut delay, mut size) = (None, DELAY.1, RESOLUTION.1);
   // In the order each subcommand lists its options, what to pet first.
   for argument in invocation.arguments {
      match (argument.name.as_str(), argument.value) {
         ("image", OptionValue::Attachment(file)) => face = Some(Face::Picture(file.bytes)),
         ("url", OptionValue::Text(link)) => face = Some(Face::Url(link.trim().to_owned())),
         ("user", OptionValue::User(user)) => {
            face = Some(Face::Person {
               user,
               guild: place.guild,
            });
         },
         ("no-server-pfp", OptionValue::Boolean(true)) => {
            if let Some(Face::Person { guild, .. }) = &mut face {
               *guild = None;
            }
         },
         ("delay", OptionValue::Integer(ms)) => delay = ms,
         ("resolution", OptionValue::Integer(pixels)) => size = pixels,
         _ => {},
      }
   }
   Ok(Job {
      face: face.ok_or("Give it someone or a picture to pet")?,
      // Both within what the options let through.
      size: u16::try_from(size).unwrap_or(u16::MAX),
      delay: u16::try_from(delay / 10).unwrap_or(u16::MAX),
      channel,
      me,
   })
}

/// A subcommand per thing to pet. Discord has no box for a file, so the runtime
/// opens a picker for every file a command lists, wanted or not.
fn shape() -> CommandShape {
   let option = |name: &str, kind, description: &str| {
      CommandOption {
         name: name.to_owned(),
         description: description.to_owned(),
         kind,
         ..Default::default()
      }
   };
   let number = |name: &str, (min, _, max): (f64, i64, f64), description: &str| {
      CommandOption {
         min_value: Some(min),
         max_value: Some(max),
         ..option(name, OptionKind::Integer, description)
      }
   };
   let subcommand = |description: &str, pets: CommandOption, more: Option<CommandOption>| {
      Branch::Subcommand(Subcommand {
         name:        pets.name.clone(),
         description: description.to_owned(),
         options:     iter::once(CommandOption {
            required: true,
            ..pets
         })
         .chain(more)
         .chain([
            number(
               "delay",
               DELAY,
               "Milliseconds each frame shows, 20 without it. More is slower",
            ),
            number("resolution", RESOLUTION, "Pixels a side, 128 without it"),
         ])
         .collect(),
      })
   };
   CommandShape::Subcommands(vec![
      subcommand(
         "Pets someone's avatar",
         option("user", OptionKind::User, "Whose avatar to pet"),
         Some(option(
            "no-server-pfp",
            OptionKind::Boolean,
            "Use their own avatar over the one they have in this server",
         )),
      ),
      subcommand(
         "Pets a picture of yours, which a file picker asks for once you send this",
         option(
            "image",
            OptionKind::Attachment,
            "A PNG, JPEG, WebP or GIF of yours to pet",
         ),
         None,
      ),
      subcommand(
         "Pets a picture from a link",
         option(
            "url",
            OptionKind::Text,
            "A link to a picture to pet. Its site sees your IP address",
         ),
         None,
      ),
   ])
}

struct Petpet;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [discord_write, http],
   description: "Sends a GIF of a hand petting someone's avatar with /petpet user, a picture of \
                 yours with /petpet image, or a linked one with /petpet url. It is sent at once, \
                 with no preview (Desktop)",
   version: "0.1.0",
   // The first release whose commands take files.
   min_sunbird: "2026.12.10.1147",
   author: "MotherSphere, based on Vencord's petpet by Ven and u32, with a hand drawn for DoroCord",
)]
impl Plugin for Petpet {
   async fn init() -> Result<(), String> {
      let command = declare_command(
         0,
         "petpet",
         "Sends a GIF of a hand petting someone or a picture",
         None,
         &shape(),
      )
      .map_err(|err| format!("no /petpet: {err:?}"))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn invoked(_tag: u32, invocation: Invocation, place: Place) -> Outcome {
      match job(invocation, place) {
         Ok(job) => {
            JOBS.with_borrow_mut(|jobs| jobs.push_back(job));
            // JavaScript plugins stand still until a command returns, so the
            // drawing starts after this one has.
            defer(0, 0);
            Outcome::None
         },
         Err(why) => Outcome::Reply(why),
      }
   }

   async fn deferred(_tag: u32, _id: u64) {
      if let Some(job) = JOBS.with_borrow_mut(VecDeque::pop_front)
         && let Err(why) = run(job).await
      {
         toast(&why);
      }
   }
}
