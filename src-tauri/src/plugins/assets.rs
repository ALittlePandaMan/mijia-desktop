use super::{
    extensions::Extensions,
    github::sha256,
    invalid,
    package::{read_member, Manifest},
    Result,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use std::{collections::BTreeSet, io::Cursor, sync::LazyLock};
type Archive<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;
const MEMBER: usize = 1024 * 1024;
const TOTAL: usize = 8 * 1024 * 1024;

#[derive(Deserialize)]
struct Compatibility {
    digest: String,
    extensions: Extensions,
}
static V1: LazyLock<Compatibility> = LazyLock::new(|| {
    serde_json::from_slice(include_bytes!("../../../plugins/compat/v1.json"))
        .expect("bundled v1 metadata")
});
pub fn legacy(bytes: &[u8]) -> Option<Extensions> {
    (sha256(bytes) == V1.digest).then(|| V1.extensions.clone())
}
pub fn data_url(package: &[u8], digest: &str, path: &str) -> Result<String> {
    if !super::extensions::asset_path(path) {
        return Err(invalid("图片路径无效。"));
    }
    let bytes = if digest == V1.digest {
        include_bytes!("../../../plugins/compat/images.zip").as_slice()
    } else {
        package
    };
    let mut zip = Archive::new(Cursor::new(bytes)).map_err(|_| invalid("无法读取图片包。"))?;
    let data = read_member(&mut zip, path, MEMBER)?;
    let mime = if path.ends_with(".png") {
        "image/png"
    } else {
        "image/webp"
    };
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(data)))
}
pub fn validate(zip: &mut Archive<'_>, manifest: &Manifest) -> Result<()> {
    let assets = manifest
        .extensions
        .as_ref()
        .map(Extensions::assets)
        .unwrap_or_default();
    let expected: BTreeSet<_> = assets
        .iter()
        .copied()
        .chain(["manifest.json", "adapter.wasm"])
        .collect();
    if expected.len() != zip.len()
        || zip
            .file_names()
            .any(|n| !n.is_ok_and(|s| expected.contains(s.as_ref())))
    {
        return Err(invalid("插件包包含重复、未声明或缺失的文件。"));
    }
    let mut size = 0;
    for path in assets {
        let data = read_member(zip, path, MEMBER)?;
        size += data.len();
        if size > TOTAL {
            return Err(invalid("插件图片总大小超过 8 MiB。"));
        }
        let format = if path.ends_with(".png") {
            image::ImageFormat::Png
        } else {
            image::ImageFormat::WebP
        };
        let dimensions = image::ImageReader::with_format(Cursor::new(&data), format)
            .into_dimensions()
            .map_err(|_| invalid(&format!("{path} 的图片格式无效。")))?;
        if !(1..=2048).contains(&dimensions.0) || !(1..=2048).contains(&dimensions.1) {
            return Err(invalid("插件图片尺寸超过 2048 像素。"));
        }
    }
    Ok(())
}
