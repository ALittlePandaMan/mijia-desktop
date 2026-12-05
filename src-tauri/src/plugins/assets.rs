use super::{extensions::asset_path, invalid, package::read_member, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::io::Cursor;

pub fn data_url(package: &[u8], path: &str) -> Result<String> {
    if !asset_path(path) {
        return Err(invalid("图片路径无效。"));
    }
    let mut zip =
        zip::ZipArchive::new(Cursor::new(package)).map_err(|_| invalid("无法读取图片包。"))?;
    let data = read_member(&mut zip, path, mijia_plugin_contract::MAX_IMAGE)?;
    let mime = if path.ends_with(".png") {
        "image/png"
    } else {
        "image/webp"
    };
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(data)))
}
