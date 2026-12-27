//! GPUI asks a Wayland compositor for a pointer by shape. That request is
//! caught in libwayland-client, and a surface with the user's image becomes
//! the pointer instead.
//!
//! Discord keeps several connections to the compositor, so everything here
//! goes by the connection an object belongs to.

use std::{
   ffi::{
      CStr,
      c_char,
      c_int,
      c_void,
   },
   fs::File,
   io::Write as _,
   os::fd::{
      AsRawFd as _,
      FromRawFd as _,
   },
   ptr::{
      self,
      NonNull,
   },
   sync::{
      Condvar,
      Mutex,
      MutexGuard,
      Once,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicPtr,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use phoenix_hook::Inline;

use super::{
   Cursor,
   ROLES,
};

/// The place in Windows' list of the pointer for `shape`, of
/// `wp_cursor_shape_device_v1.shape`: normal, help, working, busy, precision,
/// text, handwriting, unavailable, vertical, horizontal, the two diagonals,
/// move, alternate and link.
const fn role(shape: u32) -> Option<usize> {
   Some(match shape {
      // default, context_menu, alias, copy, dnd_ask
      1 | 2 | 11 | 12 | 35 => 0,
      // help
      3 => 1,
      // progress
      5 => 2,
      // wait
      6 => 3,
      // cell, crosshair, zoom_in, zoom_out
      7 | 8 | 33 | 34 => 4,
      // text, vertical_text
      9 | 10 => 5,
      // no_drop, not_allowed
      14 | 15 => 7,
      // n, s, ns and row resize
      19 | 22 | 27 | 31 => 8,
      // e, w, ew and col resize
      18 | 25 | 26 | 30 => 9,
      // nw, se and nwse resize
      21 | 23 | 29 => 10,
      // ne, sw and nesw resize
      20 | 24 | 28 => 11,
      // move, grab, grabbing, all_scroll, all_resize
      13 | 16 | 17 | 32 | 36 => 12,
      // pointer
      4 => 14,
      _ => return None,
   })
}

/// A `wl_proxy` of Discord's connection. libwayland locks the connection for
/// every request, so any thread may send one.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Proxy(NonNull<c_void>);

// SAFETY: see `Proxy`.
unsafe impl Send for Proxy {}

/// `union wl_argument`, read as the 8-byte word it is.
type Word = u64;
type Marshal = unsafe extern "C" fn(*mut c_void, u32, *mut Word);
type GetClass = unsafe extern "C" fn(*mut c_void) -> *const c_char;
type GetVersion = unsafe extern "C" fn(*mut c_void) -> u32;
type GetDisplay = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type Flush = unsafe extern "C" fn(*mut c_void) -> c_int;
type Free = unsafe extern "C" fn(*mut c_void);
type Construct =
   unsafe extern "C" fn(*mut c_void, u32, *mut Word, *const c_void, u32) -> *mut c_void;

/// What this uses of libwayland-client.
struct Wayland {
   class:     GetClass,
   version:   GetVersion,
   construct: Construct,
   /// Since 1.23.
   display:   Option<GetDisplay>,
   flush:     Flush,
   destroy:   Free,
   surface:   *const c_void,
   pool:      *const c_void,
   buffer:    *const c_void,
}

// SAFETY: functions and constant tables of a library that stays loaded.
unsafe impl Send for Wayland {}
// SAFETY: as above.
unsafe impl Sync for Wayland {}

static WAYLAND: OnceLock<Wayland> = OnceLock::new();
static MARSHAL: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
static DISCONNECT: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

/// A cursor whose frames the compositor has.
struct Drawn {
   hot:    [u16; 2],
   size:   [usize; 2],
   frames: Vec<(Proxy, Duration)>,
}

struct Shown {
   display: usize,
   role:  usize,
   frame: usize,
   since: Instant,
}

/// The objects of one connection.
struct Connection {
   display:    usize,
   compositor: Option<Proxy>,
   shm:        Option<Proxy>,
   pointer:    Option<Proxy>,
   surface:    Option<Proxy>,
   drawn:      Option<[Option<Drawn>; ROLES]>,
}

struct State {
   cursors:     [Option<Cursor>; ROLES],
   connections: Vec<Connection>,
   shown:       Option<Shown>,
}

impl State {
   /// Stops moving the pointer of `display`.
   fn hide(&mut self, display: usize) {
      self.shown.take_if(|shown| shown.display == display);
   }
}

static STATE: Mutex<State> = Mutex::new(State {
   cursors:     [const { None }; ROLES],
   connections: Vec::new(),
   shown:       None,
});
/// Wakes [`animate`] when another pointer shows.
static WAKE: Condvar = Condvar::new();

fn state() -> MutexGuard<'static, State> {
   STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sends request `opcode` of `proxy`.
fn send(proxy: Proxy, opcode: u32, mut args: impl AsMut<[Word]>) {
   let original = MARSHAL.load(Ordering::Acquire);
   if original.is_null() {
      return;
   }
   // SAFETY: the hook put `wl_proxy_marshal_array` there, `proxy` is live, and
   // callers pass the arguments of the request they name.
   unsafe {
      std::mem::transmute::<*mut c_void, Marshal>(original)(
         proxy.0.as_ptr(),
         opcode,
         args.as_mut().as_mut_ptr(),
      );
   }
}

impl Wayland {
   /// The connection `proxy` belongs to.
   fn display(&self, proxy: Proxy) -> *mut c_void {
      // SAFETY: `proxy` is live. Every libwayland before 1.23 starts its
      // `struct wl_proxy` with a `struct wl_object` of two pointers and a
      // `uint32_t`, then its `struct wl_display *`.
      unsafe {
         self.display.map_or_else(
            || proxy.0.as_ptr().cast::<*mut c_void>().add(3).read(),
            |display| display(proxy.0.as_ptr()),
         )
      }
   }

   /// Sends request `opcode` of `proxy`, which makes an object of
   /// `interface`.
   fn make(
      &self,
      proxy: Proxy,
      opcode: u32,
      mut args: impl AsMut<[Word]>,
      interface: *const c_void,
   ) -> Option<Proxy> {
      // SAFETY: as in `send`, and `interface` is the one the protocol names.
      NonNull::new(unsafe {
         (self.construct)(
            proxy.0.as_ptr(),
            opcode,
            args.as_mut().as_mut_ptr(),
            interface,
            (self.version)(proxy.0.as_ptr()),
         )
      })
      .map(Proxy)
   }
}

const fn word(value: i32) -> Word {
   value.cast_unsigned() as Word
}

fn size(value: usize) -> Word {
   Word::try_from(value).unwrap_or(0)
}

fn object(proxy: Proxy) -> Word {
   size(proxy.0.as_ptr().expose_provenance())
}

/// Hands the compositor every frame in one shared memory file.
fn draw(
   wayland: &Wayland,
   shm: Proxy,
   cursors: &[Option<Cursor>; ROLES],
) -> Option<[Option<Drawn>; ROLES]> {
   // wl_shm.create_pool, wl_shm_pool.create_buffer and wl_shm_pool.destroy
   const CREATE_POOL: u32 = 0;
   const CREATE_BUFFER: u32 = 0;
   const DESTROY_POOL: u32 = 1;
   const ARGB8888: Word = 0;

   // SAFETY: a NUL-terminated name.
   let fd = unsafe { libc::memfd_create(c"dorocord-cursor".as_ptr(), libc::MFD_CLOEXEC) };
   if fd < 0 {
      return None;
   }
   // SAFETY: a new descriptor nothing else owns.
   let mut file = unsafe { File::from_raw_fd(fd) };
   let mut len = 0;
   for (pixels, _) in cursors.iter().flatten().flat_map(|cursor| &cursor.frames) {
      file.write_all(pixels).ok()?;
      len += pixels.len();
   }
   // libwayland sends a copy of the descriptor.
   let pool = wayland.make(
      shm,
      CREATE_POOL,
      [0, word(file.as_raw_fd()), size(len)],
      wayland.pool,
   )?;
   let mut offset = 0;
   let drawn = cursors.each_ref().map(|cursor| {
      let cursor = cursor.as_ref()?;
      let frames = cursor.frames.iter().map(|(pixels, shows)| {
         let args = [
            0,
            size(offset),
            size(cursor.width),
            size(cursor.height),
            size(cursor.width * 4),
            ARGB8888,
         ];
         offset += pixels.len();
         Some((
            wayland.make(pool, CREATE_BUFFER, args, wayland.buffer)?,
            *shows,
         ))
      });
      Some(Drawn {
         hot:    cursor.hot,
         size:   [cursor.width, cursor.height],
         frames: frames.collect::<Option<_>>()?,
      })
   });
   send(pool, DESTROY_POOL, []);
   // SAFETY: the pool was made here and is not used again. The buffers keep
   // their memory.
   unsafe { (wayland.destroy)(pool.0.as_ptr()) };
   Some(drawn)
}

/// Puts `frame` of `drawn` on the pointer's surface.
fn put(surface: Proxy, drawn: &Drawn, frame: usize) {
   // wl_surface.attach, damage and commit
   const ATTACH: u32 = 1;
   const DAMAGE: u32 = 2;
   const COMMIT: u32 = 6;

   let Some(&(buffer, _)) = drawn.frames.get(frame) else {
      return;
   };
   send(surface, ATTACH, [object(buffer), 0, 0]);
   send(surface, DAMAGE, [0, 0, size(drawn.size[0]), size(drawn.size[1])]);
   send(surface, COMMIT, []);
}

/// Shows the user's pointer for `shape` on the connection of `device` in
/// answer to the event `serial`, false when there is none.
fn show(wayland: &Wayland, device: Proxy, serial: Word, shape: u32) -> bool {
   const CREATE_SURFACE: u32 = 0;
   static ANIMATED: Once = Once::new();

   let Some(role) = role(shape) else {
      return false;
   };
   let display = wayland.display(device).addr();
   let mut guard = state();
   let state = &mut *guard;
   state.hide(display);
   let Some(connection) = state
      .connections
      .iter_mut()
      .find(|connection| connection.display == display)
   else {
      return false;
   };
   let (Some(pointer), Some(compositor), Some(shm)) =
      (connection.pointer, connection.compositor, connection.shm)
   else {
      return false;
   };
   if connection.drawn.is_none() {
      connection.drawn = draw(wayland, shm, &state.cursors);
   }
   let Some(drawn) = connection.drawn.as_ref().and_then(|all| all[role].as_ref()) else {
      return false;
   };
   if connection.surface.is_none() {
      connection.surface = wayland.make(compositor, CREATE_SURFACE, [0], wayland.surface);
   }
   let Some(surface) = connection.surface else {
      return false;
   };
   send(pointer, SET_CURSOR, [
      serial,
      object(surface),
      Word::from(drawn.hot[0]),
      Word::from(drawn.hot[1]),
   ]);
   put(surface, drawn, 0);
   state.shown = Some(Shown {
      display,
      role,
      frame: 0,
      since: Instant::now(),
   });
   drop(guard);
   ANIMATED.call_once(|| drop(std::thread::spawn(animate)));
   WAKE.notify_one();
   true
}

/// Moves the shown pointer through its frames.
#[expect(
   clippy::significant_drop_tightening,
   reason = "the condvar waits take the guard"
)]
fn animate() {
   let mut guard = state();
   loop {
      let state = &mut *guard;
      let next = state.shown.as_mut().and_then(|shown| {
         let connection = state
            .connections
            .iter()
            .find(|connection| connection.display == shown.display)?;
         let drawn = connection.drawn.as_ref()?[shown.role].as_ref()?;
         let (_, shows) = drawn.frames.get(shown.frame)?;
         let until = shown.since + *shows;
         (drawn.frames.len() > 1).then_some((connection.surface?, drawn, until, shown))
      });
      let Some((surface, drawn, until, shown)) = next else {
         guard = WAKE.wait(guard).unwrap_or_else(PoisonError::into_inner);
         continue;
      };
      let now = Instant::now();
      if until > now {
         guard = WAKE
            .wait_timeout(guard, until - now)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
         continue;
      }
      shown.frame = (shown.frame + 1) % drawn.frames.len();
      shown.since = now;
      put(surface, drawn, shown.frame);
      if let Some(wayland) = WAYLAND.get() {
         // SAFETY: `disconnect_detour` forgets a connection before it closes,
         // and waits for the lock held here. Discord only flushes when it
         // sends something itself.
         unsafe { (wayland.flush)(wayland.display(surface)) };
      }
   }
}

/// `wl_pointer.set_cursor` and `release`.
const SET_CURSOR: u32 = 0;
const RELEASE: u32 = 1;

/// Catches GPUI's pointer requests, every other one goes on.
unsafe extern "C" fn marshal_detour(proxy: *mut c_void, opcode: u32, args: *mut Word) {
   const SET_SHAPE: u32 = 1;

   let taken = std::panic::catch_unwind(|| {
      let (Some(wayland), Some(live)) = (WAYLAND.get(), NonNull::new(proxy).map(Proxy)) else {
         return false;
      };
      // SAFETY: a proxy has its interface from creation, whose name is a
      // static NUL-terminated string.
      let class = unsafe { CStr::from_ptr((wayland.class)(proxy)) };
      match (class.to_bytes(), opcode) {
         (b"wp_cursor_shape_device_v1", SET_SHAPE) => {
            // SAFETY: `set_shape(serial, shape)`, whose halves above the
            // `u32`s are padding.
            let (serial, shape) =
               unsafe { (args.cast::<u32>().read(), args.add(1).cast::<u32>().read()) };
            show(wayland, live, Word::from(serial), shape)
         },
         // Discord hides the pointer while the user types.
         (b"wl_pointer", SET_CURSOR) => {
            let display = wayland.display(live).addr();
            state().hide(display);
            false
         },
         (b"wl_pointer", RELEASE) => {
            let display = wayland.display(live).addr();
            let mut state = state();
            for connection in &mut state.connections {
               if connection.pointer == Some(live) {
                  connection.pointer = None;
               }
            }
            state.hide(display);
            false
         },
         _ => false,
      }
   })
   .unwrap_or(false);
   if taken {
      return;
   }
   // SAFETY: sunhook filled the slot with the original before hooking, and
   // this forwards the caller's arguments.
   unsafe {
      std::mem::transmute::<*mut c_void, Marshal>(MARSHAL.load(Ordering::Acquire))(
         proxy, opcode, args,
      );
   }
}

/// Forgets the objects of `display` before libwayland frees them, since
/// [`animate`] may be about to use one.
unsafe extern "C" fn disconnect_detour(display: *mut c_void) {
   {
      let mut state = state();
      state.hide(display.addr());
      state
         .connections
         .retain(|connection| connection.display != display.addr());
   }
   // SAFETY: sunhook filled the slot with the original before hooking, and
   // this forwards the caller's argument.
   unsafe {
      std::mem::transmute::<*mut c_void, Free>(DISCONNECT.load(Ordering::Acquire))(display);
   }
}

/// Notes the objects the pointer needs, as Discord makes them.
#[expect(
   clippy::significant_drop_tightening,
   reason = "the connection borrows the guard"
)]
pub fn seen(class: &CStr, proxy: *mut c_void) {
   let class = class.to_bytes();
   if !matches!(class, b"wl_compositor" | b"wl_shm" | b"wl_pointer") {
      return;
   }
   let (Some(wayland), Some(proxy)) = (WAYLAND.get(), NonNull::new(proxy).map(Proxy)) else {
      return;
   };
   let display = wayland.display(proxy).addr();
   let mut state = state();
   let at = state
      .connections
      .iter()
      .position(|connection| connection.display == display)
      .unwrap_or_else(|| {
         state.connections.push(Connection {
            display,
            compositor: None,
            shm: None,
            pointer: None,
            surface: None,
            drawn: None,
         });
         state.connections.len() - 1
      });
   let connection = &mut state.connections[at];
   match class {
      b"wl_compositor" => connection.compositor = Some(proxy),
      b"wl_shm" => connection.shm = Some(proxy),
      _ => connection.pointer = Some(proxy),
   }
}

/// Pauses the pointer once it left a window. GPUI asks for a shape again when
/// it comes back.
pub fn left() {
   if WAYLAND.get().is_some() {
      state().shown = None;
   }
}

/// Takes the pointers in `cursors` and hooks libwayland-client. Runs before
/// GPUI connects.
pub(super) fn install(cursors: [Option<Cursor>; ROLES]) -> Result<(), String> {
   state().cursors = cursors;
   hook()
}

fn hook() -> Result<(), String> {
   type Symbol = NonNull<c_void>;

   // SAFETY: a NUL-terminated library name.
   let lib = unsafe { libc::dlopen(c"libwayland-client.so.0".as_ptr(), libc::RTLD_NOW) };
   if lib.is_null() {
      return Err("no libwayland-client".to_owned());
   }
   let find = |name: &CStr| {
      // SAFETY: a live handle and a NUL-terminated name.
      NonNull::new(unsafe { libc::dlsym(lib, name.as_ptr()) })
         .ok_or_else(|| format!("libwayland-client has no {}", name.to_string_lossy()))
   };
   // SAFETY: each symbol is read with its type from wayland-client-core.h.
   let wayland = unsafe {
      Wayland {
         class:     std::mem::transmute::<Symbol, GetClass>(find(c"wl_proxy_get_class")?),
         version:   std::mem::transmute::<Symbol, GetVersion>(find(c"wl_proxy_get_version")?),
         construct: std::mem::transmute::<Symbol, Construct>(find(
            c"wl_proxy_marshal_array_constructor_versioned",
         )?),
         display:   find(c"wl_proxy_get_display")
            .ok()
            .map(|found| std::mem::transmute::<Symbol, GetDisplay>(found)),
         flush:     std::mem::transmute::<Symbol, Flush>(find(c"wl_display_flush")?),
         destroy:   std::mem::transmute::<Symbol, Free>(find(c"wl_proxy_destroy")?),
         surface:   find(c"wl_surface_interface")?.as_ptr(),
         pool:      find(c"wl_shm_pool_interface")?.as_ptr(),
         buffer:    find(c"wl_buffer_interface")?.as_ptr(),
      }
   };
   let attach = |name: &CStr, detour: *const (), slot| {
      let detour = NonNull::new(detour.cast_mut().cast()).ok_or("the detour has no address")?;
      // SAFETY: both detours have their target's C signature and read the
      // original from `slot`, which sunhook fills before the jump.
      unsafe { Inline::attach_into(find(name)?, detour, slot) }
         .map(drop)
         .map_err(|err| err.to_string())
   };
   // First, so no pointer is drawn that a disconnect would not forget.
   attach(c"wl_display_disconnect", disconnect_detour as *const (), &DISCONNECT)?;
   let _ = WAYLAND.set(wayland);
   attach(c"wl_proxy_marshal_array", marshal_detour as *const (), &MARSHAL)
}
