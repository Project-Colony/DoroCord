use std::{
   cell::RefCell,
   collections::HashMap,
};

use sunbird::plugin::{
   discord::get,
   host::{
      defer,
      now,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   stores::{
      Cell,
      sql,
   },
   ui::{
      Decorator,
      Glyph,
      GlyphArt,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::{
   Decoration,
   USER_SETTINGS,
   UserSettings,
};

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Tooltip,
   Paused,
}

const ONLINE: u32 = 0xFF23A55A;
const OFFLINE: u32 = 0xFF80848E;
const PAUSED: u32 = 0xFFF0B232;
const DOT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="7"/></svg>"#;
const RING: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill-rule="evenodd" d="M12 5a7 7 0 1 0 0 14a7 7 0 1 0 0-14zm0 2.6a4.4 4.4 0 1 1 0 8.8a4.4 4.4 0 1 1 0-8.8z"/></svg>"#;

const NBSP: char = '\u{a0}';

const SEPARATORS: [(&str, char); 23] = [
   ("fr", NBSP),
   ("cs", NBSP),
   ("fi", NBSP),
   ("hu", NBSP),
   ("no", NBSP),
   ("pl", NBSP),
   ("ru", NBSP),
   ("sv", NBSP),
   ("uk", NBSP),
   ("bg", NBSP),
   ("da", '.'),
   ("de", '.'),
   ("el", '.'),
   ("es", '.'),
   ("hr", '.'),
   ("id", '.'),
   ("it", '.'),
   ("lt", '.'),
   ("nl", '.'),
   ("pt", '.'),
   ("ro", '.'),
   ("tr", '.'),
   ("vi", '.'),
];

/// How long the counts are kept before a tooltip asks for them again.
const FRESH_MS: u64 = 5 * 60_000;
/// The most servers `/users/@me/guilds` returns at once.
const PAGE: usize = 200;
/// Administrator and Manage Server.
const MANAGES: u64 = 1 << 3 | 1 << 5;

#[derive(Clone, Default)]
struct Counts {
   members: Option<u64>,
   online:  Option<u64>,
   /// Invites are paused and the account doesn't manage the server. Discord has
   /// a tooltip line of its own for those who do.
   paused:  bool,
}

struct State {
   counts:     HashMap<u64, Counts>,
   /// When `counts` came, 0 before they have.
   fetched_at: u64,
   /// Whether a fetch is running, so tooltips opening meanwhile start none.
   fetching:   bool,
   separator:  Option<char>,
   tooltip:    Vec<Decorator>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State {
      counts:     HashMap::new(),
      fetched_at: 0,
      fetching:   false,
      separator:  None,
      tooltip:    Vec::new(),
   });
}

fn number_of(record: &Value, key: &str) -> Option<u64> {
   record.get(key).and_then(|value| value.unsigned())
}

fn grouped(n: u64, separator: char) -> String {
   let digits = n.to_string();
   let mut out = String::new();
   for (index, digit) in digits.chars().enumerate() {
      if index > 0 && (digits.len() - index).is_multiple_of(3) {
         out.push(separator);
      }
      out.push(digit);
   }
   out
}

fn tooltip_row(guild: u64) -> Option<Rendered> {
   let (counts, separator) = STATE.with_borrow(|state| {
      (
         state.counts.get(&guild).cloned(),
         state.separator.unwrap_or(','),
      )
   });
   let counts = counts?;
   let members = counts.members?;
   let icon = |svg: &str, color: u32| {
      Piece {
         text:  String::new(),
         color: None,
         icons: vec![Glyph {
            art:   GlyphArt::Svg(svg.to_owned()),
            color: Some(color),
            uri:   None,
         }],
      }
   };
   let number = |n: u64, color: u32| {
      Piece {
         text:  grouped(n, separator),
         color: Some(color),
         icons: Vec::new(),
      }
   };
   let mut pieces = Vec::new();
   if let Some(online) = counts.online {
      pieces.push(icon(DOT, ONLINE));
      pieces.push(number(online, ONLINE));
      // A wider gap between the two counts than within each.
      pieces.push(Piece {
         text:  "  ".to_owned(),
         color: None,
         icons: Vec::new(),
      });
   }
   pieces.push(icon(RING, OFFLINE));
   pieces.push(number(members, OFFLINE));
   Some(Rendered { pieces, tint: None })
}

/// A row of its own, since the counts and it are too wide for one line of the
/// tooltip, which stays as wide as the line was before it broke.
fn paused_row(guild: u64) -> Option<Rendered> {
   let paused = STATE.with_borrow(|state| {
      state
         .counts
         .get(&guild)
         .is_some_and(|counts| counts.paused && counts.members.is_some())
   });
   paused.then(|| {
      Rendered {
         pieces: vec![Piece {
            text:  "Invites paused".to_owned(),
            color: Some(PAUSED),
            icons: Vec::new(),
         }],
         tint:   None,
      }
   })
}

/// The account's language, for the thousands separator.
async fn localize() {
   let settings = sql(USER_SETTINGS.to_owned(), Vec::new()).await.ok();
   let locale = settings
      .as_ref()
      .and_then(|rows| rows.rows.first()?.first())
      .and_then(|cell| {
         match cell {
            Cell::Blob(proto) => UserSettings::new(proto).locale(),
            _ => None,
         }
      })
      .unwrap_or_default();
   let language = locale.split('-').next().unwrap_or("");
   let separator = SEPARATORS
      .iter()
      .find(|(key, _)| *key == language)
      .map_or(',', |(_, separator)| *separator);
   STATE.with_borrow_mut(|state| state.separator = Some(separator));
}

/// Whether `guild`, as `/users/@me/guilds` lists it, has invites paused and
/// is not one the account manages.
fn paused(guild: &Value) -> bool {
   let off = guild.get("features").is_some_and(|features| {
      features
         .items()
         .iter()
         .any(|feature| feature.text().as_deref() == Some("INVITES_DISABLED"))
   });
   let owner = guild.get("owner").and_then(|owner| owner.boolean()) == Some(true);
   off && !owner && number_of(guild, "permissions").unwrap_or(0) & MANAGES == 0
}

/// Every server's counts from `/users/@me/guilds`, one request per
/// [`PAGE`] servers, so the first tooltip draws both counts together and the
/// rest draw at once. A `hovered` server Discord leaves out gets an entry with
/// no counts, so its tooltip doesn't ask on every draw.
async fn fetch(hovered: u64) -> Result<(), String> {
   if STATE.with_borrow(|state| state.separator.is_none()) {
      localize().await;
   }
   let mut counts = HashMap::from([(hovered, Counts::default())]);
   let mut after = String::new();
   loop {
      let res = get(format!("/users/@me/guilds?with_counts=true&limit={PAGE}{after}"))
         .await
         .map_err(|err| err.name().to_owned())?;
      if res.status != 200 {
         return Err(format!("HTTP {}", res.status));
      }
      let page = Value::parse(&res.body).ok_or("guild list is not JSON")?.items();
      let mut last = None;
      for guild in &page {
         let Some(id) = guild.get("id").and_then(|id| id.text()) else {
            continue;
         };
         let Ok(id) = id.parse::<u64>() else {
            continue;
         };
         counts.insert(id, Counts {
            members: number_of(guild, "approximate_member_count"),
            online:  number_of(guild, "approximate_presence_count"),
            paused:  paused(guild),
         });
         last = Some(id);
      }
      match last {
         Some(last) if page.len() == PAGE => after = format!("&after={last}"),
         _ => break,
      }
   }
   STATE.with_borrow_mut(|state| {
      state.counts = counts;
      state.fetched_at = now();
      for row in &state.tooltip {
         row.invalidate(None);
      }
   });
   Ok(())
}

struct MemberCount;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [discord_read, gateway],
   description: "Shows how many members a server has, how many are online and whether its invites are \
                 paused, in its tooltip in the server list",
   version: "1.2.2",
   author: "acasamit, MotherSphere, paused invites based on Vencord's ShowHiddenThings by Dolfies",
   tags: Hook,
)]
impl Plugin for MemberCount {
   async fn init() -> Result<(), String> {
      for row in [Hook::Tooltip, Hook::Paused] {
         let decorator = decorate(row.into(), Decoration::ServerTooltip.name(), 0)?;
         STATE.with_borrow_mut(|state| state.tooltip.push(decorator));
      }
      Ok(())
   }

   fn render(tag: Hook, id: u64) -> Option<Rendered> {
      if matches!(tag, Hook::Paused) {
         return paused_row(id);
      }
      let stale = STATE.with_borrow_mut(|state| {
         // A server joined since the last fetch has no entry yet.
         let stale = !state.fetching
            && (!state.counts.contains_key(&id)
               || now().saturating_sub(state.fetched_at) > FRESH_MS);
         state.fetching |= stale;
         stale
      });
      if stale {
         defer(Hook::Tooltip.into(), id);
      }
      tooltip_row(id)
   }

   async fn deferred(_tag: Hook, id: u64) {
      if let Err(err) = fetch(id).await {
         write(Level::Warn, &format!("member-count: {err}"));
      }
      STATE.with_borrow_mut(|state| state.fetching = false);
   }
}
