use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      defer,
      running_on,
      sleep,
   },
   log::{
      Level,
      write,
   },
   stores::{
      Cell,
      Rows,
      sql,
   },
   types::Platform,
   ui::{
      Decorator,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

#[derive(Clone, Copy, Default, PartialEq, Eq, sunbird_sdk::Choice)]
enum Style {
   #[default]
   #[choice(value = "plain", label = "username")]
   Plain,
   #[choice(value = "at", label = "@username")]
   At,
   #[choice(value = "parens", label = "(username)")]
   Parens,
   #[choice(value = "dot", label = "· username")]
   Dot,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Color {
   #[choice(value = "muted", label = "Muted gray")]
   Muted,
   #[choice(value = "light", label = "Light gray")]
   Light,
   #[choice(value = "blurple", label = "Blurple")]
   Blurple,
   #[choice(value = "custom", label = "Custom")]
   Custom,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "messageHeaders",
      title = "Show in message headers",
      description = "After each author's name, on Windows and Linux",
      default = true
   )]
   message_headers: bool,
   #[setting(
      key = "memberList",
      title = "Show in the member list",
      description = "After each member's name, and in the DM list",
      default = true
   )]
   member_list:     bool,
   #[setting(key = "style", title = "Style", default = Style::Plain)]
   style:           Style,
   #[setting(key = "color", title = "Color", default = Color::Muted)]
   color:           Color,
   #[setting(
      key = "customColor",
      title = "Custom color",
      description = "A hex color like #f0b232, used when Color is Custom",
      default = "#f0b232"
   )]
   custom_color:    String,
   #[setting(
      key = "always",
      title = "Show matching usernames",
      description = "Also when the name already is the username",
      default = false
   )]
   always:          bool,
}

impl Options {
   /// 0xAARRGGBB, from Discord's own text colors, which read on dark and light
   /// themes.
   fn argb(&self) -> u32 {
      const MUTED: u32 = 0xFF94_9BA4;
      match self.color {
         Color::Muted => MUTED,
         Color::Light => 0xFFDB_DEE1,
         Color::Blurple => 0xFF58_65F2,
         Color::Custom => {
            let hex = self.custom_color.trim();
            let hex = hex.strip_prefix('#').unwrap_or(hex);
            u32::from_str_radix(hex, 16)
               .ok()
               .filter(|_| hex.len() == 6)
               .map_or(MUTED, |rgb| 0xFF00_0000 | rgb)
         },
      }
   }
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   MemberList,
   MessageHeaders,
   MemberUpdate,
   UserUpdate,
}

#[derive(PartialEq)]
struct Known {
   username: String,
   /// A display name or a nickname differs from the username.
   differs:  bool,
}

#[derive(Default)]
struct State {
   hooks:   Vec<Subscription>,
   members: Option<Decorator>,
   headers: Option<Decorator>,
   users:   HashMap<u64, Known>,
   loading: HashSet<u64>,
   /// Whether an event left a person a nickname, in each server it told of.
   /// The cache holds that only a moment later.
   nicked:  HashMap<u64, HashMap<u64, bool>>,
   style:   Style,
   argb:    u32,
   always:  bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

/// Phoenix stores people and their nicknames a moment after it first draws them.
const RETRIES_MS: [u32; 3] = [3000, 10_000, 30_000];
const MAX_USERS: usize = 20_000;

impl State {
   fn invalidate(&self, user: Option<u64>) {
      for decorator in [&self.members, &self.headers].into_iter().flatten() {
         decorator.invalidate(user);
      }
   }

   fn show(&mut self, place: Hook, enabled: bool) {
      let (slot, decoration) = match place {
         Hook::MessageHeaders => (&mut self.headers, Decoration::AuthorName),
         _ => (&mut self.members, Decoration::MemberName),
      };
      if !enabled {
         *slot = None;
      } else if slot.is_none() {
         // Below other decorators' 0, so the username sits right after the name.
         match decorate(place.into(), decoration.name(), -1) {
            Ok(decorator) => *slot = Some(decorator),
            Err(err) => {
               write(
                  Level::Warn,
                  &format!("{} names are off: {err:?}", decoration.name()),
               )
            },
         }
      }
   }

   fn apply(&mut self, options: &Options) {
      // Only Desktop Phoenix on Windows and Linux draws text in message
      // headers.
      let headers = matches!(running_on(), Platform::Windows | Platform::Linux);
      self.show(Hook::MessageHeaders, headers && options.message_headers);
      self.show(Hook::MemberList, options.member_list);
      self.style = options.style;
      self.argb = options.argb();
      self.always = options.always;
      self.invalidate(None);
   }

   /// Notes what an event says of `user`'s nickname in `guild`.
   fn nick(&mut self, user: u64, guild: u64, nicked: bool) {
      if self.nicked.len() >= MAX_USERS {
         self.nicked.clear();
      }
      self.nicked.entry(user).or_default().insert(guild, nicked);
   }

   /// Whether `user` has a nickname in any server, where the cache holds one
   /// in `stored`.
   fn nicknamed(&self, user: u64, stored: &[u64]) -> bool {
      let told = self.nicked.get(&user);
      told.is_some_and(|told| told.values().any(|&nicked| nicked))
         || stored
            .iter()
            .any(|guild| !told.is_some_and(|told| told.contains_key(guild)))
   }

   /// Looks `user` up again, since a new name or nickname changes what to show.
   fn forget(&mut self, user: u64) {
      if self.users.remove(&user).is_some() {
         self.loading.remove(&user);
         self.invalidate(Some(user));
      }
   }
}

fn text(cell: &Cell) -> Option<String> {
   match cell {
      Cell::Text(text) => Some(text.clone()),
      Cell::Blob(bytes) => String::from_utf8(bytes.clone()).ok(),
      _ => None,
   }
}

fn column(rows: &Rows, row: usize, name: &str) -> Option<String> {
   let at = rows.columns.iter().position(|column| column == name)?;
   text(rows.rows.get(row)?.get(at)?)
}

/// What the cache holds on `user`. Right after the first login the store is not
/// there yet, so a failed read counts as a user not stored yet. Member keys are
/// `guild:user`, so a nickname is looked up in each server instead of scanning
/// the whole table.
async fn cached(user: u64) -> Option<Known> {
   let rows = sql(
      "SELECT json_extract(CAST(v AS TEXT), '$.username') AS username, \
       json_extract(CAST(v AS TEXT), '$.global_name') AS global_name, \
       (SELECT group_concat(g.k) FROM guilds g JOIN members m ON m.k = g.k || ':' || u.k \
       WHERE json_extract(CAST(m.v AS TEXT), '$.nick') IS NOT NULL) AS nicked \
       FROM users u WHERE k = ? LIMIT 1"
         .to_owned(),
      vec![format!("{user:020}")],
   )
   .await
   .ok()?;
   let username = column(&rows, 0, "username")?;
   let stored = column(&rows, 0, "nicked")
      .unwrap_or_default()
      .split(',')
      .filter_map(|guild| guild.parse().ok())
      .collect::<Vec<u64>>();
   let differs = column(&rows, 0, "global_name")
      .is_some_and(|name| !name.eq_ignore_ascii_case(&username))
      || STATE.with_borrow(|state| state.nicknamed(user, &stored));
   Some(Known { username, differs })
}

async fn load(user: u64) {
   let mut waits = RETRIES_MS.into_iter();
   loop {
      if let Some(known) = cached(user).await {
         let differs = known.differs;
         STATE.with_borrow_mut(|state| {
            if state.users.get(&user) == Some(&known) {
               return;
            }
            if state.users.len() >= MAX_USERS {
               state.users.clear();
            }
            state.users.insert(user, known);
            state.invalidate(Some(user));
         });
         if differs {
            return;
         }
      }
      let Some(wait) = waits.next() else {
         return;
      };
      sleep(wait).await;
   }
}

struct ShowMeYourName;

#[sunbird_sdk::plugin(
   grants: [gateway],
   description: "Shows people's usernames next to their nicknames and display names",
   version: "0.2.1",
   author: "vimjoyer",
   tags: Hook,
   settings: Options,
)]
impl Plugin for ShowMeYourName {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let mut hooks = Vec::new();
      for (hook, event) in [
         (Hook::MemberUpdate, Event::GuildMemberUpdate),
         (Hook::UserUpdate, Event::UserUpdate),
      ] {
         match subscribe(hook.into(), event.name(), all) {
            Ok(subscription) => hooks.push(subscription),
            Err(err) => {
               write(
                  Level::Warn,
                  &format!("{} is not tracked: {err:?}", event.name()),
               )
            },
         }
      }
      let options = Options::load();
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.apply(&options);
      });
      Ok(())
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      let user = match tag {
         Hook::MemberUpdate => json.get("user").and_then(|user| user.get("id")),
         _ => json.get("id"),
      };
      let Some(user) = user.and_then(|id| id.unsigned()) else {
         return;
      };
      let nick = matches!(tag, Hook::MemberUpdate)
         .then(|| {
            let guild = json.get("guild_id")?.unsigned()?;
            Some((guild, json.get("nick")?.text().is_some()))
         })
         .flatten();
      STATE.with_borrow_mut(|state| {
         if let Some((guild, nicked)) = nick {
            state.nick(user, guild, nicked);
         }
         state.forget(user);
      });
   }

   fn render(tag: Hook, id: u64) -> Option<Rendered> {
      let (text, argb) = STATE.with_borrow_mut(|state| {
         let Some(known) = state.users.get(&id) else {
            if state.loading.insert(id) {
               defer(tag.into(), id);
            }
            return None;
         };
         if !known.differs && !state.always {
            return None;
         }
         let name = &known.username;
         let text = match state.style {
            Style::Plain => name.clone(),
            Style::At => format!("@{name}"),
            Style::Parens => format!("({name})"),
            Style::Dot => format!("· {name}"),
         };
         Some((text, state.argb))
      })?;
      Some(Rendered {
         pieces: vec![Piece {
            text,
            color: Some(argb),
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }

   async fn deferred(_tag: Hook, id: u64) {
      load(id).await;
      STATE.with_borrow_mut(|state| state.loading.remove(&id));
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| state.apply(&options));
   }
}
