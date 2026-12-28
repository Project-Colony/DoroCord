//! Locates the functions the lines of Discord's loading screen are translated
//! by, for `appearance.set-loading-lines`.
//!
//! The screen picks one of about sixty lines and has it translated on every
//! draw. Most go through the translate every label uses. Those naming a key
//! press go through one that also takes arguments, and the one line with
//! markdown through another like it:
//!
//! ```text
//! translate(out, key, key_len, hash, &default) -> out
//! translate_with(out, key, key_len, hash, &default, &args, args_len) -> out
//! ```
//!
//! All write a `SharedString`. Linux 2.0.101652 has the lines in a function of
//! their own and 2498 in the screen's render, so the hooks go on the translates
//! and tell a line by its key.

use crate::{
   Found,
   index::{
      Func,
      Index,
      Op,
      Step,
   },
   locate::{
      abi::{
         Abi,
         Arg,
      },
      args_read,
      settings,
   },
   only,
};

/// Lines without values, two of each kind.
const PLAIN: [&[u8]; 4] = [
   b"LOADING_LINE_5",
   b"LOADING_LINE_12",
   b"LOADING_TIP_20",
   b"ACCESSIBILITY_LOADING_TIP_13",
];
/// Lines naming a key press.
const KEYS: [&[u8]; 3] = [
   b"LOADING_KEYBIND_TIP_1",
   b"LOADING_KEYBIND_TIP_2",
   b"LOADING_KEYBIND_TIP_7",
];
/// The line with markdown in it.
const MARKUP: [&[u8]; 1] = [b"LOADING_TIP_27"];

/// How far after its key's address the call taking it comes, and how many
/// jumps into a tail the lines share it may take.
const CALL_WITHIN: usize = 24;
const JUMPS: usize = 2;

const TRANSLATE_WITH: Abi = Abi::sret(&[
   Arg::Ptr,
   Arg::Scalar,
   Arg::Scalar,
   Arg::Ptr,
   Arg::Ptr,
   Arg::Scalar,
]);

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LoadingLines {
   pub translate: usize,
   /// The `translate_with` of the lines naming a key press, and the markdown
   /// line's.
   pub with:      [usize; 2],
}

pub fn loading_lines(ix: &Index<'_>) -> Found<LoadingLines> {
   let translate = translator(ix, &PLAIN, "loading line translate")?;
   let keys = translator(ix, &KEYS, "loading line translate with keys")?;
   let markup = translator(ix, &MARKUP, "loading line translate with markdown")?;
   if keys == translate || markup == translate || markup == keys {
      return Err(format!(
         "the loading lines share a translate: {translate:#x}, {keys:#x} and {markup:#x}"
      ));
   }
   let page_names = ix.func(settings::settings_label(ix)?.func)?;
   if !page_names.calls().contains(&translate) {
      return Err(format!(
         "the loading lines go through {translate:#x}, not the translate labels use"
      ));
   }
   settings::TRANSLATE.check(ix, "translate", translate)?;
   for with in [keys, markup] {
      TRANSLATE_WITH.check(ix, "translate with values", with)?;
   }
   // The hooks pass on the return slot and four arguments, or six.
   for (func, passed) in [(translate, 5), (keys, 7), (markup, 7)] {
      let reads = args_read(ix, &ix.func(func)?);
      if reads > passed {
         return Err(format!(
            "{func:#x} takes {reads} arguments, more than the {passed} a hook passes on"
         ));
      }
   }
   Ok(LoadingLines {
      translate,
      with: [keys, markup],
   })
}

/// The one function every key of `keys` is handed to.
fn translator(ix: &Index<'_>, keys: &[&[u8]], what: &str) -> Found<usize> {
   let mut found = Vec::new();
   for key in keys {
      let name = String::from_utf8_lossy(key);
      let at = only(
         ix.text(key)
            .into_iter()
            .filter(|&at| !ix.flat_loaders(at..at + 1).is_empty())
            .collect(),
         &name,
      )?;
      let user = ix.flat_loaders(at..at + 1).one(&name)?;
      found.push(
         taker(&user, at).ok_or_else(|| format!("{name} at {at:#x} is handed to no function"))?,
      );
   }
   only(found, what)
}

/// The first function `user` calls after it loads `key`.
fn taker(user: &Func<'_>, key: usize) -> Option<usize> {
   let steps = user.flat_steps();
   let mut at = steps
      .iter()
      .position(|step| matches!(step.op, Op::Addr { target, .. } if target == key))?;
   for _ in 0..=JUMPS {
      let next = steps[at + 1..]
         .iter()
         .take(CALL_WITHIN)
         .find_map(|step: &Step| {
            match step.op {
               Op::Call(target) => Some((target, false)),
               Op::Jump(target) => Some((target, true)),
               _ => None,
            }
         })?;
      match next {
         (target, false) => return Some(target),
         (tail, true) => {
            let landed = steps.iter().position(|step| step.at == tail)?;
            // The call can be the first step of the tail.
            if let Op::Call(target) = steps[landed].op {
               return Some(target);
            }
            at = landed;
         },
      }
   }
   None
}
