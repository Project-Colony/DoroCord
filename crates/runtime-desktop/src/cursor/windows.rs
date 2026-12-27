//! Windows draws and animates cursor files itself, so GPUI's `SetCursor`
//! calls only have to name the user's cursor in place of the system's.

use std::{
   ffi::c_void,
   os::windows::ffi::OsStrExt as _,
   path::PathBuf,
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

use super::ROLES;

type SetCursor = unsafe extern "system" fn(cursor: *mut c_void) -> *mut c_void;

/// The system's cursors in Windows' list, as `LoadCursorW` names them.
const SYSTEM: [u16; ROLES] = [
   32512, // IDC_ARROW
   32651, // IDC_HELP
   32650, // IDC_APPSTARTING
   32514, // IDC_WAIT
   32515, // IDC_CROSS
   32513, // IDC_IBEAM
   32631, // the handwriting pen, which has no IDC name
   32648, // IDC_NO
   32645, // IDC_SIZENS
   32644, // IDC_SIZEWE
   32642, // IDC_SIZENWSE
   32643, // IDC_SIZENESW
   32646, // IDC_SIZEALL
   32516, // IDC_UPARROW
   32649, // IDC_HAND
];

static ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
static FILES: OnceLock<[Option<PathBuf>; ROLES]> = OnceLock::new();
/// The address of each system cursor with the user's in its place.
static CURSORS: OnceLock<Vec<(usize, usize)>> = OnceLock::new();

#[link(name = "kernel32")]
unsafe extern "system" {
   fn GetModuleHandleA(name: *const u8) -> *mut c_void;
   fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
}

#[link(name = "user32")]
unsafe extern "system" {
   fn LoadCursorW(module: *mut c_void, name: *const u16) -> *mut c_void;
   fn LoadImageW(
      module: *mut c_void,
      name: *const u16,
      kind: u32,
      width: i32,
      height: i32,
      flags: u32,
   ) -> *mut c_void;
}

fn load() -> Vec<(usize, usize)> {
   const IMAGE_CURSOR: u32 = 2;
   const LR_LOADFROMFILE: u32 = 0x10;

   let Some(files) = FILES.get() else {
      return Vec::new();
   };
   SYSTEM
      .iter()
      .zip(files)
      .filter_map(|(&id, file)| {
         let file = file.as_ref()?;
         let path: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
         // SAFETY: a system cursor's number in place of a name, and a
         // NUL-terminated path. No size and no LR_DEFAULTSIZE keep the size
         // the file has.
         let (system, own) = unsafe {
            (
               LoadCursorW(ptr::null_mut(), ptr::without_provenance(usize::from(id))),
               LoadImageW(
                  ptr::null_mut(),
                  path.as_ptr(),
                  IMAGE_CURSOR,
                  0,
                  0,
                  LR_LOADFROMFILE,
               ),
            )
         };
         if own.is_null() {
            log::info!("cursor: Windows can't read {}, skipped", file.display());
         }
         (!system.is_null() && !own.is_null())
            .then(|| (system.expose_provenance(), own.expose_provenance()))
      })
      .collect()
}

unsafe extern "system" fn detour(cursor: *mut c_void) -> *mut c_void {
   let own = CURSORS
      .get_or_init(load)
      .iter()
      .find(|(system, _)| *system == cursor.addr())
      .map_or(cursor, |&(_, own)| ptr::with_exposed_provenance_mut(own));
   // SAFETY: sunhook stores the original before the jump goes in, and `own`
   // is a cursor this process loaded and keeps, or the caller's.
   unsafe {
      std::mem::transmute::<*mut c_void, SetCursor>(ORIGINAL.load(Ordering::Acquire))(own)
   }
}

/// Hooks `SetCursor` from [`crate::prepare`], before Discord's threads run.
/// The files load with the first cursor Discord sets.
pub fn install(files: [Option<PathBuf>; ROLES]) -> Result<(), String> {
   // SAFETY: Discord imports user32 and its module name is NUL-terminated.
   let module = unsafe { GetModuleHandleA(c"user32.dll".as_ptr().cast()) };
   if module.is_null() {
      return Err("user32 is not loaded".to_owned());
   }
   // SAFETY: a live module and a NUL-terminated name.
   let target = NonNull::new(unsafe { GetProcAddress(module, c"SetCursor".as_ptr().cast()) })
      .ok_or("no SetCursor in user32")?;
   let detour = NonNull::new((detour as *const ()).cast_mut().cast())
      .ok_or("the detour has no address")?;
   let _ = FILES.set(files);
   // SAFETY: before Discord's threads run; the detour has SetCursor's
   // signature and reads the original from the slot sunhook fills first.
   unsafe { Inline::attach_into(target, detour, &ORIGINAL) }
      .map(drop)
      .map_err(|err| err.to_string())
}
