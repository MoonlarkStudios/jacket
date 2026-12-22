//! Work in logical pixels throughout. Iced reports the monitor including desktop
//! panels, so prefer the native work area and leave room for window decorations.
use iced::{window, Size, Task};

pub(super) fn measure(id: window::Id) -> Task<Option<Size>> {
    window::monitor_size(id).then(move |monitor| {
        window::scale_factor(id).then(move |scale| {
            window::run(id, move |handle| available(monitor, native(handle, scale)))
        })
    })
}

pub(super) fn available(monitor: Option<Size>, work: Option<Size>) -> Option<Size> {
    let valid = |size: &Size| size.width > 0.0 && size.height > 0.0;
    let monitor = monitor.filter(valid);
    let area = match work.filter(valid) {
        // X11 desktops can span several outputs. Never exceed this monitor.
        Some(work) => work.min(monitor.unwrap_or(Size::INFINITE)),
        // Wayland and some X11 window managers don't publish panel insets.
        None => {
            let screen = monitor?;
            Size::new(screen.width, screen.height - 48.0)
        }
    };
    Some(area.max(Size::UNIT))
}

#[cfg(target_os = "macos")]
fn appkit(handle: &dyn window::Window) -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    use window::raw_window_handle::RawWindowHandle;
    let RawWindowHandle::AppKit(handle) = handle.window_handle().ok()?.as_raw() else {
        return None;
    };
    // SAFETY: iced invokes window::run on the main thread. The AppKit handle
    // borrows a live NSView for this callback. Keep only its retained window.
    let view = unsafe { handle.ns_view.cast::<objc2_app_kit::NSView>().as_ref() };
    view.window()
}

#[cfg(target_os = "macos")]
fn native(handle: &dyn window::Window, _scale: f32) -> Option<Size> {
    let screen = appkit(handle)?.screen()?;
    let size = screen.visibleFrame().size;
    Some(Size::new(size.width as f32, size.height as f32))
}

#[cfg(target_os = "macos")]
pub(super) fn place(id: window::Id) -> Task<super::Event> {
    // Resizing a hidden NSWindow keeps its original top left corner.
    window::run(id, |handle| {
        if let Some(window) = appkit(handle) {
            window.center();
        }
    })
    .discard()
}

#[cfg(target_os = "windows")]
fn work_rect(
    handle: &dyn window::Window,
) -> Option<(
    windows_sys::Win32::Foundation::HWND,
    windows_sys::Win32::Foundation::RECT,
)> {
    use window::raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    let RawWindowHandle::Win32(handle) = handle.window_handle().ok()?.as_raw() else {
        return None;
    };
    let hwnd = handle.hwnd.get() as _;
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: window::run keeps the HWND alive and info is a writable MONITORINFO.
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return None;
        }
    }
    Some((hwnd, info.rcWork))
}

#[cfg(target_os = "windows")]
fn native(handle: &dyn window::Window, scale: f32) -> Option<Size> {
    let (_, area) = work_rect(handle)?;
    Some(Size::new(
        (area.right - area.left) as f32 / scale,
        (area.bottom - area.top) as f32 / scale,
    ))
}

#[cfg(target_os = "windows")]
pub(super) fn place(id: window::Id) -> Task<super::Event> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    };
    window::run(id, |handle| {
        let Some((hwnd, area)) = work_rect(handle) else {
            return;
        };
        let mut frame = Default::default();
        // SAFETY: the window is alive throughout this callback. Keep the OS
        // cascade position unless growing the window put an edge offscreen.
        unsafe {
            if GetWindowRect(hwnd, &mut frame) == 0 {
                return;
            }
            let x = frame
                .left
                .min(area.right - (frame.right - frame.left))
                .max(area.left);
            let y = frame
                .top
                .min(area.bottom - (frame.bottom - frame.top))
                .max(area.top);
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    })
    .discard()
}

#[cfg(target_os = "linux")]
fn native(handle: &dyn window::Window, scale: f32) -> Option<Size> {
    use window::raw_window_handle::RawWindowHandle;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};

    // A Wayland session can have DISPLAY set for XWayland, a separate desktop.
    match handle.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_) => {}
        _ => return None,
    }
    let (connection, screen) = x11rb::connect(None).ok()?;
    let root = connection.setup().roots.get(screen)?.root;
    let property = |name: &[u8], offset, length| {
        let atom = connection.intern_atom(true, name).ok()?.reply().ok()?.atom;
        if atom == 0 {
            return None;
        }
        connection
            .get_property(false, root, atom, AtomEnum::CARDINAL, offset, length)
            .ok()?
            .reply()
            .ok()
    };
    let desktop = property(b"_NET_CURRENT_DESKTOP", 0, 1)
        .and_then(|value| value.value32()?.next())
        .unwrap_or(0);
    let work = property(b"_NET_WORKAREA", desktop.checked_mul(4)?, 4)?;
    let mut bounds = work.value32()?.skip(2);
    Some(Size::new(
        bounds.next()? as f32 / scale,
        bounds.next()? as f32 / scale,
    ))
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn native(_: &dyn window::Window, _: f32) -> Option<Size> {
    None
}
