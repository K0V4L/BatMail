//! Access to files and folders the user picked, across restarts, inside the App Sandbox.
//!
//! The Mac App Store build runs in the sandbox (`appstore/Entitlements.plist`). There a path chosen
//! in a system dialog can be used only until StormBox quits. To use it later, the choice is kept as
//! a security-scoped bookmark (`file-access.json` in the data folder) and opened again when needed.
//! Outside the sandbox nothing here does anything: a path is enough.

use crate::CmdResult;
use std::path::Path;

/// Whether StormBox runs in the App Sandbox (macOS sets this for sandboxed programs only).
pub fn sandboxed() -> bool {
    cfg!(target_os = "macos") && std::env::var_os("APP_SANDBOX_CONTAINER_ID").is_some()
}

/// Keeps the right to use `path`, which the user has just picked in a system dialog.
pub fn remember(dir: &Path, path: &str) -> CmdResult<()> {
    if !sandboxed() {
        return Ok(());
    }
    bookmarks::remember(dir, path)
}

/// Opens a path picked earlier. It can be used for as long as the returned value is kept.
pub fn open(dir: &Path, path: &str) -> CmdResult<Access> {
    if !sandboxed() {
        return Ok(Access::default());
    }
    bookmarks::open(dir, path)
}

#[cfg(not(target_os = "macos"))]
pub use elsewhere::{bookmarks, Access};
#[cfg(target_os = "macos")]
pub use mac::{bookmarks, Access};

#[cfg(not(target_os = "macos"))]
mod elsewhere {
    #[derive(Default)]
    pub struct Access(());

    pub mod bookmarks {
        use super::Access;
        use crate::CmdResult;
        use std::path::Path;

        pub fn remember(_dir: &Path, _path: &str) -> CmdResult<()> {
            Ok(())
        }
        pub fn open(_dir: &Path, _path: &str) -> CmdResult<Access> {
            Ok(Access(()))
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::rc::Retained;
    use objc2_foundation::NSURL;

    /// The right to use one picked path; given back when dropped.
    #[derive(Default)]
    pub struct Access(Option<Retained<NSURL>>);

    impl Drop for Access {
        fn drop(&mut self) {
            if let Some(url) = &self.0 {
                // Safety: balances the successful start in `bookmarks::open`.
                unsafe { url.stopAccessingSecurityScopedResource() };
            }
        }
    }

    pub mod bookmarks {
        use super::Access;
        use crate::{err, gmail::write_private, CmdResult};
        use base64::{engine::general_purpose::STANDARD, Engine};
        use objc2::runtime::Bool;
        use objc2_foundation::{
            NSData, NSString, NSURLBookmarkCreationOptions, NSURLBookmarkResolutionOptions, NSURL,
        };
        use std::{
            collections::BTreeMap,
            path::{Path, PathBuf},
            sync::Mutex,
        };

        /// One change of the file at a time.
        static FILE: Mutex<()> = Mutex::new(());

        fn file(dir: &Path) -> PathBuf {
            dir.join("file-access.json")
        }

        fn load(dir: &Path) -> BTreeMap<String, String> {
            std::fs::read(file(dir))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default()
        }

        fn save(dir: &Path, path: &str, url: &NSURL) -> CmdResult<()> {
            let data = url
                .bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
                    NSURLBookmarkCreationOptions::WithSecurityScope,
                    None,
                    None,
                )
                .map_err(|e| format!("{path}: {}", e.localizedDescription()))?;
            let _one = FILE.lock().map_err(err)?;
            let mut all = load(dir);
            all.insert(path.to_owned(), STANDARD.encode(data.to_vec()));
            write_private(&file(dir), &serde_json::to_vec(&all).map_err(err)?)
        }

        pub fn remember(dir: &Path, path: &str) -> CmdResult<()> {
            save(
                dir,
                path,
                &NSURL::fileURLWithPath(&NSString::from_str(path)),
            )
        }

        pub fn open(dir: &Path, path: &str) -> CmdResult<Access> {
            let again =
                || format!("macOS nie daje już dostępu do „{path}”; wybierz to miejsce ponownie");
            let data = load(dir)
                .get(path)
                .and_then(|b| STANDARD.decode(b).ok())
                .ok_or_else(again)?;
            let mut stale = Bool::NO;
            // Safety: `stale` outlives the call, which only writes a flag into it.
            let url = unsafe {
                NSURL::URLByResolvingBookmarkData_options_relativeToURL_bookmarkDataIsStale_error(
                    &NSData::with_bytes(&data),
                    NSURLBookmarkResolutionOptions::WithSecurityScope,
                    None,
                    &mut stale,
                )
            }
            .map_err(|_| again())?;
            // A bookmark follows a folder that was moved; the filters and settings name the old
            // path, so using the new place silently would be a surprise.
            if url.path().map(|p| PathBuf::from(p.to_string())) != Some(PathBuf::from(path)) {
                return Err(again());
            }
            // Safety: stopped once, when `Access` is dropped.
            if !unsafe { url.startAccessingSecurityScopedResource() } {
                return Err(again());
            }
            let access = Access(Some(url));
            if stale.as_bool() {
                if let Some(url) = &access.0 {
                    // The old bookmark still worked this time; a failed refresh is not an error.
                    let _ = save(dir, path, url);
                }
            }
            Ok(access)
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn a_picked_folder_opens_again_and_an_unknown_one_does_not() {
        let dir = std::env::temp_dir().join(format!("stormbox-access-{}", std::process::id()));
        let picked = dir.join("Folder ł");
        std::fs::create_dir_all(&picked).unwrap();
        // The temporary folder is behind a symbolic link on macOS; dialogs give the real path.
        let picked = picked.canonicalize().unwrap();
        let path = picked.to_str().unwrap();
        assert!(bookmarks::open(&dir, path).is_err());
        bookmarks::remember(&dir, path).unwrap();
        let access = bookmarks::open(&dir, path).unwrap();
        std::fs::write(picked.join("x"), b"1").unwrap();
        drop(access);
        std::fs::remove_dir_all(&picked).unwrap();
        assert!(bookmarks::open(&dir, path).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
