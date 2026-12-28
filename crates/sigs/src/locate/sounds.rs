//! The in-app sound player the `sound-volume-<n>` tweak turns down, and the
//! bundled sound files the `sounds` interface replaces.
//!
//! `discord-desktop-platform/src/sounds.rs` plays notification, call and UI
//! sounds through its own rodio stream. Every play but the ringtone's
//! ([`ringtone`]) goes through one function that takes the sound's volume as an
//! `f32` and puts it in the command it sends to the audio thread, so scaling
//! that argument on entry scales every sound it plays. The function that logs
//! `notification sound: playing` calls it through a thunk that passes the volume
//! on untouched, and one other function, the delayed play, calls it directly.

use iced_x86::{
   Mnemonic,
   OpKind,
};
use phoenix_hook::image::Image;

use crate::{
   Found,
   index::{
      Func,
      Funcs,
      Index,
      Isa,
      flow,
      op::{
         Native,
         Op,
         Step,
      },
   },
   locate::{
      memory_operand,
      one_decoded,
      rows::{
         decode,
         hookable,
      },
   },
   only,
};

/// The play function, which takes the sound's volume as an `f32` argument.
pub fn play(ix: &Index<'_>) -> Found<usize> {
   let notify = ix
      .literal(b"notification sound: playing")
      .one("notification sound")?;
   // arm64 ELF builds load the message in an outlined stub.
   let notify = if ix.outlined(notify.start, 12).is_some() {
      notify.callers().one("notification sound's caller")?
   } else {
      notify
   };
   let mut found = Vec::new();
   for callee in notify.calls() {
      let Ok(thunk) = ix.func(callee) else {
         continue;
      };
      if let Some(inner) = through_thunk(ix, &thunk)
         && !found.contains(&inner)
      {
         found.push(inner);
      }
   }
   // 2.0.101321's arm64 thunk is an outlined stub that sets two arguments and
   // jumps to the player. Other functions reach the player through it too.
   for step in notify.steps() {
      let Op::Call(target) = step.op else {
         continue;
      };
      let Some(Op::Jump(inner)) = ix
         .outlined(target, 12)
         .and_then(|stub| Some(stub.last()?.op))
      else {
         continue;
      };
      if !found.contains(&inner) && plays(ix, inner, target, Func::callers) {
         found.push(inner);
      }
   }
   // 2.0.101557 inlines the thunk, so the player is a direct callee.
   if found.is_empty() {
      found = notify
         .calls()
         .into_iter()
         .filter(|&callee| {
            ix.func(callee)
               .is_ok_and(|player| volume(ix, &player) == Volume::Saved)
         })
         .collect();
      found.sort_unstable();
      found.dedup();
   }
   match found[..] {
      [inner] => Ok(inner),
      [] => Err(format!("{notify:?} passes no volume to a sound player")),
      _ => {
         Err(format!(
            "{notify:?} passes a volume to {} sound players",
            found.len()
         ))
      },
   }
}

/// The command that starts, changes and ends the ringtone, of a call that comes
/// in or one the user makes. It names the sound, or none to end it.
#[derive(
   Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub struct Ringtone {
   /// The call that hands the command, its address first, to the audio thread.
   pub site:   usize,
   /// Where the command keeps its volume, an `f32` from 0 to 1.
   pub volume: isize,
}

/// [`Ringtone`], from the one function that names both ringtones and sends its
/// command through what the play function sends its own through.
pub fn ringtone(ix: &Index<'_>) -> Found<Ringtone> {
   if !matches!(ix.isa, Isa::X86_64 { win64: false }) {
      return Err("the ringtone's command was only read on Linux x86-64".to_owned());
   }
   let sends = ix.func(play(ix)?)?.calls();
   let rings = ix
      .literal(b"call_calling")
      .and(&ix.literal(b"call_ringing"));
   one_decoded("the ringtone", rings.iter(), |ring| {
      let steps = ring.steps();
      let found = steps
         .iter()
         .enumerate()
         .filter(|(_, step)| {
            matches!(step.op, Op::Call(to) if sends.contains(&to)) && hookable(ix, step)
         })
         .filter_map(|(at, step)| {
            Some(Ringtone {
               site:   step.at,
               volume: ring_volume(ix, &steps[..at])?,
            })
         })
         .collect();
      only(found, "the ringtone's command")
   })
}

/// Where the command that the straight run at the end of `before` puts at the
/// first argument keeps its volume: past the command's tag and the two words of
/// the sound's name, a percentage it divided by 100 and kept from going over 1.
fn ring_volume(ix: &Index<'_>, before: &[Step]) -> Option<isize> {
   const TAG_AND_NAME: [isize; 3] = [0, 8, 16];
   let command = ix.isa.arg(0)?;
   let from = before
      .iter()
      .rposition(|step| flow::calls(step) || matches!(step.op, Op::Branch(_) | Op::Jump(_)))
      .map_or(0, |at| at + 1);
   let run = &before[from..];
   let stored = |at: isize| {
      run.iter().any(|step| {
         matches!(step.op, Op::Store { base, offset, size: 8, .. } if base == command && offset == at)
      })
   };
   if !TAG_AND_NAME.into_iter().all(stored) {
      return None;
   }
   let floats = run
      .iter()
      .filter_map(|step| decode(ix, step))
      .collect::<Vec<_>>();
   let volumes = floats
      .iter()
      .filter(|insn| insn.mnemonic() == Mnemonic::Movss && insn.op0_kind() == OpKind::Memory)
      .filter_map(|insn| {
         let (base, offset, _) = memory_operand(insn)?;
         (base == command).then_some((offset, insn.op1_register()))
      })
      .collect::<Vec<_>>();
   let [(volume, register)] = volumes[..] else {
      return None;
   };
   let by = |mnemonic: Mnemonic, constant: f32| {
      floats.iter().any(|insn| {
         insn.mnemonic() == mnemonic
            && insn.op0_register() == register
            && insn.is_ip_rel_memory_operand()
            && usize::try_from(insn.ip_rel_memory_address())
               .ok()
               .and_then(|at| ix.image.read(at, 4))
               == Some(&constant.to_le_bytes())
      })
   };
   (volume > TAG_AND_NAME[2] && by(Mnemonic::Divss, 100.0) && by(Mnemonic::Minss, 1.0))
      .then_some(volume)
}

/// What reads the next samples of a voice message at the speed it plays at, the
/// one function that fails with this error:
///
/// ```text
/// fn(out: &mut Result<usize, Error>, source, samples: &mut [f32])
/// ```
///
/// `out` starts with the byte 0xFF when it is `Ok`, the number of frames 8
/// bytes in.
pub fn voice_read(ix: &Index<'_>) -> Found<usize> {
   Ok(ix.literal(b"time stretch stalled").one("voice message read")?.start)
}

/// The sounds compiled into the executable: a table of `{name, bytes}` entries,
/// both `(ptr, len)` and sorted by name, and the lookup the app's sound loader
/// searches it through.
///
/// `lookup(out, name, len)` takes `out` in `x8` on arm64 and writes
/// `{-1, ptr, len}` there for a name it finds, borrowing the entry's bytes, or
/// `-2` for one it doesn't.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Bundled {
   pub lookup: usize,
   pub table:  usize,
   pub count:  usize,
}

/// Bytes per table entry.
const ENTRY: usize = 32;

/// The lookup only loads the table and its length and calls the search: 43
/// bytes on Windows 2.0.100825, where the search beside it that walks every
/// bundled table also loads this one and is 162.
const LOOKUP_MOST: usize = 0x40;

/// The name of the table entry at `entry`, like `sounds/message1.mp3`.
#[must_use]
fn entry_name<'img>(image: &'img Image<'_>, entry: usize) -> Option<&'img str> {
   let ptr = image.read_usize(entry)?;
   let len = image.read_usize(entry + 8)?;
   if len > 64 {
      return None;
   }
   let name = std::str::from_utf8(image.read(ptr, len)?).ok()?;
   let stem = name.strip_prefix("sounds/")?.strip_suffix(".mp3")?;
   (!stem.is_empty()
      && stem
         .bytes()
         .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')))
   .then_some(name)
}

/// The table's names in order, when every entry has one and they ascend as
/// the lookup's binary search needs.
#[must_use]
pub fn names<'img>(image: &'img Image<'_>, bundled: &Bundled) -> Option<Vec<&'img str>> {
   if !(1..=1024).contains(&bundled.count) {
      return None;
   }
   let mut names = Vec::with_capacity(bundled.count);
   let mut entry = bundled.table;
   for _ in 0..bundled.count {
      let name = entry_name(image, entry)?;
      if names.last().is_some_and(|last| *last >= name) {
         return None;
      }
      let ptr = image.read_usize(entry + 16)?;
      let len = image.read_usize(entry + 24)?;
      let audio = image.read(ptr, len)?;
      if !matches!(audio, [b'I', b'D', b'3', ..] | [0xFF, 0xE0..=0xFF, ..]) {
         return None;
      }
      names.push(name);
      entry += ENTRY;
   }
   if entry_name(image, entry).is_some_and(|next| names.last().is_some_and(|last| *last < next)) {
      return None;
   }
   Some(names)
}

/// Discord's default message sound.
const ANCHOR: &[u8] = b"sounds/message1.mp3";

/// Whether the build lists its sounds' names alone: 0.1.0.2498 has them 16
/// bytes apart with no bytes beside them, and no table or lookup of the shape
/// [`bundled`] finds.
#[must_use]
fn listed(ix: &Index<'_>) -> bool {
   const NAME: usize = 16;
   ix.text(ANCHOR).into_iter().any(|at| {
      ix.strs_over(at).into_iter().any(|slot| {
         slot.ptr == at
            && slot.len == ANCHOR.len()
            && slot
               .slot
               .checked_sub(NAME)
               .is_some_and(|before| entry_name(ix.image, before).is_some())
            && entry_name(ix.image, slot.slot + NAME).is_some()
      })
   })
}

/// The table holding [`ANCHOR`] and its lookup.
pub fn bundled(ix: &Index<'_>) -> Found<Option<Bundled>> {
   let mut found = Vec::new();
   for at in ix.text(ANCHOR) {
      for slot in ix.strs_over(at) {
         if slot.ptr != at || slot.len != ANCHOR.len() {
            continue;
         }
         // The bundled tables beside this one sort on their own, so the walk
         // stops where the order breaks.
         let mut table = slot.slot;
         while let (Some(before), Some(here)) = (
            table
               .checked_sub(ENTRY)
               .and_then(|before| entry_name(ix.image, before)),
            entry_name(ix.image, table),
         ) && before < here
         {
            table -= ENTRY;
         }
         for lookup in ix
            .loaders(table..table + 1)
            .filter(|func| func.size() <= LOOKUP_MOST)
            .iter()
         {
            let steps = lookup.steps();
            let counts = steps
               .iter()
               .filter_map(|step| {
                  match step.op {
                     Op::Imm { value, .. } => Some(value),
                     _ => None,
                  }
               })
               .collect::<Vec<_>>();
            let calls = steps
               .iter()
               .any(|step| matches!(step.op, Op::Call(_) | Op::Jump(_)));
            let ([count], true) = (&counts[..], calls) else {
               continue;
            };
            let Ok(count) = usize::try_from(*count) else {
               continue;
            };
            let bundled = Bundled {
               lookup: lookup.start,
               table,
               count,
            };
            if count > (slot.slot - table) / ENTRY
               && names(ix.image, &bundled).is_some()
               && !found
                  .iter()
                  .any(|known: &Bundled| known.lookup == lookup.start)
            {
               found.push(bundled);
            }
         }
      }
   }
   match found[..] {
      [bundled] => Ok(Some(bundled)),
      [] if listed(ix) => Ok(None),
      [] => Err("no lookup searches the table holding sounds/message1.mp3".to_owned()),
      _ => Err(format!("{} lookups search the bundled sounds", found.len())),
   }
}

/// The floating-point register the volume arrives in: the fourth argument's
/// `xmm3` on Win64, the first float argument's `xmm0` or `s0` elsewhere.
const fn volume_register(isa: Isa) -> u8 {
   match isa {
      Isa::X86_64 { win64: true } => 3,
      _ => 0,
   }
}

/// What a function's opening instructions do with the volume register.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Volume {
   /// No opening instruction names it.
   Untouched,
   /// The first that names it copies it somewhere with a plain move.
   Saved,
   /// The first that names it writes or computes with it, or the code does not
   /// decode.
   Clobbered,
}

/// The one function `thunk` calls, when `thunk` is short, leaves the volume
/// alone, and the callee saves the volume and is called only by `thunk` and
/// one other function (so a shared helper is never taken).
fn through_thunk(ix: &Index<'_>, thunk: &Func<'_>) -> Option<usize> {
   const MOST: usize = 0x80;
   if thunk.size() > MOST || volume(ix, thunk) != Volume::Untouched {
      return None;
   }
   // arm64 thunks return through an outlined epilogue, which is no call.
   let calls = thunk
      .flat_steps()
      .into_iter()
      .filter_map(|step| {
         if let Op::Call(callee) = step.op {
            Some(callee)
         } else {
            None
         }
      })
      .collect::<Vec<_>>();
   let [inner] = calls[..] else {
      return None;
   };
   plays(ix, inner, thunk.start, Func::flat_callers).then_some(inner)
}

/// Whether `player` saves the volume and `callers` finds only `caller` and one
/// other function.
fn plays<'ix>(
   ix: &'ix Index<'ix>,
   player: usize,
   caller: usize,
   callers: impl Fn(&Func<'ix>) -> Funcs<'ix>,
) -> bool {
   let Ok(player) = ix.func(player) else {
      return false;
   };
   if volume(ix, &player) != Volume::Saved {
      return false;
   }
   let callers = callers(&player);
   let callers = callers.iter().collect::<Vec<_>>();
   let [first, second] = callers[..] else {
      return false;
   };
   first.start == caller || second.start == caller
}

/// How far into a function the player saves the volume. Build 2498's Windows
/// player takes an early return first, about 30 instructions in.
const HEAD: usize = 64;

fn volume(ix: &Index<'_>, func: &Func<'_>) -> Volume {
   match ix.isa {
      Isa::X86_64 { .. } => x86::volume(ix, func),
      Isa::Aarch64 => arm64::volume(func),
      Isa::Thumb2 => Volume::Clobbered,
   }
}

mod x86 {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };

   use super::{
      HEAD,
      Volume,
      volume_register,
   };
   use crate::index::{
      Func,
      Index,
   };

   pub(super) fn volume(ix: &Index<'_>, func: &Func<'_>) -> Volume {
      let Some(code) = ix.image.read(func.start, func.size()) else {
         return Volume::Clobbered;
      };
      let register = Register::XMM0 + u32::from(volume_register(ix.isa));
      let mut decoder = Decoder::with_ip(64, code, func.start as u64, DecoderOptions::NONE);
      for _ in 0..HEAD {
         if !decoder.can_decode() {
            break;
         }
         let insn = decoder.decode();
         // A thunk's size runs past its `ret` into padding cut off mid-instruction.
         if insn.mnemonic() == Mnemonic::Ret {
            break;
         }
         if insn.is_invalid() {
            return Volume::Clobbered;
         }
         let names =
            |op: u32| insn.op_kind(op) == OpKind::Register && insn.op_register(op) == register;
         if !(0..insn.op_count()).any(names) {
            continue;
         }
         let moves = matches!(
            insn.mnemonic(),
            Mnemonic::Movaps | Mnemonic::Movups | Mnemonic::Movss
         );
         return if moves && !names(0) {
            Volume::Saved
         } else {
            Volume::Clobbered
         };
      }
      Volume::Untouched
   }
}

mod arm64 {
   use phoenix_hook::arm64::Insn;

   use super::{
      HEAD,
      Native,
      Volume,
   };
   use crate::index::Func;

   /// `s0`'s fate in `func`'s opening, outlined stubs read in place.
   pub(super) fn volume(func: &Func<'_>) -> Volume {
      for step in func.flat_steps().into_iter().take(HEAD) {
         let Native::Arm64(Insn::Other(word)) = step.native else {
            continue;
         };
         if let Some(fate) = fate(word) {
            return fate;
         }
      }
      Volume::Untouched
   }

   /// What `word` does with `v0`, when it is a SIMD and floating-point
   /// instruction naming register 0 in any field.
   fn fate(word: u32) -> Option<Volume> {
      let field = |at: u32| (word >> at) & 0x1F;
      let load_store = word & 0x0A00_0000 == 0x0800_0000 && word & 0x0400_0000 != 0;
      let data = word & 0x0E00_0000 == 0x0E00_0000;
      if !load_store && !data {
         return None;
      }
      let named = if load_store {
         field(0) == 0 || (word & 0x3800_0000 == 0x2800_0000 && field(10) == 0)
      } else {
         field(0) == 0 || field(5) == 0 || field(16) == 0 || field(10) == 0
      };
      if !named {
         return None;
      }
      let saved = (word & 0xFFFF_FC00 == 0x1E20_4000 && field(5) == 0 && field(0) != 0)
         || (word & 0xBFE0_FC00 == 0x0EA0_1C00 && field(5) == 0 && field(16) == 0 && field(0) != 0)
         || word & 0xFFC0_0000 == 0xBD00_0000
         || word & 0xFFE0_0C00 == 0xBC00_0000
         || (word & 0xFC40_0000 == 0x2C00_0000 && (word >> 23) & 3 != 0);
      Some(if saved {
         Volume::Saved
      } else {
         Volume::Clobbered
      })
   }
}

#[cfg(test)]
mod tests {
   use phoenix_hook::image::Format;

   use super::*;
   use crate::index::{
      op,
      test_image::{
         BASE,
         image,
      },
   };

   #[test]
   fn a_ringtones_volume_is_a_percentage_behind_its_name() {
      const STORE: [u8; 5] = [0xF3, 0x0F, 0x11, 0x4F, 24]; // movss [rdi + 24], xmm1
      let found = |by: f32, most: f32, store: [u8; 5]| {
         let mut code = vec![
            0xF3, 0x0F, 0x5E, 0x0D, 29, 0, 0, 0, // divss xmm1, [by]
            0xF3, 0x0F, 0x5D, 0x0D, 25, 0, 0, 0, // minss xmm1, [most]
            0x48, 0x8D, 0x7C, 0x24, 0x78, // lea rdi, [rsp + 0x78]
            0x4C, 0x89, 0x77, 8, // mov [rdi + 8], r14
            0x4C, 0x89, 0x7F, 16, // mov [rdi + 16], r15
         ];
         code.extend(store);
         code.extend([0x48, 0x89, 7]); // mov [rdi], rax
         let end = BASE + code.len();
         code.extend(by.to_le_bytes());
         code.extend(most.to_le_bytes());
         let image = image(Format::Elf, code);
         let isa = Isa::X86_64 { win64: false };
         ring_volume(
            &Index::new(&image, isa),
            &op::decode(&image, isa, BASE, end),
         )
      };
      assert_eq!(found(100.0, 1.0, STORE), Some(24));
      assert_eq!(found(200.0, 1.0, STORE), None);
      assert_eq!(found(100.0, 2.0, STORE), None);
      // movss [rdi + 24], xmm2, and [rsi + 24], xmm1.
      assert_eq!(found(100.0, 1.0, [0xF3, 0x0F, 0x11, 0x57, 24]), None);
      assert_eq!(found(100.0, 1.0, [0xF3, 0x0F, 0x11, 0x4E, 24]), None);
   }
}
