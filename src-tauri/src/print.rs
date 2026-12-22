//! The system print dialog for the main window (its PDF button saves a file). What is on paper is
//! decided by the page's `@media print` styles.

use tauri::WebviewWindow;

/// `title` becomes the name of the print job and of a saved PDF. `direct` prints on the default
/// printer without asking (a Sorting Office filter).
#[cfg(target_os = "macos")]
pub fn print(window: &WebviewWindow, title: String, direct: bool) -> tauri::Result<()> {
    use objc2_app_kit::{NSPrintInfo, NSWindow};
    use objc2_foundation::NSString;
    use objc2_web_kit::WKWebView;

    /// Paper margin in points (15 mm).
    const MARGIN: f64 = 42.5;

    // Tauri's own `print` has no margins and no title, so the same call is made here with them.
    window.with_webview(move |webview| {
        // Safety: Tauri hands out live pointers of these classes and runs this on the main thread.
        unsafe {
            let view: &WKWebView = &*webview.inner().cast();
            let window: &NSWindow = &*webview.ns_window().cast();
            let info = NSPrintInfo::sharedPrintInfo();
            info.setTopMargin(MARGIN);
            info.setRightMargin(MARGIN);
            info.setBottomMargin(MARGIN);
            info.setLeftMargin(MARGIN);
            let operation = view.printOperationWithPrintInfo(&info);
            operation.setJobTitle(Some(&NSString::from_str(&title)));
            operation.setShowsPrintPanel(!direct);
            operation.setCanSpawnSeparateThread(true);
            operation.runOperationModalForWindow_delegate_didRunSelector_contextInfo(
                window,
                None,
                None,
                std::ptr::null_mut(),
            );
        }
    })
}

#[cfg(not(target_os = "macos"))]
pub fn print(window: &WebviewWindow, _title: String, _direct: bool) -> tauri::Result<()> {
    window.print()
}
