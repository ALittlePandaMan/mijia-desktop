//! Safe bitmap-only `plugin-asset` custom URI scheme handler.
//!
//! Enforces:
//! - Strict plugin ID & relative path validation (blocks `..`, `\`, `:`, percent-encoded escapes)
//! - Confinement to `<installed_root>/<pluginId>/assets/`
//! - Symlink / Windows reparse-point rejection on every path component + canonical prefix check
//! - Bitmap extension whitelist (`.png`, `.webp`, `.jpg`, `.jpeg`) + magic-byte verification
//! - Explicit `.svg` rejection (including SVG disguised with a `.png` extension)
//! - 2 MiB size ceiling (`MAX_ASSET_BYTES`)
use super::manifest::{is_valid_plugin_id, MAX_ASSET_BYTES};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetResponse {
    pub status: u16,
    pub content_type: &'static str,
    pub cache_control: &'static str,
    pub body: Vec<u8>,
}

impl AssetResponse {
    fn error(status: u16, message: &'static str) -> Self {
        Self {
            status,
            content_type: "text/plain; charset=utf-8",
            cache_control: "no-store",
            body: message.as_bytes().to_vec(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BitmapKind {
    Png,
    Webp,
    Jpeg,
}

impl BitmapKind {
    fn from_extension(path: &str) -> Option<Self> {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".png") {
            Some(Self::Png)
        } else if lower.ends_with(".webp") {
            Some(Self::Webp)
        } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
            Some(Self::Jpeg)
        } else {
            None
        }
    }

    const fn content_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Webp => "image/webp",
            Self::Jpeg => "image/jpeg",
        }
    }

    fn matches_magic(self, bytes: &[u8]) -> bool {
        match self {
            Self::Png => bytes.len() >= 8 && bytes[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A],
            Self::Webp => bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
            Self::Jpeg => bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF,
        }
    }
}

struct ParsedAssetRequest {
    plugin_id: String,
    rel_segments: Vec<String>,
    has_version_query: bool,
}

fn percent_decode_strict(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn parse_asset_uri(uri: &str) -> Result<ParsedAssetRequest, u16> {
    // Reject raw dot-segments, backslashes, or percent-encoded escapes BEFORE `url::Url::parse`
    // can normalize away `/../` or `/./` sequences.
    let without_query = uri.split(['?', '#']).next().unwrap_or(uri);
    let raw_after_scheme = without_query.split_once("://").map(|(_, rest)| rest).ok_or(400u16)?;
    let raw_before_parse_path = raw_after_scheme
        .find('/')
        .map(|idx| &raw_after_scheme[idx..])
        .unwrap_or("");
    let raw_before_lower = raw_before_parse_path.to_ascii_lowercase();
    if raw_before_parse_path.contains('\\')
        || raw_before_parse_path.contains(':')
        || raw_before_lower.contains("%2e")
        || raw_before_lower.contains("%2f")
        || raw_before_lower.contains("%5c")
        || raw_before_lower.contains("%00")
        || raw_before_parse_path
            .split('/')
            .any(|seg| seg == "." || seg == "..")
    {
        return Err(403);
    }

    let parsed = url::Url::parse(uri).map_err(|_| 400u16)?;
    let has_version_query = parsed
        .query_pairs()
        .any(|(k, v)| k == "v" && !v.is_empty() && v.len() <= 64);

    // Secondary defense on parsed path.
    let raw_path = parsed.path();
    let raw_lower = raw_path.to_ascii_lowercase();
    if raw_lower.contains("%2f") || raw_lower.contains("%5c") || raw_lower.contains("%00") {
        return Err(403);
    }

    let decoded_path = percent_decode_strict(raw_path).ok_or(400u16)?;
    if decoded_path.contains('\\')
        || decoded_path.contains(':')
        || decoded_path.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return Err(403);
    }

    let mut raw_segments: Vec<&str> = decoded_path
        .trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();

    // Determine <pluginId>:
    // - Windows WebView2: http(s)://plugin-asset.localhost/<pluginId>/<relPath>
    // - macOS / Linux:    plugin-asset://localhost/<pluginId>/<relPath>
    //                     or plugin-asset://<pluginId>/<relPath>
    let host = parsed.host_str().unwrap_or("");
    let plugin_id = match parsed.scheme() {
        "http" | "https" if host.eq_ignore_ascii_case("plugin-asset.localhost") => {
            if raw_segments.is_empty() {
                return Err(400);
            }
            raw_segments.remove(0).to_owned()
        }
        "plugin-asset" => {
            if host.is_empty() || host.eq_ignore_ascii_case("localhost") {
                if raw_segments.is_empty() {
                    return Err(400);
                }
                raw_segments.remove(0).to_owned()
            } else {
                host.to_owned()
            }
        }
        _ => return Err(400),
    };

    if !is_valid_plugin_id(&plugin_id) {
        return Err(403);
    }

    // Allow optional leading `assets/` prefix in URL while still confining to `assets/`.
    if raw_segments.first().copied() == Some("assets") {
        raw_segments.remove(0);
    }
    if raw_segments.is_empty() {
        return Err(400);
    }

    let mut rel_segments = Vec::with_capacity(raw_segments.len());
    for seg in raw_segments {
        if seg.is_empty()
            || seg == "."
            || seg == ".."
            || seg.contains('/')
            || seg.contains('\\')
            || seg.contains(':')
        {
            return Err(403);
        }
        rel_segments.push(seg.to_owned());
    }

    Ok(ParsedAssetRequest {
        plugin_id,
        rel_segments,
        has_version_query,
    })
}

pub(crate) fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

/// Resolves and validates a `plugin-asset` request under `<installed_root>/<pluginId>/assets/`.
pub fn serve_asset(installed_root: &Path, uri: &str) -> AssetResponse {
    serve_asset_with_resolver(uri, |plugin_id| Some(installed_root.join(plugin_id)))
}

/// Resolves and validates a `plugin-asset` request using a custom `plugin_id -> plugin_root`
/// resolver (supporting both `<data_dir>/plugins-v3/installed/<id>` and linked local directories
/// with identical bitmap whitelist, anti-SVG, anti-symlink, magic-byte, and 2 MiB limits).
pub fn serve_asset_with_resolver<F>(uri: &str, resolve_plugin_root: F) -> AssetResponse
where
    F: FnOnce(&str) -> Option<PathBuf>,
{
    let req = match parse_asset_uri(uri) {
        Ok(r) => r,
        Err(status) => return AssetResponse::error(status, "Invalid plugin asset path."),
    };

    let filename = req.rel_segments.last().map(String::as_str).unwrap_or("");
    let Some(bitmap_kind) = BitmapKind::from_extension(filename) else {
        return AssetResponse::error(415, "Only PNG, WebP, and JPEG bitmap assets are allowed.");
    };

    let Some(plugin_root) = resolve_plugin_root(&req.plugin_id) else {
        return AssetResponse::error(404, "Plugin asset not found.");
    };
    let assets_dir = plugin_root.join("assets");
    let Ok(assets_meta) = fs::symlink_metadata(&assets_dir) else {
        return AssetResponse::error(404, "Plugin asset not found.");
    };
    if is_reparse_or_symlink(&assets_meta) || !assets_meta.is_dir() {
        return AssetResponse::error(403, "Forbidden plugin asset root.");
    }

    // Walk every intermediate segment verifying zero symlink / reparse traversal.
    let mut current: PathBuf = assets_dir.clone();
    for seg in &req.rel_segments {
        let comp = Path::new(seg).components().next();
        if !matches!(comp, Some(Component::Normal(_))) {
            return AssetResponse::error(403, "Forbidden path segment.");
        }
        current.push(seg);
        let Ok(meta) = fs::symlink_metadata(&current) else {
            return AssetResponse::error(404, "Plugin asset not found.");
        };
        if is_reparse_or_symlink(&meta) {
            return AssetResponse::error(403, "Symlink traversal is forbidden.");
        }
    }

    let Ok(canonical_assets) = fs::canonicalize(&assets_dir) else {
        return AssetResponse::error(404, "Plugin asset not found.");
    };
    let Ok(canonical_target) = fs::canonicalize(&current) else {
        return AssetResponse::error(404, "Plugin asset not found.");
    };
    if !canonical_target.starts_with(&canonical_assets) {
        return AssetResponse::error(403, "Asset escaped plugin assets directory.");
    }

    let Ok(file_meta) = fs::metadata(&canonical_target) else {
        return AssetResponse::error(404, "Plugin asset not found.");
    };
    if !file_meta.is_file() {
        return AssetResponse::error(404, "Plugin asset not found.");
    }
    if file_meta.len() > MAX_ASSET_BYTES as u64 {
        return AssetResponse::error(413, "Plugin asset exceeds 2 MiB limit.");
    }

    let Ok(bytes) = fs::read(&canonical_target) else {
        return AssetResponse::error(500, "Failed to read plugin asset.");
    };
    if bytes.len() > MAX_ASSET_BYTES {
        return AssetResponse::error(413, "Plugin asset exceeds 2 MiB limit.");
    }
    if !bitmap_kind.matches_magic(&bytes) {
        return AssetResponse::error(415, "Asset content does not match allowed bitmap magic bytes.");
    }

    AssetResponse {
        status: 200,
        content_type: bitmap_kind.content_type(),
        cache_control: if req.has_version_query {
            "public, max-age=31536000, immutable"
        } else {
            "no-store"
        },
        body: bytes,
    }
}

#[cfg(feature = "desktop")]
pub fn protocol_handler<R: tauri::Runtime>(
    ctx: tauri::UriSchemeContext<'_, R>,
    request: tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<Vec<u8>> {
    use std::sync::Arc;
    use tauri::Manager;
    let host = ctx.app_handle().try_state::<Arc<super::PluginV3Host>>();
    let response = serve_asset_with_resolver(&request.uri().to_string(), |plugin_id| {
        host.as_ref()
            .and_then(|h| h.resolve_plugin_root(plugin_id))
            .or_else(|| Some(super::default_data_dir().join("installed").join(plugin_id)))
    });
    tauri::http::Response::builder()
        .status(response.status)
        .header(tauri::http::header::CONTENT_TYPE, response.content_type)
        .header(tauri::http::header::CACHE_CONTROL, response.cache_control)
        .header("X-Content-Type-Options", "nosniff")
        .body(response.body)
        .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL_PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0];
    const MINIMAL_WEBP: &[u8] = b"RIFF\x10\x00\x00\x00WEBPVP8 ";
    const MINIMAL_JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];

    fn setup_plugin_dir() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let assets = dir.path().join("demo.plugin").join("assets");
        fs::create_dir_all(assets.join("nested")).unwrap();
        fs::write(assets.join("icon.png"), MINIMAL_PNG).unwrap();
        fs::write(assets.join("nested").join("art.webp"), MINIMAL_WEBP).unwrap();
        fs::write(assets.join("photo.jpg"), MINIMAL_JPEG).unwrap();
        fs::write(assets.join("vector.svg"), b"<svg xmlns='http://www.w3.org/2000/svg'/>").unwrap();
        fs::write(
            assets.join("spoofed.png"),
            b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>",
        )
        .unwrap();
        fs::write(dir.path().join("demo.plugin").join("secret.png"), MINIMAL_PNG).unwrap();
        let root = dir.path().to_path_buf();
        (dir, root)
    }

    #[test]
    fn serves_valid_bitmaps_across_windows_and_unix_uri_formats() {
        let (_guard, root) = setup_plugin_dir();

        let png = serve_asset(&root, "http://plugin-asset.localhost/demo.plugin/icon.png?v=abc123");
        assert_eq!(png.status, 200);
        assert_eq!(png.content_type, "image/png");
        assert_eq!(png.cache_control, "public, max-age=31536000, immutable");
        assert_eq!(png.body, MINIMAL_PNG);

        let webp = serve_asset(&root, "plugin-asset://localhost/demo.plugin/nested/art.webp");
        assert_eq!(webp.status, 200);
        assert_eq!(webp.content_type, "image/webp");
        assert_eq!(webp.cache_control, "no-store");

        let jpg = serve_asset(&root, "plugin-asset://demo.plugin/assets/photo.jpg?v=1");
        assert_eq!(jpg.status, 200);
        assert_eq!(jpg.content_type, "image/jpeg");
    }

    #[test]
    fn rejects_svg_and_spoofed_magic_bytes() {
        let (_guard, root) = setup_plugin_dir();

        let svg = serve_asset(&root, "http://plugin-asset.localhost/demo.plugin/vector.svg");
        assert_eq!(svg.status, 415);

        let spoofed = serve_asset(&root, "http://plugin-asset.localhost/demo.plugin/spoofed.png");
        assert_eq!(spoofed.status, 415);
    }

    #[test]
    fn blocks_path_traversal_and_oversized_assets() {
        let (_guard, root) = setup_plugin_dir();

        for bad_uri in [
            "http://plugin-asset.localhost/demo.plugin/../secret.png",
            "http://plugin-asset.localhost/demo.plugin/%2e%2e/secret.png",
            "http://plugin-asset.localhost/demo.plugin/nested/%2e%2e%2f%2e%2e%2fsecret.png",
            "http://plugin-asset.localhost/demo.plugin/nested/..%5c..%5csecret.png",
            "http://plugin-asset.localhost/../demo.plugin/assets/icon.png",
            "http://plugin-asset.localhost/demo.plugin/C:/Windows/icon.png",
        ] {
            let resp = serve_asset(&root, bad_uri);
            assert!(
                matches!(resp.status, 400 | 403 | 404),
                "expected traversal rejection for {bad_uri}, got {}",
                resp.status
            );
            assert_ne!(resp.status, 200, "traversal MUST NOT succeed for {bad_uri}");
        }

        // Oversized asset (> 2 MiB) must be rejected with 413.
        let mut big = Vec::with_capacity(MAX_ASSET_BYTES + 16);
        big.extend_from_slice(MINIMAL_PNG);
        big.resize(MAX_ASSET_BYTES + 1, 0);
        fs::write(
            root.join("demo.plugin").join("assets").join("huge.png"),
            big,
        )
        .unwrap();
        let huge = serve_asset(&root, "http://plugin-asset.localhost/demo.plugin/huge.png");
        assert_eq!(huge.status, 413);
    }

    #[test]
    fn resolver_supports_linked_plugin_directory_with_identical_security_checks() {
        let linked = tempfile::tempdir().unwrap();
        let assets = linked.path().join("assets");
        fs::create_dir_all(&assets).unwrap();
        fs::write(assets.join("bs2.webp"), MINIMAL_WEBP).unwrap();
        fs::write(assets.join("bad.svg"), b"<svg/>").unwrap();

        let root_path = linked.path().to_path_buf();
        let ok = serve_asset_with_resolver(
            "http://plugin-asset.localhost/flydigi.bs2-pro/bs2.webp?v=epoch2",
            |id| (id == "flydigi.bs2-pro").then(|| root_path.clone()),
        );
        assert_eq!(ok.status, 200);
        assert_eq!(ok.content_type, "image/webp");
        assert_eq!(ok.body, MINIMAL_WEBP);

        let root_path2 = linked.path().to_path_buf();
        let svg = serve_asset_with_resolver(
            "http://plugin-asset.localhost/flydigi.bs2-pro/bad.svg?v=epoch2",
            |id| (id == "flydigi.bs2-pro").then(|| root_path2.clone()),
        );
        assert_eq!(svg.status, 415);
    }
}
