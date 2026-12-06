use super::{
    storage_error,
    store::{read_limited, Origin},
    Result,
};
pub(super) use mijia_plugin_contract::package::*;
use std::{io::Cursor, path::Path, sync::LazyLock};

static HOST_VERSION: LazyLock<semver::Version> = LazyLock::new(|| {
    semver::Version::parse(env!("CARGO_PKG_VERSION")).expect("valid desktop version")
});

impl From<mijia_plugin_contract::Error> for super::AppError {
    fn from(error: mijia_plugin_contract::Error) -> Self {
        Self::new(error.kind, error.message, false)
    }
}

pub(super) fn parse(bytes: &[u8]) -> Result<Package> {
    Ok(Package::parse(bytes, Some(&HOST_VERSION))?)
}

pub(super) fn decode(bytes: &[u8]) -> Result<Package> {
    Ok(Package::decode(bytes, Some(&HOST_VERSION))?)
}

// The digest identifies a package admitted through the current manifest validator.
pub(super) fn verified_bytes(root: &Path, origin: &Origin) -> Result<Vec<u8>> {
    let bytes = read_limited(&root.join(format!("{}.zip", origin.digest())), MAX_ZIP)?;
    if super::github::sha256(&bytes) != origin.digest() {
        return Err(storage_error());
    }
    Ok(bytes)
}

pub(super) fn adapter_at(root: &Path, origin: &Origin) -> Result<Vec<u8>> {
    let bytes = verified_bytes(root, origin)?;
    let mut zip =
        zip::ZipArchive::new(Cursor::new(bytes.as_slice())).map_err(|_| storage_error())?;
    Ok(read_member(&mut zip, "adapter.wasm", MAX_WASM)?)
}
