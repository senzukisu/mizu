//! Automatic updates of Mizu itself.
//!
//! Once a day (and on demand from `mizu://about`) Mizu downloads the signed release manifest
//! from GitHub, verifies its ed25519 signature against the compiled-in Kagi Studio key, and – if
//! the version is newer – downloads the installer and checks its SHA-256 against the signed
//! manifest. Only then is "Restart to update" offered; the installer runs silently, waits for
//! Mizu to exit, replaces the program files and starts Mizu again. The web engine itself is
//! updated by Windows independently.

use crate::app::App;
use crate::queue::{WorkerResult, WorkerSender};
use mizu_engine::ViewKey;
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate { checked_at: i64 },
    /// A newer version exists but this copy is not installed (portable/dev build).
    Available { version: String, notes: String },
    /// The installer of a newer version is downloading.
    Downloading { version: String, notes: String, received: u64, total: u64 },
    /// Installer downloaded and verified; ready to install on restart.
    Ready { version: String, notes: String, #[serde(skip)] installer: Installer },
    Failed { error: String },
}

pub enum Outcome {
    UpToDate,
    Available { version: String, notes: String },
    Ready { version: String, notes: String, installer: Installer },
}

/// A downloaded installer and what the signed manifest says about it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Installer {
    path: PathBuf,
    sha256: String,
    size: u64,
}

impl Installer {
    /// Opens the file so that nobody can change it any more, and checks it again: hours can
    /// pass between the download and the restart. The handle must live until it has started.
    fn lock_verified(&self) -> Result<std::fs::File, String> {
        use std::io::Read;
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&self.path)
            .map_err(|e| format!("could not open the update: {e}"))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        if bytes.len() as u64 != self.size || !mizu_update::sha256_hex(&bytes).eq_ignore_ascii_case(&self.sha256) {
            return Err("The downloaded update was changed on disk. Check for updates again.".into());
        }
        Ok(file)
    }
}

/// Only the copy MizuSetup installed (in the folder the user chose, recorded in the
/// uninstall entry) is replaced automatically; portable and development copies are not.
pub fn is_installed_copy() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let Some(dir) = installed_location() else { return false };
    exe.parent().is_some_and(|p| {
        p.to_string_lossy().trim_end_matches('\\').eq_ignore_ascii_case(dir.trim_end_matches('\\'))
    })
}

fn installed_location() -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    use windows_core::HSTRING;
    let mut buf = vec![0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: RegGetValueW writes at most `size` bytes into `buf`.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            // The key id keeps the studio's former name (see mizu-setup).
            &HSTRING::from(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\OnibiLab.Mizu"),
            &HSTRING::from("InstallLocation"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if r.is_err() {
        return None;
    }
    let len = (size as usize / 2).saturating_sub(1).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..len])).filter(|s| !s.is_empty())
}

pub const RELEASES_URL: &str = "https://github.com/senzukisu/mizu/releases/latest";

/// Downloads and verifies one channel's manifest.
fn fetch_manifest(url: &str, sig_url: &str) -> Result<mizu_update::Manifest, String> {
    let manifest = mizu_privacy::fetch_https_bytes(url, 64 * 1024).map_err(|e| e.to_string())?;
    let sig = mizu_privacy::fetch_https_bytes(sig_url, 4 * 1024).map_err(|e| e.to_string())?;
    let sig = String::from_utf8(sig).map_err(|_| "bad signature file".to_string())?;
    mizu_update::verify(&manifest, &sig).map_err(|e| e.to_string())
}

fn run(sender: WorkerSender, dir: PathBuf, reply: Option<(ViewKey, u64)>, beta: bool, skipped: String) {
    std::thread::Builder::new()
        .name("mizu-update".into())
        .spawn(move || {
            let result = (|| -> Result<Outcome, String> {
                let mut m = fetch_manifest(mizu_update::MANIFEST_URL, mizu_update::SIGNATURE_URL)?;
                if beta {
                    // The beta wins when it is newer; a missing beta release is not an error.
                    if let Ok(b) = fetch_manifest(mizu_update::BETA_MANIFEST_URL, mizu_update::BETA_SIGNATURE_URL) {
                        if mizu_update::is_newer(&b.version, &m.version) {
                            m = b;
                        }
                    }
                }
                if !mizu_update::is_newer(&m.version, mizu_core::VERSION) || m.version == skipped {
                    return Ok(Outcome::UpToDate);
                }
                if !is_installed_copy() {
                    return Ok(Outcome::Available { version: m.version, notes: m.notes });
                }
                let mut last = 0u64;
                let version = m.version.clone();
                let installer = mizu_privacy::fetch_https_bytes_progress(&m.url, 400 * 1024 * 1024, |done, total| {
                    let total = total.unwrap_or(m.size);
                    // About every 1 % (and the last chunk), not for every 64 KB.
                    if done == total || done.saturating_sub(last) >= (total / 100).max(256 * 1024) {
                        last = done;
                        sender.send(WorkerResult::UpdateProgress(version.clone(), done, total));
                    }
                })
                .map_err(|e| e.to_string())?;
                mizu_update::check_installer(&installer, &m).map_err(|e| e.to_string())?;
                // In the profile, not in the shared temporary folder; installers of older
                // updates go.
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let path = dir.join("MizuSetup.exe");
                std::fs::write(&path, &installer).map_err(|e| e.to_string())?;
                let installer = Installer { path, sha256: m.sha256, size: m.size };
                Ok(Outcome::Ready { version: m.version, notes: m.notes, installer })
            })();
            sender.send(WorkerResult::Update { result, reply });
        })
        .ok();
}

impl App {
    /// Starts an update check unless one is running or an update is already downloaded.
    pub fn check_for_update(&mut self, reply: Option<(ViewKey, u64)>) {
        if matches!(self.update, UpdateState::Checking | UpdateState::Downloading { .. } | UpdateState::Ready { .. }) {
            if let Some((key, rid)) = reply {
                crate::commands::reply(key, rid, serde_json::to_value(&self.update).unwrap_or_default());
            }
            return;
        }
        self.update = UpdateState::Checking;
        let beta = self.settings.general.update_channel == "beta";
        run(self.worker.clone(), self.paths.root.join("update"), reply, beta, self.settings.general.skipped_update.clone());
    }

    pub fn finish_update_check(&mut self, result: Result<Outcome, String>, reply: Option<(ViewKey, u64)>) {
        self.update = match result {
            Ok(Outcome::UpToDate) => UpdateState::UpToDate { checked_at: mizu_storage::now_ms() },
            Ok(Outcome::Available { version, notes }) => UpdateState::Available { version, notes },
            Ok(Outcome::Ready { version, notes, installer }) => {
                tracing::info!(version, "update downloaded and verified");
                UpdateState::Ready { version, notes, installer }
            }
            Err(error) => {
                tracing::warn!(error, "update check failed");
                UpdateState::Failed { error }
            }
        };
        for w in &mut self.windows {
            w.state_dirty = true;
        }
        if let Some((key, rid)) = reply {
            crate::commands::reply(key, rid, serde_json::to_value(&self.update).unwrap_or_default());
        } else {
            self.offer_update();
        }
    }

    /// After an automatic check: asks once per version "Update now?" in the main window
    /// (a portable copy is offered the download page instead).
    fn offer_update(&mut self) {
        let (version, kind) = match &self.update {
            UpdateState::Ready { version, .. } => (version.clone(), crate::app::ConfirmKind::InstallUpdate),
            UpdateState::Available { version, .. } => (version.clone(), crate::app::ConfirmKind::DownloadUpdate),
            _ => return,
        };
        if self.update_prompted.as_deref() == Some(version.as_str()) {
            return;
        }
        let Some(id) = self.main_window(false) else { return };
        let busy = self.window(id).is_none_or(|w| !w.shown || !w.flyout.ready || w.flyout.kind.is_some());
        if busy {
            // Another panel is open: the toolbar's update button still offers it.
            self.toast_all(&format!("Mizu {version} is ready — restart to update"));
            self.update_prompted = Some(version);
            return;
        }
        self.update_prompted = Some(version.clone());
        let data = if kind == crate::app::ConfirmKind::InstallUpdate {
            serde_json::json!({
                "title": format!("Update to Mizu {version}?"),
                "message": "The new version is downloaded and verified. Mizu restarts and your tabs come back.",
                "confirm": "Update now",
                "cancel": "Later",
                "icon": "upload",
                "primary": true,
            })
        } else {
            serde_json::json!({
                "title": format!("Mizu {version} is available"),
                "message": "This copy is not installed with MizuSetup, so it cannot update itself. Download the new version from the releases page.",
                "confirm": "Download",
                "cancel": "Later",
                "icon": "upload",
                "primary": true,
            })
        };
        self.show_confirm(id, kind, data);
    }

    /// Runs the verified installer silently and closes Mizu; the installer relaunches it.
    pub fn install_update(&mut self) -> Result<(), String> {
        let UpdateState::Ready { installer, .. } = &self.update else {
            return Err("No update is ready".into());
        };
        let path = installer.path.clone();
        let locked = match installer.lock_verified() {
            Ok(f) => f,
            Err(e) => {
                tracing::error!(error = %e, "update refused");
                self.update = UpdateState::Failed { error: e.clone() };
                return Err(e);
            }
        };
        let pid = std::process::id().to_string();
        std::process::Command::new(path)
            .args(["/S", "--wait-pid", &pid, "--relaunch"])
            .spawn()
            .map_err(|e| format!("could not start the installer: {e}"))?;
        drop(locked);
        tracing::info!("installing update; closing Mizu");
        let ids: Vec<_> = self.windows.iter().map(|w| w.id).collect();
        for id in ids {
            self.close_window(id);
        }
        Ok(())
    }
}

/// The installer leaves `update-pending` next to `mizu.exe` while a new version proves it
/// starts; Mizu removes it once its first window is ready. If the new version fails, the
/// installer puts the old one back and leaves `update-failed` with the version that failed.
fn marker(name: &str) -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(|d| d.join(name))
}

/// The first window is up: this version starts fine.
pub fn confirm_started() {
    if let Some(p) = marker("update-pending").filter(|p| p.exists()) {
        let _ = std::fs::remove_file(p);
        tracing::info!("update confirmed: the new version started");
    }
}

/// After a rollback: the version that failed (the marker is consumed).
pub fn take_failed_update() -> Option<String> {
    let p = marker("update-failed").filter(|p| p.exists())?;
    let v = std::fs::read_to_string(&p).ok().map(|s| s.trim().chars().take(32).collect::<String>());
    let _ = std::fs::remove_file(&p);
    v.filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installer_changed_on_disk_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("MizuSetup.exe");
        std::fs::write(&path, b"installer").unwrap();
        let i = Installer { path: path.clone(), sha256: mizu_update::sha256_hex(b"installer"), size: 9 };
        let held = i.lock_verified().unwrap();
        assert!(std::fs::write(&path, b"other").is_err(), "locked while it is being started");
        drop(held);
        std::fs::write(&path, b"INSTALLER").unwrap();
        assert!(i.lock_verified().is_err());
    }
}
