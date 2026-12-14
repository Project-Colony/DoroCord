//! The theme's background shader and what draws it inside GPUI's frames.
//!
//! The shader draws at the window clear. Compilation and theme reads stay off
//! the render thread.

use std::{
   cell::Cell,
   path::PathBuf,
   sync::{
      Arc,
      Mutex,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicU32,
         AtomicU64,
         Ordering,
      },
   },
   time::Instant,
};

use crate::{
   css::ShaderSource,
   events,
   picture::{
      self,
      Picture,
   },
   shader::{
      self,
      Bytecode,
   },
   vulkan,
};

/// What the clear hook draws for the current theme.
#[derive(Clone)]
pub enum Program {
   /// Still compiling: keep the clear opaque.
   Pending,
   Ready(Arc<Bytecode>),
   /// Logged once: keep the clear opaque.
   Failed,
}

struct Shared {
   /// Bumped on every new source so a slow compile can't publish over a
   /// newer theme, and so the render thread rebuilds its pipeline.
   generation: u64,
   source:     Option<ShaderSource>,
   /// The percent of the window's size the shader draws at.
   resolution: u8,
   /// What the theme's `@image` or `--backdrop-image` names.
   image:      Option<String>,
   /// Whether the source draws something new between GPUI's draws.
   animated:   bool,
   program:    Program,
   fallback:   [f32; 4],
   started:    Instant,
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);
/// Whether this library runs: between `start` and `stop`.
static RUNNING: AtomicBool = AtomicBool::new(false);
/// Bumped by each `start`, so draw depths counted under an earlier start
/// don't carry over.
static STARTS: AtomicU64 = AtomicU64::new(0);
/// Whether a theme declares a background shader, so draws are armed to
/// make the window's clear opaque.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Why backgrounds can't draw on this Discord, once known.
static UNDRAWABLE: Mutex<Option<String>> = Mutex::new(None);
/// The last generation turned off, so each shader is told about once.
static TURNED_OFF: AtomicU64 = AtomicU64::new(0);
/// Whether that shader compiled and draws, so it needs frames of its own
/// when animated. Only changed under the `SHARED` lock.
static READY: AtomicBool = AtomicBool::new(false);
/// Sunbird's stickers folder, which the theme's picture is read from.
static STICKERS: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The share of the drawn background darkened toward black, from 0 to 0.9,
/// as `f32` bits.
static DIM: AtomicU32 = AtomicU32::new(0);

/// The share of the drawn background darkened toward black, from 0 to 0.9.
pub fn dim() -> f32 {
   f32::from_bits(DIM.load(Ordering::Relaxed))
}

/// Darkens the drawn background toward black by `percent`, from 0 to 90,
/// and asks for one frame showing it.
pub fn set_dim(percent: f32) {
   DIM.store((percent / 100.0).to_bits(), Ordering::Relaxed);
   crate::redraw();
}

/// Whether Sunbird was told this library draws behind the window since it
/// last stopped.
static SAID_DRAWING: AtomicBool = AtomicBool::new(false);

/// Called where a draw took over the window's clear, which an armed draw
/// makes opaque even before its shader compiles: tells Sunbird once, so a
/// shader theme's surfaces can be translucent.
pub fn owns_clear() {
   if !SAID_DRAWING.swap(true, Ordering::AcqRel) {
      crate::backdrop(true, None);
   }
}

/// Tells Sunbird the window's clear is GPUI's again, transparent, and why.
fn gave_up_clear(reason: Option<&str>) {
   SAID_DRAWING.store(false, Ordering::Release);
   crate::backdrop(false, reason);
}

/// One frame's worth of what the clear hook needs.
pub struct Job {
   pub generation: u64,
   pub program:    Program,
   pub fallback:   [f32; 4],
   pub time:       f32,
   /// Whether to ask for the next frame right after this one.
   pub animated:   bool,
}

/// Starts drawing: reads what Sunbird located, registers the draw callback
/// and follows the active theme.
pub fn start() {
   stop();
   STARTS.fetch_add(1, Ordering::AcqRel);
   *UNDRAWABLE.lock().unwrap_or_else(PoisonError::into_inner) = None;
   TURNED_OFF.store(0, Ordering::Release);
   SAID_DRAWING.store(false, Ordering::Release);
   RUNNING.store(true, Ordering::SeqCst);
   let Some(home) = crate::query("home").map(PathBuf::from) else {
      warn!("theme shader: Sunbird gave no home folder, so no theme is read");
      return;
   };
   *STICKERS.lock().unwrap_or_else(PoisonError::into_inner) = Some(home.join("stickers"));
   if crate::query("draw-hooked").as_deref() != Some("true") {
      cannot_draw("DoroCord didn't hook how this Discord build draws its window.");
   } else if !crate::observe_draw(Some(crate::draw_callback)) {
      cannot_draw("DoroCord refused the draw callback.");
   }
   crate::theme::start(home);
}

/// Stops the watcher and releases the resources held for its last theme.
pub fn stop() {
   if !RUNNING.swap(false, Ordering::SeqCst) {
      return;
   }
   crate::walker::stop();
   crate::observe_draw(None);
   crate::theme::stop();
   set(None, 100, None, [0.0, 0.0, 0.0, 1.0]);
   crate::keep_frames(false);
   gave_up_clear(None);
   vulkan::drop_pipeline();
   crate::redraw();
}

/// Whether this library runs, for detours Sunbird hasn't taken off yet.
pub fn running() -> bool {
   RUNNING.load(Ordering::SeqCst)
}

/// Says why backgrounds can't draw on this Discord. Where a theme with a
/// shader leaves the window clear it would show what is behind it, so that
/// shader stops, and so does any walk.
pub fn cannot_draw(reason: &str) {
   let first = {
      let mut undrawable = UNDRAWABLE.lock().unwrap_or_else(PoisonError::into_inner);
      let first = undrawable.is_none();
      if first {
         *undrawable = Some(reason.to_owned());
      }
      first
   };
   if first {
      warn!("theme shader: backgrounds can't draw here: {reason}");
   }
   turn_off_because(None, reason);
   crate::walker::stop();
}

fn undrawable() -> bool {
   undrawable_reason().is_some()
}

/// Why backgrounds can't draw on this Discord, once known.
pub fn undrawable_reason() -> Option<String> {
   UNDRAWABLE
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clone()
}

/// Sunbird's stickers folder, empty until the library started.
pub fn stickers() -> PathBuf {
   STICKERS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clone()
      .unwrap_or_default()
}

/// Stops drawing the current shader, when of `only`, and logs why once per
/// shader. Sunbird turned the theme off here; a library can't, so the shader
/// stays off until the theme changes.
fn turn_off_because(only: Option<u64>, reason: &str) {
   let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
   let Some(current) = shared
      .as_mut()
      .filter(|s| s.source.is_some() && only.is_none_or(|only| only == s.generation))
   else {
      return;
   };
   let generation = current.generation;
   current.program = Program::Failed;
   READY.store(false, Ordering::Release);
   listen(None);
   // Where the clear can still be made opaque it stays so, for tokens that
   // count on a background behind them.
   if undrawable() {
      ACTIVE.store(false, Ordering::Release);
      gave_up_clear(Some(reason));
   }
   let claimed = TURNED_OFF.swap(generation, Ordering::AcqRel) != generation;
   drop(shared);
   changed();
   if claimed {
      warn!("theme shader: the background shader stopped drawing. {reason}");
   }
}

/// Shows `source` behind Discord, or nothing for `None`, drawn at
/// `resolution` percent of the window's size and reading the picture
/// `image` names. `fallback` is the opaque clear used while it compiles
/// or when it fails.
pub fn set(source: Option<&ShaderSource>, resolution: u8, image: Option<&str>, fallback: [f32; 4]) {
   let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some(current) = shared.as_mut()
      && current.source.as_ref() == source
      && current.resolution == resolution
      && current.image.as_deref() == image
   {
      current.fallback = fallback;
      return;
   }
   let generation = shared.as_ref().map_or(1, |s| s.generation + 1);
   *shared = Some(Shared {
      generation,
      source: source.cloned(),
      resolution,
      image: image.map(str::to_owned),
      animated: source.is_some_and(shader::animated),
      program: Program::Pending,
      fallback,
      started: Instant::now(),
   });
   READY.store(false, Ordering::Release);
   let active = source.is_some() && drawable();
   ACTIVE.store(active, Ordering::Release);
   // Until it compiles.
   listen(None);
   drop(shared);
   changed();
   if source.is_some()
      && let Some(reason) = undrawable_reason()
   {
      turn_off_because(None, &reason);
   }
   let mut queue = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);
   if queue
      .next
      .as_ref()
      .is_some_and(|next| next.generation > generation)
   {
      return;
   }
   let Some(source) = source.filter(|_| active).cloned() else {
      // A build still waiting would only be dropped once done.
      queue.next = None;
      return;
   };
   queue.next = Some(Request {
      generation,
      source,
      resolution,
      image: image.map(str::to_owned),
   });
   if queue.running {
      return;
   }
   queue.running = true;
   drop(queue);
   // naga recurses once for each declaration another one waits on, which a
   // 64 KB shader can chain thousands deep, and a stack overflow ends
   // Discord. Only the pages the thread touches are committed.
   let spawned = std::thread::Builder::new()
      .name("sunbird-theme-shader".to_owned())
      .stack_size(64 << 20)
      .spawn(|| crate::guard((), compile_queued));
   if let Err(err) = spawned {
      warn!("theme shader: starting the compiler thread: {err}");
      let mut queue = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);
      queue.running = false;
      let waiting = queue.next.take();
      drop(queue);
      if let Some(request) = waiting {
         publish(request.generation, Program::Failed);
      }
   }
}

/// A shader for the compiler thread to build.
struct Request {
   generation: u64,
   source:     ShaderSource,
   resolution: u8,
   image:      Option<String>,
}

/// What waits for the compiler thread. Only the newest shader waits, so
/// a run of edits builds one shader at a time and drops those replaced
/// before their turn.
struct Queue {
   next:    Option<Request>,
   /// Whether the compiler thread runs, so it takes `next` when done.
   running: bool,
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue {
   next:    None,
   running: false,
});

/// Builds what waits in [`QUEUE`] until nothing does.
fn compile_queued() {
   /// Clears `running` however the thread ends, so the next shader starts
   /// a compiler again.
   struct Done;
   impl Drop for Done {
      fn drop(&mut self) {
         QUEUE.lock().unwrap_or_else(PoisonError::into_inner).running = false;
      }
   }
   let _done = Done;
   loop {
      let mut queue = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);
      let Some(request) = queue.next.take() else {
         return;
      };
      drop(queue);
      build(
         request.generation,
         &request.source,
         request.resolution,
         request.image.as_deref(),
      );
   }
}

fn build(generation: u64, source: &ShaderSource, resolution: u8, image: Option<&str>) {
   let built = std::panic::catch_unwind(|| {
      let mut bytecode = shader::build(source, resolution)?;
      if shader::reads_audio(source) {
         warn!("theme shader: this build has no audio input, so sunbird.audio reads zero");
      }
      if shader::reads_image(source) {
         bytecode.image = Some(load_picture(image));
      }
      Ok::<_, String>(bytecode)
   });
   let program = match built {
      Ok(Ok(bytecode)) => Program::Ready(Arc::new(bytecode)),
      Ok(Err(err)) => {
         warn!("theme shader: {err}, drawing the plain background");
         Program::Failed
      },
      Err(_) => {
         warn!("theme shader: compiling panicked, drawing the plain background");
         Program::Failed
      },
   };
   store(generation, program, true);
}

/// The picture a shader reading `sunbird_image` gets: what the theme's
/// `@image` or `--backdrop-image` names, or one black pixel when it names
/// none or that can't be read.
fn load_picture(image: Option<&str>) -> Picture {
   let Some(image) = image else {
      warn!(
         "theme shader: the shader reads sunbird_image but the theme has no @image or \
          --backdrop-image"
      );
      return Picture::missing();
   };
   match picture::load(image, &stickers()) {
      Ok(picture) => {
         info!(
            "theme shader: read a {}x{} picture",
            picture.width, picture.height
         );
         picture
      },
      Err(err) => {
         let named = if image.starts_with("data:") {
            "the data: URL"
         } else {
            image
         };
         warn!("theme shader: picture {named}: {err}, reading black instead");
         Picture::missing()
      },
   }
}

/// Hands `program` to the clear hook, unless a newer theme came since.
fn publish(generation: u64, program: Program) {
   store(generation, program, false);
}

/// [`publish`], or with `compiled` only while that shader still waits for
/// its compiler, so one stopped while it compiled stays stopped.
fn store(generation: u64, program: Program, compiled: bool) {
   let ready = matches!(program, Program::Ready(_));
   let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
   let Some(current) = shared.as_mut().filter(|s| {
      s.generation == generation && (!compiled || matches!(s.program, Program::Pending))
   }) else {
      return;
   };
   current.program = program;
   current.started = Instant::now();
   READY.store(ready, Ordering::Release);
   listen(current.source.as_ref().filter(|_| ready));
   drop(shared);
   changed();
   crate::redraw();
}

/// Lets the inputs `source` reads listen, or none for `None`, so nothing
/// is parsed or measured for a shader that doesn't draw.
fn listen(source: Option<&ShaderSource>) {
   events::listen(source.is_some());
}

/// Drops the shader of `generation` after it failed to draw, leaving the
/// opaque clear.
pub fn fail(generation: u64, err: &str) {
   warn!("theme shader: {err}, drawing the plain background");
   publish(generation, Program::Failed);
}

/// What to draw this frame, or `None` when no theme has a shader.
pub fn job() -> Option<Job> {
   let shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
   let job = shared
      .as_ref()
      .filter(|s| s.source.is_some())
      .map(|current| {
         Job {
            generation: current.generation,
            program:    current.program.clone(),
            fallback:   current.fallback,
            time:       current.started.elapsed().as_secs_f32(),
            animated:   current.animated,
         }
      });
   drop(shared);
   job
}

/// Whether backgrounds can draw on this Discord.
fn drawable() -> bool {
   !undrawable()
}

/// Keeps frames coming while an animated shader draws or Doro walks.
/// Returns whether Sunbird agreed.
pub fn changed() -> bool {
   static WARNED: AtomicBool = AtomicBool::new(false);
   // A compile, a theme change, a walk and unload can reach here from different
   // threads.
   let shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
   // A static shader draws only when GPUI does; `full_redraws` turned damage tracking off at start.
   let animated = READY.load(Ordering::Acquire) && shared.as_ref().is_some_and(|s| s.animated);
   let kept = crate::keep_frames(animated || crate::walker::walking());
   if !kept && animated && !WARNED.swap(true, Ordering::Relaxed) {
      warn!("theme shader: Sunbird couldn't keep frames running on this build");
   }
   kept
}

thread_local! {
   /// Renderer draws running on this thread under start number `.0`, more
   /// than one when a draw renders part of its scene into a texture of its
   /// own.
   static DEPTH: Cell<(u64, usize)> = const { Cell::new((0, 0)) };
   /// Whether the outermost draw on this thread armed the clear hook.
   static ARMED: Cell<bool> = const { Cell::new(false) };
}

/// Sunbird's draw callback: `entering` before GPUI draws with `renderer`,
/// then not after. Arms the layer for the outermost draw only, since an
/// inner one draws into a texture the window draw then shows, and only
/// while a theme has a background shader or Doro walks.
pub fn on_draw(renderer: usize, entering: bool) {
   if !running() {
      return;
   }
   let start = STARTS.load(Ordering::Acquire);
   let (counted, depth) = DEPTH.get();
   // A draw that began under an earlier start never told this one it ended.
   let depth = if counted == start { depth } else { 0 };
   if !entering {
      let depth = depth.saturating_sub(1);
      DEPTH.set((start, depth));
      if depth == 0 && ARMED.replace(false) {
         vulkan::disarm();
      }
      return;
   }
   DEPTH.set((start, depth + 1));
   if depth > 0 {
      return;
   }
   ARMED.set(false);
   if ACTIVE.load(Ordering::Acquire) || crate::walker::walking() {
      ARMED.set(vulkan::arm(renderer));
   } else {
      vulkan::drop_pipeline();
   }
}
