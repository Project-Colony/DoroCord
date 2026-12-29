//! The forward dialog's channel switch, which `phoenix.ui.stayAfterForward`
//! turns off.

use phoenix_hook::{
   arm64::Insn,
   image::Format,
};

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
         Regs,
         Val,
      },
   },
   locate::{
      ARG,
      CodePatch,
      arg_offset,
      arm64_b,
      regs_of,
      seeded_steps,
      x86_memory,
   },
};

const TOAST: &[u8] = b"Message forwarded!";
/// The longest arm64 outlined stub between the dialog and the switch, which
/// moves three arguments and branches.
const STUB: usize = 6;
/// The switch is 54 bytes on Linux, 59 on Windows and 72 on macOS.
const MOST: usize = 0x80;
/// The most steps past an inlined switch's branch to its pointer read and
/// dialog offset.
const INLINED: usize = 32;
/// The most functions that open a channel through one closure table, four on
/// 2.0.101652.
const MOST_OPENERS: usize = 8;

/// The patches that keep a forward to one destination from opening its channel.
///
/// Linux x64 opens it in three places, `switch_at_press`, `switch_after_send`
/// and `switch_at_close`, and any one alone still does. The last two were looked
/// for on no other build, so there this is the first alone.
pub fn stay_after_forward(ix: &Index<'_>) -> Found<Vec<CodePatch>> {
   let press = switch_at_press(ix)?;
   let mut patches = vec![press];
   if (ix.isa, ix.image.format) == (Isa::X86_64 { win64: false }, Format::Elf) {
      patches.push(switch_after_send(ix)?);
      patches.push(switch_at_close(ix, press.site)?);
   }
   Ok(patches)
}

/// The jump over the switch in the task that sends the forward, patched to
/// always jump.
///
/// Once Discord's server answered, the task shows its own "Message forwarded!"
/// toast, and opens the channel when two flags side by side are set (the
/// dialog may open channels, and it had one destination) and the destination
/// gave it a channel id.
fn switch_after_send(ix: &Index<'_>) -> Found<CodePatch> {
   let jumps = ix
      .literal(TOAST)
      .iter()
      .flat_map(|task| jumps_over_switch(ix, &task.steps()))
      .collect::<Vec<_>>();
   always_jump(ix, crate::one("channel switch after a sent forward", &jumps)?)
}

/// The patch making the `je` at `site` over a switch always jump.
fn always_jump(ix: &Index<'_>, site: usize) -> Found<CodePatch> {
   // `je rel8` becomes `jmp rel8`, `je rel32` a `nop` and `jmp rel32`, whose
   // two bytes must share an aligned word.
   match ix.image.read(site, 2) {
      Some([0x74, _]) => CodePatch::at(ix, site, &[0xEB]),
      Some([0x0F, 0x84]) if site % 8 != 7 => CodePatch::at(ix, site, &[0x90, 0xE9]),
      _ => {
         Err(format!(
            "the jump over the channel switch at {site:#x} is no patchable je"
         ))
      },
   }
}

/// The jump over the switch in the closure that closes the dialog once the
/// forward left, patched to always jump, so the dialog still closes.
///
/// The closure takes an `Option` of the channel to open. It opens it through a
/// sibling of the function called past `press`, the switch as Send is pressed:
/// Discord has one of them per kind of context, all loading the same closure
/// table.
fn switch_at_close(ix: &Index<'_>, press: usize) -> Found<CodePatch> {
   let dialog = ix.function(press).ok_or("the forward dialog is no function")?;
   let opener = dialog
      .flat_steps()
      .iter()
      .skip_while(|step| step.at < press)
      .take(INLINED)
      .find_map(|step| match step.op {
         Op::Call(target) => ix.function(target),
         _ => None,
      })
      .ok_or("the forward dialog's switch calls nothing")?;
   let mut sites = Vec::new();
   for table in opener.loads() {
      let openers = ix.loaders(table..table + 1);
      if !(2..=MOST_OPENERS).contains(&openers.len()) {
         continue;
      }
      let starts = openers.iter().map(|opener| opener.start).collect::<Vec<_>>();
      sites.extend(
         openers
            .callers()
            .iter()
            .flat_map(|closure| jumps_over_option(&closure.steps(), &starts)),
      );
   }
   sites.sort_unstable();
   sites.dedup();
   always_jump(ix, crate::one("channel switch as the forward dialog closes", &sites)?)
}

/// Where `steps` jump over a call of one of `openers` when a one-byte `Option`
/// tag is unset, reading the `Option`'s value on the way.
fn jumps_over_option(steps: &[Step], openers: &[usize]) -> Vec<usize> {
   steps
      .windows(3)
      .enumerate()
      .filter_map(|(at, run)| {
         let (
            Op::CmpMem {
               base,
               offset,
               size: 1,
               value: 0,
            },
            Op::Branch(over),
            Op::Load {
               base: read,
               offset: value,
               size: 8,
               ..
            },
         ) = (run[0].op, run[1].op, run[2].op)
         else {
            return None;
         };
         let calls = steps[at + 3..]
            .iter()
            .take_while(|step| step.at < over)
            .last()
            .is_some_and(|step| matches!(step.op, Op::Call(to) if openers.contains(&to)));
         (read == base && value == offset + 8 && calls).then_some(run[1].at)
      })
      .collect()
}

/// Where `steps` jump over a switch unless both flags are set: the jump on the
/// flags, then one to the same place on the id's `Option` tag, and past them
/// the id read for a call.
fn jumps_over_switch(ix: &Index<'_>, steps: &[Step]) -> Vec<usize> {
   steps
      .windows(5)
      .enumerate()
      .filter_map(|(at, run)| {
         let [flag, both, jump, tag, unset] = run else {
            return None;
         };
         let Op::Load {
            base: task,
            offset: second,
            size: 1,
            ..
         } = flag.op
         else {
            return None;
         };
         let (
            Op::Branch(over),
            Op::CmpMem {
               base,
               offset: id,
               size: 4,
               value: 1,
            },
         ) = (jump.op, tag.op)
         else {
            return None;
         };
         let flags = matches!(both.native, Native::X86(iced_x86::Mnemonic::Test))
            && matches!(x86_memory(ix, both), Some((base, first, 1))
               if base == task && first.abs_diff(second) == 1);
         let mut after = steps[at + 5..].iter().take(INLINED);
         let reads_id = after.any(|step| {
            matches!(step.op, Op::Load { base, offset, size: 8, .. }
               if base == task && offset == id + 8)
         });
         (flags
            && base == task
            && unset.op == Op::Branch(over)
            && reads_id
            && after.any(|step| matches!(step.op, Op::Call(_))))
         .then_some(jump.at)
      })
      .collect()
}

/// The function the forward dialog calls as Send is pressed to open the one
/// destination's channel, patched to return at its entry.
///
/// It reads the dialog's destinations as a `Vec`, and when there is exactly
/// one and it is a channel, passes its id to the workspace at a field of the
/// dialog. Returning at once leaves the current channel open, the way a
/// forward to several destinations does.
///
/// The dialog is the function loading the "Message forwarded!" toast, or on
/// macOS calling the outlined helper that loads it. It calls the switch three
/// times, through an outlined stub on macOS.
fn switch_at_press(ix: &Index<'_>) -> Found<CodePatch> {
   let dialog = ix.isa.arg(0).ok_or("no first argument register")?;
   let loaders = ix.literal(TOAST);
   let mut dialogs = loaders.iter().copied().collect::<Vec<_>>();
   dialogs.extend(loaders.callers().iter().copied());
   let mut switches = dialogs
      .iter()
      .flat_map(Func::calls)
      .map(|target| {
         ix.outlined(target, STUB)
            .and_then(|stub| {
               match stub.last()?.op {
                  Op::Jump(to) => Some(to),
                  _ => None,
               }
            })
            .unwrap_or(target)
      })
      .filter(|&target| opens_channel(ix, target, dialog))
      .collect::<Vec<_>>();
   switches.sort_unstable();
   switches.dedup();
   if switches.is_empty() {
      return inlined_switch(ix, &dialogs, dialog);
   }
   let switch = crate::one("forward channel switch", &switches)?;
   match ix.isa {
      #[cfg(desktop_locators)]
      Isa::X86_64 { .. } => CodePatch::at(ix, switch, &[0xC3]),
      Isa::Aarch64 => CodePatch::at(ix, switch, &0xD65F_03C0_u32.to_le_bytes()),
      Isa::Thumb2 => Err("Desktop Phoenix has no Thumb-2 build".into()),
   }
}

/// The switch inlined into a dialog (Windows since 2.0.3), patched to always
/// skip it: the branch on the inlined `len == 1` test becomes a jump. Reads
/// match the tested register's walked offset, since a linear walk through
/// other blocks can shift it off the dialog's.
fn inlined_switch(ix: &Index<'_>, dialogs: &[Func<'_>], dialog: Reg) -> Found<CodePatch> {
   let mut skips = Vec::new();
   for func in dialogs {
      let steps = seeded_steps(ix, func.flat_steps(), &[(dialog, 0)]);
      let steps = reloaded(ix, steps);
      let regs = regs_of(ix, &steps);
      // Windows arm64 2.0.101557 tests a `Vec` it collected from the
      // dialog's into its own frame, addressed from a copy of `sp` its stack
      // probe leaves the walk unable to value.
      let (frames, homes) = frame_and_homes(ix, &steps, &regs);
      let origin_of = |at: usize, base: Reg| {
         match regs[at][usize::from(base)] {
            value @ Val::Stack(_) if arg_offset(value).is_some() => {
               arg_offset(value).map(Origin::Dialog)
            },
            _ => frames.contains(&base).then_some(Origin::Frame(base)),
         }
      };
      for at in 0..steps.len() {
         let tested = match steps[at].op {
            Op::CmpMem {
               base,
               offset,
               size: 8,
               value: 1,
            } => origin_of(at, base).map(|origin| (origin, offset, at + 1)),
            // Windows arm64 2.0.101557 puts an unrelated `add` between the
            // load and the compare.
            Op::Load {
               reg,
               base,
               offset,
               size: 8,
            } => {
               let compare = (at + 1..steps.len().min(at + 3))
                  .take_while(|&next| {
                     next == at + 1 || steps[next - 1].writes & 1 << reg == 0
                  })
                  .find(|&next| steps[next].op == Op::Cmp { reg, value: 1 });
               compare.and_then(|compare| {
                  origin_of(at, base).map(|origin| (origin, offset, compare + 1))
               })
            },
            _ => None,
         };
         let Some((origin, len, branch)) = tested else {
            continue;
         };
         let Some(&Step {
            op: Op::Branch(target),
            ..
         }) = steps.get(branch)
         else {
            continue;
         };
         let mut after = branch + 1..steps.len().min(branch + 1 + INLINED);
         let reads_ptr = after.clone().any(|at| {
            matches!(
               steps[at].op,
               Op::Load { base, offset, size: 8, .. }
                  if offset == len - 8 && origin_of(at, base) == Some(origin)
            )
         });
         let offsets_dialog = after.any(|at| {
            let Op::Offset { base, offset, .. } = steps[at].op else {
               return false;
            };
            match origin {
               Origin::Dialog(_) => offset > 0 && origin_of(at, base) == Some(origin),
               Origin::Frame(_) => offset > 0 && homes.contains(&base),
            }
         });
         if reads_ptr && offsets_dialog {
            let in_frame = matches!(origin, Origin::Frame(_));
            skips.push((in_frame, steps[branch].at, target, steps[branch].native, steps[at]));
         }
      }
   }
   // A test of the dialog's own `Vec` wins over one of a frame copy.
   if skips.iter().any(|&(framed, ..)| !framed) {
      skips.retain(|&(framed, ..)| !framed);
   }
   skips.sort_unstable_by_key(|&(_, site, ..)| site);
   skips.dedup_by_key(|&mut (_, site, ..)| site);
   let [(_, site, target, native, test)] = skips[..] else {
      return Err(format!(
         "forward channel switch matched 0 times, {} inlined",
         skips.len()
      ));
   };
   skip_patch(ix, site, target, native, test)
}

/// The patch making the branch at `site` on an inlined `len == 1` `test`
/// always skip the switch.
fn skip_patch(
   ix: &Index<'_>,
   site: usize,
   target: usize,
   native: Native,
   test: Step,
) -> Found<CodePatch> {
   if let Native::Arm64(insn) = native {
      return match insn {
         Insn::BCond { cond: 1, .. } => {
            CodePatch::at(ix, site, &arm64_b(site, target)?.to_le_bytes())
         },
         _ => {
            Err(format!(
               "the inlined forward switch branch at {site:#x} is no b.ne"
            ))
         },
      };
   }
   // `jne rel8` becomes `jmp rel8`, `jne rel32` a `nop` and `jmp rel32`,
   // whose two bytes must share an aligned word.
   match ix.image.read(site, 2) {
      Some([0x75, _]) => CodePatch::at(ix, site, &[0xEB]),
      Some([0x0F, 0x85]) if site % 8 != 7 => CodePatch::at(ix, site, &[0x90, 0xE9]),
      // Linux 2.0.101056 puts the opcode across a word, so its `cmp [len], 1`
      // compares with -128 instead, which no length equals.
      Some([0x0F, 0x85])
         if matches!(test.op, Op::CmpMem { .. })
            && test.at + usize::from(test.len) == site
            && ix
               .image
               .read(test.at, usize::from(test.len))
               .is_some_and(|cmp| {
                  cmp.get(..2).is_some_and(|head| head.contains(&0x83)) && cmp.last() == Some(&1)
               }) =>
      {
         CodePatch::at(ix, site - 1, &[0x80])
      },
      _ => {
         Err(format!(
            "the inlined forward switch branch at {site:#x} is no patchable jne"
         ))
      },
   }
}

/// The registers addressing the frame, `sp` and its copies, and those the
/// dialog is moved to, which its later uses go through after calls the
/// linear walk loses it across.
fn frame_and_homes(ix: &Index<'_>, steps: &[Step], regs: &[Regs]) -> (Vec<Reg>, Vec<Reg>) {
   let sp = ix.isa.sp();
   let frames = steps
      .iter()
      .filter_map(|step| {
         match step.op {
            Op::Offset { reg, base, offset: 0 } | Op::Move { dst: reg, src: base }
               if base == sp =>
            {
               Some(reg)
            },
            _ => None,
         }
      })
      .chain([sp])
      .collect::<Vec<_>>();
   let homes = steps
      .iter()
      .zip(regs)
      .filter_map(|(step, held)| {
         match step.op {
            Op::Move { dst, src } if arg_offset(held[usize::from(src)]) == Some(0) => Some(dst),
            _ => None,
         }
      })
      .collect::<Vec<_>>();
   (frames, homes)
}

/// Where a tested `Vec` sits: in the dialog at an offset, or in the frame.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
   Dialog(isize),
   /// The register addressing the frame.
   Frame(Reg),
}

/// `steps` with each frame reload of a value [`seeded_steps`] seeded turned
/// into the offset it reloads, since the walk keeps no memory. Windows arm64
/// 2.0.100825 spills the dialog across a call and tests its destinations
/// through the reload. A reload takes the last store to its slot before it.
fn reloaded(ix: &Index<'_>, mut steps: Vec<Step>) -> Vec<Step> {
   let sp = ix.isa.sp();
   let regs = regs_of(ix, &steps);
   let slot = |at: usize, base: Reg, offset: isize| {
      match regs[at][usize::from(base)] {
         Val::Stack(frame) if arg_offset(Val::Stack(frame)).is_none() => Some(frame + offset),
         _ => None,
      }
   };
   // `(slot, what it holds)`, in step order.
   let mut stored = Vec::<(isize, Option<isize>)>::new();
   for at in 0..steps.len() {
      match steps[at].op {
         Op::Store {
            value: Value::Reg(value),
            base,
            offset,
            size: 8,
         } => {
            if let Some(slot) = slot(at, base, offset) {
               stored.push((slot, arg_offset(regs[at][usize::from(value)])));
            }
         },
         Op::Store { base, offset, .. } => {
            if let Some(slot) = slot(at, base, offset) {
               stored.push((slot, None));
            }
         },
         Op::StorePair {
            base, offset, size, ..
         } => {
            if let Some(slot) = slot(at, base, offset) {
               stored.push((slot, None));
               stored.push((slot + isize::from(size), None));
            }
         },
         Op::Load {
            reg,
            base,
            offset,
            size: 8,
         } => {
            let held = slot(at, base, offset).and_then(|slot| {
               stored
                  .iter()
                  .rfind(|&&(stored, _)| stored == slot)
                  .and_then(|&(_, held)| held)
            });
            if let (Some(held), Val::Stack(now)) = (held, regs[at][usize::from(sp)]) {
               steps[at].op = Op::Offset {
                  reg,
                  base: sp,
                  offset: ARG + held - now,
               };
            }
         },
         _ => {},
      }
   }
   steps
}

/// Whether `start` tests `len == 1` on a `Vec` field of `dialog`, reads that
/// `Vec`'s pointer just below, and offsets `dialog` to another field.
fn opens_channel(ix: &Index<'_>, start: usize, dialog: Reg) -> bool {
   let Some(func) = ix.function(start) else {
      return false;
   };
   if func.start != start || func.end - start > MOST {
      return false;
   }
   let steps = func.steps();
   let len = steps.windows(2).find_map(|pair| {
      match (pair[0].op, pair[1].op) {
         (
            Op::CmpMem {
               base,
               offset,
               size: 8,
               value: 1,
            },
            _,
         ) if base == dialog => Some(offset),
         (
            Op::Load {
               reg,
               base,
               offset,
               size: 8,
            },
            Op::Cmp {
               reg: tested,
               value: 1,
            },
         ) if base == dialog && reg == tested => Some(offset),
         _ => None,
      }
   });
   let Some(len) = len else {
      return false;
   };
   let reads_ptr = steps.iter().any(|step| {
      matches!(step.op, Op::Load { base, offset, size: 8, .. } if base == dialog && offset == len - 8)
   });
   let offsets_dialog = steps.iter().any(|step| {
      matches!(step.op, Op::Offset { reg, base, offset } if reg == dialog && base == dialog && offset > 0)
   });
   reads_ptr && offsets_dialog
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::index::{
      op,
      test_image::{
         BASE,
         image,
      },
   };

   #[test]
   fn the_sending_tasks_switch_is_told_by_its_two_flags_and_its_channel() {
      let found = |first: u8, unset: u8, id: u8, call: u8| {
         let code = [
            &[0x8A, 0x83, 0xF9, 5, 0, 0][..], // mov al, [rbx + 0x5F9]
            &[0x84, 0x83, first, 5, 0, 0],    // test [rbx + first], al
            &[0x0F, 0x84, 0x19, 0, 0, 0],     // je over
            &[0x83, 0xBB, 0x20, 6, 0, 0, 1],  // cmp dword ptr [rbx + 0x620], 1
            &[0x0F, 0x85, unset, 0, 0, 0],    // jne over
            &[0x48, 0x8B, 0xB3, id, 6, 0, 0], // mov rsi, [rbx + id]
            &[call, 0, 0, 0, 0],              // call over
            &[0xC3],                          // over: ret
         ]
         .concat();
         let end = BASE + code.len();
         let image = image(Format::Elf, code);
         let isa = Isa::X86_64 { win64: false };
         jumps_over_switch(
            &Index::new(&image, isa),
            &op::decode(&image, isa, BASE, end),
         )
      };
      assert_eq!(found(0xF8, 0x0C, 0x28, 0xE8), [BASE + 12]);
      assert_eq!(found(0xF0, 0x0C, 0x28, 0xE8), [0; 0], "flags apart");
      assert_eq!(found(0xF8, 0x07, 0x28, 0xE8), [0; 0], "two ways on");
      assert_eq!(found(0xF8, 0x0C, 0x30, 0xE8), [0; 0], "another field");
      // mov eax, 0
      assert_eq!(found(0xF8, 0x0C, 0x28, 0xB8), [0; 0], "no call");
   }
   #[test]
   fn the_closing_dialogs_switch_is_told_by_its_option_and_its_opener() {
      let found = |tag: u8, value: u8, over: u8, opener: usize| {
         let code = [
            &[0x41, 0x80, 0x7D, 0, tag][..], // cmp byte ptr [r13], tag
            &[0x74, over],                   // je over
            &[0x49, 0x8B, 0x45, value],      // mov rax, [r13 + value]
            &[0xE8, 0, 0, 0, 0],             // call over
            &[0xC3],                         // over: ret
         ]
         .concat();
         let end = BASE + code.len();
         let image = image(Format::Elf, code);
         jumps_over_option(
            &op::decode(&image, Isa::X86_64 { win64: false }, BASE, end),
            &[opener],
         )
      };
      let over = BASE + 16;
      assert_eq!(found(0, 8, 9, over), [BASE + 5]);
      assert_eq!(found(1, 8, 9, over), [0; 0], "another tag");
      assert_eq!(found(0, 16, 9, over), [0; 0], "another field");
      assert_eq!(found(0, 8, 4, over), [0; 0], "the call is not jumped over");
      assert_eq!(found(0, 8, 9, BASE), [0; 0], "another function");
   }
}
