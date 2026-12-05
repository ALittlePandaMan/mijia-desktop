use super::{
    invalid,
    package::{read_member, Manifest},
    Result,
};
use std::{collections::BTreeSet, io::Cursor};

type Archive<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;
pub const MAX_IMAGE: usize = 1024 * 1024;
const TOTAL: usize = 8 * 1024 * 1024;

pub fn validate(zip: &mut Archive<'_>, manifest: &Manifest) -> Result<()> {
    let assets = manifest.extensions.assets();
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
        let data = read_member(zip, path, MAX_IMAGE)?;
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
