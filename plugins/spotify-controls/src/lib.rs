//! A Spotify player above the account row, and `/track`, `/album` and
//! `/artist` to share what it plays.

mod spotify;

use std::{
   cell::RefCell,
   collections::VecDeque,
};

use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   commands::{
      Command,
      CommandOption,
      CommandShape,
      Invocation,
      OptionValue,
      Outcome,
      declare_command,
   },
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::{
      current_user,
      defer,
      now,
      sleep,
   },
   log::{
      Level,
      write,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Align,
      Button,
      ButtonStyle,
      Component,
      Dialog,
      DialogSize,
      Image,
      Mounted,
      Node,
      Panel,
      PanelButton,
      PanelProgress,
      Slider,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      UserPanel,
      add_user_panel,
      copy,
      open_dialog,
      open_image,
      open_url,
      toast,
   },
};

use crate::spotify::{
   Order,
   Player,
   Repeat,
   Track,
   Trouble,
};

/// How often Spotify is asked while it plays, and while it does not.
const PLAYING_MS: u32 = 15_000;
const QUIET_MS: u32 = 30_000;
/// How often to look for the account while Discord starts.
const SIGN_IN_MS: u32 = 1000;
/// How often Discord is asked again for a linked account without one.
const UNLINKED_MS: u32 = 300_000;
/// How long Spotify takes to report what it was just told.
const SETTLE_MS: u32 = 1000;
/// A slider sends every step of a drag, and only where it stops counts.
const DRAG_MS: u32 = 400;
/// How long a paused player stays.
const PAUSED_MS: u64 = 300_000;
/// Previous goes back to the start of a song that is further in than this, as
/// Spotify's own button does.
const RESTART_MS: u64 = 3_000;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Start,
   Shuffle,
   Previous,
   Toggle,
   Next,
   Repeat,
   More,
   Dialog,
   Position,
   Volume,
   Open,
   CopySong,
   CopyAlbum,
   CopyArtists,
   Cover,
   ShareTrack,
   ShareAlbum,
   ShareArtist,
}

#[derive(sunbird_sdk::ToJson)]
struct Message<'a> {
   content: &'a str,
}

#[derive(sunbird_sdk::FromJson)]
struct Refusal {
   message: String,
}

/// A `/track`, `/album` or `/artist` to answer in `channel` as account `me`.
struct Share {
   tag:     Hook,
   message: String,
   channel: u64,
   me:      u64,
}

#[derive(Default)]
struct State {
   panel:    Option<UserPanel>,
   commands: Vec<Command>,
   player:   Option<Player>,
   /// Since when the player is paused.
   paused:   Option<u64>,
   /// The running loop, raised to end it and start another.
   turn:     u32,
   /// The last slider step, so an earlier one of the same drag is dropped.
   drag:     u32,
   /// Whether a slider was dragged and Spotify has yet to answer.
   sliding:  bool,
   /// The More dialog, the song it is about and its position slider.
   dialog:   Option<(Mounted, Track, Option<Node>)>,
   /// What `deferred` has yet to send.
   shares:   VecDeque<Share>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

/// `m:ss`, or `h:mm:ss` for a long podcast.
fn clock(ms: u64) -> String {
   let seconds = ms / 1000;
   let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
   if hours > 0 {
      format!("{hours}:{minutes:02}:{seconds:02}")
   } else {
      format!("{minutes}:{seconds:02}")
   }
}

fn icon(shapes: &str) -> Icon {
   Icon::Svg(format!(
      r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{shapes}</svg>"#
   ))
}

const PLAY: &str = r#"<path d="M7 4.5v15L19.5 12z"/>"#;
const PAUSE: &str = r#"<path d="M6 5h4v14H6zM14 5h4v14h-4z"/>"#;
const NEXT: &str = r#"<path d="M5 5v14l10-7zM16 5h3v14h-3z"/>"#;
const PREVIOUS: &str = r#"<path d="M19 5v14L9 12zM5 5h3v14H5z"/>"#;
const SHUFFLE: &str = r##"<path fill="none" stroke="#000" stroke-width="2" d="M3 7h4l9 10h3M3 17h4l3-3.3M13 10.3L16 7h3"/><path d="M18 3.5v7L22 7zM18 13.5v7l4-3.5z"/>"##;
const REPEAT: &str = r##"<path fill="none" stroke="#000" stroke-width="2" d="M5 12V9q0-2 2-2h10M19 12v3q0 2-2 2H7"/><path d="M16 3.5v7L20.5 7zM8 13.5v7L3.5 17z"/>"##;
const ONE: &str = r#"<path d="M11.2 9.5h1.9v5h-1.9z"/>"#;
const MORE: &str = r#"<path d="M4 10h4v4H4zM10 10h4v4h-4zM16 10h4v4h-4z"/>"#;

fn names(of: &[spotify::Linked]) -> String {
   of.iter()
      .map(|linked| linked.name.as_str())
      .collect::<Vec<_>>()
      .join(", ")
}

/// Who made `track` over what it is on.
fn credits(track: &Track) -> String {
   let album = track.album.as_ref().map(|album| album.name.clone());
   [Some(names(&track.artists)), album]
      .into_iter()
      .flatten()
      .filter(|line| !line.is_empty())
      .collect::<Vec<_>>()
      .join("\n")
}

#[expect(
   clippy::cast_precision_loss,
   reason = "a song's length in milliseconds fits an f32 closely enough for a bar"
)]
fn part(position: u64, length: u64) -> f32 {
   position as f32 / length.max(1) as f32
}

fn drawn(player: &Player) -> Panel {
   let button = |tag: Hook, label: &str, shapes: &str, active| {
      PanelButton {
         tag: tag.into(),
         label: label.to_owned(),
         icon: Some(icon(shapes)),
         active,
      }
   };
   let position = player.position();
   Panel {
      image:    player.track.cover.clone(),
      title:    player.track.song.name.clone(),
      subtitle: credits(&player.track),
      progress: Some(PanelProgress {
         value: part(position, player.track.length),
         start: clock(position),
         end:   clock(player.track.length),
      }),
      buttons:  vec![
         button(Hook::Shuffle, "Shuffle", SHUFFLE, player.shuffle),
         button(Hook::Previous, "Previous", PREVIOUS, false),
         if player.playing {
            button(Hook::Toggle, "Pause", PAUSE, false)
         } else {
            button(Hook::Toggle, "Play", PLAY, false)
         },
         button(Hook::Next, "Next", NEXT, false),
         match player.repeat {
            Repeat::Off => button(Hook::Repeat, "Repeat", REPEAT, false),
            Repeat::All => button(Hook::Repeat, "Repeat", REPEAT, true),
            Repeat::One => button(Hook::Repeat, "Repeat", &format!("{REPEAT}{ONE}"), true),
         },
         button(Hook::More, "More", MORE, false),
      ],
   }
}

fn draw() {
   STATE.with_borrow(|state| {
      let Some(panel) = &state.panel else {
         return;
      };
      let shown = state.player.as_ref().filter(|player| {
         player.playing
            || state
               .paused
               .is_none_or(|since| now().saturating_sub(since) < PAUSED_MS)
      });
      panel.update(shown.map(drawn).as_ref());
      // The song must not pull the slider out of a hand.
      if !state.sliding
         && let (Some((_, track, Some(slider))), Some(player)) = (&state.dialog, &state.player)
         && player.track == *track
      {
         let _ = slider.update_slider(&position(player));
      }
   });
}

/// Asks Spotify what plays.
async fn read() -> Result<(), Trouble> {
   let user = current_user();
   let answer = spotify::player().await;
   if current_user() != user {
      // The other account's song.
      return Err(Trouble::Offline);
   }
   STATE.with_borrow_mut(|state| {
      match answer {
         Ok(player) => {
            state.paused = match &player {
               Some(player) if !player.playing => state.paused.or_else(|| Some(now())),
               _ => None,
            };
            state.player = player;
            Ok(())
         },
         // What was read last still holds.
         Err(trouble @ Trouble::Wait(_)) => Err(trouble),
         Err(trouble) => {
            state.player = None;
            Err(trouble)
         },
      }
   })
}

fn current(turn: u32) -> bool {
   STATE.with_borrow(|state| state.turn == turn)
}

/// Keeps the panel up to date until another loop takes over.
async fn run(turn: u32) {
   while current(turn) {
      let wait = match read().await {
         Ok(()) => {
            STATE.with_borrow(|state| {
               state
                  .player
                  .as_ref()
                  .filter(|player| player.playing)
                  .map_or(QUIET_MS, |player| {
                     let left = player.track.length - player.position();
                     u32::try_from(left)
                        .unwrap_or(PLAYING_MS)
                        .saturating_add(SETTLE_MS)
                        .min(PLAYING_MS)
                  })
            })
         },
         Err(Trouble::Wait(ms)) => ms.max(1000),
         Err(Trouble::SignedOut) => SIGN_IN_MS,
         Err(Trouble::NotLinked) => UNLINKED_MS,
         Err(_) => QUIET_MS,
      };
      let due = now() + u64::from(wait);
      while current(turn) {
         draw();
         let left = due.saturating_sub(now());
         if left == 0 {
            break;
         }
         let playing = STATE.with_borrow(|state| {
            let player = state.player.as_ref().filter(|player| player.playing)?;
            Some(1000 - player.position() % 1000)
         });
         // Never long, since a loop ends only when it wakes up.
         let step = playing.unwrap_or_else(|| QUIET_MS.into()).min(left);
         sleep(u32::try_from(step).unwrap_or(QUIET_MS).max(20)).await;
      }
   }
}

/// Starts the loop over, `after` this many milliseconds.
async fn restart(after: u32) {
   let turn = STATE.with_borrow_mut(|state| {
      state.turn = state.turn.wrapping_add(1);
      // Without a panel there is nothing to keep up to date: the commands ask
      // by themselves.
      state.panel.is_some().then_some(state.turn)
   });
   if let Some(turn) = turn {
      sleep(after).await;
      run(turn).await;
   }
}

/// Sends `order`, and on success shows `change` before Spotify confirms it.
async fn tell(order: Order, change: impl FnOnce(&mut Player)) {
   let drag = STATE.with_borrow(|state| state.drag);
   let told = spotify::order(order).await;
   STATE.with_borrow_mut(|state| {
      // A drag that went on meanwhile has yet to be told.
      state.sliding &= state.drag != drag;
      if told.is_ok()
         && let Some(player) = &mut state.player
      {
         change(player);
      }
   });
   draw();
   match told {
      Ok(()) => restart(SETTLE_MS).await,
      Err(trouble) => toast(&trouble.text()),
   }
}

fn text(value: &str, style: TextStyle) -> Result<Node, UiError> {
   Node::create(
      Hook::Dialog.into(),
      &Component::Text(Text {
         value: value.to_owned(),
         style,
         color: None,
      }),
   )
}

const fn slider(max: f32, value: f32) -> Slider {
   Slider {
      min: 0.0,
      max,
      step: 1.0,
      value,
      marks: Vec::new(),
   }
}

/// How far `player` is, in seconds.
#[expect(clippy::cast_precision_loss, reason = "seconds of a song fit an f32")]
fn position(player: &Player) -> Slider {
   slider(
      (player.track.length / 1000).max(1) as f32,
      (player.position() / 1000) as f32,
   )
}

/// What the panel has no room for: the sliders, the links and the cover. Comes
/// with the position slider, to move along.
#[expect(clippy::cast_possible_truncation, reason = "percents fit an f32")]
fn details(player: &Player) -> Result<(Mounted, Option<Node>), UiError> {
   let track = &player.track;
   let root = Node::create(
      Hook::Dialog.into(),
      &Component::Column(Stack {
         gap:   Space::Md,
         align: Align::Stretch,
         wrap:  false,
      }),
   )?;
   if let Some(cover) = &track.cover {
      let image = Component::Image(Image {
         url:    cover.clone(),
         width:  160,
         height: 160,
      });
      root.insert(&Node::create(Hook::Dialog.into(), &image)?, None);
   }
   root.insert(&text(&credits(track), TextStyle::Body)?, None);
   // A build without Discord's slider goes without.
   let position = Node::create_slider(Hook::Position.into(), &position(player)).ok();
   let volume = player.volume.and_then(|volume| {
      Node::create_slider(Hook::Volume.into(), &slider(100.0, volume as f32)).ok()
   });
   for (label, slider) in [("Position in seconds", &position), ("Volume", &volume)] {
      if let Some(slider) = slider {
         root.insert(&text(label, TextStyle::Label)?, None);
         root.insert(slider, None);
      }
   }
   let has_url = |linked: &spotify::Linked| linked.url.is_some();
   let row = Node::create(
      Hook::Dialog.into(),
      &Component::Row(Stack {
         gap:   Space::Sm,
         align: Align::Start,
         wrap:  true,
      }),
   )?;
   for (tag, label, there) in [
      (Hook::Open, "Open on Spotify", has_url(&track.song)),
      (Hook::CopySong, "Copy Song Link", has_url(&track.song)),
      (
         Hook::CopyAlbum,
         "Copy Album Link",
         track.album.as_ref().is_some_and(has_url),
      ),
      (
         Hook::CopyArtists,
         if track.artists.len() > 1 {
            "Copy Artist Links"
         } else {
            "Copy Artist Link"
         },
         track.artists.iter().any(has_url),
      ),
      (Hook::Cover, "View Cover", track.cover.is_some()),
   ] {
      if there {
         let button = Component::Button(Button {
            label:    label.to_owned(),
            icon:     None,
            style:    ButtonStyle::Secondary,
            active:   false,
            disabled: false,
         });
         row.insert(&Node::create(tag.into(), &button)?, None);
      }
   }
   root.insert(&row, None);
   let dialog = open_dialog(
      &Dialog {
         title:    track.song.name.clone(),
         subtitle: None,
         size:     DialogSize::Small,
      },
      &root,
      None,
   )?;
   Ok((dialog, position))
}

fn copy_link(link: Option<String>) {
   if let Some(link) = link {
      copy(&link);
      toast("Copied");
   }
}

/// A press on one of the dialog's buttons, on the `track` it shows.
fn pressed_on(tag: Hook, track: Track) {
   let done = match tag {
      Hook::Open => track.song.url.map_or(Ok(()), |url| open_url(&url)),
      Hook::Cover => track.cover.map_or(Ok(()), |cover| open_image(&cover)),
      Hook::CopyAlbum => {
         copy_link(track.album.and_then(|album| album.url));
         Ok(())
      },
      Hook::CopyArtists => {
         let links = track
            .artists
            .into_iter()
            .filter_map(|artist| artist.url)
            .collect::<Vec<_>>();
         copy_link(Some(links.join("\n")));
         Ok(())
      },
      _ => {
         copy_link(track.song.url);
         Ok(())
      },
   };
   if let Err(err) = done {
      toast(&format!("Could not open it: {}", err.name()));
   }
}

/// A slider of the dialog moved to `value`, on the `track` it shows.
#[expect(
   clippy::cast_possible_truncation,
   clippy::cast_sign_loss,
   reason = "the slider's own bounds, all small and never negative"
)]
async fn dragged(tag: Hook, value: &str, track: Track) {
   let Ok(value) = value.parse::<f64>() else {
      return;
   };
   let drag = STATE.with_borrow_mut(|state| {
      state.drag = state.drag.wrapping_add(1);
      state.sliding = true;
      state.drag
   });
   sleep(DRAG_MS).await;
   let (last, same) = STATE.with_borrow(|state| {
      let same = state
         .player
         .as_ref()
         .is_some_and(|player| player.track == track);
      (state.drag == drag, same)
   });
   if !last {
      return;
   }
   if tag == Hook::Volume {
      let percent = value as u8;
      tell(Order::Volume(percent), |player| {
         player.volume = Some(f64::from(percent));
      })
      .await;
   } else if same {
      let to = value as u64 * 1000;
      tell(Order::Seek(to), |player| player.seek(to)).await;
   } else {
      STATE.with_borrow_mut(|state| state.sliding = false);
      toast("Spotify plays another song by now");
   }
}

/// The `/track`, `/album` or `/artist` link, or why there is none.
async fn link(tag: Hook) -> Result<String, String> {
   // What the panel shows may be a song behind, and a sent link stays.
   read().await.map_err(Trouble::text)?;
   let track = STATE
      .with_borrow(|state| state.player.as_ref().map(|player| player.track.clone()))
      .ok_or("Nothing is playing on Spotify")?;
   let linked = match tag {
      Hook::ShareAlbum => track.album,
      Hook::ShareArtist => track.artists.into_iter().next(),
      _ => Some(track.song),
   };
   linked
      .ok_or("A podcast has no artist to share")?
      .url
      .ok_or_else(|| "That is a file of yours, which has no page on Spotify".to_owned())
}

async fn post(share: Share) -> Result<(), String> {
   let link = link(share.tag).await?;
   // Requests go out as whichever account is in front.
   if current_user() != Some(share.me) {
      return Err("You switched accounts, so nothing was sent".to_owned());
   }
   let text = format!("{} {link}", share.message.trim());
   let message = Message {
      content: text.trim_start(),
   };
   let response = send(Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{}/messages", share.channel),
      body:   Some(message.to_json()),
   })
   .await
   .map_err(|_| "Discord didn't answer, so the link may not have been sent")?;
   if (200..300).contains(&response.status) {
      return Ok(());
   }
   Err(match Refusal::parse(&response.body) {
      Some(refusal) => format!("Discord refused it: {}", refusal.message),
      None => format!("Discord refused it ({})", response.status),
   })
}

fn share(tag: Hook, name: &str, what: &str) -> Option<Command> {
   let message = CommandOption {
      name: "message".to_owned(),
      description: "Text to send before the link".to_owned(),
      ..Default::default()
   };
   declare_command(
      tag.into(),
      name,
      &format!("Sends a link to the {what} Spotify is playing"),
      None,
      &CommandShape::Options(vec![message]),
   )
   .inspect_err(|err| write(Level::Warn, &format!("no /{name}: {err:?}")))
   .ok()
}

struct SpotifyControls;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [discord_write, http],
   description: "Puts a Spotify player above your account, and adds /track, /album and /artist to \
                 send a link to what you are playing. Asks api.spotify.com with the Spotify account \
                 linked to your Discord. The buttons need Spotify Premium. A paused player goes away \
                 after 5 minutes (Desktop)",
   version: "0.1.2",
   // The first loader with the open-image WIT function.
   min_sunbird: "2026.12.20.1607",
   author: "MotherSphere, based on Vencord's SpotifyControls by Ven, afn, KraXen72, Av32000 and \
            nin0dev, and SpotifyShareCommands by katlyn",
   tags: Hook,
)]
impl Plugin for SpotifyControls {
   async fn init() -> Result<(), String> {
      let panel = add_user_panel(None)
         .inspect_err(|err| {
            write(
               Level::Warn,
               &format!("the player can't be shown, only the commands work: {err:?}"),
            );
         })
         .ok();
      let commands = [
         share(Hook::ShareTrack, "track", "song"),
         share(Hook::ShareAlbum, "album", "album of the song"),
         share(Hook::ShareArtist, "artist", "artist of the song"),
      ];
      STATE.with_borrow_mut(|state| {
         state.panel = panel;
         state.commands = commands.into_iter().flatten().collect();
      });
      defer(Hook::Start.into(), 0);
      Ok(())
   }

   async fn deferred(tag: Hook, _id: u64) {
      if tag == Hook::Start {
         restart(0).await;
      } else if let Some(share) = STATE.with_borrow_mut(|state| state.shares.pop_front())
         && let Err(why) = post(share).await
      {
         toast(&why);
      }
   }

   async fn account_switched(_user: u64) {
      spotify::forget();
      STATE.with_borrow_mut(|state| {
         state.player = None;
         state.paused = None;
         state.dialog = None;
      });
      draw();
      restart(0).await;
   }

   async fn ui_event(tag: Hook, event: Event, _place: Place) {
      let shown =
         STATE.with_borrow(|state| state.dialog.as_ref().map(|(_, track, _)| track.clone()));
      match (event, shown) {
         (Event::Dismissed, _) => STATE.with_borrow_mut(|state| state.dialog = None),
         (Event::Input(value), Some(track)) => dragged(tag, &value, track).await,
         (Event::Press, shown) => pressed(tag, shown).await,
         _ => {},
      }
   }

   async fn invoked(tag: Hook, invocation: Invocation, place: Place) -> Outcome {
      let (Some(channel), Some(me)) = (place.channel, current_user()) else {
         return Outcome::Reply("Open a channel to send it in".to_owned());
      };
      let message = invocation
         .arguments
         .into_iter()
         .find_map(|argument| {
            match argument.value {
               OptionValue::Text(text) => Some(text),
               _ => None,
            }
         })
         .unwrap_or_default();
      STATE.with_borrow_mut(|state| {
         state.shares.push_back(Share {
            tag,
            message,
            channel,
            me,
         });
      });
      // JavaScript plugins stand still until a command returns, so Spotify is
      // asked after this one has.
      defer(tag.into(), 0);
      Outcome::None
   }
}

async fn pressed(tag: Hook, shown: Option<Track>) {
   // The dialog keeps its song after Spotify closes.
   if matches!(
      tag,
      Hook::Open | Hook::CopySong | Hook::CopyAlbum | Hook::CopyArtists | Hook::Cover
   ) {
      if let Some(track) = shown {
         pressed_on(tag, track);
      }
      return;
   }
   let Some(player) = STATE.with_borrow(|state| state.player.clone()) else {
      return;
   };
   match tag {
      Hook::Shuffle => {
         let on = !player.shuffle;
         tell(Order::Shuffle(on), |player| player.shuffle = on).await;
      },
      Hook::Previous if player.position() > RESTART_MS => {
         tell(Order::Seek(0), |player| player.seek(0)).await;
      },
      Hook::Previous => tell(Order::Previous, |_| {}).await,
      Hook::Toggle => {
         let playing = !player.playing;
         let order = if playing { Order::Play } else { Order::Pause };
         let position = player.position();
         tell(order, |player| {
            player.seek(position);
            player.playing = playing;
         })
         .await;
      },
      Hook::Next => tell(Order::Next, |_| {}).await,
      Hook::Repeat => {
         let repeat = player.repeat.next();
         tell(Order::Repeat(repeat), |player| player.repeat = repeat).await;
      },
      Hook::More => {
         match details(&player) {
            Ok((dialog, position)) => {
               STATE.with_borrow_mut(|state| {
                  state.dialog = Some((dialog, player.track, position));
               });
            },
            Err(err) => toast(&format!("Could not open the player: {}", err.name())),
         }
      },
      _ => {},
   }
}
