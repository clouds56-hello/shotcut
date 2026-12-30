//! GPUI on Windows saves the requested bounds until the first show.
//! Size the hidden client explicitly, without showing or activating it.
use gpui::{App, Pixels, Size, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
  Foundation::RECT, System::Threading::GetCurrentThreadId, UI::WindowsAndMessaging::*,
};

/// A hidden HWND gets no regular paint messages. GPUI's layout pass
/// queues D3D atlas uploads even here. Give its normal presentation
/// callback a chance to retire them without a readback or a focus change.
pub(super) fn request_paint(window: &Window) {
  let Ok(handle) = HasWindowHandle::window_handle(window) else {
    return;
  };
  let RawWindowHandle::Win32(handle) = handle.as_raw() else {
    return;
  };
  // SAFETY: This thread owns the borrowed HWND and posts an asynchronous
  // paint with no payload. The platform can throttle or coalesce draws.
  unsafe {
    PostMessageW(handle.hwnd.get() as _, WM_PAINT, 0, 0);
  }
}

pub(super) fn set_client_size(window: &Window, size: Size<Pixels>, cx: &App) {
  let Ok(handle) = HasWindowHandle::window_handle(window) else {
    return;
  };
  let RawWindowHandle::Win32(handle) = handle.as_raw() else {
    return;
  };
  let scale = window.scale_factor();
  let width = (f32::from(size.width) * scale).round() as i32;
  let height = (f32::from(size.height) * scale).round() as i32;
  // WM_SIZE re-enters the platform event loop. Let GPUI finish attaching
  // the root view and release its window borrow first.
  cx.foreground_executor()
    .spawn(async move {
      let hwnd = handle.hwnd.get() as _;
      let mut outer = RECT::default();
      let mut client = RECT::default();
      // SAFETY: Check for a live, still hidden window on this GUI thread.
      // Both RECT outputs live for the calls. No z-order or focus changes.
      unsafe {
        if GetWindowThreadProcessId(hwnd, std::ptr::null_mut()) != GetCurrentThreadId()
          || IsWindowVisible(hwnd) != 0
          || GetWindowRect(hwnd, &mut outer) == 0
          || GetClientRect(hwnd, &mut client) == 0
        {
          return;
        }
        let w = width + (outer.right - outer.left) - (client.right - client.left);
        let h = height + (outer.bottom - outer.top) - (client.bottom - client.top);
        SetWindowPos(
          hwnd,
          std::ptr::null_mut(),
          0,
          0,
          w,
          h,
          SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
        );
      }
    })
    .detach();
}
