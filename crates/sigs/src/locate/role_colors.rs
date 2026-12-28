//! A member's role color, and the places that draw a name without one.
//!
//! Those are mentions, the member list's role headers, people in voice under
//! their channel, and the dialogs of who reacted and who voted.

use iced_x86::{
   Decoder,
   DecoderOptions,
   Mnemonic,
};
use phoenix_hook::arm64::Insn;

use crate::{
   Found,
   index::{
      Func,
      Index,
      Isa,
      Native,
      Op,
      Reg,
      Step,
      Value,
      flow::{
         self,
         Val,
      },
   },
   locate::{
      ARG,
      arg_offset,
      entry_hookable,
      framed_steps,
      hookable,
      profiles::unthunk,
      regs_of,
      rows::x86_frame,
      seeded_steps,
      stack_arg,
   },
   only,
};

mod arm64;

pub use arm64::{
   MentionRuns,
   mention_runs,
};

/// The most the search for the run at a position spans.
const STYLE_AT_SIZE: usize = 0x100;
/// How many steps before a link's push the builder stores its kind and id.
const PUSH_REACH: usize = 70;

/// The run style markup is drawn with, and the links that cover its text.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct MentionStyle {
   /// `fn(out: &mut Style, &Markup, at: usize) -> &mut Style`.
   pub style_at: usize,
   /// Where a style keeps its mention tag: -1 for none, 2 for a plain one,
   /// and 0 for one in a role's color.
   pub tag:      isize,
   /// Where a style keeps that color, `0xRRGGBB`.
   pub color:    isize,
   /// Where markup keeps its links' pointer, with their count 8 bytes on.
   pub links:    isize,
   /// The size of a link, which opens with the range of text it covers.
   pub stride:   usize,
   /// Where a link keeps its kind, with a user's id 8 bytes on.
   pub kind:     isize,
   /// The kind of a user mention.
   pub user:     u64,
}

/// [`MentionStyle`], from the two painters of chat text and the builder of
/// the markup they paint.
pub fn mention_style(ix: &Index<'_>) -> Found<MentionStyle> {
   let shapers = callees(
      ix,
      &ix.source("markup/src/chat/tree.rs")
         .iter()
         .copied()
         .collect::<Vec<_>>(),
   );
   let painters = callees(
      ix,
      &ix.source("chat-timeline-view/src/text.rs")
         .iter()
         .copied()
         .collect::<Vec<_>>(),
   );
   let style_at = only(
      painters
         .iter()
         .filter(|func| finds_run(ix, func))
         .map(|func| func.start)
         .collect::<Vec<_>>(),
      "the style of a text position",
   )?;
   let (tag, color) = only(
      shared(&callees(ix, &shapers), &callees(ix, &painters))
         .filter_map(|func| role_fields(ix, func))
         .collect::<Vec<_>>(),
      "a mention's role color",
   )?;
   let builder = ix
      .literal(b"unknown-game")
      .and(&ix.literal(b"@everyone"))
      .one("the markup builder")?;
   let (push, user) = user_link(&builder, tag)?;
   let (links, stride, kind) =
      link_list(ix, &ix.func(push)?).ok_or("the link push does not append a range and its link")?;
   Ok(MentionStyle {
      style_at,
      tag,
      color,
      links,
      stride,
      kind,
      user,
   })
}

/// [`MentionRuns`] of the chat layout on Linux, which looks a text position's
/// style up inline, so [`MentionStyle::style_at`] never runs for a message.
/// `style` tells what a run's style and a link hold.
pub fn laid_out_runs(ix: &Index<'_>, style: &MentionStyle) -> Found<MentionRuns> {
   if !matches!(ix.isa, Isa::X86_64 { win64: false }) {
      return Err("the chat layout's markup was only read on Linux x86-64".to_owned());
   }
   let layout = ix
      .literal(b"mention-pill")
      .and(&ix.literal(b"role-mention-dot"))
      .one("the chat layout")?;
   hookable(ix, layout.start)?;
   // Both return through a slot, so their markup comes second.
   let markup = ix.isa.slot_arg(0).ok_or("no second argument")?;
   let lookups = |func: &Func<'_>| {
      let steps = func.steps();
      (0..steps.len())
         .filter_map(|at| run_lookup(ix, &steps, at))
         .filter(|&(list, ..)| holds_argument(ix, &steps, list, markup))
         .map(|(_, found)| found)
         .collect::<Vec<_>>()
   };
   let known = only(lookups(&ix.func(style.style_at)?), "the runs of markup")?;
   let (runs, run, kept) = only(lookups(&layout), "the runs the chat layout reads")?;
   if (runs, run, kept) != known {
      return Err("the chat layout reads other runs than the painters".to_owned());
   }
   Ok(MentionRuns {
      readers: vec![layout.start],
      runs,
      run,
      tag: kept + style.tag,
      color: kept + style.color,
      links: style.links,
      link: style.stride,
      kind: style.kind,
      user: style.user,
   })
}

/// `(list, (runs, run, style))` when `steps[at]` copies out the style of the run
/// a loop found: the step before it that loads the runs' count, where markup
/// keeps their pointer, a run's size and where in a run its style is, which goes
/// on to the run's end.
fn run_lookup(ix: &Index<'_>, steps: &[Step], at: usize) -> Option<(usize, (isize, usize, isize))> {
   /// How far before its copy the search of a style begins.
   const REACH: usize = 40;
   const RCX: Reg = 1;
   const RSI: Reg = 6;
   if !copies_run(ix, &steps[at]) {
      return None;
   }
   let from = at.saturating_sub(REACH);
   let before = &steps[from..at];
   let words = before.iter().rev().find_map(|step| {
      match step.op {
         Op::Imm { reg: RCX, value } => isize::try_from(value).ok(),
         _ => None,
      }
   })?;
   let style = before.iter().rev().find_map(|step| {
      match step.op {
         Op::Offset {
            reg: RSI,
            base: RSI,
            offset,
         } => Some(offset),
         _ => None,
      }
   })?;
   let run = style + words * 8;
   let next = before.iter().rposition(
      |step| matches!(step.op, Op::Offset { reg, base, offset } if reg == base && offset == run),
   )?;
   let loads = before[..next]
      .iter()
      .enumerate()
      .filter_map(|(at, step)| {
         match step.op {
            Op::Load {
               base,
               offset,
               size: 8,
               ..
            } => Some((at, base, offset)),
            _ => None,
         }
      })
      .collect::<Vec<_>>();
   // The loop tests the count before it loads the pointer.
   let &[.., (count, markup, length), (_, base, runs)] = &loads[..] else {
      return None;
   };
   (markup == base && length == runs + 8)
      .then_some((from + count, (runs, usize::try_from(run).ok()?, style)))
}

/// Whether the load at `steps[at]` goes through the argument in `arg`: `arg`
/// itself, or a reload of the one slot it was spilled to.
fn holds_argument(ix: &Index<'_>, steps: &[Step], at: usize, arg: Reg) -> bool {
   let Op::Load { base, .. } = steps[at].op else {
      return false;
   };
   let Some(set) = steps[..at].iter().rfind(|step| step.writes >> base & 1 == 1) else {
      return base == arg;
   };
   let sp = ix.isa.sp();
   let Op::Load {
      base: from,
      offset: slot,
      size: 8,
      ..
   } = set.op
   else {
      return false;
   };
   let stores = steps
      .iter()
      .enumerate()
      .filter(|(_, step)| {
         matches!(step.op, Op::Store { base, offset, .. } if base == sp && offset == slot)
      })
      .collect::<Vec<_>>();
   let [(at, spill)] = stores[..] else {
      return false;
   };
   from == sp
      && matches!(spill.op, Op::Store { value: Value::Reg(value), size: 8, .. } if value == arg)
      && steps[..at].iter().all(|step| step.writes >> arg & 1 == 0)
}

/// Every function `funcs` call, each once.
fn callees<'ix>(ix: &'ix Index<'ix>, funcs: &[Func<'ix>]) -> Vec<Func<'ix>> {
   let mut starts = funcs.iter().flat_map(Func::calls).collect::<Vec<_>>();
   starts.sort_unstable();
   starts.dedup();
   starts
      .into_iter()
      .filter_map(|start| ix.func(start).ok())
      .collect()
}

fn shared<'a, 'ix>(
   a: &'a [Func<'ix>],
   b: &'a [Func<'ix>],
) -> impl Iterator<Item = &'a Func<'ix>> + 'a {
   a.iter()
      .filter(|func| b.iter().any(|other| other.start == func.start))
}

/// The pinned builds copy both link records and text styles in bytes or qwords.
fn copies_run(ix: &Index<'_>, step: &Step) -> bool {
   matches!(step.native, Native::X86(Mnemonic::Movsb | Mnemonic::Movsq))
      && ix
         .image
         .read(step.at, usize::from(step.len))
         .is_some_and(|code| {
            Decoder::new(64, code, DecoderOptions::NONE)
               .decode()
               .has_rep_prefix()
         })
}

/// Whether `func` copies out the style of the run its position falls in: a
/// short loop over the runs of its second argument that ends in one block copy.
/// Linux makes the style of a position past them in a call.
fn finds_run(ix: &Index<'_>, func: &Func<'_>) -> bool {
   let Some(markup) = ix.isa.arg(1) else {
      return false;
   };
   let steps = func.steps();
   func.size() <= STYLE_AT_SIZE
      && func.calls().len() <= 1
      && steps
         .iter()
         .any(|step| matches!(step.op, Op::Load { base, size: 8, .. } if base == markup))
      && steps.iter().any(|step| copies_run(ix, step))
}

/// `(tag, color)` when `func` picks a run's text color: it tests a tag of its
/// style against -1, and hands the color kept with it to the palette.
fn role_fields(ix: &Index<'_>, func: &Func<'_>) -> Option<(isize, isize)> {
   let color_arg = ix.isa.arg(3)?;
   let steps = func.steps();
   let (at, style, tag) = steps.windows(2).enumerate().find_map(|(i, pair)| {
      match (pair[0].op, pair[1].op) {
         (
            Op::Load {
               reg,
               base,
               offset,
               size: 4,
            },
            Op::Cmp { reg: tested, value },
         ) if reg == tested && value & 0xFFFF_FFFF == 0xFFFF_FFFF => Some((i, base, offset)),
         _ => None,
      }
   })?;
   let color = steps[at..]
      .iter()
      .take_while(|step| !flow::calls(step))
      .find_map(|step| {
         match step.op {
            Op::Load {
               reg,
               base,
               offset,
               size: 4,
            } if reg == color_arg && base == style => Some(offset),
            _ => None,
         }
      })?;
   Some((tag, color))
}

/// `(push, kind)` of the builder's user mentions: the plain mentions whose
/// link is a kind followed by an id from a register. A role's link keeps a
/// constant between the two.
fn user_link(builder: &Func<'_>, tag: isize) -> Found<(usize, u64)> {
   let steps = builder.steps();
   let mut found = Vec::new();
   for (at, step) in steps.iter().enumerate() {
      if !matches!(step.op, Op::Store { value: Value::Imm(2), offset, size: 4, .. } if offset == tag)
      {
         continue;
      }
      let Some(call) = (at..steps.len().min(at + PUSH_REACH)).find(|&i| flow::calls(&steps[i]))
      else {
         continue;
      };
      let Some(push) = builder.callee(&steps[call]) else {
         continue;
      };
      let kind = steps[at..call].iter().rev().find_map(|step| {
         match step.op {
            Op::Store {
               value: Value::Imm(kind),
               base,
               offset,
               size: 8,
            } => Some((kind, base, offset)),
            _ => None,
         }
      });
      let Some((kind, base, slot)) = kind else {
         continue;
      };
      let id = steps[at.saturating_sub(PUSH_REACH)..call]
         .iter()
         .rev()
         .find_map(|step| {
            match step.op {
               Op::Store {
                  value,
                  base: to,
                  offset,
                  size: 8,
               } if to == base && offset == slot + 8 => Some(value),
               _ => None,
            }
         });
      if matches!(id, Some(Value::Reg(_))) {
         found.push((push, kind));
      }
   }
   only(found, "the builder's user mention")
}

/// `(links, stride, kind)` from the push of a link: the list's pointer field,
/// the record's size, and the link's place after the range in it.
fn link_list(ix: &Index<'_>, push: &Func<'_>) -> Option<(isize, usize, isize)> {
   const RCX: usize = 1;
   let steps = push.steps();
   // The link's full record is copied in bytes or in 64-bit words.
   let copy = steps.iter().position(|step| copies_run(ix, step))?;
   let Val::Imm(count) = regs_of(ix, &steps)[copy][RCX] else {
      return None;
   };
   let width = if matches!(steps[copy].native, Native::X86(Mnemonic::Movsq)) {
      8
   } else {
      1
   };
   let stride = usize::try_from(count).ok()?.checked_mul(width)?;
   if stride < 32 {
      return None;
   }
   let count = steps[copy..]
      .iter()
      .find_map(|step| step.op.stored_reg())?
      .1;
   // The record's address, loaded for the copy, and the two bounds at its
   // start.
   let (frame, record): (Reg, isize) = steps[..copy].iter().rev().find_map(|step| {
      match step.op {
         Op::Offset { base, offset, .. } if offset < 0 => Some((base, offset)),
         // System V frames can keep it at their very end.
         Op::Move { src, .. } if src == ix.isa.sp() => Some((src, 0)),
         _ => None,
      }
   })?;
   let stores = |at: isize, size: u8| {
      steps.iter().any(|step| {
         match step.op {
            Op::Store {
               base,
               offset,
               size: wide,
               ..
            }
            | Op::VecStore {
               base,
               offset,
               size: wide,
               ..
            } => base == frame && offset == at && wide == size,
            _ => false,
         }
      })
   };
   (stores(record, 8) && stores(record + 8, 8)).then_some((count - 8, stride, 0x10))
}

/// The argument of [`MemberGroup::header`] holding its server's tag, with the
/// id in the next.
pub const GROUP_GUILD: usize = 4;
/// The register Win64 frames address their slots from.
const RBP: Reg = 5;

/// The register `ix`'s frames address their slots from.
const fn frame_reg(ix: &Index<'_>) -> Reg {
   x86_frame(ix.isa.arg(4).is_none()).0
}

/// Where an element ID made of a name and a number keeps the number.
const ID_NUMBER: isize = 0x10;

/// A role's header in the member list.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct MemberGroup {
   /// Takes the role id's text, its length and, from [`GROUP_GUILD`], the
   /// server as an `Option<u64>`.
   pub header: usize,
   /// Its call of `text_color(node, rgba: u32) -> node`, whose color the
   /// role's name and count inherit.
   pub color:  usize,
}

/// [`MemberGroup`], given any copy of `text_color`.
pub fn member_group(ix: &Index<'_>, text_color: usize) -> Found<MemberGroup> {
   let list = ix.source("channel-members/src/mana_member_list.rs");
   let header = ix
      .literal(b"CHANNEL_MEMBERS_A11Y_LABEL")
      .filter(|func| {
         func
            .callers()
            .iter()
            .any(|caller| list.iter().any(|func| func.start == caller.start))
      })
      .one("the member list's role header")?;
   // Win64 has it on the stack, and System V in a register it may spill.
   let seeds = ix.isa.arg(GROUP_GUILD).map(|reg| (reg, 0));
   let steps = seeded_steps(ix, framed_steps(&header), seeds.as_slice());
   let mut spills = Vec::new();
   let takes_server = steps.iter().zip(&regs_of(ix, &steps)).any(|(step, regs)| {
      let held = |reg: Reg| {
         let value = regs[usize::from(reg)];
         arg_offset(value) == Some(0)
            || matches!(value, Val::Spilled { slot, bias: 0 } if spills.contains(&slot))
      };
      if let Native::Arm64(Insn::Cbz { rt, .. }) = step.native {
         return held(rt);
      }
      match step.op {
         Op::Cmp { reg, value: 0 } => held(reg),
         Op::Test {
            lhs,
            rhs: Value::Reg(rhs),
            ..
         } if lhs == rhs => held(lhs),
         Op::CmpMem {
            base,
            offset,
            size: 8,
            value: 0,
         } => {
            matches!(regs[usize::from(base)], Val::Stack(at) if spills.contains(&(at + offset))
               || stack_arg(ix, at + offset) == Some(GROUP_GUILD))
         },
         Op::Store {
            value: Value::Reg(reg),
            base,
            offset,
            size: 8,
         } if held(reg) => {
            if let Val::Stack(at) = regs[usize::from(base)] {
               spills.push(at + offset);
            }
            false
         },
         _ => false,
      }
   });
   if !takes_server {
      return Err("the role header's server moved".to_owned());
   }
   let convert = ix.func(text_color)?.call(0)?.start;
   let colors = header
      .calls_at()
      .into_iter()
      .filter(|&(_, callee)| {
         ix.func(callee)
            .and_then(|func| func.call(0))
            .is_ok_and(|first| first.start == convert)
      })
      .collect();
   let (color, setter) = only(colors, "the role header's text color")?;
   if ix.isa == Isa::Aarch64 {
      entry_hookable(ix, header.start)?;
      arm64::hookable_call(ix, color, setter)?;
   }
   Ok(MemberGroup {
      header: header.start,
      color,
   })
}

/// How far into a seeded argument `val` points.
const fn pointed(val: Val) -> Option<isize> {
   match val {
      Val::Stack(at) if at > ARG / 2 => Some(at - ARG),
      _ => None,
   }
}

/// How the message box draws the pill of a user's mention.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct ComposerMention {
   /// The call wrapping the tooltip's optional guild and user in an Arc.
   pub tooltip: usize,
   /// Its calls of `fn(out: &mut [Hsla; 2], cx) -> out` for the colors of its
   /// text and background, and the ones under the pointer.
   pub colors:  [usize; 2],
   /// `fn(out: &mut Color, &Color, hovered: bool, cx) -> out`, which picks
   /// those of a role's pill.
   pub style:   usize,
   /// `fn(out: &mut Color, tag: u32, rgb: u32, cx) -> out`, the role color as
   /// the user's settings have it drawn. A color opens with a tag, 1 for one.
   pub color:   usize,
}

/// [`ComposerMention`], from the pill's tooltip and the role pills around it.
pub fn composer_mention(ix: &Index<'_>) -> Found<ComposerMention> {
   /// The most the function that picks a role pill's colors spans.
   const STYLE_SIZE: usize = 0x80;
   const NAME: &[u8] = b"text-area-user-mention";
   let color = ix.isa.arg(1).ok_or("no second argument")?;
   // 101652 inlines the pill in the composer. Start at the user label,
   // excluding the adjacent role, game and channel mention styles.
   let mut found = Vec::new();
   for pill in ix.literal(NAME).iter() {
      let steps = pill.flat_steps();
      let Some(label) = steps.iter().find(|step| {
         matches!(step.op, Op::Addr { target, .. } if ix.image.read(target, NAME.len()) == Some(NAME))
      }) else {
         continue;
      };
      let calls = pill
         .calls_at()
         .into_iter()
         .filter(|&(site, _)| site > label.at)
         .collect::<Vec<_>>();
      let Some((start, &(tooltip, _))) = calls
         .iter()
         .enumerate()
         .find(|(_, (_, target))| ix.func(*target).is_ok_and(|func| tooltip_arc(ix, &func)))
      else {
         continue;
      };
      for pair in calls[start + 1..].windows(2).take(18) {
         let [(rest, plain), (hover, hovered)] = pair else {
            continue;
         };
         if plain == hovered {
            continue;
         }
         let Ok(callee) = ix.func(*plain) else {
            continue;
         };
         for style in callee
            .callers()
            .iter()
            .filter(|func| func.size() <= STYLE_SIZE)
         {
            if style.calls().contains(hovered)
               && style.steps().iter().any(|step| {
                  step.op
                     == Op::CmpMem {
                        base:   color,
                        offset: 0,
                        size:   4,
                        value:  1,
                     }
               })
            {
               found.push((tooltip, style.start, [*rest, *hover]));
            }
         }
      }
   }
   let (tooltip, style, colors) = only(found, "the role pill's colors")?;
   let fills = ix
      .func(style)?
      .callers()
      .iter()
      .flat_map(|func| fills_of(ix, func, style))
      .collect();
   Ok(ComposerMention {
      tooltip,
      colors,
      style,
      color: only(fills, "the role pill's color")?,
   })
}

/// The tooltip's three words follow the two reference counts in the Arc.
/// Check both counts and the copy of the last word.
fn tooltip_arc(ix: &Index<'_>, func: &Func<'_>) -> bool {
   if func.size() > 112 {
      return false;
   }
   let result = ix.isa.ret();
   let steps = func.steps();
   [0, 8].into_iter().all(|at| {
      steps
         .iter()
         .any(|s| matches!(s.op,Op::Store{base,offset,size:8,..} if base==result && offset==at))
   }) && steps
      .iter()
      .any(|s| matches!(s.op,Op::Store{base,offset:32,size:8,..} if base==result))
      && steps.iter().any(|s| {
         matches!(s.op, Op::Load {
            offset: 16,
            size: 8,
            ..
         })
      })
}

/// What `func` fills the slot with that it hands `reader` second.
fn fills_of(ix: &Index<'_>, func: &Func<'_>, reader: usize) -> Vec<usize> {
   let steps = func.flat_steps();
   let passed = |call: usize, arg: usize| {
      let reg = ix.isa.arg(arg)?;
      let last = steps[..call]
         .iter()
         .rev()
         .find(|step| step.writes >> reg & 1 == 1)?;
      match last.op {
         Op::Offset {
            base: RBP, offset, ..
         } => Some(offset),
         _ => None,
      }
   };
   let calls = steps
      .iter()
      .enumerate()
      .filter_map(|(at, step)| Some((at, func.callee(step)?)))
      .collect::<Vec<_>>();
   calls
      .iter()
      .filter(|&&(_, callee)| callee == reader)
      .filter_map(|&(at, _)| {
         let slot = passed(at, 1)?;
         calls
            .iter()
            .rev()
            .skip_while(|&&(later, _)| later >= at)
            .find(|&&(before, _)| passed(before, 0) == Some(slot))
            .map(|&(_, callee)| callee)
      })
      .collect()
}

/// The name of someone in voice, under their channel.
///
/// Its row colors the box around the name with the theme's plain text, or in
/// some states with the color in one of its frame's slots, which the name in
/// it takes too.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct VoiceName {
   /// The row's call of `fn(out, node, &State) -> out` that picks one, where
   /// a state opens with a `&bool` for the slot's color and that slot's
   /// address. The rest are offsets of the row's slots from
   /// [`super::Frame::of`], or on arm64 from the state.
   pub site:   usize,
   /// The color, `0xRRGGBBAA`.
   pub color:  isize,
   /// The tag of the server's `Option<u64>`.
   pub server: isize,
   /// The server's id.
   pub guild:  isize,
   pub user:   isize,
}

const VOICE_NAME: &[u8] = b"voice-user-name-leaf";

/// [`VoiceName`], from the row's call that hands the person and the color on
/// and the call before it that takes the color's address.
pub fn voice_name(ix: &Index<'_>) -> Found<VoiceName> {
   if ix.isa == Isa::Aarch64 {
      return arm64::voice_name(ix);
   }
   // More than one view can use this element ID. Require a single row
   // with the matching user, server and name color layout.
   crate::locate::one_decoded("the voice user row", ix.literal(VOICE_NAME), |row| {
      voice_row(ix, row)
   })
}

fn voice_row(ix: &Index<'_>, row: Func<'_>) -> Found<VoiceName> {
   let steps = row.flat_steps();
   let frame = frame_reg(ix);
   let user = steps
      .iter()
      .enumerate()
      .find_map(|(at, step)| {
         let Op::Addr { reg, target } = step.op else {
            return None;
         };
         (ix.image.read(target, VOICE_NAME.len()) == Some(VOICE_NAME))
            .then(|| id_number(&steps, at, reg, frame))
            .flatten()
      })
      .ok_or("the voice user's id is in no slot")?;
   let calls = steps
      .iter()
      .enumerate()
      .filter(|(_, step)| row.callee(step).is_some())
      .map(|(at, _)| at)
      .collect::<Vec<_>>();
   let people = calls
      .windows(2)
      .filter_map(|pair| person_slots(ix, &steps, pair[0] + 1, pair[1]))
      .collect();
   let (server, guild, color) = only(people, "the voice user's name")?;
   let sites = calls
      .windows(2)
      .filter(|pair| takes_address(&steps[pair[0] + 1..pair[1]], frame, color))
      .filter(|pair| {
         row.callee(&steps[pair[1]])
            .is_some_and(|callee| picks_color(ix, callee))
      })
      .map(|pair| steps[pair[1]].at)
      .collect();
   Ok(VoiceName {
      site: only(sites, "the box of the voice user's name")?,
      color,
      server,
      guild,
      user,
   })
}

/// The slot of `frame` that `steps[at]` finds `reg` loaded from.
fn slot_of(steps: &[Step], at: usize, reg: Reg, frame: Reg) -> Option<isize> {
   let last = steps[..at]
      .iter()
      .rev()
      .find(|step| step.writes >> reg & 1 == 1)?;
   match last.op {
      Op::Load { base, offset, .. } if base == frame => Some(offset),
      _ => None,
   }
}

/// The slot of the number in the element ID whose name `steps[at]` loads into
/// `name`.
fn id_number(steps: &[Step], at: usize, name: Reg, frame: Reg) -> Option<isize> {
   const REACH: usize = 8;
   let stores = (at + 1..steps.len().min(at + REACH))
      .filter_map(|i| {
         match steps[i].op {
            Op::Store {
               value: Value::Reg(reg),
               base,
               offset,
               size: 8,
            } => Some((i, reg, base, offset)),
            _ => None,
         }
      })
      .collect::<Vec<_>>();
   let &(_, _, id, start) = stores.iter().find(|&&(_, reg, ..)| reg == name)?;
   let &(i, number, ..) = stores
      .iter()
      .find(|&&(.., base, offset)| base == id && offset == start + ID_NUMBER)?;
   slot_of(steps, i, number, frame)
}

/// The slots of the server's tag and id and of the color that
/// `steps[from..call]` put into the struct the call takes fifth.
fn person_slots(
   ix: &Index<'_>,
   steps: &[Step],
   from: usize,
   call: usize,
) -> Option<(isize, isize, isize)> {
   /// Where Win64 passes the fifth argument.
   const FIFTH: isize = 0x20;
   let stores = (from..call)
      .filter_map(|i| {
         match steps[i].op {
            Op::Store {
               value: Value::Reg(reg),
               base,
               offset,
               size,
            } => Some((base, offset, size, i, reg)),
            _ => None,
         }
      })
      .collect::<Vec<_>>();
   // System V passes it in a register.
   let person = ix.isa.arg(4).or_else(|| {
      stores
         .iter()
         .find(|&&(base, offset, ..)| base == ix.isa.sp() && offset == FIFTH)
         .map(|&(.., person)| person)
   })?;
   let frame = frame_reg(ix);
   let slot = |at: isize, wide: u8| {
      let &(.., i, reg) = stores
         .iter()
         .find(|&&(base, offset, size, ..)| base == person && offset == at && size == wide)?;
      slot_of(steps, i, reg, frame)
   };
   let colors = stores
      .iter()
      .filter(|&&(base, _, size, ..)| base == person && size == 4)
      .map(|&(_, offset, ..)| offset)
      .collect();
   Some((
      slot(0, 8)?,
      slot(8, 8)?,
      slot(only(colors, "the name's color").ok()?, 4)?,
   ))
}

/// Whether `steps` put the address of `frame`'s `slot` second in a struct.
fn takes_address(steps: &[Step], frame: Reg, slot: isize) -> bool {
   steps.windows(2).any(|pair| {
      matches!(
         (pair[0].op, pair[1].op),
         (
            Op::Offset { reg, base, offset },
            Op::Store { value: Value::Reg(value), offset: 8, size: 8, .. },
         ) if reg == value && base == frame && offset == slot
      )
   })
}

/// Whether `func` tests the bool its third argument first points at.
fn picks_color(ix: &Index<'_>, func: usize) -> bool {
   let (Some(state), Ok(func)) = (ix.isa.arg(2), ix.func(func)) else {
      return false;
   };
   func.steps().windows(2).any(|pair| {
      matches!(
         (pair[0].op, pair[1].op),
         (
            Op::Load { reg, base, offset: 0, size: 8 },
            Op::CmpMem { base: tested, offset: 0, size: 1, value: 0 },
         ) if base == state && tested == reg
      )
   })
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct DialogName {
   pub avatar: usize,
   /// Where the person `avatar` takes keeps the user's id, or `None` when it
   /// takes the id itself.
   pub user:   Option<isize>,
   pub site:   usize,
}

pub fn reactor_name(ix: &Index<'_>) -> Found<DialogName> {
   dialog_name(ix, false)
}

pub fn voter_name(ix: &Index<'_>) -> Found<DialogName> {
   dialog_name(ix, true)
}

fn dialog_name(ix: &Index<'_>, poll: bool) -> Found<DialogName> {
   const NAME: &[u8] = b"reactor-name";
   let reactor = ix.literal(NAME).one("the reactor row")?;
   let steps = reactor.flat_steps();
   let named = steps
      .iter()
      .position(|step| {
         matches!(step.op, Op::Addr { target, .. } if ix.image.read(target, NAME.len()) == Some(NAME))
      })
      .ok_or("the reactor row loads no name")?;
   let before = steps[..named]
      .iter()
      .filter_map(|step| reactor.callee(step))
      .collect::<Vec<_>>();
   let &[.., _, text, line] = before.as_slice() else {
      return Err("the reactor's name is made in fewer calls".to_owned());
   };

   // On Win64 101989 the reactor calls a jump thunk and the voter calls
   // the text builder directly. Keep the call sites in the rows themselves.
   let text = unthunk(ix, text);
   let name = |pair: &[(usize, usize)]| pair[1].1 == line && unthunk(ix, pair[0].1) == text;
   let voter = ix
      .source("poll_voters.rs")
      .filter(|row| row.calls_at().windows(2).any(name))
      .one("the poll voter row")?;
   let second = ix.isa.slot_arg(0).ok_or("no second argument register")?;
   let calls = voter.calls();
   // Both dialogs call the same avatar builder with the person second.
   // Its first word read from the person follows the two-word display name.
   // Later calls no longer retain the person on 101652.
   let avatars = before
      .iter()
      .copied()
      .filter(|a| calls.contains(a))
      .filter_map(|addr| {
         let func = ix.func(addr).ok()?;
         if !(180..=360).contains(&func.size()) {
            return None;
         }
         let user = first_word(ix, &func, second)?;
         if user != 0x10 {
            return None;
         }
         Some((addr, user))
      })
      .collect();
   let (avatar, user) = only(avatars, "the dialog's avatar")?;
   let row = |row: Func<'_>| {
      let made = row.calls_at();
      let site = only(
         made
            .windows(2)
            .filter(|pair| name(pair))
            .map(|p| p[1].0)
            .collect(),
         "dialog name",
      )?;
      let avatar = only(
         made
            .iter()
            .filter(|&&(at, f)| at < site && f == avatar)
            .map(|&(at, _)| at)
            .collect(),
         "avatar call",
      )?;
      Ok::<_, String>(DialogName {
         avatar,
         user: Some(user),
         site,
      })
   };
   let found = row(if poll { voter } else { reactor })?;
   // The Windows row was not read for its call of the member's avatar.
   if poll && matches!(ix.isa, Isa::X86_64 { win64: false }) {
      return member_avatar(ix, &voter.flat_steps(), &found);
   }
   if ix.isa == Isa::Aarch64 {
      arm64::hookable_call(ix, found.site, line)?;
      if poll {
         return arm64::member_avatar(ix, &voter, &found);
      }
      arm64::hookable_call(ix, found.avatar, avatar)?;
   }
   Ok(found)
}

/// The voter row's call for the avatar of a server's member on Linux x86-64,
/// as [`arm64::member_avatar`]. It is the last call before the one both
/// dialogs share, which the row makes only when this one finds no member. It
/// takes the same server, and the user's id itself.
fn member_avatar(ix: &Index<'_>, steps: &[Step], shared: &DialogName) -> Found<DialogName> {
   let arg = |index| ix.isa.arg(index).ok_or("no such argument register");
   let [out, user, some, guild, sixth] = [arg(0)?, arg(1)?, arg(2)?, arg(3)?, arg(5)?];
   let regs = regs_of(ix, steps);
   let holds = |at: usize, reg: Reg| regs[at][usize::from(reg)];
   let calls = (0..steps.len())
      .filter(|&at| flow::calls(&steps[at]))
      .collect::<Vec<_>>();
   let avatars = calls
      .windows(3)
      .filter_map(|made| {
         let &[before, member, fallback] = made else {
            return None;
         };
         let equal = |reg| {
            matches!(holds(member, reg), Val::Spilled { .. })
               && holds(member, reg) == holds(fallback, reg)
         };
         let falls_back = (member + 1..fallback).any(|at| {
            matches!(
               (steps[at].op, steps[at + 1].op),
               (
                  Op::CmpMem { base, offset, size: 8, value: u64::MAX },
                  Op::Branch(to),
               ) if matches!(holds(at, base), Val::Stack(slot) if holds(member, out) == Val::Stack(slot + offset))
                  && (steps[at].at..steps[fallback].at).contains(&to)
            )
         });
         (steps[fallback].at == shared.avatar
            && falls_back
            && equal(some)
            && equal(guild)
            && arm64::loads_id(&steps[..member], user)
            // The detour hands five arguments on.
            && steps[before + 1..member].iter().all(|step| step.writes >> sixth & 1 == 0))
         .then_some(steps[member].at)
      })
      .collect();
   Ok(DialogName {
      avatar: only(avatars, "the voter's server avatar")?,
      user: None,
      ..*shared
   })
}

fn first_word(ix: &Index<'_>, func: &Func<'_>, arg: Reg) -> Option<isize> {
   let steps = seeded_steps(ix, func.flat_steps(), &[(arg, 0)]);
   steps
      .iter()
      .zip(&regs_of(ix, &steps))
      .find_map(|(step, regs)| {
         match step.op {
            Op::Load {
               base,
               offset,
               size: 8,
               ..
            } => pointed(regs[usize::from(base)]).map(|at| at + offset),
            _ => None,
         }
      })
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
   fn a_run_is_looked_up_in_the_spilled_markup() {
      const SPILL: [u8; 5] = [0x48, 0x89, 0x74, 0x24, 24]; // mov [rsp + 24], rsi
      let looked_up = |opening: &[u8], count: u8, words: u8| {
         let mut code = opening.to_vec();
         code.extend([
            0x48, 0x8B, 0x6C, 0x24, 24, // mov rbp, [rsp + 24]
            0x48, 0x8B, 0x4D, count, // mov rcx, [rbp + count]
            0x48, 0x8B, 0x45, 32, // mov rax, [rbp + 32]
            0x48, 0x6B, 0xC9, 104, // imul rcx, rcx, 104
            0x48, 0x03, 0x34, 0x10, // add rsi, [rax + rdx]
            0x48, 0x83, 0xC2, 104, // add rdx, 104
            0x48, 0x8D, 0x34, 0x10, // lea rsi, [rax + rdx]
            0x48, 0x83, 0xC6, 8, // add rsi, 8
            0xB9, words, 0, 0, 0, // mov ecx, words
         ]);
         let copy = BASE + code.len();
         code.extend([0xF3, 0x48, 0xA5]); // rep movsq
         let end = BASE + code.len();
         let image = image(Format::Elf, code);
         let isa = Isa::X86_64 { win64: false };
         let ix = Index::new(&image, isa);
         let steps = op::decode(&image, isa, BASE, end);
         let at = steps.iter().position(|step| step.at == copy)?;
         let (list, found) = run_lookup(&ix, &steps, at)?;
         holds_argument(&ix, &steps, list, isa.slot_arg(0)?).then_some(found)
      };
      assert_eq!(looked_up(&SPILL, 40, 12), Some((32, 104, 8)));
      assert_eq!(looked_up(&SPILL, 48, 12), None, "no pointer and its count");
      assert_eq!(looked_up(&SPILL, 40, 11), None, "no style up to a run's end");
      assert_eq!(looked_up(&SPILL.repeat(2), 40, 12), None, "a slot used again");
      // mov rsi, rdi, and mov [rsp + 24], rdx.
      let moved = [&[0x48, 0x89, 0xFE][..], &SPILL].concat();
      assert_eq!(looked_up(&moved, 40, 12), None, "another argument");
      assert_eq!(looked_up(&[0x48, 0x89, 0x54, 0x24, 24], 40, 12), None);
   }

   #[test]
   fn the_voters_member_is_asked_for_before_the_shared_avatar() {
      const ID: &[u8] = &[0x4D, 0x8B, 0x37]; // mov r14, [r15]
      // The voter row of the Linux build of 11 December 2026.
      let found = |id: &[u8], sixth: &[u8], tested: u8, guild: u8| {
         let mut code = vec![0xE8, 0, 0, 0, 0]; // call
         code.extend(id); // r14 = the user's id
         code.extend(sixth);
         code.extend([
            0x48, 0x8D, 0x7C, 0x24, 0x40, // lea rdi, [rsp + 0x40]
            0x4C, 0x89, 0xF6, // mov rsi, r14
            0x48, 0x8B, 0x54, 0x24, 0x10, // mov rdx, [rsp + 0x10]
            0x48, 0x8B, 0x4C, 0x24, 0x20, // mov rcx, [rsp + 0x20]
            0x4D, 0x8D, 0x44, 0x24, 0x20, // lea r8, [r12 + 0x20]
         ]);
         let member = BASE + code.len();
         code.extend([
            0xE8, 0, 0, 0, 0, // call
            0x48, 0x83, 0x7C, 0x24, tested, 0xFF, // cmp qword [rsp + tested], -1
            0x74, 0x02, // je past the jump
            0xEB, 0x1C, // jmp past the shared call
            0x48, 0x8D, 0x7C, 0x24, 0x60, // lea rdi, [rsp + 0x60]
            0x48, 0x89, 0xDE, // mov rsi, rbx
            0x48, 0x8B, 0x54, 0x24, 0x10, // mov rdx, [rsp + 0x10]
            0x48, 0x8B, 0x4C, 0x24, guild, // mov rcx, [rsp + guild]
            0x4D, 0x8D, 0x44, 0x24, 0x20, // lea r8, [r12 + 0x20]
         ]);
         let shared = DialogName {
            avatar: BASE + code.len(),
            user:   Some(16),
            site:   BASE,
         };
         code.extend([0xE8, 0, 0, 0, 0, 0xC3]); // call, ret
         let end = BASE + code.len();
         let image = image(Format::Elf, code);
         let isa = Isa::X86_64 { win64: false };
         let steps = op::decode(&image, isa, BASE, end);
         member_avatar(&Index::new(&image, isa), &steps, &shared)
            .map(|found| (found.avatar - member, found.user))
      };
      assert_eq!(found(ID, &[], 0x40, 0x20), Ok((0, None)));
      // mov r14d, [r15], half of the id.
      assert!(found(&[0x45, 0x8B, 0x37], &[], 0x40, 0x20).is_err());
      // mov r9, r14, an argument the detour does not hand on.
      assert!(found(ID, &[0x4D, 0x89, 0xF1], 0x40, 0x20).is_err());
      assert!(
         found(ID, &[], 0x48, 0x20).is_err(),
         "another result decides"
      );
      assert!(found(ID, &[], 0x40, 0x28).is_err(), "another server");
   }
}
