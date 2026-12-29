//! The script Phoenix adds to every embed's web view, which plugins extend.
//!
//! Phoenix plays `YouTube`, `TikTok` and other embeds in a `WebView2` on
//! Windows and in CEF on Linux, and hands its builder a script that runs before
//! each page's own, in every frame (`chat` embeds' `play()` diagnostics, which
//! only acts on `tiktok.com`, `youtube.com` and `youtube-nocookie.com`). The
//! builder's `with_initialization_script(&'static str)` pushes the borrowed
//! text onto its list, so a hook there can hand it a longer `'static` script
//! instead.

use crate::{
   Found,
   index::{
      Index,
      Isa,
      Op,
   },
   locate::abi::{
      Abi,
      Arg,
   },
   one,
};

/// How the script starts, the only text in the image that does.
const START: &[u8] = b"(function () {\n  if (!/(^|\\.)tiktok\\.com$/.test(location.hostname) &&";
/// How it ends.
const END: &[u8] = b"})();";
/// The script is about a kilobyte long.
const MAX_LEN: usize = 0x1000;
/// How many steps after its address the call adding it comes.
const CALL_WITHIN: usize = 6;
/// The longest stub arm64 linkers and outliners put in front of a function.
const MAX_STUB: usize = 12;
/// `with_initialization_script(out, builder, script, len) -> out`.
const ADD: Abi = Abi::sret(&[Arg::Ptr, Arg::Ptr, Arg::Scalar]);

/// The embed web view's script, and the builder method it goes through.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EmbedScript {
   /// The call adding the script, the only call that passes it.
   pub site:   usize,
   /// The builder method it calls.
   pub add:    usize,
   /// The script's text.
   pub script: usize,
   pub len:    usize,
}

/// Locates [`EmbedScript`].
///
/// The one function loading the script's text puts its length in the argument
/// after it and calls the builder method within a few steps. The builder comes
/// before the two, and the return slot before that or, on arm64, in its own
/// register.
pub fn embed_script(ix: &Index<'_>) -> Found<EmbedScript> {
   let texts = ix.text(START);
   let script = one("embed script", &texts)?;
   let tail = ix
      .image
      .read(script, MAX_LEN)
      .ok_or("embed script runs off its section")?;
   let len = tail
      .windows(END.len())
      .position(|window| window == END)
      .ok_or("embed script has no end")?
      + END.len();
   let pointer = ix.isa.slot_arg(1).ok_or("no script argument register")?;
   let length = ix.isa.slot_arg(2).ok_or("no length argument register")?;
   let loads = ix
      .loads_of(script..script + 1)
      .into_iter()
      .map(|(site, _)| site)
      .collect::<Vec<_>>();
   let site = one("embed script load", &loads)?;
   let func = ix
      .function(site)
      .ok_or("embed script load has no function bounds")?;
   let steps = func.steps();
   let at = steps
      .iter()
      .position(|step| step.at == site)
      .ok_or("embed script load not decoded")?;
   if !matches!(steps[at].op, Op::Addr { reg, .. } if reg == pointer) {
      return Err("embed script is not loaded into the builder method's argument".into());
   }
   let after = &steps[at + 1..steps.len().min(at + 1 + CALL_WITHIN)];
   let (call, add) = after
      .iter()
      .enumerate()
      .find_map(|(at, step)| {
         match step.op {
            Op::Call(target) => Some((at, target)),
            _ => None,
         }
      })
      .ok_or("embed script load reaches no call")?;
   let sized = after[..call].iter().any(|step| {
      step.op
         == Op::Imm {
            reg:   length,
            value: len as u64,
         }
   });
   if !sized {
      return Err(format!(
         "embed script's {len}-byte length is not the argument after it"
      ));
   }
   // A call can't be pointed elsewhere on arm64, so the method itself is
   // hooked.
   if ix.isa == Isa::Aarch64 {
      if ix.outlined(add, MAX_STUB).is_some() {
         return Err(format!("embed script goes to {add:#x}, a stub"));
      }
      ADD.check(ix, "embed script builder method", add)?;
   }
   Ok(EmbedScript {
      site: after[call].at,
      add,
      script,
      len,
   })
}
