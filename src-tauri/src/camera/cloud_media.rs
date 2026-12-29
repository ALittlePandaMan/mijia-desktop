//! Authenticated cloud event assets. Store identifiers and signed URLs stay native.
use crate::{
    cloud::Cloud,
    error::{AppError, Result},
    models::Device,
};
use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use serde_json::json;
use std::{collections::HashMap, sync::{Arc, Mutex}};
use tokio::sync::{OnceCell, Semaphore};
use tokio_util::sync::CancellationToken;
const MAX_VIDEO: usize = 48 * 1024 * 1024;
#[derive(Serialize)]
pub struct Video {
    session: String,
    parts: Vec<f64>,
}

#[derive(Default)]
pub(crate) struct PlaybackSessions(Mutex<HashMap<String, Arc<Playback>>>);

pub(crate) struct Playback {
    owner: String,
    home: String,
    generation: u64,
    did: String,
    cloud: Arc<Cloud>,
    manifest: Manifest,
    key: OnceCell<Vec<u8>>,
    closed: CancellationToken,
    requests: Mutex<[Option<(u32, CancellationToken)>; 2]>,
    slots: Arc<Semaphore>,
}

impl PlaybackSessions {
    pub(crate) fn open(
        &self, owner: String, home: String, generation: u64, did: String,
        cloud: Arc<Cloud>, manifest: Manifest,
    ) -> Result<Video> {
        let session = uuid::Uuid::new_v4().to_string();
        let mut sessions = self.0.lock().map_err(|_| AppError::stale())?;
        if sessions.len() >= 4 {
            return Err(AppError::new("cloudVideoBusy", "云录像连接繁忙，请重试。", true));
        }
        let parts = manifest.durations.clone();
        sessions.insert(session.clone(), Arc::new(Playback {
            owner, home, generation, did, cloud, manifest, key: OnceCell::new(),
            closed: CancellationToken::new(), requests: Mutex::new([None, None]),
            slots: Arc::new(Semaphore::new(2)),
        }));
        Ok(Video { session, parts })
    }

    pub(crate) fn get(
        &self, session: &str, owner: &str, home: &str, generation: u64, device: &Device,
        cloud: &Arc<Cloud>,
    ) -> Result<Arc<Playback>> {
        self.0.lock().map_err(|_| AppError::stale())?.get(session).filter(|playback|
            playback.owner == owner && playback.home == home && playback.generation == generation &&
            playback.did == device.control_did() && Arc::ptr_eq(&playback.cloud, cloud)
        ).cloned().ok_or_else(AppError::stale)
    }

    pub(crate) fn close(&self, owner: &str, session: &str) {
        let Ok(mut sessions) = self.0.lock() else { return };
        if sessions.get(session).is_some_and(|playback| playback.owner == owner) {
            if let Some(playback) = sessions.remove(session) { playback.closed.cancel(); }
        }
    }

    pub(crate) fn clear(&self) {
        if let Ok(mut sessions) = self.0.lock() {
            for (_, playback) in sessions.drain() { playback.closed.cancel(); }
        }
    }
}

impl Playback {
    pub(crate) async fn part(&self, device: &Device, index: usize, prefetch: bool, sequence: u32) -> Result<Vec<u8>> {
        let cancel = {
            let mut requests = self.requests.lock().map_err(|_| AppError::stale())?;
            let slot = &mut requests[usize::from(prefetch)];
            if slot.as_ref().is_some_and(|(latest, _)| *latest >= sequence) {
                return Err(AppError::stale());
            }
            let cancel = self.closed.child_token();
            if let Some((_, old)) = slot.replace((sequence, cancel.clone())) { old.cancel(); }
            cancel
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(AppError::stale()),
            result = async {
                let permit = self.slots.clone().acquire_owned().await.map_err(|_| AppError::stale())?;
                let key = self.key.get_or_try_init(|| self.manifest.key(&self.cloud, device)).await?;
                let bytes = self.manifest.part(&self.cloud, device, index, key).await?;
                let remux = tokio::task::spawn_blocking(move || {
                    let _permit = permit;
                    super::cloud_mp4::join(vec![bytes]).map_err(|_| {
                        AppError::new(
                            "cloudVideoContainer",
                            "此云录像的封装格式暂时无法解析，请重试。",
                            true,
                        )
                    })
                });
                remux.await.map_err(|_| AppError::protocol())?
            } => result,
        }
    }
}
pub(crate) fn asset_url(
    region: &str,
    service: &str,
    device: &Device,
    text: &str,
    key: bool,
) -> Result<url::Url> {
    let url_err = || AppError::new("cloudVideoUrl", "云端录像地址校验未通过，请稍后重试。", true);
    let url = url::Url::parse(text).map_err(|_| url_err())?;
    let host = if service == "mijia" {
        "app.processor.smartcamera.api.mijia.tech".to_owned()
    } else if region == "cn" {
        "app.processor.smartcamera.api.io.mi.com".to_owned()
    } else {
        format!("{region}.app.processor.smartcamera.api.io.mi.com")
    };
    if url.scheme() != "https"
        || url.host_str() != Some(&host)
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.path()
            != if key {
                "/common/app/play/v1/key"
            } else {
                "/common/app/play/v1/video"
            }
        || url
            .query_pairs()
            .find(|(k, _)| k == "did")
            .map(|(_, v)| v.to_string())
            .as_deref()
            != Some(device.control_did())
    {
        return Err(url_err());
    }
    Ok(url)
}
pub(crate) struct Manifest {
    key: String,
    iv: [u8; 16],
    segments: Vec<String>,
    durations: Vec<f64>,
}
fn parse_hls_key(rest: &str) -> Option<(String, [u8; 16])> {
    let mut method_ok = false;
    let mut uri = None;
    let mut iv = None;
    let mut cursor = rest.trim();
    while !cursor.is_empty() {
        let eq = cursor.find('=')?;
        let name = cursor[..eq].trim();
        cursor = &cursor[eq + 1..];
        let (value, next) = if let Some(after_quote) = cursor.strip_prefix('"') {
            let end = after_quote.find('"')?;
            let val = &after_quote[..end];
            let rem = after_quote[end + 1..].trim_start();
            (val, rem.strip_prefix(',').unwrap_or(rem).trim_start())
        } else if let Some(comma) = cursor.find(',') {
            (cursor[..comma].trim(), cursor[comma + 1..].trim_start())
        } else {
            (cursor.trim(), "")
        };
        match name {
            "METHOD" => method_ok = value == "AES-128",
            "URI" => {
                if !value.is_empty() {
                    uri = Some(value.to_owned());
                }
            }
            "IV" => {
                let hex = value
                    .strip_prefix("0x")
                    .or_else(|| value.strip_prefix("0X"))
                    .filter(|v| v.len() == 32)?;
                let mut bytes = [0u8; 16];
                for (i, b) in bytes.iter_mut().enumerate() {
                    *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
                }
                iv = Some(bytes);
            }
            _ => {}
        }
        cursor = next;
    }
    if !method_ok {
        return None;
    }
    Some((uri?, iv?))
}

fn manifest(bytes: &[u8]) -> Result<Manifest> {
    let manifest_err = || AppError::new("cloudVideoManifest", "云端录像清单格式无法识别，请稍后重试。", true);
    let text = std::str::from_utf8(bytes)
        .map_err(|_| manifest_err())?
        .trim_start_matches('\u{feff}')
        .trim_start();
    if text.starts_with('{') {
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(text) {
            crate::cloud_backoff::check_code(&json)?;
        }
        return Err(AppError::new(
            "cloudVideoUnavailable",
            "云录像暂时无法获取播放地址，请稍后重试。",
            true,
        ));
    }
    if !text.starts_with("#EXTM3U") || !text.lines().any(|l| l.trim() == "#EXT-X-ENDLIST") {
        return Err(manifest_err());
    }
    let mut key: Option<String> = None;
    let mut iv: Option<[u8; 16]> = None;
    let mut segments = Vec::new();
    let mut duration = 0.;
    let mut durations = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("#EXT-X-KEY:") {
            let (parsed_key, parsed_iv) = parse_hls_key(rest).ok_or_else(manifest_err)?;
            if let (Some(existing_key), Some(existing_iv)) = (&key, &iv) {
                if existing_key != &parsed_key || existing_iv != &parsed_iv {
                    return Err(manifest_err());
                }
            } else {
                key = Some(parsed_key);
                iv = Some(parsed_iv);
            }
        } else if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let value = rest
                .split(',')
                .next()
                .unwrap_or("")
                .trim()
                .parse::<f64>()
                .map_err(|_| manifest_err())?;
            if !value.is_finite() || value <= 0. {
                return Err(manifest_err());
            }
            duration += value;
            durations.push(value);
        } else if !line.is_empty() && !line.starts_with('#') {
            segments.push(line.to_owned());
        }
    }
    if durations.len() != segments.len()
        || segments.is_empty()
        || segments.len() > 100
        || !duration.is_finite()
        || duration <= 0.
        || duration > 600.
    {
        return Err(manifest_err());
    }
    Ok(Manifest {
        key: key.ok_or_else(manifest_err)?,
        iv: iv.ok_or_else(manifest_err)?,
        segments,
        durations,
    })
}
pub(crate) async fn prepare(cloud: &Cloud, device: &Device, date: &str, id: &str) -> Result<Manifest> {
    let manifest = manifest(&playlist(cloud, device, date, id).await?)?;
    // Validate the complete response before requesting any signed resource.
    asset_url(
        &cloud.credentials.region,
        &cloud.credentials.service_id,
        device,
        &manifest.key,
        true,
    )?;
    for segment in &manifest.segments {
        asset_url(
            &cloud.credentials.region,
            &cloud.credentials.service_id,
            device,
            segment,
            false,
        )?;
    }
    Ok(manifest)
}

impl Manifest {
    async fn key(&self, cloud: &Cloud, device: &Device) -> Result<Vec<u8>> {
        let key = cloud.camera_cloud_segment(device, &self.key, true).await?;
        if key.len() != 16 {
            return Err(AppError::new("cloudVideoKey", "云端录像暂时无法取得播放密钥。", true));
        }
        Ok(key)
    }

    async fn part(&self, cloud: &Cloud, device: &Device, index: usize, key: &[u8]) -> Result<Vec<u8>> {
        let segment = self.segments.get(index).ok_or_else(AppError::protocol)?;
        let mut encrypted = cloud.camera_cloud_segment(device, segment, false).await?;
        let size = cbc::Decryptor::<aes::Aes128>::new_from_slices(key, &self.iv)
            .map_err(|_| AppError::protocol())?
            .decrypt_padded_mut::<Pkcs7>(&mut encrypted)
            .map_err(|_| {
                AppError::new("cloudVideoDecrypt", "云端录像暂时无法解密，请重试。", true)
            })?.len();
        encrypted.truncate(size);
        if size < 16 || encrypted[4..8] != *b"ftyp" || size > MAX_VIDEO {
            return Err(AppError::new("cloudVideoFormat", "此云录像的媒体格式暂时无法播放。", true));
        }
        Ok(encrypted)
    }
}

pub(crate) async fn download(cloud: &Cloud, device: &Device, date: &str, id: &str) -> Result<Vec<Vec<u8>>> {
    let manifest = prepare(cloud, device, date, id).await?;
    let key = manifest.key(cloud, device).await?;
    let mut segments = Vec::with_capacity(manifest.segments.len());
    let mut total = 0usize;
    for index in 0..manifest.segments.len() {
        let bytes = manifest.part(cloud, device, index, &key).await?;
        total += bytes.len();
        if total > MAX_VIDEO { return Err(AppError::protocol()); }
        segments.push(bytes);
    }
    Ok(segments)
}

pub async fn playlist(cloud: &Cloud, device: &Device, date: &str, id: &str) -> Result<Vec<u8>> {
    let record = super::events::record(cloud, device, date, id).await?;
    let file = record
        .file
        .ok_or_else(|| AppError::invalid("此事件没有可播放的云录像。"))?;
    cloud.camera_cloud_file(device,"/common/app/m3u8",json!({"did":device.control_did(),"model":device.model,"fileId":file,"isAlarm":true,"videoCodec":"H265"}),1024*1024).await
}
pub async fn thumbnail(cloud: &Cloud, device: &Device, date: &str, id: &str) -> Result<Vec<u8>> {
    use rand::RngCore;
    let record = super::events::record(cloud, device, date, id).await?;
    let image = record
        .image
        .ok_or_else(|| AppError::invalid("此事件没有缩略图。"))?;
    let mut iv = [0; 16];
    rand::rngs::OsRng.fill_bytes(&mut iv);
    let encrypted=cloud.camera_cloud_file(device,"/common/app/v1/img",json!({"did":device.control_did(),"stoId":image,"region":cloud.credentials.region.to_uppercase(),"segmentIv":STANDARD.encode(iv)}),2*1024*1024).await?;
    let key = STANDARD
        .decode(&cloud.credentials.security)
        .map_err(|_| AppError::protocol())?;
    cbc::Decryptor::<aes::Aes128>::new_from_slices(&key, &iv)
        .map_err(|_| AppError::protocol())?
        .decrypt_padded_vec_mut::<Pkcs7>(&encrypted)
        .map_err(|_| AppError::protocol())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thumbnail_decryption_matches_independent_android_compatible_vector() {
        let v: serde_json::Value = serde_json::from_str(include_str!(
            "../fixtures/regression/protocol-cloud-thumbnail-vector.json"
        ))
        .unwrap();
        let decode = |field: &str| STANDARD.decode(v[field].as_str().unwrap()).unwrap();
        let key = decode("securityBase64");
        let iv = decode("segmentIvBase64");
        let encrypted = decode("ciphertextBase64");
        let plain = cbc::Decryptor::<aes::Aes128>::new_from_slices(&key, &iv)
            .unwrap()
            .decrypt_padded_vec_mut::<Pkcs7>(&encrypted)
            .unwrap();
        assert_eq!(plain, decode("plaintextBase64"));
    }
    #[test]
    fn closed_manifest() {
        let good=b"#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"https://example.invalid/key\",IV=0x00112233445566778899AABBCCDDEEFF\n#EXTINF:3.0\nhttps://example.invalid/segment\n#EXT-X-ENDLIST";
        let parsed = manifest(good).unwrap();
        assert_eq!(parsed.durations.iter().sum::<f64>(), 3.);
        assert_eq!(parsed.iv[15], 255);
        assert_eq!(parsed.segments.len(), 1);
        for bad in [
            "#EXTM3U\n",
            "#EXTM3U\n#EXT-X-ENDLIST",
            "#EXTM3U\n#EXT-X-KEY:METHOD=NONE\n#EXTINF:3\nsegment\n#EXT-X-ENDLIST",
        ] {
            assert!(manifest(bad.as_bytes()).is_err());
        }
        let huge = String::from_utf8(good.to_vec())
            .unwrap()
            .replace("#EXTINF:3.0", "#EXTINF:601");
        assert!(manifest(huge.as_bytes()).is_err());
    }
    #[test]
    fn manifest_supports_reordered_key_attributes_repeated_identical_keys_and_extinf_titles() {
        let playlist = concat!(
            "\u{feff}#EXTM3U\n",
            "#EXT-X-KEY:URI=\"https://example.invalid/key?a=1,2\",IV=0X00112233445566778899aabbccddeeff,METHOD=AES-128\n",
            "#EXTINF:3.5,segment-1\n",
            "https://example.invalid/seg1\n",
            "#EXT-X-KEY:METHOD=AES-128,URI=\"https://example.invalid/key?a=1,2\",IV=0x00112233445566778899AABBCCDDEEFF\n",
            "#EXTINF:2.5,\n",
            "https://example.invalid/seg2\n",
            "#EXT-X-ENDLIST\n"
        );
        let parsed = manifest(playlist.as_bytes()).unwrap();
        assert_eq!(parsed.key, "https://example.invalid/key?a=1,2");
        assert_eq!(parsed.segments.len(), 2);
        assert_eq!(parsed.durations, vec![3.5, 2.5]);
        assert_eq!(manifest(br#"{"code":-1,"message":"not found"}"#).err().unwrap().kind, "cloudVideoUnavailable");
        // Rotating to a different key mid-playlist remains rejected.
        let rotated = playlist.replace("seg2", "seg2").replacen(
            "https://example.invalid/key?a=1,2",
            "https://example.invalid/other",
            1,
        );
        assert!(manifest(rotated.as_bytes()).is_err());
    }
    #[test]
    fn media_urls_cannot_escape_device_or_processor() {
        let device:Device=serde_json::from_value(json!({"did":"fixture-device","name":"camera","model":"chuangmi.camera.81ac1","online":true,"roomId":"","roomName":""})).unwrap();
        let good="https://app.processor.smartcamera.api.mijia.tech/common/app/play/v1/key?did=fixture-device&keyInfo=fixture&yetAnotherServiceToken=fixture";
        assert!(asset_url("cn", "mijia", &device, good, true).is_ok());
        for bad in [
            good.replace("https:", "http:"),
            good.replace(
                "app.processor.smartcamera.api.mijia.tech",
                "example.invalid",
            ),
            good.replace("did=fixture-device", "did=another"),
            good.replace("/key?", "/video?"),
            good.replace("https://", "https://user:pass@"),
            good.replace(".tech/", ".tech:444/"),
        ] {
            assert!(asset_url("cn", "mijia", &device, &bad, true).is_err());
        }
    }
}
