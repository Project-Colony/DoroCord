//! Locates the animation Discord's settings open and close with, for the
//! `no-animation-layer-fade` tweak.
//!
//! `layer_host.rs` draws every full window layer (user settings, server
//! settings) with springs named after what they move: `layer-appear` fades the
//! layer itself through Mana's presence helper, `layer-under` the chat behind
//! it, and `standard-sidebar-view-fade` its pages. Newer builds also draw some
//! layers as a card over a scrim. All of them read their value from one Mana
//! function,
//!
//! ```text
//! animate(out, &id, &transition, from, to, _, window, cx, location) -> out
//! ```
//!
//! which steps the spring kept under `id` and copies it to `out`. Presence
//! takes a leaving layer down once `out` says its spring finished.
//!
//! The veil behind a card is Mana's modal host's own, shared with the dialogs,
//! where the window has one. Its spring takes another way than `animate`, and
//! the layer host passes its value to the function drawing the card
//! ([`settings_veil`]).

use iced_x86::{
   Decoder,
   DecoderOptions,
   Mnemonic,
   OpKind,
   Register,
};
use phoenix_hook::image::Format;

use crate::{
   Found,
   index::{
      Func,
      Index,
      Isa,
      Native,
      Op,
      Step,
      Value,
      flow::{
         self,
         Val,
         imm_of,
      },
   },
   locate::{
      framed_steps,
      memory_operand,
      regs_of,
      stack_arity,
   },
   only,
};

const APPEAR: &[u8] = b"layer-appear";
const PAGES: &[u8] = b"standard-sidebar-view-fade";
const UNDER: &[u8] = b"layer-under";
/// The card and scrim, which older builds have not.
const CARD: [&[u8]; 2] = [b"modal-layer-card", b"modal-layer-scrim"];

/// The spring struct is 0x38 bytes on the builds seen.
const MOST: isize = 0x80;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LayerFade {
   pub animate:  usize,
   /// Where `animate` puts the spring's `f32` value in `out`.
   pub value:    usize,
   /// Where it puts whether the spring has come to rest, one byte.
   pub finished: usize,
   /// The springs' names, as the ids hold them: address and length.
   pub names:    Vec<(usize, usize)>,
}

pub fn layer_fade(ix: &Index<'_>) -> Found<LayerFade> {
   let (appear, layer) = named(ix, APPEAR)?;
   let (pages, host) = named(ix, PAGES)?;
   let (under, under_in) = named(ix, UNDER)?;
   if under_in.start != host.start {
      return Err("the layer under is not faded where the settings pages are".to_owned());
   }
   if layer.start != host.start && !host.calls().contains(&layer.start) {
      return Err("the layer host never makes the layer appear".to_owned());
   }
   let found = layer
      .calls()
      .into_iter()
      .filter_map(|callee| presence(ix, &ix.function(callee)?))
      .collect();
   let (animate, value, finished) = only(found, "layer presence")?;
   // The host's own springs go through the same function, straight or through
   // a helper that returns the value alone.
   let direct = |func: &Func<'_>| func.calls().contains(&animate);
   if !direct(&host)
      && !host
         .calls()
         .into_iter()
         .filter_map(|callee| ix.function(callee))
         .any(|callee| callee.start != layer.start && direct(&callee))
   {
      return Err(format!("the layer host never animates with {animate:#x}"));
   }
   let mut names = vec![
      (appear, APPEAR.len()),
      (pages, PAGES.len()),
      (under, UNDER.len()),
   ];
   names.extend(
      CARD
         .iter()
         .filter_map(|name| Some((named(ix, name).ok()?.0, name.len()))),
   );
   Ok(LayerFade {
      animate,
      value,
      finished,
      names,
   })
}

/// The function that settles the card a layer sits on, for Linux x64, the one
/// system it was looked at on.
///
/// ```text
/// card(out, &layer, open, instant, window, cx, veil) -> out
/// ```
///
/// `veil`, a float in `xmm0`, is how much of the shared veil shows, which it
/// hands on at `out + 4`. A closed card stays up while any of the veil does,
/// however still its own spring is. The layer host calls it with the settings
/// open and once more for when they close, and nothing else does, so a dialog's
/// veil never comes through here. None on the older builds without a card,
/// which have no veil either.
pub fn settings_veil(ix: &Index<'_>) -> Found<Option<usize>> {
   if (ix.isa, ix.image.format) != (Isa::X86_64 { win64: false }, Format::Elf) {
      return Err("the settings veil was looked for on Linux x64 alone".to_owned());
   }
   if ix.text(CARD[0]).is_empty() {
      return Ok(None);
   }
   let (_, card) = named(ix, CARD[0])?;
   let (_, host) = named(ix, PAGES)?;
   if card
      .callers()
      .iter()
      .any(|caller| caller.start != host.start)
   {
      return Err("more than the layer host draws the settings card".to_owned());
   }
   let steps = framed_steps(&host);
   let regs = regs_of(ix, &steps);
   let open = ix.isa.arg(2).ok_or("no third argument register")?;
   let mut asked = steps
      .iter()
      .zip(&regs)
      .filter(|(step, _)| step.op == Op::Call(card.start))
      .map(|(_, regs)| imm_of(Value::Reg(open), regs))
      .collect::<Vec<_>>();
   asked.sort_unstable();
   if asked != [Some(0), Some(1)] {
      return Err(format!("the layer host asks for its card with {asked:?}"));
   }
   if stack_arity(ix, &card).is_some() || !hands_on_veil(ix, &card.steps()) {
      return Err(format!("the card at {:#x} takes no veil", card.start));
   }
   Ok(Some(card.start))
}

/// Whether `steps` save `xmm0` as it came in and store it at `out + 4`.
fn hands_on_veil(ix: &Index<'_>, steps: &[Step]) -> bool {
   let insns = steps
      .iter()
      .filter_map(|step| ix.image.read(step.at, usize::from(step.len)))
      .map(|code| Decoder::new(64, code, DecoderOptions::NONE).decode())
      .collect::<Vec<_>>();
   let Some(first) = insns
      .iter()
      .position(|insn| (0..insn.op_count()).any(|op| insn.op_register(op) == Register::XMM0))
   else {
      return false;
   };
   let into_memory = |insn: &iced_x86::Instruction| {
      (insn.op0_kind() == OpKind::Memory && insn.op1_kind() == OpKind::Register)
         .then(|| memory_operand(insn))?
   };
   let Some((frame, slot, _)) =
      into_memory(&insns[first]).filter(|&(base, ..)| base == ix.isa.sp())
   else {
      return false;
   };
   if steps[..first]
      .iter()
      .any(|step| matches!(step.op, Op::Call(_)))
   {
      return false;
   }
   let Some(out) = steps.iter().find_map(|step| {
      match step.op {
         Op::Move { dst, src } if Some(src) == ix.isa.arg(0) => Some(dst),
         _ => None,
      }
   }) else {
      return false;
   };
   let mut veil = Register::None;
   insns[first + 1..].iter().any(|insn| {
      if let Some(to) = into_memory(insn) {
         return to == (out, 4, 4) && insn.op1_register() == veil;
      }
      if insn.op0_kind() == OpKind::Register {
         let from = memory_operand(insn).map(|(base, offset, _)| (base, offset));
         if from == Some((frame, slot)) {
            veil = insn.op0_register();
         } else if insn.op0_register() == veil {
            veil = Register::None;
         }
      }
      false
   })
}

/// Where the literal `name` starts, and the one function loading it.
fn named<'ix>(ix: &'ix Index<'ix>, name: &[u8]) -> Found<(usize, Func<'ix>)> {
   let what = String::from_utf8_lossy(name);
   let loads = ix
      .text(name)
      .into_iter()
      .flat_map(|at| ix.loads_of(at..at + 1))
      .collect::<Vec<_>>();
   let at = only(loads.iter().map(|&(_, at)| at).collect(), &what)?;
   let func = ix
      .funcs(loads.into_iter().map(|(site, _)| site))
      .one(&format!("{what}'s function"))?;
   Ok((at, func))
}

/// `(animate, value, finished)` when `func` is Mana's presence helper: it hands
/// `animate` a spring on its own frame, then reads back a float and a byte it
/// turns around, since a layer that is leaving stays until its spring finished.
fn presence(ix: &Index<'_>, func: &Func<'_>) -> Option<(usize, usize, usize)> {
   let steps = framed_steps(func);
   let regs = regs_of(ix, &steps);
   steps.iter().enumerate().find_map(|(at, step)| {
      let Op::Call(animate) = step.op else {
         return None;
      };
      let Val::Stack(out) = regs[at][usize::from(ix.isa.slot()?)] else {
         return None;
      };
      takes_spring(ix, &steps, &regs, at).then_some(())?;
      let animated = ix.func(animate).ok()?;
      forwards(ix, &animated).then_some(())?;
      let field = |index: usize, base, offset: isize| {
         match regs[index][usize::from(base)] {
            Val::Stack(slot) => Some(slot + offset - out).filter(|field| (0..MOST).contains(field)),
            _ => None,
         }
      };
      let after = steps.iter().enumerate().skip(at + 1);
      let mut values = Vec::new();
      let mut bytes = Vec::new();
      for (index, step) in after {
         match step.op {
            Op::Load {
               reg,
               base,
               offset,
               size: 1,
            } => {
               if let Some(field) = field(index, base, offset)
                  && steps[index + 1..]
                     .iter()
                     .take(3)
                     .any(|next| flips(ix, next, reg))
               {
                  bytes.push(field);
               }
            },
            Op::Load {
               base,
               offset,
               size: 4,
               ..
            }
            | Op::VecLoad {
               base,
               offset,
               size: 4,
               ..
            } => values.extend(field(index, base, offset)),
            _ => {},
         }
      }
      let value = only(values, "spring value").ok()?;
      let finished = only(bytes, "spring rest").ok()?;
      (value != finished).then_some((
         animate,
         usize::try_from(value).ok()?,
         usize::try_from(finished).ok()?,
      ))
   })
}

/// Whether `step` turns the bool in `reg` around.
fn flips(ix: &Index<'_>, step: &Step, reg: crate::index::Reg) -> bool {
   let Some(code) = ix.image.read(step.at, usize::from(step.len)) else {
      return false;
   };
   if step.writes & 1 << reg == 0 {
      return false;
   }
   match step.native {
      Native::X86(Mnemonic::Xor) => {
         let insn = iced_x86::Decoder::new(64, code, iced_x86::DecoderOptions::NONE).decode();
         insn.op1_kind() != iced_x86::OpKind::Register && insn.immediate(1) == 1
      },
      // `eor wD, wN, #1`.
      Native::Arm64(_) => {
         <[u8; 4]>::try_from(code)
            .is_ok_and(|word| u32::from_le_bytes(word) & 0xFFFF_FC00 == 0x5200_0000)
      },
      _ => false,
   }
}

/// Whether the call at `steps[at]` passes what `animate` takes: the id and the
/// transition by address after the return slot, a flag that is off, and on the
/// stack exactly what the ABI leaves for it.
fn takes_spring(ix: &Index<'_>, steps: &[Step], regs: &[flow::Regs], at: usize) -> bool {
   let held = |reg: Option<crate::index::Reg>| reg.map(|reg| regs[at][usize::from(reg)]);
   let on_frame = |index| matches!(held(ix.isa.slot_arg(index)), Some(Val::Stack(_)));
   if !on_frame(0) || !on_frame(1) {
      return false;
   }
   let Val::Stack(sp) = regs[at][usize::from(ix.isa.sp())] else {
      return false;
   };
   // `(offset from sp, size, value)` of what was put there for the call.
   let passed = |slot: isize| {
      steps[..at]
         .iter()
         .enumerate()
         .rev()
         .find_map(|(index, step)| {
            let Op::Store {
               value,
               base,
               offset,
               size,
            } = step.op
            else {
               return None;
            };
            let Val::Stack(base) = regs[index][usize::from(base)] else {
               return None;
            };
            (base + offset - sp == slot).then(|| (size, imm_of(value, &regs[index])))
         })
   };
   let pointer = |slot| matches!(passed(slot), Some((8, _)));
   match ix.isa {
      // After the four register places and the target, a float: the flag, the
      // window, the app and the location.
      Isa::X86_64 { win64: true } => {
         matches!(passed(0x28), Some((1 | 4, Some(0))))
            && [0x30, 0x38, 0x40].into_iter().all(pointer)
            && !pointer(0x48)
      },
      Isa::X86_64 { win64: false } => held(ix.isa.arg(3)) == Some(Val::Imm(0)) && pointer(0),
      Isa::Aarch64 => held(ix.isa.arg(2)) == Some(Val::Imm(0)),
      Isa::Thumb2 => false,
   }
}

/// Whether a hook passing on `animate`'s arguments as [`takes_spring`] knows
/// them hands `func` all it reads.
fn forwards(ix: &Index<'_>, func: &Func<'_>) -> bool {
   let most = match ix.isa {
      Isa::X86_64 { win64: true } => 9,
      Isa::X86_64 { win64: false } => 7,
      _ => 0,
   };
   stack_arity(ix, func).unwrap_or(0) <= most
}

#[test]
fn a_bool_is_turned_around_by_its_own_register_alone() {
   use crate::index::test_image::{
      BASE,
      arm64,
   };

   let code = [
      0x5200_0108, // eor w8, w8, #1
      0x5200_0109, // eor w9, w8, #1
      0x521F_0108, // eor w8, w8, #2
      0xD65F_03C0, // ret
   ];
   arm64(&code, |ix| {
      let steps = ix.func(BASE).unwrap().steps();
      let turned = |at: usize| flips(ix, &steps[at], 8);
      assert_eq!([turned(0), turned(1), turned(2)], [true, false, false]);
   });
}

#[test]
fn a_card_hands_on_the_veil_it_was_called_with() {
   use crate::index::{
      op,
      test_image::{
         BASE,
         image,
      },
   };

   const SAVE: [u8; 5] = [0x0F, 0x29, 0x44, 0x24, 0x10]; // movaps [rsp + 0x10], xmm0

   let hands_on = |save: [u8; 5], reload: u8, at: u8| {
      let code = [
         &save[..],
         &[0x48, 0x89, 0xFB],               // mov rbx, rdi
         &[0x0F, 0x57, 0xC0],               // xorps xmm0, xmm0
         &[0x0F, 0x28, 0x54, 0x24, reload], // movaps xmm2, [rsp + reload]
         &[0xF3, 0x0F, 0x11, 0x53, at],     // movss [rbx + at], xmm2
         &[0xC3],
      ]
      .concat();
      let end = BASE + code.len();
      let image = image(Format::Elf, code);
      let isa = Isa::X86_64 { win64: false };
      hands_on_veil(
         &Index::new(&image, isa),
         &op::decode(&image, isa, BASE, end),
      )
   };
   assert!(hands_on(SAVE, 0x10, 4));
   assert!(!hands_on(SAVE, 0x20, 4), "another float");
   assert!(!hands_on(SAVE, 0x10, 8), "another field");
   let load = [0x0F, 0x28, 0x44, 0x24, 0x10]; // movaps xmm0, [rsp + 0x10]
   assert!(!hands_on(load, 0x10, 4), "set here");
}
