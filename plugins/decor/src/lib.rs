//! Shows the avatar decorations of Decor, which Discord then draws like its
//! own: the plugin puts a number that stands for one on a person's user object,
//! and the host loads those numbers' pictures from Decor's picture site.

use std::{
   cell::RefCell,
   collections::{
      BTreeMap,
      BTreeSet,
   },
   mem,
};

use exports::sunbird::plugin::rewrite_handler::Verdict;
use sunbird::plugin::{
   appearance::{
      Look,
      LookError,
      decoration_number,
      set_decoration_source,
   },
   commands::{
      Command,
      Outcome,
      register,
   },
   discord::{
      Interceptor,
      Request as DiscordRequest,
      Response,
      Route,
   },
   discord_write::intercept_responses,
   entities::Body,
   gateway::{
      Filter,
      Payload,
      Subscription,
   },
   host::{
      current_user,
      defer,
      now,
      sleep,
   },
   http::{
      Method,
      Request,
      fetch,
      open_url,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   rewrite::{
      enqueue,
      enqueue_update,
      intercept,
   },
   storage,
   stores::{
      Cell,
      find_message,
      sql,
   },
   types::Place,
   ui::{
      current_place,
      decorate,
   },
};
use sunbird_sdk::{
   Api,
   Decoration as Spot,
   Event,
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   /// A payload with people on screen, whom Decor is asked about.
   Seen,
   /// A message, whose people are on screen in the open channel alone.
   Message,
   /// The user read a channel, whose newest messages Discord may have drawn
   /// without loading them.
   Read,
   /// A payload with people who may not be on screen, who only get what is
   /// known already.
   Known,
   Ask,
   Show,
   Save,
   Site,
}

/// Whether the people in a payload are on screen.
#[derive(Clone, Copy)]
enum Screen {
   Shown,
   /// When this channel is the open one.
   In(u64),
   Unknown,
}

const SITE: &str = "https://decor.fieryflames.dev/";
/// Sent in place of the runtime's own, which names this client.
const AGENT: &str = "Mozilla/5.0";
const USERS: &str = "https://decor.fieryflames.dev/api/users?ids=";
const PICTURES: &str = "https://ugc.decor.fieryflames.dev/";
/// What the name of an animated decoration starts with.
const ANIMATED: &str = "a_";

const STORE_KEY: &str = "people";
/// How long an answer about someone counts, in seconds.
const FRESH: u64 = 4 * 3600;
/// How long Decor is left alone after it did not answer, in seconds.
const REST: u64 = 5 * 60;
/// How long ids are gathered into one request, in milliseconds.
const GATHER: u32 = 1500;
/// How long answers are gathered into one save, in milliseconds.
const SAVE_PAUSE: u32 = 2 * 60 * 1000;
/// How long Discord may take to write someone it draws to its cache, in
/// milliseconds.
const CACHED: u32 = 3000;
/// The pause after each member handed to Discord, so that many do not hold up
/// its thread, in milliseconds.
const PACE: u32 = 50;
/// Discord takes what is handed to it a moment later, on its own thread.
const TAKEN: u32 = 500;
/// Messages of a channel that was read whose authors count as on screen.
const SCREENFUL: usize = 50;
/// People per request, which keeps its address under 1500 characters.
const BATCH: usize = 50;
/// Deep enough for a member list update's `ops[].items[].member.user`.
const DEPTH_MAX: u8 = 8;

/// Read on every object walked: its id, whether it is a user, whether that is
/// a bot, and the keys under which Discord nests people in the payloads hooked
/// below.
const KEYS: [&str; 21] = [
   "id",
   "username",
   "bot",
   "author",
   "user",
   "users",
   "mentions",
   "referenced_message",
   "message_snapshots",
   "message",
   "messages",
   "members",
   "member",
   "guild_member",
   "recipients",
   "relationships",
   "private_channels",
   "ops",
   "items",
   "item",
   "added_members",
];

const EVENTS: [(Hook, &str); 15] = [
   (Hook::Message, Event::MessageCreate.name()),
   (Hook::Message, Event::MessageUpdate.name()),
   (Hook::Read, Event::MessageAck.name()),
   (Hook::Seen, "GUILD_MEMBER_LIST_UPDATE"),
   (Hook::Known, Event::Ready.name()),
   (Hook::Known, "INITIAL_GUILD"),
   (Hook::Known, Event::GuildCreate.name()),
   (Hook::Known, "GUILD_MEMBER_ADD"),
   (Hook::Known, Event::GuildMemberUpdate.name()),
   (Hook::Known, "GUILD_MEMBERS_CHUNK"),
   (Hook::Known, "PRESENCE_UPDATE"),
   (Hook::Known, "THREAD_MEMBERS_UPDATE"),
   (Hook::Known, Event::ChannelCreate.name()),
   (Hook::Known, Event::RelationshipAdd.name()),
   (Hook::Known, Event::RelationshipUpdate.name()),
];

const RESPONSES: [(Hook, Api); 6] = [
   (Hook::Seen, Api::Messages),
   (Hook::Seen, Api::Message),
   (Hook::Seen, Api::Search),
   (Hook::Seen, Api::Pins),
   (Hook::Seen, Api::Profile),
   (Hook::Known, Api::Relationships),
];

/// What Decor said about someone.
#[derive(Clone, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct Answer {
   /// The name of their decoration, `None` when they wear none.
   asset: Option<String>,
   /// When to ask again, in seconds since the Unix epoch.
   until: i64,
}

/// A user object's `avatar_decoration_data`. Discord draws a decoration by its
/// product number and skips one without.
#[derive(sunbird_sdk::ToJson)]
struct Decoration {
   asset:  String,
   sku_id: String,
}

#[derive(Default)]
struct State {
   people:       BTreeMap<u64, Answer>,
   /// Whether `people` holds answers that are not saved, and whether a save is
   /// on its way.
   unsaved:      bool,
   saving:       bool,
   /// People seen whom Decor was not asked about yet.
   wanted:       BTreeSet<u64>,
   /// The channel and people of messages that came in, and the channel read
   /// last, until [`look`] tells which channel is open.
   heard:        BTreeSet<(u64, u64)>,
   read:         Option<u64>,
   asking:       bool,
   /// People whose decoration changed, until [`show`] hands them on.
   changed:      Vec<u64>,
   /// Decor is not asked before this second.
   rest:         u64,
   hooks:        Vec<Subscription>,
   interceptors: Vec<Interceptor>,
   source:       Option<Look>,
   _site:        Option<Command>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn seconds() -> u64 {
   now() / 1000
}

/// Whether `asset` is a file name of Decor's, as the host takes it.
fn is_asset(asset: &str) -> bool {
   let name = asset.strip_prefix(ANIMATED).unwrap_or(asset);
   !name.is_empty()
      && name.len() <= 128
      && name
         .bytes()
         .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Puts Decor's `asset` on `user`. Discord gets its number alone, and never its
/// name.
fn dress(source: Option<&Look>, user: &Value, asset: &str) {
   let Some(number) = source.and_then(|source| decoration_number(source, asset).ok()) else {
      return;
   };
   let decoration = Decoration {
      asset:  number.to_string(),
      sku_id: number.to_string(),
   };
   user.set("avatar_decoration_data", &decoration.to_json());
}

/// Takes the decoration someone wears in one server off their `member` object,
/// which Discord draws over the one on their user object.
fn undress(member: &Value) {
   if member
      .get("avatar_decoration_data")
      .is_some_and(|worn| worn.kind() == Kind::Object)
   {
      member.set("avatar_decoration_data", "null");
   }
}

impl State {
   fn load() -> BTreeMap<u64, Answer> {
      let time = seconds();
      storage::get(STORE_KEY)
         .and_then(|text| BTreeMap::<String, Answer>::parse(&text))
         .unwrap_or_default()
         .into_iter()
         .filter(|(_, answer)| u64::try_from(answer.until).is_ok_and(|until| until > time))
         .filter_map(|(id, answer)| Some((id.parse().ok()?, answer)))
         .collect()
   }

   fn save(&mut self) {
      self.unsaved = false;
      let people = self
         .people
         .iter()
         .map(|(id, answer)| (id.to_string(), answer))
         .collect::<BTreeMap<_, _>>();
      if let Err(err) = storage::set(STORE_KEY, &people.to_json()) {
         write(Level::Warn, &format!("saving decorations: {err:?}"));
      }
   }

   /// Notes `user` for the next request if they are on screen.
   fn want(&mut self, user: u64, screen: Screen) {
      let time = seconds();
      let known = self
         .people
         .get(&user)
         .is_some_and(|answer| u64::try_from(answer.until).is_ok_and(|until| until > time));
      if known || time < self.rest {
         return;
      }
      match screen {
         Screen::Shown => self.wanted.insert(user),
         Screen::In(channel) => self.heard.insert((channel, user)),
         Screen::Unknown => false,
      };
   }

   /// Whether there may be someone to ask Decor about.
   fn wonders(&self) -> bool {
      !self.wanted.is_empty() || !self.heard.is_empty() || self.read.is_some()
   }

   /// Starts asking Decor about the people on screen, unless it is being asked.
   fn ask(&mut self) {
      if self.wonders() && !self.asking {
         self.asking = true;
         defer(Hook::Ask.into(), 0);
      }
   }

   /// Puts the decorations known on every user object in `value`, following
   /// only the keys that hold people. Returns who the object itself is, or
   /// whose message or membership, and whether they were dressed.
   fn walk(&mut self, value: &Value, screen: Screen, depth: u8) -> Option<bool> {
      if depth > DEPTH_MAX {
         return None;
      }
      match value.kind() {
         Kind::Array => {
            for item in value.items() {
               self.walk(&item, screen, depth + 1);
            }
            None
         },
         Kind::Object => {
            let fields = value.fields(&KEYS.map(str::to_owned));
            let mut person = None;
            if let [Some(id), Some(_), bot, ..] = &fields[..]
               && let Some(id) = id.unsigned()
            {
               // Bots, and webhooks among them, have no account with Decor.
               let bot = bot.as_ref().and_then(Value::boolean) == Some(true);
               if !bot {
                  self.want(id, screen);
               }
               let asset = self
                  .people
                  .get(&id)
                  .and_then(|answer| answer.asset.as_deref());
               if let Some(asset) = asset {
                  dress(self.source.as_ref(), value, asset);
               }
               person = Some(asset.is_some());
            }
            let mut member = None;
            let mut whose = None;
            for (key, child) in KEYS.iter().zip(fields).skip(3) {
               let Some(child) = child else { continue };
               let found = self.walk(&child, screen, depth + 1);
               match *key {
                  "author" | "user" => whose = found,
                  "member" | "guild_member" => member = Some(child),
                  _ => {},
               }
            }
            if person.or(whose) == Some(true) {
               // A membership holds its user, a message its author beside their
               // membership, and a mention the membership inside the user.
               if person.is_none() {
                  undress(value);
               }
               if let Some(member) = member {
                  undress(&member);
               }
            }
            person
         },
         _ => None,
      }
   }

   /// Takes Decor's answer about `asked` and returns whose decoration changed.
   fn learn(&mut self, asked: &[u64], mut found: BTreeMap<u64, String>) -> Vec<u64> {
      let until = i64::try_from(seconds() + FRESH).unwrap_or(i64::MAX);
      let mut changed = Vec::new();
      for &user in asked {
         let asset = found.remove(&user);
         let answer = Answer {
            asset: asset.clone(),
            until,
         };
         let before = self.people.insert(user, answer);
         if before.and_then(|answer| answer.asset) != asset {
            changed.push(user);
         }
      }
      // An answer that ran out still dresses its person until the next one.
      let old = i64::try_from(seconds().saturating_sub(FRESH)).unwrap_or(0);
      self.people.retain(|_, answer| answer.until > old);
      self.unsaved = true;
      if !self.saving {
         self.saving = true;
         defer(Hook::Save.into(), 0);
      }
      changed
   }
}

/// Asks Decor which of `users` wear one of its decorations.
async fn wearers(users: &[u64]) -> Result<BTreeMap<u64, String>, String> {
   let ids = users
      .iter()
      .map(|id| format!("%22{id}%22"))
      .collect::<Vec<_>>()
      .join("%2C");
   let response = fetch(Request {
      method:  Method::Get,
      url:     format!("{USERS}%5B{ids}%5D"),
      headers: vec![("User-Agent".to_owned(), AGENT.to_owned())],
      body:    None,
   })
   .await?;
   if response.status != 200 {
      return Err(format!("it answered {}", response.status));
   }
   let answer = String::from_utf8(response.body)
      .ok()
      .and_then(|text| Value::parse(&text))
      .filter(|answer| answer.kind() == Kind::Object)
      .ok_or("its answer is no list of people")?;
   Ok(answer
      .entries()
      .into_iter()
      .filter_map(|(id, asset)| Some((id.parse().ok()?, asset.text().filter(|it| is_asset(it))?)))
      .collect())
}

/// Hands the client one of `user`'s newest cached messages again with what they
/// wear now on its author, so it is drawn without waiting for their next event.
/// False when it holds none it takes.
async fn refresh(user: u64) -> bool {
   let rows = sql(
      "SELECT substr(k, -20) FROM messages WHERE json_extract(CAST(v AS TEXT), '$.author.id') = ? \
       ORDER BY substr(k, -20) DESC LIMIT 8"
         .to_owned(),
      vec![user.to_string()],
   )
   .await;
   let Ok(rows) = rows else {
      return false;
   };
   for row in rows.rows {
      let Some(Cell::Text(id)) = row.into_iter().next() else {
         continue;
      };
      let Ok(id) = id.parse() else {
         continue;
      };
      let Some(copy) = find_message(id)
         .await
         .and_then(|message| message.detach().ok())
      else {
         continue;
      };
      let json = copy.json();
      let Some(author) = json.get("author") else {
         continue;
      };
      STATE.with_borrow(|state| {
         match state.people.get(&user).and_then(|it| it.asset.as_deref()) {
            Some(asset) => dress(state.source.as_ref(), &author, asset),
            None => {
               author.set("avatar_decoration_data", "null");
            },
         }
      });
      if enqueue_update(&copy).is_ok() {
         return true;
      }
   }
   false
}

/// Hands the client `users` as members again with what they wear now, each in
/// the open server or else in another one they share, as its cache holds them.
async fn refresh_members(users: &[u64]) {
   let open = current_place().guild.unwrap_or(0);
   let mut keys = vec![format!("{open:020}")];
   keys.extend(users.iter().map(|user| format!("{user:020}")));
   // SQLite takes the other columns from the row that has the `max`.
   let rows = sql(
      format!(
         "SELECT m.k, CAST(m.v AS TEXT), CAST(u.v AS TEXT), max(g.k = ?) FROM users u JOIN guilds \
          g JOIN members m ON m.k = g.k || ':' || u.k WHERE u.k IN ({}) GROUP BY u.k",
         vec!["?"; users.len()].join(",")
      ),
      keys,
   )
   .await;
   for row in rows.map_or_default(|rows| rows.rows) {
      let [Cell::Text(key), Cell::Text(member), Cell::Text(user), ..] = &row[..] else {
         continue;
      };
      let (Some((guild, _)), Some(member), Some(user)) = (
         key.split_once(':'),
         Value::parse(member),
         Value::parse(user),
      ) else {
         continue;
      };
      user.set("avatar_decoration_data", "null");
      member.set("user", &user.to_text());
      member.set(
         "guild_id",
         &guild.trim_start_matches('0').to_owned().to_json(),
      );
      STATE.with_borrow_mut(|state| state.walk(&member, Screen::Unknown, 0));
      let _ = enqueue(Event::GuildMemberUpdate.name(), &member.to_text());
      sleep(PACE).await;
   }
}

/// Has Discord draw the people whose decoration changed.
async fn show() {
   let changed = STATE.with_borrow_mut(|state| mem::take(&mut state.changed));
   if changed.is_empty() {
      return;
   }
   let mut silent = Vec::new();
   for user in changed {
      if !refresh(user).await {
         silent.push(user);
      }
   }
   if !silent.is_empty() {
      sleep(CACHED).await;
      refresh_members(&silent).await;
   }
   sleep(TAKEN).await;
   // The member list builds its rows again for a plugin's decoration that comes
   // or goes, and not for a person's.
   drop(decorate(Hook::Show.into(), Spot::MemberName.name(), 0));
}

/// Who wrote the newest messages Discord holds of `channel`, bots aside.
async fn writers(channel: u64) -> Vec<u64> {
   let rows = sql(
      format!(
         "SELECT DISTINCT json_extract(m, '$.author.id') FROM (SELECT CAST(v AS TEXT) AS m FROM \
          messages WHERE k BETWEEN ? AND ? ORDER BY k DESC LIMIT {SCREENFUL}) WHERE \
          json_extract(m, '$.author.bot') IS NOT 1"
      ),
      vec![format!("{channel:020}:"), format!("{channel:020}:~")],
   )
   .await;
   rows
      .map_or_default(|rows| rows.rows)
      .into_iter()
      .filter_map(|row| {
         match row.into_iter().next()? {
            Cell::Text(id) => id.parse().ok(),
            _ => None,
         }
      })
      .collect()
}

/// Wants those of the people heard of since the last look whose channel is
/// open, and forgets the others.
async fn look() {
   let (heard, read) =
      STATE.with_borrow_mut(|state| (mem::take(&mut state.heard), state.read.take()));
   if heard.is_empty() && read.is_none() {
      return;
   }
   let Some(open) = current_place().channel else {
      return;
   };
   let mut shown = heard
      .into_iter()
      .filter(|&(channel, _)| channel == open)
      .map(|(_, user)| user)
      .collect::<Vec<_>>();
   if read == Some(open) {
      shown.extend(writers(open).await);
   }
   STATE.with_borrow_mut(|state| {
      for user in shown {
         state.want(user, Screen::Shown);
      }
   });
}

/// Saves the answers, and again after a pause for as long as new ones come.
async fn save_all() {
   loop {
      STATE.with_borrow_mut(State::save);
      sleep(SAVE_PAUSE).await;
      let again = STATE.with_borrow_mut(|state| {
         state.saving = state.unsaved;
         state.saving
      });
      if !again {
         return;
      }
   }
}

/// Asks about everyone wanted, a batch at a time, until no one is left.
async fn ask_all() {
   loop {
      sleep(GATHER).await;
      look().await;
      let batch = STATE.with_borrow_mut(|state| {
         state.asking = state.wonders();
         let batch = state.wanted.iter().copied().take(BATCH).collect::<Vec<_>>();
         for user in &batch {
            state.wanted.remove(user);
         }
         state.asking.then_some(batch)
      });
      let Some(batch) = batch else {
         return;
      };
      if batch.is_empty() {
         continue;
      }
      match wearers(&batch).await {
         Ok(found) => {
            STATE.with_borrow_mut(|state| {
               let changed = state.learn(&batch, found);
               state.changed.extend(changed);
            });
            defer(Hook::Show.into(), 0);
         },
         Err(why) => {
            write(
               Level::Warn,
               &format!("Decor did not say who wears what: {why}"),
            );
            STATE.with_borrow_mut(|state| {
               state.wanted.clear();
               state.asking = false;
               state.rest = seconds() + REST;
            });
            return;
         },
      }
   }
}

fn want_me() {
   STATE.with_borrow_mut(|state| {
      if let Some(me) = current_user() {
         state.want(me, Screen::Shown);
      }
      state.ask();
   });
}

struct Decor;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [rewrite, discord_write, http],
   description: "Shows the avatar decorations people picked on Decor, in place of the ones they wear \
                 on Discord. Someone new gets theirs a few seconds after they show in the open \
                 channel, a member list or a profile. Picking your own needs a sign-in with Decor, \
                 which this plugin leaves out: /decor opens Decor's site. Don't use it with \
                 no-profile-themes, which takes these decorations off again. After you turn it off, \
                 the people it changed show no decoration until Discord loads them again. Made for \
                 Linux x64, may do nothing on other systems",
   version: "0.1.1",
   min_sunbird: "2026.12.28.1300",
   author: "MotherSphere, after Vencord's Decor",
   warning: "Sends the Discord ids of the people in the channels, member lists, profiles and search results you open, and your own, to decor.fieryflames.dev, and loads pictures from ugc.decor.fieryflames.dev. Both also get your IP address.",
   restart: true,
   tags: Hook,
)]
impl Plugin for Decor {
   async fn init() -> Result<(), String> {
      let source = set_decoration_source(PICTURES).map_err(|err| {
         match err {
            LookError::NotOnThisPlatform => "Discord can't take other decorations here".to_owned(),
            LookError::Failed(why) => why,
         }
      })?;
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let mut hooks = Vec::new();
      for (hook, event) in EVENTS {
         match intercept(hook.into(), event, all) {
            Ok(subscription) => hooks.push(subscription),
            Err(err) => {
               write(
                  Level::Warn,
                  &format!("no decorations from {event}: {err:?}"),
               );
            },
         }
      }
      let interceptors = RESPONSES
         .into_iter()
         .map(|(hook, api)| {
            intercept_responses(hook.into(), &Route {
               method:   None,
               endpoint: api.into(),
            })
         })
         .collect();
      let site = register(
         Hook::Site.into(),
         "decor",
         "Opens Decor's site, where avatar decorations are picked and made",
         None,
      )
      .inspect_err(|err| write(Level::Warn, &format!("no /decor: {err:?}")))
      .ok();
      let people = State::load();
      // Discord may draw someone it kept from the last start before anything
      // here dresses them again.
      for asset in people.values().filter_map(|answer| answer.asset.as_deref()) {
         let _ = decoration_number(&source, asset);
      }
      STATE.with_borrow_mut(|state| {
         state.people = people;
         state.hooks = hooks;
         state.interceptors = interceptors;
         state.source = Some(source);
         state._site = site;
      });
      want_me();
      Ok(())
   }

   async fn account_switched(_user: u64) {
      want_me();
   }

   fn rewrite(tag: Hook, payload: &Payload) -> Verdict {
      STATE.with_borrow_mut(|state| {
         let screen = match tag {
            Hook::Read => {
               state.read = payload.channel();
               state.ask();
               return;
            },
            Hook::Seen => Screen::Shown,
            Hook::Message => payload.channel().map_or(Screen::Unknown, Screen::In),
            _ if state.people.is_empty() => return,
            _ => Screen::Unknown,
         };
         state.walk(&payload.json(), screen, 0);
         state.ask();
      });
      Verdict::Keep
   }

   async fn discord_rewrite_response(
      tag: Hook,
      _request: DiscordRequest,
      status: u16,
      body: &Body,
   ) -> Option<Response> {
      if (200..300).contains(&status)
         && let Some(json) = body.json()
      {
         let screen = if tag == Hook::Seen {
            Screen::Shown
         } else {
            Screen::Unknown
         };
         STATE.with_borrow_mut(|state| {
            state.walk(&json, screen, 0);
            state.ask();
         });
      }
      None
   }

   async fn deferred(tag: Hook, _id: u64) {
      match tag {
         Hook::Save => save_all().await,
         Hook::Show => show().await,
         _ => ask_all().await,
      }
   }

   async fn command(_tag: Hook, _args: String, _place: Place) -> Outcome {
      match open_url(SITE) {
         Ok(()) => Outcome::None,
         Err(err) => Outcome::Reply(format!("{SITE} did not open: {}", err.name())),
      }
   }
}
