//! The window of a [`crate::Splash`], drawn with GDI on a thread of its own,
//! since Discord's renderer has not started yet.

use std::{
   ffi::c_void,
   ptr,
   sync::mpsc,
   thread,
   time::Duration,
};

use super::{
   CreateWindowExW,
   DefWindowProcW,
   DeleteObject,
   DestroyIcon,
   DestroyWindow,
   DispatchMessageW,
   GetMessageW,
   GetModuleHandleW,
   GetSystemMetrics,
   Msg,
   PostMessageW,
   PostQuitMessage,
   RegisterClassExW,
   WndClassExW,
   wide,
};

type Handle = *mut c_void;

const PICTURE: &[u8] = include_bytes!("../dorocord.png");
/// The window's size and what it holds, in pixels at 96 dpi.
const WIDTH: i32 = 320;
const HEIGHT: i32 = 316;
const MARGIN: i32 = 28;
const PICTURE_SIZE: i32 = 128;

/// Colors as `0x00BBGGRR`.
const BACKGROUND: u32 = 0x0025_2222;
const TITLE: u32 = 0x00FF_FFFF;
const BODY: u32 = 0x00D0_CBC8;
const TRACK: u32 = 0x0040_3A38;
const DONE: u32 = 0x00F2_6558;

const WM_PAINT: u32 = 0x000F;
const WM_CLOSE: u32 = 0x0010;
const WM_DESTROY: u32 = 0x0002;
const WM_ERASEBKGND: u32 = 0x0014;
/// Sets the bar to the percentage in `wparam`.
const WM_PERCENT: u32 = 0x8001;
const GWLP_USERDATA: i32 = -21;

#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
   left:   i32,
   top:    i32,
   right:  i32,
   bottom: i32,
}

#[repr(C)]
struct Paint {
   dc:       Handle,
   erase:    i32,
   rect:     Rect,
   restore:  i32,
   update:   i32,
   reserved: [u8; 32],
}

#[link(name = "user32")]
unsafe extern "system" {
   fn SetWindowLongPtrW(hwnd: Handle, index: i32, value: isize) -> isize;
   fn GetWindowLongPtrW(hwnd: Handle, index: i32) -> isize;
   fn InvalidateRect(hwnd: Handle, rect: *const Rect, erase: i32) -> i32;
   fn BeginPaint(hwnd: Handle, paint: *mut Paint) -> Handle;
   fn EndPaint(hwnd: Handle, paint: *const Paint) -> i32;
   fn GetDC(hwnd: Handle) -> Handle;
   fn ReleaseDC(hwnd: Handle, dc: Handle) -> i32;
   fn FillRect(dc: Handle, rect: *const Rect, brush: Handle) -> i32;
   fn DrawTextW(dc: Handle, text: *const u16, len: i32, rect: *mut Rect, format: u32) -> i32;
   fn LoadCursorW(module: Handle, name: *const u16) -> Handle;
   fn CreateIconFromResourceEx(
      bytes: *const u8,
      len: u32,
      icon: i32,
      version: u32,
      width: i32,
      height: i32,
      flags: u32,
   ) -> Handle;
   fn DrawIconEx(
      dc: Handle,
      x: i32,
      y: i32,
      icon: Handle,
      width: i32,
      height: i32,
      step: u32,
      brush: Handle,
      flags: u32,
   ) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
   fn GetDeviceCaps(dc: Handle, index: i32) -> i32;
   fn CreateSolidBrush(color: u32) -> Handle;
   fn SelectObject(dc: Handle, object: Handle) -> Handle;
   fn SetBkMode(dc: Handle, mode: i32) -> i32;
   fn SetTextColor(dc: Handle, color: u32) -> u32;
   fn CreateFontW(
      height: i32,
      width: i32,
      escapement: i32,
      orientation: i32,
      weight: i32,
      italic: u32,
      underline: u32,
      strike: u32,
      charset: u32,
      out: u32,
      clip: u32,
      quality: u32,
      pitch: u32,
      face: *const u16,
   ) -> Handle;
}

/// Dots per inch of the main screen, 96 when unscaled.
fn dpi() -> i32 {
   const LOGPIXELSX: i32 = 88;

   // SAFETY: the screen's device context, released below.
   unsafe {
      let dc = GetDC(ptr::null_mut());
      let dpi = GetDeviceCaps(dc, LOGPIXELSX);
      ReleaseDC(ptr::null_mut(), dc);
      dpi.max(96)
   }
}

const fn scaled(pixels: i32, dpi: i32) -> i32 {
   pixels * dpi / 96
}

/// Where the bar goes.
const fn bar(dpi: i32) -> Rect {
   Rect {
      left:   scaled(MARGIN, dpi),
      top:    scaled(HEIGHT - MARGIN - 8, dpi),
      right:  scaled(WIDTH - MARGIN, dpi),
      bottom: scaled(HEIGHT - MARGIN, dpi),
   }
}

/// Draws the whole window into `dc`.
///
/// # Safety
///
/// `dc` is a live device context.
unsafe fn draw(dc: Handle, dpi: i32, percent: i32, title: &[u16], body: &[u16]) {
   const DI_NORMAL: u32 = 3;
   const TRANSPARENT: i32 = 1;
   const CENTER: u32 = 0x1;
   const WORDBREAK: u32 = 0x10;
   const NOPREFIX: u32 = 0x800;
   const CLEARTYPE: u32 = 5;

   let at = |pixels| scaled(pixels, dpi);
   // SAFETY: `dc` is live, every object made here is deleted here after it is
   // selected out, and both texts and the face name end in NUL.
   unsafe {
      let fill = |rect: Rect, color: u32| {
         let brush = CreateSolidBrush(color);
         FillRect(dc, &raw const rect, brush);
         DeleteObject(brush);
      };
      fill(
         Rect {
            left:   0,
            top:    0,
            right:  at(WIDTH),
            bottom: at(HEIGHT),
         },
         BACKGROUND,
      );
      let icon = CreateIconFromResourceEx(
         PICTURE.as_ptr(),
         u32::try_from(PICTURE.len()).unwrap_or(0),
         1,
         0x0003_0000,
         at(PICTURE_SIZE),
         at(PICTURE_SIZE),
         0,
      );
      if !icon.is_null() {
         let (left, size) = (at((WIDTH - PICTURE_SIZE) / 2), at(PICTURE_SIZE));
         DrawIconEx(
            dc,
            left,
            at(20),
            icon,
            size,
            size,
            0,
            ptr::null_mut(),
            DI_NORMAL,
         );
         DestroyIcon(icon);
      }
      SetBkMode(dc, TRANSPARENT);
      let face = wide("Segoe UI");
      let write = |text: &[u16], top: i32, bottom: i32, size: i32, weight: i32, color: u32| {
         let font = CreateFontW(
            -at(size),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            1,
            0,
            0,
            CLEARTYPE,
            0,
            face.as_ptr(),
         );
         let before = SelectObject(dc, font);
         SetTextColor(dc, color);
         let mut rect = Rect {
            left:   at(MARGIN),
            top:    at(top),
            right:  at(WIDTH - MARGIN),
            bottom: at(bottom),
         };
         DrawTextW(
            dc,
            text.as_ptr(),
            -1,
            &raw mut rect,
            CENTER | WORDBREAK | NOPREFIX,
         );
         SelectObject(dc, before);
         DeleteObject(font);
      };
      write(title, 160, 192, 22, 700, TITLE);
      write(body, 200, 268, 14, 400, BODY);
      let track = bar(dpi);
      fill(track, TRACK);
      fill(
         Rect {
            right: track.left + (track.right - track.left) * percent / 100,
            ..track
         },
         DONE,
      );
   }
}

unsafe extern "system" fn window_proc(
   hwnd: Handle,
   message: u32,
   wparam: usize,
   lparam: isize,
) -> isize {
   // SAFETY: Windows calls this on the window's thread with its live handle.
   unsafe {
      match message {
         WM_PERCENT => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, wparam.min(100).cast_signed());
            let bar = bar(dpi());
            InvalidateRect(hwnd, &raw const bar, 0);
         },
         WM_PAINT => {
            let mut paint = std::mem::zeroed::<Paint>();
            let dc = BeginPaint(hwnd, &raw mut paint);
            let percent = i32::try_from(GetWindowLongPtrW(hwnd, GWLP_USERDATA)).unwrap_or(0);
            draw(
               dc,
               dpi(),
               percent,
               &wide(crate::SPLASH_TITLE),
               &wide(crate::SPLASH_BODY),
            );
            EndPaint(hwnd, &raw const paint);
         },
         WM_ERASEBKGND => return 1,
         WM_CLOSE => {
            DestroyWindow(hwnd);
         },
         WM_DESTROY => PostQuitMessage(0),
         _ => return DefWindowProcW(hwnd, message, wparam, lparam),
      }
      0
   }
}

/// Makes the window and answers its messages until it closes.
fn run(made: &mpsc::Sender<Window>) {
   const WS_POPUP_VISIBLE: u32 = 0x9000_0000;
   const IDC_APPSTARTING: usize = 32650;

   let (dpi, name) = (dpi(), wide("DoroCordSplash"));
   let (width, height) = (scaled(WIDTH, dpi), scaled(HEIGHT, dpi));
   // SAFETY: the class name outlives the calls, and the loop runs on the
   // thread that made the window.
   unsafe {
      let instance = GetModuleHandleW(ptr::null());
      let class = WndClassExW {
         cb_size: u32::try_from(size_of::<WndClassExW>()).unwrap_or(0),
         style: 0,
         wnd_proc: window_proc,
         cls_extra: 0,
         wnd_extra: 0,
         instance,
         icon: ptr::null_mut(),
         cursor: LoadCursorW(ptr::null_mut(), ptr::without_provenance(IDC_APPSTARTING)),
         background: ptr::null_mut(),
         menu_name: ptr::null(),
         class_name: name.as_ptr(),
         icon_sm: ptr::null_mut(),
      };
      RegisterClassExW(&raw const class);
      let hwnd = CreateWindowExW(
         0,
         name.as_ptr(),
         wide("DoroCord").as_ptr(),
         WS_POPUP_VISIBLE,
         (GetSystemMetrics(0) - width) / 2,
         (GetSystemMetrics(1) - height) / 2,
         width,
         height,
         ptr::null_mut(),
         ptr::null_mut(),
         instance,
         ptr::null_mut(),
      );
      if hwnd.is_null() || made.send(Window(hwnd.expose_provenance())).is_err() {
         return;
      }
      let mut message = std::mem::zeroed::<Msg>();
      while GetMessageW(&raw mut message, ptr::null_mut(), 0, 0) > 0 {
         DispatchMessageW(&raw const message);
      }
   }
}

/// The window's handle as an address, which other threads may use. Dropping
/// it closes the window.
struct Window(usize);

impl Window {
   fn post(&self, message: u32, wparam: usize) {
      // SAFETY: a stale handle only makes the call fail.
      unsafe { PostMessageW(ptr::with_exposed_provenance_mut(self.0), message, wparam, 0) };
   }
}

impl Drop for Window {
   fn drop(&mut self) {
      self.post(WM_CLOSE, 0);
   }
}

pub fn open() -> Option<crate::SplashWindow> {
   let (made, window) = mpsc::channel();
   thread::Builder::new()
      .name("sunbird-splash".to_owned())
      .spawn(move || run(&made))
      .ok()?;
   let window = window.recv_timeout(Duration::from_secs(2)).ok()?;
   Some(Box::new(move |percent| {
      window.post(WM_PERCENT, usize::from(percent));
   }))
}
