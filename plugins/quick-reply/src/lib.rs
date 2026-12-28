//! Replies to and edits messages from the keyboard, one press per message.

use std::{
   cell::RefCell,
   collections::BTreeSet,
   ops::Bound,
};

use sunbird::plugin::{
   entities::{
      Message,
      MessageFlags,
   },
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      now,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   settings::{
      Keys,
      Shortcut,
      define_shortcuts,
   },
   stores::drawn_message,
   ui::{
      Decorator,
      Gesture,
      Rendered,
      UiError,
      current_place,
      decorate,
      start_gesture,
      toast,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

/// How long a place among the messages is kept after a press. A reply dropped
/// with Escape tells the plugin nothing.
const KEPT_MS: u64 = 60_000;

/// Discord's message types that take a reply: a message, a reply, and what a
/// slash or a menu command posts. Only the first two can be yours to edit.
const REPLYABLE: [i64; 4] = [0, 19, 20, 23];
const EDITABLE: [i64; 2] = [0, 19];

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Deleted,
   Sent,
   Edited,
   Drawn,
}

#[derive(Clone, Copy)]
enum Way {
   Older,
   Newer,
}

struct Command {
   key:         &'static str,
   title:       &'static str,
   description: &'static str,
   keys:        &'static str,
   gesture:     Gesture,
   way:         Way,
}

/// The Linux client has no shortcut of its own on these keys, except Ctrl+Up
/// and Ctrl+Down while the keyboard is in the message list, where the arrows
/// alone do the same. Ctrl+Shift+Up and Down, which Vencord uses, move a
/// channel tab. On macOS, Command+Up and Down also move the cursor in a text
/// box.
const COMMANDS: [Command; 4] = [
   Command {
      key:         "replyOlder",
      title:       "Reply to the message above",
      description: "Starts a reply to the newest message, then goes up one with each press. \
                    Starts over once you send, change channel or press nothing for a minute",
      keys:        "up",
      gesture:     Gesture::Reply,
      way:         Way::Older,
   },
   Command {
      key:         "replyNewer",
      title:       "Reply to the message below",
      description: "Goes back down one. Past the newest message it starts over, and Escape drops \
                    the reply",
      keys:        "down",
      gesture:     Gesture::Reply,
      way:         Way::Newer,
   },
   Command {
      key:         "editOlder",
      title:       "Edit your message above",
      description: "Starts editing your newest message, then goes up one of yours with each \
                    press. Starts over once you save, send a message, change channel or press \
                    nothing for a minute",
      keys:        "pageup",
      gesture:     Gesture::Edit,
      way:         Way::Older,
   },
   Command {
      key:         "editNewer",
      title:       "Edit your message below",
      description: "Goes back down one of yours. Past the newest it starts over, and Escape drops \
                    the edit",
      keys:        "pagedown",
      gesture:     Gesture::Edit,
      way:         Way::Newer,
   },
];

/// The message a reply or an edit is on.
#[derive(Clone, Copy)]
struct At {
   channel: u64,
   message: u64,
   /// The newest message drawn anywhere at the press, so one of yours after it
   /// is the reply going out.
   newest:  u64,
   pressed: u64,
}

#[derive(Default)]
struct State {
   /// Every message Discord drew, in order, since ids grow with time.
   ///
   /// shortcut: ids stay until the plugin stops, 8 bytes each, drop the oldest
   /// if a session ever draws millions.
   drawn:     BTreeSet<u64>,
   reply:     Option<At>,
   edit:      Option<At>,
   hooks:     Vec<Subscription>,
   decorator: Option<Decorator>,
   /// Said that this build's messages can't be read.
   warned:    bool,
}

impl State {
   const fn at(&mut self, gesture: Gesture) -> &mut Option<At> {
      match gesture {
         Gesture::Reply => &mut self.reply,
         Gesture::Edit => &mut self.edit,
      }
   }
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn yours(message: &Message) -> bool {
   let author = message.author().and_then(|author| author.id());
   author.is_some() && author == current_user()
}

/// Whether `gesture` can start on message `id` of `channel`.
fn takes(id: u64, channel: u64, gesture: Gesture) -> bool {
   let Some(message) = drawn_message(id) else {
      return false;
   };
   if message.channel() != Some(channel) || message.flags().contains(MessageFlags::EPHEMERAL) {
      return false;
   }
   let kind = message
      .json()
      .get("type")
      .and_then(|kind| kind.integer())
      .unwrap_or(0);
   match gesture {
      Gesture::Reply => REPLYABLE.contains(&kind),
      Gesture::Edit => EDITABLE.contains(&kind) && yours(&message),
   }
}

/// The message a press of `way` goes to, and the newest one drawn anywhere.
fn next(
   drawn: &BTreeSet<u64>,
   at: Option<At>,
   channel: u64,
   gesture: Gesture,
   way: Way,
) -> Option<(u64, u64)> {
   let after = |id| {
      drawn
         .range((Bound::Excluded(id), Bound::Unbounded))
         .copied()
   };
   let at = at.filter(|at| {
      at.channel == channel
         && now().saturating_sub(at.pressed) < KEPT_MS
         // One of yours since then is the reply, sent.
         && !after(at.newest).any(|id| takes(id, channel, Gesture::Edit))
   });
   let found = match way {
      Way::Older => {
         drawn
            .range(..at.map_or(u64::MAX, |at| at.message))
            .rev()
            .copied()
            .find(|&id| takes(id, channel, gesture))
      },
      Way::Newer => after(at?.message).find(|&id| takes(id, channel, gesture)),
   };
   Some((found?, *drawn.last()?))
}

/// Whether Discord drew messages but none can be read, as when the runtime does
/// not find how this build writes them out.
fn unreadable() -> bool {
   STATE.with_borrow_mut(|state| {
      let unreadable =
         !state.drawn.is_empty() && state.drawn.iter().all(|&id| drawn_message(id).is_none());
      if unreadable && !std::mem::replace(&mut state.warned, true) {
         write(
            Level::Warn,
            "the shortcuts do nothing: this Discord build lets no plugin read the messages it \
             draws",
         );
      }
      unreadable
   })
}

fn press(command: &Command) {
   let Some(channel) = current_place().channel else {
      return;
   };
   let Command { gesture, way, .. } = *command;
   let found = STATE.with_borrow_mut(|state| {
      let at = *state.at(gesture);
      next(&state.drawn, at, channel, gesture, way)
   });
   let Some((message, newest)) = found else {
      match way {
         _ if unreadable() => {
            toast("Quick Reply can't read messages in this version of Discord");
         },
         Way::Older => toast("Discord has drawn no older message to go to. Scroll up first."),
         Way::Newer => STATE.with_borrow_mut(|state| *state.at(gesture) = None),
      }
      return;
   };
   if let Err(err) = start_gesture(message, gesture) {
      toast(&format!("Could not go to that message: {}", err.name()));
      return;
   }
   STATE.with_borrow_mut(|state| {
      *state.at(gesture) = Some(At {
         channel,
         message,
         newest,
         pressed: now(),
      });
   });
}

struct QuickReply;

#[sunbird_sdk::plugin(
   // Discord on ARM Windows and Linux has no way to start a reply for us.
   platform: ["windows-x86_64", "linux-x86_64", "macos"],
   grants: [gateway],
   description: "Replies to messages with Ctrl+Up and Ctrl+Down, and edits yours with Ctrl+Page Up \
                 and Ctrl+Page Down. Reaches only messages Discord has drawn: scroll up for older \
                 ones. On macOS the keys use Command, so Command+Up and Command+Down no longer move \
                 the cursor to the start or end of your text. The plugin's page can change them",
   version: "0.1.0",
   // The first loader with the start-gesture WIT function.
   min_sunbird: "2026.12.21.2149",
   author: "MotherSphere, based on Vencord's QuickReply by fawn, Ven and pylix",
   tags: Hook,
)]
impl Plugin for QuickReply {
   async fn init() -> Result<(), String> {
      // No message has id 0, so this starts nothing and only asks whether this
      // build can.
      if matches!(
         start_gesture(0, Gesture::Reply),
         Err(UiError::NotFoundInThisBuild)
      ) {
         return Err("this Discord build can't start a reply".to_owned());
      }
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let hooks = [
         (Hook::Deleted, Event::MessageDelete),
         (Hook::Deleted, Event::MessageDeleteBulk),
         (Hook::Sent, Event::MessageCreate),
         (Hook::Edited, Event::MessageUpdate),
      ]
      .into_iter()
      .map(|(hook, event)| subscribe(hook.into(), event.name(), all))
      .collect::<Result<Vec<_>, _>>()?;
      let decorator = decorate(Hook::Drawn.into(), Decoration::MessageContent.name(), 0)?;
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.decorator = Some(decorator);
      });
      define_shortcuts(
         &COMMANDS
            .iter()
            .map(|command| {
               Shortcut {
                  key:         command.key.to_owned(),
                  title:       command.title.to_owned(),
                  description: Some(command.description.to_owned()),
                  default:     Keys {
                     key:   command.keys.to_owned(),
                     ctrl:  true,
                     shift: false,
                     alt:   false,
                  },
               }
            })
            .collect::<Vec<_>>(),
      );
      Ok(())
   }

   /// Draws nothing: being asked is how the plugin learns which messages are
   /// there.
   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      STATE.with_borrow_mut(|state| state.drawn.insert(id));
      None
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      if tag == Hook::Deleted {
         let several = payload.json().get("ids").map(|ids| ids.items());
         let gone = several
            .unwrap_or_default()
            .iter()
            .filter_map(Value::unsigned)
            .chain(payload.id())
            .collect::<Vec<_>>();
         STATE.with_borrow_mut(|state| state.drawn.retain(|id| !gone.contains(id)));
         return;
      }
      let Some(message) = payload.message().filter(yours) else {
         return;
      };
      STATE.with_borrow_mut(|state| {
         if tag == Hook::Sent {
            // Discord may draw a message under its nonce until the server has
            // given it an id, and nothing answers to that one afterwards.
            if let Some(nonce) = message.nonce().and_then(|nonce| nonce.parse().ok()) {
               state.drawn.remove(&nonce);
            }
         } else if message
            .json()
            .get("edited_timestamp")
            .is_some_and(|at| at.text().is_some())
         {
            // Without the time, it is Discord adding a link's preview.
            state.edit.take_if(|at| message.id() == Some(at.message));
         }
      });
   }

   async fn setting_pressed(key: String) {
      if let Some(command) = COMMANDS.iter().find(|command| command.key == key) {
         press(command);
      }
   }
}
