use crate::i18n::{t, tf};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub const LOCAL: &str = env!("BASALT_TARGET");
pub struct Asset {
    pub target: &'static str,
    pub kind: &'static str,
    pub sha: &'static str,
    bytes: &'static [u8],
}
pub static ASSETS: &[Asset] = include!(concat!(env!("OUT_DIR"), "/bundle.rs"));
pub fn find(kind: &str, target: &str) -> Result<&'static Asset> {
    ASSETS.iter().find(|a| a.kind == kind && a.target == target).with_context(|| {
        tf("This build does not support {0}. Install a Basalt build that includes its {1}.", &[&target, &part(kind)])
    })
}
/// What a bundled program is called in a message.
fn part(kind: &str) -> &str {
    match kind {
        "manager" => t("manager"),
        "agent" => t("agent"),
        other => other,
    }
}
impl Asset {
    pub fn extract(&self, profile: &Path) -> Result<PathBuf> {
        let dir = profile.join("bin").join(self.target).join(self.sha);
        fs::create_dir_all(&dir)?;
        let ext = if self.target.starts_with("windows") { ".exe" } else { "" };
        let path = dir.join(format!("basalt-{}{ext}", self.kind));
        if let Ok(meta) = fs::symlink_metadata(&path)
            && meta.is_file()
            && meta.len() == self.bytes.len() as u64
            && hex::encode(Sha256::digest(fs::read(&path)?)) == self.sha
        {
            executable(&path)?;
            return Ok(path);
        }
        ensure!(
            hex::encode(Sha256::digest(self.bytes)) == self.sha,
            tf("Damaged embedded {0} for {1}", &[&part(self.kind), &self.target])
        );
        let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
        tmp.write_all(self.bytes)?;
        tmp.as_file().sync_all()?;
        executable(tmp.path())?;
        basalt_common::util::rename_over(tmp, &path)?;
        #[cfg(target_os = "linux")]
        until_nobody_writes(&path)?;
        Ok(path)
    }
}
/// Linux refuses to start a program that some process still holds open for writing ("Text file busy"). This one has
/// closed it, but a process that another thread was just starting has a copy of the handle until its own program runs.
/// A read lease is granted once nobody holds the file that way; it ends with the handle here.
#[cfg(target_os = "linux")]
fn until_nobody_writes(path: &Path) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    let file = fs::File::open(path)?;
    for _ in 0..400 {
        // SAFETY: fcntl on a descriptor this function holds open; no memory is passed.
        let leased = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETLEASE, libc::F_RDLCK) } == 0;
        // any other refusal is a file system without leases
        if leased || std::io::Error::last_os_error().raw_os_error() != Some(libc::EAGAIN) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    Ok(())
}
fn executable(_path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = _path;
        if path.metadata()?.permissions().mode() & 0o777 != 0o700 {
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_manager_is_embedded_and_restores_damaged_cache() {
        let dir = tempfile::tempdir().unwrap();
        for target in ["linux-x64", "macos-arm64", "macos-x64"] {
            find("manager", target).unwrap();
        }
        for asset in ASSETS {
            let p = asset.extract(dir.path()).unwrap();
            assert_eq!(hex::encode(Sha256::digest(fs::read(&p).unwrap())), asset.sha);
            fs::write(&p, b"corrupt").unwrap();
            assert_eq!(fs::read(asset.extract(dir.path()).unwrap()).unwrap(), asset.bytes);
        }
        assert!(find("manager", "unknown").is_err());
    }
    #[test]
    fn a_damaged_copy_being_read_is_restored() {
        let dir = tempfile::tempdir().unwrap();
        let asset = find("manager", "linux-x64").unwrap();
        let path = asset.extract(dir.path()).unwrap();
        fs::write(&path, b"corrupt").unwrap();
        let _reader = fs::File::open(&path).unwrap();
        asset.extract(dir.path()).unwrap();
        assert_eq!(fs::read(&path).unwrap(), asset.bytes);
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn a_program_just_written_is_started_only_once_nobody_writes_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("true");
        fs::copy("/bin/true", &path).unwrap();
        executable(&path).unwrap();
        let held = fs::OpenOptions::new().append(true).open(&path).unwrap();
        let busy = std::process::Command::new(&path).status().unwrap_err();
        assert_eq!(busy.raw_os_error(), Some(libc::ETXTBSY));
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            drop(held);
        });
        until_nobody_writes(&path).unwrap();
        assert!(std::process::Command::new(&path).status().unwrap().success());
        release.join().unwrap();
    }
}
