//! Narrow Xiaomi HLS reader. No generic fetch API, cookies, key loading or redirects.
use super::{invalid, unavailable, Result};
use crate::camera::{mp4, ts};
use reqwest::{Client, Url};
use std::time::Duration;

pub(super) const PLAYLIST_LIMIT: usize = 64 * 1024;
pub(super) const SEGMENT_LIMIT: usize = 2 * 1024 * 1024;

pub(super) fn client() -> Result<Client> {
    crate::network::builder()?
        .https_only(true)
        .user_agent(concat!("MijiaDesktop/", env!("CARGO_PKG_VERSION")))
        .referer(false)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(6))
        .build()
        .map_err(|_| unavailable())
}

fn filename(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 512
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_~.".contains(&b))
}

fn clean(raw: &str) -> bool {
    raw.len() <= 4096
        && raw
            .bytes()
            .all(|b| b.is_ascii_graphic() && b != b'\\' && b != b'#')
        && !raw
            .split('?')
            .next()
            .unwrap_or_default()
            .split('/')
            .any(|p| matches!(p, "." | "..") || p.contains('%'))
}

pub(super) fn playlist_url(raw: &str) -> Result<Url> {
    if !clean(raw) {
        return Err(invalid());
    }
    let url = Url::parse(raw).map_err(|_| invalid())?;
    let region = url
        .host_str()
        .and_then(|host| host.strip_suffix(".livestreaming.io.mi.com"))
        .and_then(|prefix| prefix.strip_prefix("cn"))
        .ok_or_else(invalid)?;
    let parts: Vec<_> = url.path().split('/').collect();
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || region.len() > 2
        || !region.bytes().all(|b| b.is_ascii_digit())
        || !matches!(parts.as_slice(), ["", "hlstranscoder" | "hls", id, name]
            if filename(id) && filename(name) && name.ends_with(".m3u8"))
    {
        return Err(invalid());
    }
    Ok(url)
}

fn segment_url(base: &Url, raw: &str) -> Result<Url> {
    if !clean(raw) {
        return Err(invalid());
    }
    let url = base.join(raw).map_err(|_| invalid())?;
    let (dir, name) = url.path().rsplit_once('/').ok_or_else(invalid)?;
    if url.origin() != base.origin()
        || !url.username().is_empty()
        || url.password().is_some()
        || Some(dir) != base.path().rsplit_once('/').map(|p| p.0)
        || !filename(name)
        || !name.ends_with(".ts")
    {
        return Err(invalid());
    }
    Ok(url)
}

#[derive(Clone, Copy, Debug)]
pub(super) enum FetchError {
    Http(u16),
    Connect,
    Response,
    Timeout,
    Body,
    Size,
}

impl FetchError {
    pub(super) fn temporary(self) -> bool {
        matches!(self, Self::Connect | Self::Response | Self::Body |
            Self::Http(202 | 204 | 404 | 408 | 500 | 502 | 503 | 504))
    }
}

pub(super) type FetchResult = std::result::Result<Vec<u8>, FetchError>;

pub(super) trait Source {
    async fn fetch(&self, url: &Url, limit: usize) -> FetchResult;
}

impl Source for Client {
    async fn fetch(&self, url: &Url, limit: usize) -> FetchResult {
        let mut response = self.get(url.clone())
            .header(reqwest::header::CACHE_CONTROL, "no-cache")
            .send().await.map_err(|e| {
                if e.is_timeout() { FetchError::Timeout }
                else if e.is_connect() { FetchError::Connect }
                else { FetchError::Response }
            })?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(FetchError::Http(response.status().as_u16()));
        }
        if response.content_length().is_some_and(|n| n > limit as u64) {
            return Err(FetchError::Size);
        }
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| {
            if e.is_timeout() { FetchError::Timeout } else { FetchError::Body }
        })? {
            if chunk.len() > limit - data.len() {
                return Err(FetchError::Size);
            }
            data.extend_from_slice(&chunk);
        }
        Ok(data)
    }
}

// Start on the live edge and advance once per sequence, even if signed URLs
// rotate. We do not follow master playlists, external keys or variant URIs.
pub(super) fn next_segment(
    base: &Url,
    bytes: &[u8],
    last: Option<u64>,
) -> Result<Option<(u64, Url)>> {
    if bytes.len() > PLAYLIST_LIMIT {
        return Err(invalid());
    }
    let mut lines = std::str::from_utf8(bytes)
        .map_err(|_| invalid())?
        .lines()
        .map(str::trim);
    if lines.next() != Some("#EXTM3U") {
        return Err(invalid());
    }
    let mut first: Option<u64> = None;
    let mut count = 0;
    let mut pending = false;
    let mut next = None;
    for line in lines.filter(|s| !s.is_empty()) {
        if let Some(value) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            if first.is_some() || count > 0 || pending {
                return Err(invalid());
            }
            first = Some(value.parse().map_err(|_| invalid())?);
        } else if let Some(value) = line.strip_prefix("#EXTINF:") {
            let duration = value
                .split(',')
                .next()
                .unwrap_or_default()
                .parse::<f32>()
                .map_err(|_| invalid())?;
            if pending || !(0.05..=16.0).contains(&duration) {
                return Err(invalid());
            }
            pending = true;
        } else if line.starts_with('#') {
            if [
                "#EXT-X-KEY:",
                "#EXT-X-SESSION-KEY:",
                "#EXT-X-MAP:",
                "#EXT-X-BYTERANGE:",
                "#EXT-X-STREAM-INF:",
                "#EXT-X-I-FRAME-STREAM-INF:",
                "#EXT-X-ENDLIST",
                "#EXT-X-GAP",
            ]
            .iter()
            .any(|tag| line.starts_with(tag))
            {
                return Err(invalid());
            }
        } else {
            if !pending || count >= 64 {
                return Err(invalid());
            }
            let url = segment_url(base, line)?;
            let sequence = first.unwrap_or(0).checked_add(count).ok_or_else(invalid)?;
            if last.is_none() || last.is_some_and(|n| sequence > n) && next.is_none() {
                next = Some((sequence, url));
            }
            count += 1;
            pending = false;
        }
    }
    if pending {
        return Err(invalid());
    }
    Ok(next)
}

// Demux only video PES and remux through the same video-only TS writer used
// by MISS. Audio, ID3 metadata and other private tracks never leave Rust.
pub(super) fn video(bytes: &[u8], mux: &mut ts::Mux) -> Result<Vec<u8>> {
    if bytes.is_empty() || bytes.len() > SEGMENT_LIMIT || bytes.len() % 188 != 0 {
        return Err(invalid());
    }
    let mut video_pid = None;
    let mut frames: Vec<(u64, Vec<u8>)> = Vec::new();
    let mut continuity = None;
    for packet in bytes.chunks_exact(188) {
        if packet[0] != 0x47 || packet[1] & 0x80 != 0 || packet[3] & 0xc0 != 0 {
            return Err(invalid());
        }
        let pid = u16::from_be_bytes([packet[1] & 0x1f, packet[2]]);
        if packet[3] & 0x10 == 0 || video_pid.is_some_and(|p| p != pid) {
            continue;
        }
        let start = if packet[3] & 0x20 != 0 {
            5 + packet[4] as usize
        } else {
            4
        };
        let payload = packet.get(start..).ok_or_else(invalid)?;
        if packet[1] & 0x40 != 0 {
            if !matches!(payload, [0, 0, 1, 0xe0..=0xef, ..]) {
                if video_pid.is_some() {
                    return Err(invalid());
                }
                continue;
            }
            video_pid = Some(pid);
            if frames.len() >= 480 || payload.len() < 14 || payload[7] & 0x80 == 0 || payload[8] < 5
            {
                return Err(invalid());
            }
            let pts = ((payload[9] as u64 & 14) << 29)
                | ((payload[10] as u64) << 22)
                | ((payload[11] as u64 & 254) << 14)
                | ((payload[12] as u64) << 7)
                | ((payload[13] as u64) >> 1);
            let video = payload.get(9 + payload[8] as usize..).ok_or_else(invalid)?;
            frames.push((pts / 90, video.to_vec()));
        } else if let Some((_, data)) = frames.last_mut() {
            data.extend_from_slice(payload);
        }
        if video_pid == Some(pid) {
            if continuity.is_some_and(|n| n != packet[3] & 15) {
                return Err(invalid());
            }
            continuity = Some((packet[3] + 1) & 15);
        }
    }
    let mut data = Vec::with_capacity(bytes.len());
    let mut parameters = mp4::Parameters::default();
    for (pts, frame) in frames {
        let key = mp4::has_keyframe(4, &frame);
        let payload = if data.is_empty() {
            if !key {
                parameters.observe(4, &frame);
                continue;
            }
            let frame = parameters.with_parameters(&frame);
            parameters.observe(4, &frame);
            if !parameters.has_h264_parameters() {
                return Err(invalid());
            }
            frame
        } else {
            frame
        };
        data.extend(mux.video(4, pts, &payload, key).map_err(|_| invalid())?);
        if data.len() > 3 * 1024 * 1024 {
            return Err(invalid());
        }
    }
    if data.is_empty() {
        return Err(invalid());
    }
    Ok(data)
}
