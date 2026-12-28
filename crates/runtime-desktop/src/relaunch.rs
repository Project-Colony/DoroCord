//! Keeps `DoroCord` when Discord restarts itself on Linux, which Ctrl+R, a few
//! settings and its updater do. The loader took itself out of `LD_PRELOAD`, so
//! the Discord that came back was without it, and with a build past its date
//! only there to say so. The launcher starts it instead.

use std::{
   ffi::{
      CStr,
      CString,
      c_char,
      c_int,
      c_void,
   },
   os::unix::ffi::OsStrExt as _,
   ptr::{
      self,
      NonNull,
   },
   sync::{
      OnceLock,
      atomic::{
         AtomicPtr,
         Ordering,
      },
   },
};

use phoenix_hook::Inline;

/// Discord's helper, `<executable> --phoenix-linux-relaunch <pid> <executable>
/// <count> <count paths to delete> [--args <arguments>]`.
const HELPER: &[u8] = b"--phoenix-linux-relaunch";
/// In the scripts of GPUI and of Discord 0.1.0.2498, `bash -c <script> <pid>
/// <executable> <arguments>`.
const SCRIPT: &[u8] = b"while kill -0 \"$0\"";
/// How the script of 0.1.0.2498's updater starts, `sh -c <script> <pid>
/// <executable> <count> <count paths to delete> <arguments>`.
const UPDATER: &[u8] = b"pid=\"$0\"; app=\"$1\"; n=\"$2\"; shift 2; while kill -0";

/// Does the same for the launcher, as `sh -c <script> <pid> <launcher>
/// <executable> <count> <count paths to delete> [--args] <arguments>`. The
/// launcher quits a Discord that runs without the loader, which it knows by an
/// `AppImage`'s `APPIMAGE`. An older one would find that in its own
/// environment and quit itself.
const WAITER: &CStr = c"while kill -0 \"$0\" 2>/dev/null; do sleep 0.1; done
start=$1; [ -x \"$start\" ] || start=$2
left=$3; shift 3
while [ \"$left\" -gt 0 ]; do rm -rf -- \"$1\"; shift; left=$((left - 1)); done
[ \"${1-}\" != --args ] || shift
exec env -u APPIMAGE \"$start\" \"$@\"";

type Spawn = unsafe extern "C" fn(
   *mut c_int,
   *const c_char,
   *const c_void,
   *const c_void,
   *const *mut c_char,
   *const *mut c_char,
) -> c_int;

static LAUNCHER: OnceLock<CString> = OnceLock::new();
static SPAWN: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

/// What to run in place of `argv`, when that starts Discord again once the
/// process `own` is gone.
///
/// # Safety
///
/// `argv` is null or a null-terminated array of NUL-terminated strings.
unsafe fn waiter(
   argv: *const *mut c_char,
   own: u32,
   launcher: &'static CStr,
) -> Option<Vec<*mut c_char>> {
   if argv.is_null() {
      return None;
   }
   let mut len = 0;
   // SAFETY: forwarded from the caller, and it stops at the terminator.
   while !unsafe { *argv.add(len) }.is_null() {
      len += 1;
   }
   // SAFETY: `len` entries were just read.
   let args = unsafe { std::slice::from_raw_parts(argv, len) };
   // SAFETY: as above.
   let text = |arg: &*mut c_char| unsafe { CStr::from_ptr(*arg) }.to_bytes();
   let (rest, counted) = if args.get(1).is_some_and(|arg| text(arg) == HELPER) {
      (&args[2..], true)
   } else {
      let flag = args.iter().position(|arg| text(arg) == b"-c")?;
      let script = text(args.get(flag + 1)?);
      let counted = script.starts_with(UPDATER);
      if !counted && !script.windows(SCRIPT.len()).any(|part| part == SCRIPT) {
         return None;
      }
      (&args[flag + 2..], counted)
   };
   let (pid, executable, rest) = match rest {
      [pid, executable, rest @ ..] if text(pid) == own.to_string().as_bytes() => {
         (pid, executable, rest)
      },
      _ => return None,
   };
   if counted && rest.is_empty() {
      return None;
   }
   let none = (!counted).then(|| c"0".as_ptr().cast_mut());
   let shell = [c"sh", c"-c", WAITER].map(|arg| arg.as_ptr().cast_mut());
   Some(
      shell
         .into_iter()
         .chain([*pid, launcher.as_ptr().cast_mut(), *executable])
         .chain(none)
         .chain(rest.iter().copied())
         .chain([ptr::null_mut()])
         .collect(),
   )
}

unsafe extern "C" fn spawn_detour(
   pid: *mut c_int,
   file: *const c_char,
   actions: *const c_void,
   attrs: *const c_void,
   argv: *const *mut c_char,
   envp: *const *mut c_char,
) -> c_int {
   // SAFETY: sunhook stores the original before the jump goes in.
   let spawn =
      unsafe { std::mem::transmute::<*mut c_void, Spawn>(SPAWN.load(Ordering::Acquire)) };
   let own = std::process::id();
   // SAFETY: the argv `posix_spawnp` takes.
   if let Some(argv) = LAUNCHER.get().and_then(|launcher| unsafe { waiter(argv, own, launcher) }) {
      log::info!("relaunch: Discord restarts through DoroCord's launcher");
      // SAFETY: Discord's own spawn state, with an argv that outlives the call.
      return unsafe { spawn(pid, c"/bin/sh".as_ptr(), actions, attrs, argv.as_ptr(), envp) };
   }
   // SAFETY: the caller's own arguments.
   unsafe { spawn(pid, file, actions, attrs, argv, envp) }
}

/// Hooks the `posix_spawnp` that std's `Command` starts all of them through,
/// from [`crate::prepare`], before Discord's own code runs.
pub fn install() {
   let Some(launcher) = phoenix_ui_desktop::launcher() else {
      log::info!("relaunch: no DoroCord launcher, Discord restarts without it");
      return;
   };
   if let Err(err) = hook(&launcher) {
      log::warn!("relaunch: {err}, Discord restarts without DoroCord");
   }
}

fn hook(launcher: &std::path::Path) -> Result<(), String> {
   let launcher = CString::new(launcher.as_os_str().as_bytes()).map_err(|err| err.to_string())?;
   let _ = LAUNCHER.set(launcher);
   // SAFETY: a NUL-terminated name.
   let target = NonNull::new(unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"posix_spawnp".as_ptr()) })
      .ok_or("no posix_spawnp")?;
   let detour = NonNull::new((spawn_detour as *const ()).cast_mut().cast())
      .ok_or("the detour has no address")?;
   // SAFETY: before Discord's `main`; the detour has posix_spawnp's signature
   // and reads the original from the slot sunhook fills first.
   unsafe { Inline::attach_into(target, detour, &SPAWN) }
      .map(drop)
      .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
   use std::{
      ffi::{
         CStr,
         CString,
         OsStr,
         c_char,
      },
      fs,
      os::unix::{
         ffi::OsStrExt as _,
         fs::PermissionsExt as _,
      },
      path::Path,
      process::Command,
      ptr,
   };

   const GPUI: &str = "\n            while kill -0 \"$0\" 2>/dev/null; do\n                sleep \
                       0.1\n            done\n\n            app_path=\"$1\"\n            \
                       shift\n            \"$app_path\" \"$@\"\n            ";
   const RESTART_2498: &str = "\n        while kill -0 \"$0\" 2>/dev/null; do sleep 0.1; done\n        \
                               app=\"$1\"; shift\n        exec \"$app\" \"$@\"\n    ";
   const UPDATER_2498: &str = "pid=\"$0\"; app=\"$1\"; n=\"$2\"; shift 2; while kill -0 \"$pid\" \
                               2>/dev/null; do sleep 0.1; done; while [ \"$n\" -gt 0 ]; do rm -rf -- \
                               \"$1\"; shift; n=$((n - 1)); done; exec \"$app\" \"$@\"";

   /// What `posix_spawnp` gets for `args` in the process `own`, or `None` when
   /// they stay as they are.
   fn redirected(args: &[&OsStr], own: u32, launcher: &Path) -> Option<Vec<CString>> {
      let leak = |arg: &OsStr| &*Box::leak(CString::new(arg.as_bytes()).unwrap().into_boxed_c_str());
      let given = args
         .iter()
         .map(|arg| leak(arg).as_ptr().cast_mut())
         .chain([ptr::null_mut::<c_char>()])
         .collect::<Vec<_>>();
      // SAFETY: a null-terminated array over strings that are never freed.
      let ours = unsafe { super::waiter(given.as_ptr(), own, leak(launcher.as_os_str())) }?;
      let (end, ours) = ours.split_last().unwrap();
      assert!(end.is_null());
      // SAFETY: as above.
      Some(ours.iter().map(|&arg| unsafe { CStr::from_ptr(arg) }.to_owned()).collect())
   }

   #[test]
   fn every_restart_starts_the_launcher_and_else_discord() {
      let dir = std::env::temp_dir().join(format!("sunbird-relaunch-{}", std::process::id()));
      fs::create_dir_all(&dir).unwrap();
      for name in ["discord", "launcher"] {
         let path = dir.join(name);
         let text = format!("#!/bin/sh\nprintf '{name}%s' \"$APPIMAGE\"; printf ' [%s]' \"$@\"\n");
         fs::write(&path, text).unwrap();
         fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
      }
      let (exe, old) = (dir.join("discord"), dir.join("old build"));
      let (exe, old) = (exe.as_os_str(), old.as_os_str());
      let mut gone = Command::new("true").spawn().unwrap();
      let own = gone.id();
      gone.wait().unwrap();
      let pid = own.to_string();
      let o = OsStr::new;
      let run = |launcher: &str, args: &[&OsStr]| {
         let shell = redirected(args, own, &dir.join(launcher)).unwrap();
         let out = Command::new("/bin/sh")
            .args(shell.iter().skip(1).map(|arg| OsStr::from_bytes(arg.to_bytes())))
            .env("APPIMAGE", "set")
            .output()
            .unwrap();
         assert!(out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
         String::from_utf8(out.stdout).unwrap()
      };

      let helper = [exe, o("--phoenix-linux-relaunch"), o(&pid), exe];
      assert_eq!(run("launcher", &[&helper[..], &[o("0")]].concat()), "launcher []");
      let args = [o("--url"), o("a b")];
      let gpui = [o("/usr/bin/env"), o("bash"), o("-c"), o(GPUI), o(&pid), exe];
      let restart = [o("bash"), o("-c"), o(RESTART_2498), o(&pid), exe];
      let updater = [o("/bin/sh"), o("-c"), o(UPDATER_2498), o(&pid), exe, o("1"), old];
      for restart in [
         [&helper[..], &[o("0"), o("--args")], &args].concat(),
         [&helper[..], &[o("1"), old, o("--args")], &args].concat(),
         [&gpui[..], &args].concat(),
         [&restart[..], &args].concat(),
         [&updater[..], &args].concat(),
      ] {
         fs::create_dir_all(old).unwrap();
         assert_eq!(run("launcher", &restart), "launcher [--url] [a b]");
         assert_eq!(Path::new(old).exists(), !restart.contains(&old));
         assert_eq!(run("no launcher", &restart), "discord [--url] [a b]");
         assert_eq!(redirected(&restart, own + 1, &dir), None);
      }
      for other in [
         &[o("discord_media"), o("--type")][..],
         &[o("sh"), o("-c")],
         &[o("sh"), o("-c"), o("true"), o(&pid), exe],
         &helper,
      ] {
         assert_eq!(redirected(other, own, &dir), None);
      }
      fs::remove_dir_all(&dir).unwrap();
   }
}
