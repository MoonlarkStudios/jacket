//! Small native integrations that must run after the application window exists.

/// Make the standard macOS Quit action use Jacket's normal close workflow.
///
/// The close request lets the application finish persistence and stop its
/// current worker before iced destroys the window. Repeated calls are harmless.
#[cfg(target_os = "macos")]
pub fn window_ready() {
    use objc2::{sel, MainThreadMarker};
    use objc2_app_kit::NSApplication;

    let Some(marker) = MainThreadMarker::new() else {
        return;
    };
    let Some(main_menu) = NSApplication::sharedApplication(marker).mainMenu() else {
        return;
    };
    for menu_item in main_menu.itemArray().iter() {
        let Some(menu) = menu_item.submenu() else {
            continue;
        };
        for entry in menu.itemArray().iter() {
            if entry.action() == Some(sel!(terminate:)) {
                // SAFETY: On the main thread, a nil target dispatches the standard
                // performClose: action through AppKit's responder chain. Changing
                // the target and action leaves the menu arrays intact.
                unsafe {
                    entry.setTarget(None);
                    entry.setAction(Some(sel!(performClose:)));
                }
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn window_ready() {}
