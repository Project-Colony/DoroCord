//! Copies custom emojis from a message to a server where the account may add
//! them. Nothing is created before a second press names the server.

use std::cell::RefCell;

use base64::{
   Engine,
   engine::general_purpose::STANDARD,
};
use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   discord::{
      Response,
      get,
   },
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::Message,
   host::current_user,
   http::{
      Method,
      Request,
      fetch,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Dialog,
      DialogSize,
      Image,
      Input,
      InputStyle,
      MessageAction,
      Mounted,
      Node,
      Scroll,
      Select,
      SelectEntry,
      Space,
      Stack,
      UiError,
      add_message_action,
      open_dialog,
      toast,
   },
};

/// Administrator, Manage Expressions and Create Expressions, any of which
/// lets an account add emojis.
const ADDS: u64 = 1 << 3 | 1 << 30 | 1 << 43;
/// The largest file Discord takes for an emoji.
const LARGEST: usize = 256 << 10;

/// The dialog's tags: itself, its server list, then a name and a button per
/// emoji, counted from these.
const DIALOG: u32 = 0;
const SERVER: u32 = 1;
const NAMES: u32 = 1 << 16;
const BUTTONS: u32 = 2 << 16;

#[derive(Clone, PartialEq, Eq)]
struct Emoji {
   id:       u64,
   name:     String,
   animated: bool,
}

#[derive(Clone)]
struct Server {
   id:   u64,
   name: String,
}

#[derive(sunbird_sdk::FromJson)]
struct Guild {
   id:          u64,
   name:        String,
   owner:       Option<bool>,
   permissions: Option<u64>,
}

#[derive(sunbird_sdk::FromJson)]
struct Refusal {
   message: String,
}

#[derive(sunbird_sdk::ToJson)]
struct NewEmoji<'a> {
   name:  &'a str,
   image: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
   Offered,
   /// Pressed once: the button names the server, and the next press creates.
   Asked,
   Adding,
   Added,
}

struct Row {
   emoji:  Emoji,
   button: Node,
   step:   Step,
}

struct Open {
   /// The account the servers are of.
   me:      u64,
   servers: Vec<Server>,
   picked:  Option<Server>,
   rows:    Vec<Row>,
   _dialog: Mounted,
}

thread_local! {
   static ACTION: RefCell<Option<Action>> = const { RefCell::new(None) };
   static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// The custom emoji `text` starts with, past its `<`, like `a:name:123>`.
fn emoji_at(text: &str) -> Option<Emoji> {
   let mut parts = text.split('>').next()?.splitn(3, ':');
   let animated = match parts.next()? {
      "a" => true,
      "" => false,
      _ => return None,
   };
   let name = parts.next().filter(|name| named(name))?;
   Some(Emoji {
      id: parts.next()?.parse().ok()?,
      name: name.to_owned(),
      animated,
   })
}

fn named(name: &str) -> bool {
   (2..=32).contains(&name.len())
      && name
         .bytes()
         .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Every custom emoji in `message`: in its text, embeds, forwarded messages
/// and reactions, but not in the message it replies to.
fn emojis(message: &Message) -> Vec<Emoji> {
   let mut found = Vec::<Emoji>::new();
   let mut add = |emoji: Emoji| {
      if found.iter().all(|known| known.id != emoji.id) {
         found.push(emoji);
      }
   };
   let json = message.json();
   for (key, value) in json.entries() {
      if key == "referenced_message" {
         continue;
      }
      for text in value.to_text().split('<').skip(1) {
         if let Some(emoji) = emoji_at(text) {
            add(emoji);
         }
      }
   }
   let reactions = json.get("reactions").map(|list| list.items());
   for reaction in reactions.unwrap_or_default() {
      let Some(emoji) = reaction.get("emoji") else {
         continue;
      };
      let text = |key| emoji.get(key).and_then(|value| value.text());
      if let (Some(id), Some(name)) = (emoji.get("id").and_then(|id| id.unsigned()), text("name")) {
         add(Emoji {
            id,
            name,
            animated: emoji.get("animated").and_then(|value| value.boolean()) == Some(true),
         });
      }
   }
   found
}

/// Why Discord didn't take a request.
fn refusal(response: &Response) -> String {
   match Refusal::parse(&response.body) {
      Some(refusal) => format!("Discord refused it: {}", refusal.message),
      None => format!("Discord refused it ({})", response.status),
   }
}

/// The servers where the account may add emojis, by name.
async fn servers() -> Result<Vec<Server>, String> {
   // shortcut: Discord lists 200 servers at most in one answer, page through it
   // once an account can join more.
   let response = get("/users/@me/guilds".to_owned())
      .await
      .map_err(|_| "Could not reach Discord")?;
   if response.status != 200 {
      return Err(refusal(&response));
   }
   let mut servers = Vec::<Guild>::parse(&response.body)
      .ok_or("Discord sent no list of servers")?
      .into_iter()
      .filter(|guild| guild.owner == Some(true) || guild.permissions.unwrap_or(0) & ADDS != 0)
      .map(|guild| {
         Server {
            id:   guild.id,
            name: guild.name,
         }
      })
      .collect::<Vec<_>>();
   servers.sort_by_cached_key(|server| server.name.to_lowercase());
   Ok(servers)
}

fn button(step: Step, server: Option<&Server>) -> Component {
   let label = match (step, server) {
      (Step::Asked, Some(server)) => format!("Add to {}", server.name),
      (Step::Adding, _) => "Adding".to_owned(),
      (Step::Added, _) => "Added".to_owned(),
      _ => "Clone".to_owned(),
   };
   Component::Button(Button {
      label,
      icon: None,
      // Lit instead of primary: Enter in a name box presses a dialog's only
      // primary button, whichever emoji it is for.
      style: ButtonStyle::Secondary,
      active: step == Step::Asked,
      disabled: matches!(step, Step::Adding | Step::Added),
   })
}

const fn column(gap: Space) -> Stack {
   Stack {
      gap,
      align: Align::Stretch,
      wrap: false,
   }
}

/// The dialog that offers `found` to each of `servers`.
fn offer(me: u64, found: Vec<Emoji>, servers: Vec<Server>) -> Result<Open, UiError> {
   let node = |component: &Component| Node::create(DIALOG, component);
   let root = node(&Component::Column(column(Space::Md)))?;
   let entries = servers
      .iter()
      .map(|server| {
         SelectEntry {
            value: server.id.to_string(),
            label: server.name.clone(),
         }
      })
      .collect();
   root.insert(
      &Node::create_select(SERVER, &Select {
         entries,
         selected: None,
      })?,
      None,
   );
   let list = node(&Component::Scroll(Scroll {
      max_height: Some(360),
      columns:    1,
   }))?;
   let mut rows = Vec::with_capacity(found.len());
   for (at, emoji) in (0..).zip(found) {
      let row = node(&Component::Row(Stack {
         gap:   Space::Sm,
         align: Align::Center,
         wrap:  false,
      }))?;
      row.insert(
         &node(&Component::Image(Image {
            url:    format!(
               "https://cdn.discordapp.com/emojis/{}.webp?size=64&animated={}",
               emoji.id, emoji.animated
            ),
            width:  32,
            height: 32,
         }))?,
         None,
      );
      row.insert(
         &Node::create(
            NAMES + at,
            &Component::Input(Input {
               initial:     emoji.name.clone(),
               placeholder: "name".to_owned(),
               style:       InputStyle::Plain,
               multiline:   false,
            }),
         )?,
         None,
      );
      let button = Node::create(BUTTONS + at, &button(Step::Offered, None))?;
      row.insert(&button, None);
      list.insert(&row, None);
      rows.push(Row {
         emoji,
         button,
         step: Step::Offered,
      });
   }
   root.insert(&list, None);
   let dialog = open_dialog(
      &Dialog {
         title:    "Clone Emojis".to_owned(),
         subtitle: Some(
            "Pick a server where you may add emojis. Everyone there will see what you add."
               .to_owned(),
         ),
         size:     DialogSize::Medium,
      },
      &root,
      None,
   )?;
   Ok(Open {
      me,
      servers,
      picked: None,
      rows,
      _dialog: dialog,
   })
}

/// `emoji`'s picture as a data URI, the largest copy Discord takes back.
async fn picture(emoji: &Emoji) -> Result<String, String> {
   // Discord has no GIF of an animated emoji that was uploaded as WebP.
   let kinds: &[(&str, &str)] = if emoji.animated {
      &[("gif", ""), ("webp", "&animated=true")]
   } else {
      &[("png", "")]
   };
   for (kind, query) in kinds {
      for size in [128, 64, 32] {
         let response = fetch(Request {
            method:  Method::Get,
            url:     format!(
               "https://cdn.discordapp.com/emojis/{}.{kind}?size={size}{query}",
               emoji.id
            ),
            // Without one the request would name DoroCord.
            headers: vec![("User-Agent".to_owned(), "Mozilla/5.0".to_owned())],
            body:    None,
         })
         .await
         .map_err(|_| "Could not download the emoji")?;
         if response.status != 200 {
            break;
         }
         if response.body.len() <= LARGEST {
            return Ok(format!(
               "data:image/{kind};base64,{}",
               STANDARD.encode(&response.body)
            ));
         }
      }
   }
   Err("Discord has no copy of this emoji small enough to add".to_owned())
}

/// Adds `emoji` to server `guild` as account `me`.
async fn create(emoji: &Emoji, guild: u64, me: u64) -> Result<(), String> {
   let body = NewEmoji {
      name:  &emoji.name,
      image: picture(emoji).await?,
   }
   .to_json();
   // Requests go out as whichever account is in front.
   if current_user() != Some(me) {
      return Err("You switched accounts, so nothing was added".to_owned());
   }
   let response = send(Write {
      method: WriteMethod::Post,
      path:   format!("/guilds/{guild}/emojis"),
      body:   Some(body),
   })
   .await
   .map_err(|_| "Discord didn't answer, so check the server's emojis before trying again")?;
   if (200..300).contains(&response.status) {
      Ok(())
   } else {
      Err(refusal(&response))
   }
}

/// Moves row `at` to `step` and redraws its button.
fn show(open: &mut Open, at: usize, step: Step) {
   let server = open.picked.clone();
   if let Some(row) = open.rows.get_mut(at) {
      row.step = step;
      let _ = row.button.update(&button(step, server.as_ref()));
   }
}

/// Starts rows over, or only one, since the server or the name they were asked
/// or added with changed.
fn start_over(open: &mut Open, only: Option<usize>) {
   for at in 0..open.rows.len() {
      if open.rows[at].step != Step::Adding && only.is_none_or(|only| only == at) {
         show(open, at, Step::Offered);
      }
   }
}

/// A press on row `at`: the first asks, the second returns what to create.
fn confirm(at: usize) -> Option<(Emoji, Server, u64)> {
   OPEN.with_borrow_mut(|open| {
      let open = open.as_mut()?;
      let row = open.rows.get(at)?;
      let (emoji, step) = (row.emoji.clone(), row.step);
      let Some(server) = open.picked.clone() else {
         toast("Pick a server first");
         return None;
      };
      if !named(&emoji.name) {
         toast("An emoji's name takes 2 to 32 letters, digits and underscores");
         return None;
      }
      match step {
         Step::Offered => {
            show(open, at, Step::Asked);
            None
         },
         Step::Asked => {
            show(open, at, Step::Adding);
            Some((emoji, server, open.me))
         },
         Step::Adding | Step::Added => None,
      }
   })
}

async fn pressed(at: usize) {
   let Some((emoji, server, me)) = confirm(at) else {
      return;
   };
   let created = create(&emoji, server.id, me).await;
   OPEN.with_borrow_mut(|open| {
      // Another dialog may have taken its place meanwhile.
      let open = open.as_mut().filter(|open| {
         open
            .rows
            .get(at)
            .is_some_and(|row| row.emoji.id == emoji.id && row.step == Step::Adding)
      });
      if let Some(open) = open {
         let step = if created.is_ok() {
            Step::Added
         } else {
            Step::Offered
         };
         show(open, at, step);
      }
   });
   match created {
      Ok(()) => toast(&format!("Added :{}: to {}", emoji.name, server.name)),
      Err(why) => toast(&why),
   }
}

struct CloneEmojis;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [discord_write, http],
   description: "Adds Clone Emojis to the menu of a message with custom emojis or reactions, to add \
                 them to a server where you may. It asks before it adds each one. Stickers can't be \
                 cloned, because Discord takes new ones in a kind of request plugins can't make \
                 (Desktop)",
   version: "0.1.0",
   author: "MotherSphere, based on Vencord's ExpressionManager by Ven, Nuckyz, scattagain and sadan",
)]
impl Plugin for CloneEmojis {
   async fn init() -> Result<(), String> {
      let action = add_message_action(0, &MessageAction {
         row:         Choice {
            label:  "Clone Emojis".to_owned(),
            icon:   Some(Icon::Mana("CirclePlus".to_owned())),
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      })?;
      ACTION.set(Some(action));
      Ok(())
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      !emojis(message).is_empty()
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let found = emojis(message);
      let Some(me) = current_user().filter(|_| !found.is_empty()) else {
         return;
      };
      let opened = match servers().await {
         Ok(servers) if servers.is_empty() => {
            Err("There is no server where you may add emojis".to_owned())
         },
         Ok(servers) => {
            offer(me, found, servers).map_err(|err| format!("Could not open it: {}", err.name()))
         },
         Err(why) => Err(why),
      };
      match opened {
         Ok(open) => OPEN.set(Some(open)),
         Err(why) => toast(&why),
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (_, Event::Dismissed) => OPEN.set(None),
         (SERVER, Event::Input(id)) => {
            OPEN.with_borrow_mut(|open| {
               if let Some(open) = open {
                  open.picked = open
                     .servers
                     .iter()
                     .find(|server| server.id.to_string() == id)
                     .cloned();
                  start_over(open, None);
               }
            });
         },
         (BUTTONS.., Event::Press) => pressed((tag - BUTTONS) as usize).await,
         (NAMES..BUTTONS, Event::Input(name)) => {
            let at = (tag - NAMES) as usize;
            OPEN.with_borrow_mut(|open| {
               if let Some(open) = open
                  && let Some(row) = open.rows.get_mut(at)
               {
                  name
                     .trim()
                     .trim_matches(':')
                     .clone_into(&mut row.emoji.name);
                  start_over(open, Some(at));
               }
            });
         },
         _ => {},
      }
   }
}
