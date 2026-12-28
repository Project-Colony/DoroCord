//! Spotify's player, through the token Discord holds for the linked account.
//! The token stays in memory and goes to Spotify alone.

use std::cell::RefCell;

use crate::{
   FromJson,
   sunbird::plugin::{
      discord::{
         RequestError,
         get,
      },
      host::{
         current_user,
         now,
      },
      http::{
         Method,
         Request,
         Response,
         fetch,
      },
   },
};

const PLAYER: &str = "https://api.spotify.com/v1/me/player";
/// What a refusal without a `Retry-After` waits.
const RETRY_MS: u32 = 30_000;

/// Why Spotify did not do as asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
   /// Discord started a moment ago: its account or session is not known yet.
   SignedOut,
   NotLinked,
   Offline,
   /// Spotify takes player commands from Premium accounts alone.
   Premium,
   NoDevice,
   /// Too many requests, for this many milliseconds.
   Wait(u32),
   Refused(u16),
}

impl Trouble {
   pub fn text(self) -> String {
      match self {
         Self::SignedOut => "Discord isn't signed in yet".to_owned(),
         Self::NotLinked => {
            "Link your Spotify account under Connections in Discord's settings first".to_owned()
         },
         Self::Offline => "Could not reach Spotify".to_owned(),
         Self::Premium => "Spotify lets only Premium accounts control playback".to_owned(),
         Self::NoDevice => "Spotify is not open on any device. Start a song there first".to_owned(),
         Self::Wait(_) => "Spotify is getting too many requests. Try again in a moment".to_owned(),
         Self::Refused(status) => format!("Spotify refused ({status})"),
      }
   }
}

/// Something with a page on Spotify.
#[derive(Clone, PartialEq, Eq)]
pub struct Linked {
   pub name: String,
   /// None for a file on the user's own disk.
   pub url:  Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Track {
   pub song:    Linked,
   /// Empty for a podcast.
   pub artists: Vec<Linked>,
   /// The album, or the podcast an episode is of.
   pub album:   Option<Linked>,
   pub cover:   Option<String>,
   pub length:  u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
   Off,
   All,
   One,
}

impl Repeat {
   /// What Spotify calls it.
   pub const fn name(self) -> &'static str {
      match self {
         Self::Off => "off",
         Self::All => "context",
         Self::One => "track",
      }
   }

   pub const fn next(self) -> Self {
      match self {
         Self::Off => Self::All,
         Self::All => Self::One,
         Self::One => Self::Off,
      }
   }
}

#[derive(Clone)]
pub struct Player {
   pub track:    Track,
   pub playing:  bool,
   pub shuffle:  bool,
   pub repeat:   Repeat,
   /// In percent, None on a device whose volume Spotify can't set.
   pub volume:   Option<f64>,
   /// How far in it was at `read_at`, both in milliseconds.
   pub progress: u64,
   pub read_at:  u64,
}

impl Player {
   /// How far into the song it is now.
   pub fn position(&self) -> u64 {
      let since = if self.playing {
         now().saturating_sub(self.read_at)
      } else {
         0
      };
      (self.progress + since).min(self.track.length)
   }

   /// Moves it to `progress` milliseconds in, as of now.
   pub fn seek(&mut self, progress: u64) {
      self.progress = progress;
      self.read_at = now();
   }
}

#[derive(sunbird_sdk::FromJson)]
struct Answer {
   is_playing:    bool,
   progress_ms:   Option<u64>,
   shuffle_state: Option<bool>,
   repeat_state:  Option<String>,
   device:        Option<Device>,
   item:          Option<Item>,
}

#[derive(sunbird_sdk::FromJson)]
struct Device {
   volume_percent:  Option<f64>,
   supports_volume: Option<bool>,
}

#[derive(sunbird_sdk::FromJson)]
struct Item {
   name:          String,
   duration_ms:   u64,
   external_urls: Option<Urls>,
   artists:       Option<Vec<Page>>,
   album:         Option<Page>,
   show:          Option<Page>,
   images:        Option<Vec<Image>>,
}

/// An album, an artist or a podcast.
#[derive(sunbird_sdk::FromJson)]
struct Page {
   name:          String,
   external_urls: Option<Urls>,
   images:        Option<Vec<Image>>,
}

#[derive(sunbird_sdk::FromJson)]
struct Urls {
   spotify: Option<String>,
}

#[derive(sunbird_sdk::FromJson)]
struct Image {
   url: String,
}

fn linked(name: String, urls: Option<Urls>) -> Linked {
   Linked {
      name,
      url: urls.and_then(|urls| urls.spotify),
   }
}

impl From<Item> for Track {
   fn from(item: Item) -> Self {
      let mut album = item.album.or(item.show);
      // Spotify lists the largest picture first.
      let cover = album
         .as_mut()
         .and_then(|album| album.images.take())
         .into_iter()
         .chain(item.images)
         .flatten()
         .map(|image| image.url)
         .next();
      Self {
         song: linked(item.name, item.external_urls),
         artists: item
            .artists
            .unwrap_or_default()
            .into_iter()
            .map(|artist| linked(artist.name, artist.external_urls))
            .collect(),
         album: album.map(|album| linked(album.name, album.external_urls)),
         cover,
         length: item.duration_ms,
      }
   }
}

#[derive(sunbird_sdk::FromJson)]
struct Connection {
   #[json(rename = "type")]
   kind:         String,
   id:           String,
   access_token: Option<String>,
}

#[derive(sunbird_sdk::FromJson)]
struct Fresh {
   access_token: String,
}

/// The Spotify account linked to Discord account `user`, and its token.
#[derive(Clone)]
struct Link {
   user:  u64,
   id:    String,
   token: String,
}

thread_local! {
   static LINK: RefCell<Option<Link>> = const { RefCell::new(None) };
}

/// Forgets the token, as when another Discord account comes to the front.
pub fn forget() {
   LINK.set(None);
}

async fn asked(path: String) -> Result<String, Trouble> {
   let response = get(path).await.map_err(|err| {
      match err {
         RequestError::NoSessionYet => Trouble::SignedOut,
         _ => Trouble::Offline,
      }
   })?;
   match response.status {
      200 => Ok(response.body),
      // Discord could not renew it: the link is gone or was revoked.
      400 | 401 | 403 | 404 => Err(Trouble::NotLinked),
      _ => Err(Trouble::Offline),
   }
}

/// A token Discord renewed for Spotify account `id`.
async fn renewed(id: &str) -> Result<String, Trouble> {
   let body = asked(format!("/users/@me/connections/spotify/{id}/access-token")).await?;
   Ok(Fresh::parse(&body).ok_or(Trouble::Offline)?.access_token)
}

/// The token in memory, else the one Discord has, `stale` being one Spotify
/// refused.
async fn token(stale: Option<&str>) -> Result<String, Trouble> {
   let user = current_user().ok_or(Trouble::SignedOut)?;
   let known = LINK
      .with_borrow(Clone::clone)
      .filter(|link| link.user == user);
   let link = match known {
      Some(link) if stale != Some(link.token.as_str()) => return Ok(link.token),
      Some(link) => {
         Link {
            token: renewed(&link.id).await?,
            ..link
         }
      },
      None => {
         let body = asked("/users/@me/connections".to_owned()).await?;
         let spotify = Vec::<Connection>::parse(&body)
            .ok_or(Trouble::Offline)?
            .into_iter()
            .find(|connection| connection.kind == "spotify")
            .ok_or(Trouble::NotLinked)?;
         let token = match spotify.access_token.filter(|token| !token.is_empty()) {
            Some(token) => token,
            None => renewed(&spotify.id).await?,
         };
         Link {
            user,
            id: spotify.id,
            token,
         }
      },
   };
   // Requests go out as the account in front, which may have changed.
   if current_user() != Some(user) {
      return Err(Trouble::Offline);
   }
   let token = link.token.clone();
   LINK.set(Some(link));
   Ok(token)
}

async fn send(method: Method, url: &str, token: &str) -> Result<Response, Trouble> {
   let mut headers = vec![
      ("Authorization".to_owned(), format!("Bearer {token}")),
      // Without one the request would name DoroCord.
      ("User-Agent".to_owned(), "Mozilla/5.0".to_owned()),
   ];
   if !matches!(method, Method::Get) {
      headers.push(("Content-Length".to_owned(), "0".to_owned()));
   }
   fetch(Request {
      method,
      url: url.to_owned(),
      headers,
      body: None,
   })
   .await
   .map_err(|_| Trouble::Offline)
}

async fn call(method: Method, path: &str) -> Result<Response, Trouble> {
   let url = format!("{PLAYER}{path}");
   let first = token(None).await?;
   let mut response = send(method, &url, &first).await?;
   if response.status == 401 {
      let renewed = token(Some(&first)).await?;
      response = send(method, &url, &renewed).await?;
   }
   match response.status {
      200..=299 => Ok(response),
      403 if String::from_utf8_lossy(&response.body).contains("PREMIUM_REQUIRED") => {
         Err(Trouble::Premium)
      },
      404 => Err(Trouble::NoDevice),
      429 => {
         let wait = response
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("retry-after"))
            .and_then(|(_, seconds)| seconds.trim().parse::<u32>().ok())
            .map_or(RETRY_MS, |seconds| seconds.saturating_mul(1000));
         Err(Trouble::Wait(wait))
      },
      status => Err(Trouble::Refused(status)),
   }
}

/// What Spotify plays, `None` when nothing is open.
pub async fn player() -> Result<Option<Player>, Trouble> {
   let response = call(Method::Get, "?additional_types=track,episode").await?;
   let read_at = now();
   let body = String::from_utf8_lossy(&response.body);
   // 204, with no body, when no device is active.
   let Some(answer) = Answer::parse(&body) else {
      return Ok(None);
   };
   // An advertisement has no item.
   let Some(item) = answer.item else {
      return Ok(None);
   };
   Ok(Some(Player {
      track: item.into(),
      playing: answer.is_playing,
      shuffle: answer.shuffle_state.unwrap_or(false),
      repeat: match answer.repeat_state.as_deref() {
         Some("context") => Repeat::All,
         Some("track") => Repeat::One,
         _ => Repeat::Off,
      },
      volume: answer
         .device
         .filter(|device| device.supports_volume != Some(false))
         .and_then(|device| device.volume_percent),
      progress: answer.progress_ms.unwrap_or(0),
      read_at,
   }))
}

/// Something the player can be told to do.
#[derive(Clone, Copy)]
pub enum Order {
   Play,
   Pause,
   Next,
   Previous,
   Shuffle(bool),
   Repeat(Repeat),
   /// To this many milliseconds in.
   Seek(u64),
   /// In percent.
   Volume(u8),
}

pub async fn order(order: Order) -> Result<(), Trouble> {
   let (method, path) = match order {
      Order::Play => (Method::Put, "/play".to_owned()),
      Order::Pause => (Method::Put, "/pause".to_owned()),
      Order::Next => (Method::Post, "/next".to_owned()),
      Order::Previous => (Method::Post, "/previous".to_owned()),
      Order::Shuffle(on) => (Method::Put, format!("/shuffle?state={on}")),
      Order::Repeat(repeat) => (Method::Put, format!("/repeat?state={}", repeat.name())),
      Order::Seek(to) => (Method::Put, format!("/seek?position_ms={to}")),
      Order::Volume(percent) => (Method::Put, format!("/volume?volume_percent={percent}")),
   };
   call(method, &path).await.map(drop)
}
