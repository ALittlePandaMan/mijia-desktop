//! One authenticated snapshot per application build. Never inspect another
//! build's file, even when two previews share a public version number.
use super::vault::Record;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

const MAX_HANDLE: usize = 8192;
const MAX_BYTES: usize = 4 * 1024 * 1024;
type Derive = fn(&mut Vec<u8>) -> io::Result<Zeroizing<[u8; 32]>>;

unsafe extern "C" {
    fn mijia_login_key(handle: *mut u8, length: usize, capacity: usize, output: *mut u8) -> usize;
}

fn unavailable() -> io::Error {
    io::Error::other("Mac login storage unavailable")
}

fn enclave(handle: &mut Vec<u8>) -> io::Result<Zeroizing<[u8; 32]>> {
    let mut key = Zeroizing::new([0; 32]);
    let old = handle.len();
    handle.resize(MAX_HANDLE, 0);
    // SAFETY: Swift only borrows these disjoint, initialized buffers for the
    // duration of this call. It bounds the handle and writes a 32-byte key.
    let size = unsafe { mijia_login_key(handle.as_mut_ptr(), old, MAX_HANDLE, key.as_mut_ptr()) };
    if size == 0 || size > MAX_HANDLE || (old != 0 && size != old) {
        return Err(unavailable());
    }
    handle.truncate(size);
    Ok(key)
}

pub(super) struct Disk {
    path: PathBuf,
    build: [u8; 32],
    handle: Vec<u8>,
    key: Zeroizing<[u8; 32]>,
}

impl Disk {
    pub(super) fn current() -> io::Result<(Self, Vec<Record>)> {
        let root = crate::app_settings::directory().map_err(|_| unavailable())?;
        let mut hash = Sha256::new();
        hash.update(b"io.mijiadesktop.client.mac-login.v1");
        hash.update(unsafe { libc::geteuid() }.to_be_bytes());
        io::copy(&mut File::open(std::env::current_exe()?)?, &mut hash)?;
        Self::open(&root, hash.finalize().into(), enclave)
    }

    pub(super) fn open(
        root: &Path,
        build: [u8; 32],
        derive: Derive,
    ) -> io::Result<(Self, Vec<Record>)> {
        fs::create_dir_all(root)?;
        let dir = root.join("mac-login-v1");
        match DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e),
        }
        let meta = dir.symlink_metadata()?;
        if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
            return Err(unavailable());
        }
        let name: String = build.iter().map(|byte| format!("{byte:02x}")).collect();
        let path = dir.join(format!("{name}.sealed"));
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path);
        match file {
            Ok(file) => {
                let meta = file.metadata()?;
                if !meta.is_file()
                    || meta.uid() != unsafe { libc::geteuid() }
                    || meta.mode() & 0o077 != 0
                    || meta.nlink() != 1
                    || meta.len() > MAX_BYTES as u64
                {
                    return Err(unavailable());
                }
                let mut bytes = Vec::new();
                file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
                if let Ok(restored) = Self::restore(path.clone(), build, derive, &mut bytes) {
                    return Ok(restored);
                }
                // A damaged or device-incompatible snapshot cannot authenticate.
                // Replace it only after a new, phone-approved sign-in.
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
        let mut handle = Vec::new();
        let key = derive(&mut handle)?;
        Ok((
            Self {
                path,
                build,
                handle,
                key,
            },
            Vec::new(),
        ))
    }

    fn cipher(&self) -> io::Result<LessSafeKey> {
        Ok(LessSafeKey::new(
            UnboundKey::new(&AES_256_GCM, self.key.as_ref()).map_err(|_| unavailable())?,
        ))
    }

    fn restore(
        path: PathBuf,
        build: [u8; 32],
        derive: Derive,
        bytes: &mut [u8],
    ) -> io::Result<(Self, Vec<Record>)> {
        if bytes.len() < 2 || bytes.len() > MAX_BYTES {
            return Err(unavailable());
        }
        let len = u16::from_be_bytes([bytes[0], bytes[1]]) as usize;
        if len == 0 || len > MAX_HANDLE || bytes.len() < 2 + len + 12 + AES_256_GCM.tag_len() {
            return Err(unavailable());
        }
        let mut handle = bytes[2..2 + len].to_vec();
        let key = derive(&mut handle)?;
        let disk = Self {
            path,
            build,
            handle,
            key,
        };
        let nonce = Nonce::try_assume_unique_for_key(&bytes[2 + len..14 + len])
            .map_err(|_| unavailable())?;
        let mut payload = Zeroizing::new(bytes[14 + len..].to_vec());
        let data = disk
            .cipher()?
            .open_in_place(nonce, Aad::from(build), &mut payload)
            .map_err(|_| unavailable())?;
        let records = serde_json::from_slice(data).map_err(|_| unavailable())?;
        Ok((disk, records))
    }

    pub(super) fn save(&self, records: &[Record]) -> io::Result<()> {
        let mut payload = Zeroizing::new(serde_json::to_vec(records).map_err(|_| unavailable())?);
        if payload.len() + 14 + self.handle.len() + AES_256_GCM.tag_len() > MAX_BYTES {
            return Err(unavailable());
        }
        let mut nonce = [0; 12];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut nonce)
            .map_err(|_| unavailable())?;
        self.cipher()?
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(self.build),
                &mut *payload,
            )
            .map_err(|_| unavailable())?;
        let tmp = self
            .path
            .with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        let result = (|| {
            file.write_all(&(self.handle.len() as u16).to_be_bytes())?;
            file.write_all(&self.handle)?;
            file.write_all(&nonce)?;
            file.write_all(&payload)?;
            file.sync_all()?;
            fs::rename(&tmp, &self.path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        } else {
            self.prune_previous_builds();
        }
        result
    }

    // Only retire our own snapshots after the new login was safely written.
    // No opening, decryption or migration of older files.
    fn prune_previous_builds(&self) {
        let Some(dir) = self.path.parent() else {
            return;
        };
        let Ok(files) = fs::read_dir(dir) else { return };
        for file in files.flatten() {
            let name = file.file_name();
            if file.path() == self.path || !file.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            if name
                .to_str()
                .and_then(|s| s.strip_suffix(".sealed"))
                .is_some_and(|s| {
                    s.len() == 64
                        && s.bytes()
                            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                })
            {
                let _ = fs::remove_file(file.path());
            }
        }
    }

    pub(super) fn forget(&self) -> io::Result<()> {
        match fs::remove_file(&self.path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{auth::CREDENTIAL_SERVICE, login_store::vault::Vault};
    use std::os::unix::fs::{symlink, PermissionsExt};

    // Test-only hardware stand-in for hosted Macs with no Secure Enclave.
    // File I/O, authenticated encryption, serialization and login routing are real.
    fn fixture(handle: &mut Vec<u8>) -> io::Result<Zeroizing<[u8; 32]>> {
        if handle.is_empty() {
            handle.extend_from_slice(b"fixture-only");
        }
        assert_eq!(handle, b"fixture-only");
        Ok(Zeroizing::new([42; 32]))
    }

    fn open(root: &Path, build: u8) -> (Vault, PathBuf) {
        let (disk, records) = Disk::open(root, [build; 32], fixture).unwrap();
        let path = disk.path.clone();
        (Vault::local(disk, records), path)
    }

    #[test]
    fn native_enclave_roundtrip_or_explicit_unavailability() {
        unsafe extern "C" {
            fn mijia_enclave_available() -> usize;
        }
        let mut handle = Vec::new();
        if unsafe { mijia_enclave_available() } == 0 {
            assert!(enclave(&mut handle).is_err());
            eprintln!("Secure Enclave unavailable on runner. Verified refusal.");
            return;
        }
        let original = enclave(&mut handle).unwrap();
        let restored = enclave(&mut handle).unwrap();
        assert!(original.as_ref() == restored.as_ref());
        eprintln!("Secure Enclave hardware roundtrip passed.");
    }

    #[test]
    fn saved_login_survives_process_restart_and_logout_removes_all_scopes() {
        const CHILD: &str = "MIJIA_TEST_REOPEN_LOGIN";
        if let Some(path) = std::env::var_os(CHILD) {
            let (v, _) = open(Path::new(&path), 1);
            let session = v.entry(CREDENTIAL_SERVICE, "active");
            assert_eq!(session.get_password().unwrap(), "fixture-session");
            assert_eq!(
                v.entry("identity", "desktop").get_password().unwrap(),
                "fixture-id"
            );
            assert_eq!(
                v.entry("assistant", "home1").get_password().unwrap(),
                "fixture-assistant"
            );
            assert!(v.entry("assistant", "home2").get_password().is_err());
            session.set_password("refreshed").unwrap();
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let (v, path) = open(root.path(), 1);
        v.entry("identity", "desktop")
            .set_password("fixture-id")
            .unwrap();
        assert!(!path.exists(), "no file before scan approval");
        v.entry(CREDENTIAL_SERVICE, "active")
            .set_password("fixture-session")
            .unwrap();
        v.entry("assistant", "home1")
            .set_password("fixture-assistant")
            .unwrap();
        v.clear();
        assert_eq!(path.metadata().unwrap().mode() & 0o777, 0o600);
        assert_eq!(
            path.parent().unwrap().metadata().unwrap().mode() & 0o777,
            0o700
        );
        let bytes = fs::read(&path).unwrap();
        for secret in [
            "fixture-session",
            "fixture-assistant",
            "fixture-id",
            CREDENTIAL_SERVICE,
        ] {
            assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
        }
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "login_store::disk::tests::saved_login_survives_process_restart_and_logout_removes_all_scopes"])
            .env(CHILD,root.path()).status().unwrap();
        assert!(status.success());
        let (v, _) = open(root.path(), 1);
        let session = v.entry(CREDENTIAL_SERVICE, "active");
        assert_eq!(session.get_password().unwrap(), "refreshed");
        session.delete_credential().unwrap();
        assert!(!path.exists());
        assert!(v.entry("assistant", "home1").get_password().is_err());
        assert!(open(root.path(), 1)
            .0
            .entry(CREDENTIAL_SERVICE, "active")
            .get_password()
            .is_err());
    }

    #[test]
    fn update_skips_old_file_and_rejects_copies_and_corruption() {
        let root = tempfile::tempdir().unwrap();
        let (old, path) = open(root.path(), 1);
        old.entry(CREDENTIAL_SERVICE, "active")
            .set_password("old")
            .unwrap();
        let (new, next_path) = open(root.path(), 2);
        assert!(new
            .entry(CREDENTIAL_SERVICE, "active")
            .get_password()
            .is_err());
        assert!(!next_path.exists());
        fs::copy(&path, &next_path).unwrap();
        assert!(open(root.path(), 2)
            .0
            .entry(CREDENTIAL_SERVICE, "active")
            .get_password()
            .is_err());
        let mut bytes = fs::read(&path).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(&path, &bytes).unwrap();
        assert!(open(root.path(), 1)
            .0
            .entry(CREDENTIAL_SERVICE, "active")
            .get_password()
            .is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let (new, _) = open(root.path(), 2);
        new.entry(CREDENTIAL_SERVICE, "active")
            .set_password("new")
            .unwrap();
        assert!(!path.exists());
        assert_eq!(
            open(root.path(), 2)
                .0
                .entry(CREDENTIAL_SERVICE, "active")
                .get_password()
                .unwrap(),
            "new"
        );
    }

    #[test]
    fn temporary_or_unavailable_storage_never_writes_a_session() {
        let root = tempfile::tempdir().unwrap();
        let (v, path) = open(root.path(), 1);
        v.begin_temporary();
        v.entry(CREDENTIAL_SERVICE, "active")
            .set_password("one-time")
            .unwrap();
        assert!(v.temporary() && !path.exists());
        assert!(Disk::open(root.path(), [1; 32], |_| Err(unavailable())).is_err());
        let (v, _) = open(root.path(), 2);
        fs::rename(path.parent().unwrap(), root.path().join("moved")).unwrap();
        v.entry(CREDENTIAL_SERVICE, "active")
            .set_password("one-time")
            .unwrap();
        assert!(v.temporary());
        assert_eq!(
            v.entry(CREDENTIAL_SERVICE, "active")
                .get_password()
                .unwrap(),
            "one-time"
        );
    }

    #[test]
    fn refuse_shared_permissions_and_symlinks() {
        let root = tempfile::tempdir().unwrap();
        let (_, path) = open(root.path(), 1);
        let other = root.path().join("other");
        fs::write(&other, "unrelated").unwrap();
        symlink(&other, &path).unwrap();
        assert!(Disk::open(root.path(), [1; 32], fixture).is_err());
        assert_eq!(fs::read_to_string(&other).unwrap(), "unrelated");
        fs::set_permissions(path.parent().unwrap(), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(Disk::open(root.path(), [2; 32], fixture).is_err());
    }
}
