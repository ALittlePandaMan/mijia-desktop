//! The media worker consumes the same MISS messages from either carrier.
use super::{encoded, err, transport, tutk25, MediaEvidence, Result};
use serde_json::Value;
use std::{sync::atomic::AtomicBool, time::Instant};

pub(super) enum Connection {
    Cs2(transport::Connection),
    Tutk(tutk25::Connection),
}

impl From<transport::Connection> for Connection {
    fn from(connection: transport::Connection) -> Self {
        Self::Cs2(connection)
    }
}

impl Connection {
    pub fn command(&mut self, data: &[u8]) -> Result<()> {
        match self {
            Self::Cs2(c) => c.command(data),
            Self::Tutk(c) => c.command(data),
        }
    }

    pub fn start_video(
        &mut self,
        model: &str,
        body: &Value,
        quality: u8,
        key: &[u8; 32],
        stop: &AtomicBool,
    ) -> Result<()> {
        if let Self::Tutk(c) = self {
            if c.version() == 18 && tutk25::uses_dafang_start(model) {
                return c.start_dafang(quality, key, stop);
            }
        }
        self.command(&encoded(0x102, &body.to_string(), key)?)
    }

    pub fn control_command(&mut self, data: &[u8]) -> Result<()> {
        match self {
            Self::Cs2(c) => c.control_command(data),
            Self::Tutk(c) => c.command(data),
        }
    }

    pub fn write_channel(&mut self, channel: u8, data: &[u8], reliable: bool) -> Result<()> {
        match self {
            Self::Cs2(c) => c.write_channel(channel, data, reliable),
            Self::Tutk(c) if channel == 0 => c.command(data),
            Self::Tutk(_) => Err(unsupported()),
        }
    }

    pub fn next(&mut self) -> Result<Option<(u8, Vec<u8>)>> {
        match self {
            Self::Cs2(c) => c.next(),
            Self::Tutk(c) => c.next(),
        }
    }

    pub fn take_media_discontinuity(&mut self) -> bool {
        match self {
            Self::Cs2(_) => false,
            Self::Tutk(c) => c.take_media_discontinuity(),
        }
    }

    pub fn received_bytes(&self) -> u64 {
        match self {
            Self::Cs2(c) => c.received_bytes(),
            Self::Tutk(c) => c.received_bytes(),
        }
    }

    pub(super) fn tutk_probe_complete(&self, stop: &AtomicBool) -> super::AppError {
        if stop.load(std::sync::atomic::Ordering::Acquire) {
            return super::AppError::stale();
        }
        let error = err("videoLegacyUnsupported", "此摄像机的旧版视频认证或开流协议尚未接入。");
        match self {
            Self::Tutk(c) => super::connect::tutk_failure(error, c.transport_evidence()),
            Self::Cs2(_) => error,
        }
    }

    pub(super) fn tutk_auth_failure(&self, error: super::AppError, stop: &AtomicBool) -> super::AppError {
        match self {
            Self::Tutk(connection) => connection.auth_failure(error, stop),
            Self::Cs2(_) => super::connect::transport_failure(error),
        }
    }

    pub(super) fn diagnostics(&self, started: Instant, queue_drops: u64) -> MediaEvidence {
        match self {
            Self::Cs2(c) => c.diagnostics(started, queue_drops),
            Self::Tutk(c) => c.diagnostics(started, queue_drops),
        }
    }

    pub fn speaker_ready(&self) -> bool {
        match self {
            Self::Cs2(_) => true,
            Self::Tutk(c) => c.speaker_ready(),
        }
    }

    pub fn send_microphone(&mut self, data: &[u8]) -> Result<()> {
        match self {
            Self::Cs2(c) => c.write_channel(3, data, false),
            Self::Tutk(c) => c.send_microphone(data),
        }
    }

    pub fn set_talk_active(&self, active: bool) -> Result<()> {
        match self {
            Self::Cs2(c) => c.set_talk_active(active),
            Self::Tutk(c) => c.set_talk_active(active),
        }
    }

    pub fn flush_command(&mut self) {
        if let Self::Cs2(c) = self {
            c.flush_command();
        }
    }

    pub fn finish_stop(&mut self) {
        match self {
            Self::Cs2(c) => c.finish_stop(),
            Self::Tutk(c) => c.finish_stop(),
        }
    }

    pub fn tutk_version(&self) -> Option<u8> {
        match self {
            Self::Cs2(_) => None,
            Self::Tutk(c) => Some(c.version()),
        }
    }

    pub fn observe_codec(&mut self, codec: u32) {
        if let Self::Tutk(c) = self {
            c.observe_codec(codec);
        }
    }

    pub fn timestamp(&self, timestamp: u64) -> u64 {
        match self {
            Self::Tutk(c) if c.version() == 18 => c.timestamp(),
            _ => timestamp,
        }
    }
}

fn unsupported() -> super::AppError {
    err("cameraFeatureUnsupported", "此传输尚未接入这项视频能力。")
}
