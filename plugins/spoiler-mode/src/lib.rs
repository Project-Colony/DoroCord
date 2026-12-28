use std::cell::RefCell;

use exports::sunbird::plugin::{
   discord_write_handler,
   messages_handler,
   ui_handler,
};
use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Route,
   },
   discord_write::intercept_requests,
   entities::{
      Body,
      Message,
   },
   host::running_on,
   log::{
      Level,
      write,
   },
   messages::{
      SendHook,
      hook_send,
      is_preview,
   },
   settings,
   storage,
   types::{
      Icon,
      Place,
      Platform,
   },
   ui::{
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      copy,
      mount,
      toast,
   },
};
use sunbird_sdk::{
   Api,
   Slot,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "enabled",
      title = "Spoiler mode",
      description = "Wrap outgoing messages and attachments in spoilers automatically",
      default = false
   )]
   enabled: bool,
}

const KEY: &str = "enabled";
const LIMIT: usize = 2000;
const EYE: &str = concat!(
   "M12 4.5C6.9 4.5 3 7.9 1.3 11.3a1.6 1.6 0 0 0 0 1.4C3 16.1 6.9 19.5 12 19.5s9-3.4 10.7-6.8a1.6 \
    1.6 0 0 0 0-1.4C21 7.9 17.1 4.5 12 4.5Z",
   "M12 16.5a4.5 4.5 0 1 1 0-9 4.5 4.5 0 0 1 0 9Z",
   "M12 14.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5Z",
);

fn glyph(path: &str, struck: bool) -> String {
   let (open, line) = if struck {
      (
         r##"<defs><mask id="cut"><rect width="24" height="24" fill="#fff"/><path d="M3 3 21 21" stroke="#000" stroke-width="5" stroke-linecap="round"/></mask></defs><g mask="url(#cut)">"##,
         r##"<path d="M3 3 21 21" stroke="#000" stroke-width="2" stroke-linecap="round"/>"##,
      )
   } else {
      ("<g>", "")
   };
   format!(
      r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><g>{open}<path fill="#000" fill-rule="evenodd" d="{path}"/></g>{line}</g></svg>"##
   )
}

fn desktop() -> bool {
   matches!(
      running_on(),
      Platform::Windows | Platform::Linux | Platform::Macos
   )
}

fn icon(on: bool) -> Icon {
   if desktop() {
      Icon::Svg(glyph(EYE, !on))
   } else {
      Icon::Mana("ImageSpoiler".to_owned())
   }
}

fn look(on: bool) -> Component {
   let label = if on {
      "Spoiler mode (on)"
   } else {
      "Spoiler mode (off)"
   };
   Component::Button(Button {
      label:    label.to_owned(),
      icon:     Some(icon(on)),
      style:    ButtonStyle::Icon,
      active:   on,
      disabled: false,
   })
}

/// The first spoiler in `text` as Discord reads one, which ends at the next
/// `||`, between what stands before it and after it.
fn split_spoiler(text: &str) -> Option<(&str, &str, &str)> {
   let start = text.find("||")?;
   let second = start + 2 + text[start + 2..].chars().next()?.len_utf8();
   let end = second + text[second..].find("||")? + 2;
   Some((&text[..start], &text[start..end], &text[end..]))
}

/// A spoiler around `text`, with the whitespace at its ends left outside. Its
/// own bars are escaped where they would end it, and a space keeps a link or
/// an @ off the bars after it, which DoroCord would read as part of the link.
fn cover(text: &str) -> String {
   let core = text.trim();
   let Some((lead, tail)) = text.split_once(core).filter(|_| !core.is_empty()) else {
      return text.to_owned();
   };
   let gap = if core.ends_with(['|', '@']) || !links(core).is_empty() {
      " "
   } else {
      ""
   };
   let core = if core.contains("||") {
      core.replace('|', r"\|")
   } else {
      core.to_owned()
   };
   format!("{lead}||{core}{gap}||{tail}")
}

/// Each link in `text`, up to the next space.
fn links(text: &str) -> Vec<&str> {
   text
      .split_whitespace()
      .filter_map(|word| {
         let lower = word.to_ascii_lowercase();
         let schemes = ["http:", "https:"].into_iter();
         let start = schemes.filter_map(|scheme| lower.find(scheme)).min()?;
         Some(&word[start..])
      })
      .collect()
}

/// `text` with all of it in spoilers, the user's own kept as they are, or why
/// it cannot be hidden.
fn hide(text: &str) -> Result<String, &'static str> {
   let mut hidden = String::new();
   let mut rest = text;
   while let Some((before, spoiler, after)) = split_spoiler(rest) {
      hidden += &cover(before);
      hidden += spoiler;
      rest = after;
   }
   hidden += &cover(rest);
   if hidden == text {
      return Ok(hidden);
   }
   // Bars in code are no spoiler, and one read from them would cut the code up.
   if text.contains('`') {
      hidden = cover(text);
   }
   // DoroCord refuses an edit that changes a link, and sends the text as typed.
   // After a bare "https:" it looks further on for the host, up to an @.
   let bare = |link: &&str| link.trim_end_matches(['/', '\\']).ends_with([':', '@']);
   let misread = text.contains("||") && text.contains('@') && links(text).iter().any(bare);
   if misread || links(&hidden) != links(text) {
      return Err("a link in it can't be hidden as a spoiler");
   }
   // Only Nitro accounts can type more than the limit, and theirs is twice it.
   let nitro = text.chars().count() > LIMIT;
   let limit = if nitro { 2 * LIMIT } else { LIMIT };
   if hidden.chars().count() > limit {
      return Err("too long to hide as a spoiler");
   }
   Ok(hidden)
}

/// Says why `text` is not sent. Desktop keeps it in the chat as a failed
/// message, and phones empty the message box.
fn hold_back(text: &str, why: &str) {
   if desktop() || is_preview() {
      toast(&format!("Not sent: {why}"));
   } else {
      copy(text);
      toast(&format!("Not sent: {why}. The text is copied"));
   }
}

/// Whether all of `message` is hidden now.
fn spoilerize(message: &Message) -> bool {
   if let Some(content) = message.content() {
      match hide(&content) {
         Ok(hidden) if hidden != content => {
            let _ = message.set_content(&hidden);
         },
         Ok(_) => {},
         Err(why) => {
            hold_back(&content, why);
            return false;
         },
      }
   }
   for attachment in message.attachments() {
      let Some(filename) = attachment.filename() else {
         continue;
      };
      if !filename.starts_with("SPOILER_") {
         let _ = attachment.set_filename(&format!("SPOILER_{filename}"));
      }
   }
   true
}

struct Toggle {
   node:     Node,
   _mounted: Mounted,
}

struct Hooks {
   _send:        SendHook,
   _interceptor: Interceptor,
}

struct State {
   on:     bool,
   button: Option<Toggle>,
   hooks:  Option<Hooks>,
}

impl State {
   fn set(&mut self, on: bool) {
      self.on = on;
      if let Some(button) = &self.button {
         let _ = button.node.update(&look(on));
      }
   }
}

thread_local! {
   static STATE: RefCell<State> = const { RefCell::new(State {
      on:     false,
      button: None,
      hooks:  None,
   }) };
}

struct SpoilerMode;

#[sunbird_sdk::plugin(settings: Options, grants: [discord_write, messages], description: "Adds a toggle to automatically spoiler everything you send", version: "1.4.1", author: "cmdr-chara")]
impl Plugin for SpoilerMode {
   async fn init() -> Result<(), String> {
      let mut on = Options::load().enabled;
      // Up to 1.4.0 the button saved here, and the mode started on when either
      // this or the setting was.
      if let Some(saved) = storage::get(KEY) {
         on |= saved == "true";
         settings::set(KEY, &settings::Value::Switch(on));
         storage::delete(KEY);
      }
      STATE.with_borrow_mut(|state| state.on = on);

      let node = Node::create(0, &look(on))?;
      match mount(Slot::ComposerActions.name(), &node) {
         Ok(mounted) => {
            STATE.with_borrow_mut(|state| {
               state.button = Some(Toggle {
                  node,
                  _mounted: mounted,
               });
            });
         },
         Err(err) => write(Level::Info, &format!("no composer button: {}", err.name())),
      }

      STATE.with_borrow_mut(|state| {
         state.hooks = Some(Hooks {
            _send:        hook_send(0),
            _interceptor: intercept_requests(0, &Route {
               method:   Some(Method::Post),
               endpoint: Api::Messages.into(),
            }),
         });
      });
      Ok(())
   }

   fn send(_tag: u32, text: String, _place: Place) -> messages_handler::Verdict {
      let on = STATE.with_borrow(|state| state.on);
      if !on {
         return messages_handler::Verdict::Keep;
      }
      match hide(&text) {
         Ok(hidden) => messages_handler::Verdict::Replace(hidden),
         Err(why) => {
            hold_back(&text, why);
            messages_handler::Verdict::Drop
         },
      }
   }

   fn discord_request(
      _tag: u32,
      _request: Request,
      body: &Body,
   ) -> discord_write_handler::RequestVerdict {
      let on = STATE.with_borrow(|state| state.on);
      if !on {
         return discord_write_handler::RequestVerdict::Keep;
      }
      if body.messages().iter().all(spoilerize) {
         discord_write_handler::RequestVerdict::Keep
      } else {
         discord_write_handler::RequestVerdict::Drop
      }
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| state.set(options.enabled));
   }

   async fn ui_event(_tag: u32, event: ui_handler::Event, _place: Place) {
      if let ui_handler::Event::Press = event {
         settings::set(KEY, &settings::Value::Switch(!Options::load().enabled));
      }
   }
}
