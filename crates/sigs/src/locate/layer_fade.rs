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

use iced_x86::Mnemonic;

use crate::{
   Found,
   index::{
      Func,
      Index,
      Isa,
      Native,
      Op,
      Step,
      flow::{
         self,
         Val,
         imm_of,
      },
   },
   locate::{
      framed_steps,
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
