//! MISS/TUTK framing. Wire fields follow go2rtc v1.10.0 (MIT).
//! One scoped media worker owns the connected UDP socket and the reassembly buffers.
use super::{err, AppError, MediaEvidence, Result};
use crate::error::{CameraNetworkEvidence, CameraNetworkPath, CameraTransportPhase, CameraTutkRemote};
use std::{
    collections::{BTreeMap, VecDeque},
    io,
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg_attr(not(test), allow(dead_code))]
mod remote;
mod talk;

pub(super) fn remote_eligibility(
    region: &str,
    model: &str,
    firmware: Option<&str>,
    uid: &str,
) -> CameraTutkRemote {
    let route = remote_route(region, uid);
    if route == CameraTutkRemote::Eligible
        && super::profiles::firmware_eligibility(model, firmware) == Some(false)
    {
        return CameraTutkRemote::Firmware;
    }
    route
}

pub(super) fn remote_route(region: &str, uid: &str) -> CameraTutkRemote {
    if region != "cn" {
        CameraTutkRemote::Region
    } else if !valid_uid(uid) || uid.len() > REMOTE_UID_BYTES {
        CameraTutkRemote::PeerFormat
    } else {
        CameraTutkRemote::Eligible
    }
}

pub(super) fn supports_miss18(model: &str, firmware: Option<&str>) -> bool {
    match model {
        "isa.camera.df3" => firmware == Some("5.5.1_1025"),
        "isa.camera.isc5c1" => true,
        "chuangmi.camera.ipc009" => {
            super::profiles::firmware_eligibility(model, firmware) == Some(true)
        }
        _ => false,
    }
}

pub(super) fn uses_dafang_start(model: &str) -> bool {
    matches!(model, "isa.camera.df3" | "isa.camera.isc5c1")
}

const REMOTE_UID_BYTES: usize = 20;
const HEADER: usize = 28;
const FRAME_HEADER: usize = 32;
const MAX_FRAME: usize = 2 * 1024 * 1024;
const MAX_FRAGMENTS: usize = 4096;
const LE16: fn(&[u8]) -> u16 = |bytes| u16::from_le_bytes([bytes[0], bytes[1]]);
const MAGIC: [u8; 3] = [4, 2, 25];

pub(super) fn valid_uid(uid: &str) -> bool {
    !uid.is_empty()
        && uid.len() <= 36
        && uid
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn clock_ms() -> u32 {
    epoch_ms() as u32
}

fn connection_error(kind: &str) -> AppError {
    err(kind, "摄像机 TUTK 会话中断。")
}

fn deadline_error() -> AppError {
    err("videoConnectTimeout", "摄像机 TUTK 连接超时。")
}

fn is_timeout(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}

fn exchange_wire(input: &[u8], receive: bool) -> Vec<u8> {
    let mask = b"Charlie is the designer of P2P!!";
    let mut output: Vec<u8> = Vec::with_capacity(input.len());
    for block in input.chunks(16) {
        // IOTC prefix mode transforms only the header and 48 more bytes.
        // Read the flag from the decoded header. Bytes after it include the
        // directory records or the extended rendezvous session identifier.
        if receive && output.len() == 64 && output[3] & 1 != 0 {
            output.extend_from_slice(&input[64..]);
            break;
        }
        let mut data = block.to_vec();
        let order: &[usize] = match block.len() {
            2 => &[1, 0],
            4 => &[2, 3, 0, 1],
            8 => &[7, 4, 3, 2, 1, 6, 5, 0],
            16 => &[11, 9, 8, 15, 13, 10, 12, 14, 2, 1, 5, 0, 6, 4, 7, 3],
            _ => &[],
        };
        let rotate = |data: &mut [u8], base: u32, inverse: bool| {
            if data.len() != 16 {
                return;
            }
            for (i, chunk) in data.chunks_exact_mut(4).enumerate() {
                let value = u32::from_le_bytes(chunk.try_into().unwrap());
                let bits = base + 4 * i as u32;
                let value = if inverse {
                    value.rotate_right(bits)
                } else {
                    value.rotate_left(bits)
                };
                chunk.copy_from_slice(&value.to_le_bytes());
            }
        };
        if receive {
            rotate(&mut data, 3, false);
        } else {
            rotate(&mut data, 1, true);
        }
        if !receive {
            for (byte, key) in data.iter_mut().zip(mask) {
                *byte ^= key;
            }
        }
        if !order.is_empty() {
            data = order.iter().map(|index| data[*index]).collect();
        }
        if receive {
            for (byte, key) in data.iter_mut().zip(mask) {
                *byte ^= key;
            }
        }
        if receive {
            rotate(&mut data, 1, false);
        } else {
            rotate(&mut data, 3, true);
        }
        output.extend(data);
    }
    output
}

fn datagram(bytes: &[u8]) -> Option<Vec<u8>> {
    decode_datagram(bytes, false)
}

fn decode_datagram(bytes: &[u8], allow_directory_padding: bool) -> Option<Vec<u8>> {
    if bytes.len() < 16 || bytes.len() > 1500 {
        return None;
    }
    let mut decoded = exchange_wire(bytes, true);
    let end = 16 + usize::from(LE16(&decoded[4..6]));
    if decoded[..2] != MAGIC[..2] || end > decoded.len() {
        return None;
    }
    if end != decoded.len() {
        // Only the directory response may have unparsed trailing bytes.
        // Do not relax length checks on session, authentication or media data.
        if !allow_directory_padding || decoded[8..10] != [8, 16] {
            return None;
        }
        decoded.truncate(end);
    }
    Some(decoded)
}

struct DiscoveryProbe {
    socket: UdpSocket,
    #[cfg(windows)]
    interface: Option<super::lan::Interface>,
}

impl DiscoveryProbe {
    fn send(&self, target: SocketAddr, packet: &[u8]) -> io::Result<()> {
        #[cfg(windows)]
        if let (Some(interface), SocketAddr::V4(target)) = (self.interface, target) {
            return interface.send_on_link(&self.socket, *target.ip(), target.port(), packet);
        }
        self.socket.send_to(packet, target).map(|_| ())
    }
}

fn validate_discovery_route(network: &CameraNetworkEvidence) -> Result<()> {
    if network.same_subnet == Some(false) {
        return Err(err("videoTutkRemoteUnavailable", "旧款摄像机暂不支持跨网 TUTK 访问，请在同一局域网下观看。"));
    }
    Ok(())
}

fn unrecognized(network: &mut CameraNetworkEvidence, length: usize, tutk_header: bool) {
    network.unrecognized_replies = network.unrecognized_replies.saturating_add(1);
    let bucket = match length {
        0..=15 => 0,
        16..=64 => 1,
        65..=255 => 2,
        256..=1500 => 3,
        _ => 4,
    };
    network.unrecognized_lengths[bucket] = network.unrecognized_lengths[bucket].saturating_add(1);
    let counter = if tutk_header { &mut network.tutk_headers } else { &mut network.unidentified_headers };
    *counter = counter.saturating_add(1);
}

fn discovery_timeout(network: &CameraNetworkEvidence, sent: bool) -> AppError {
    if network.unrecognized_replies > 0 {
        err("videoTutkDiscoveryMismatch", "摄像机的 TUTK 发现应答格式无法识别。")
    } else if !sent || network.udp_port_unreachable {
        connection_error("videoNetwork")
    } else {
        deadline_error()
    }
}

// Hold a short window on the existing worker so interleaved audio/video frames
// do not discard one another. In-order frames leave immediately.
const REORDER_FRAMES: usize = 24;
const REORDER_BYTES: usize = 2 * MAX_FRAME;
const REORDER_WAIT: Duration = Duration::from_millis(200);
const MAX_SEQ_DISTANCE: u16 = 4096;

#[derive(Default)]
struct Assembly {
    pending: VecDeque<Fragments>,
    next_sequence: Option<u16>,
    dropped_ack: Option<u16>,
    bytes: usize,
    fragments: usize,
    discarded: u64,
    reordered: u64,
    discontinuity: bool,
}

struct Fragments {
    origin: u16,
    is_video: bool,
    count: usize,
    bytes: usize,
    parts: BTreeMap<usize, Vec<u8>>,
    contiguous: usize,
    arrived: Instant,
    reordered: bool,
}

fn seq_before(left: u16, right: u16) -> bool {
    (left.wrapping_sub(right) as i16) < 0
}

impl Assembly {
    fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Highest contiguous fragment sequence at the head of the queue when no
    /// leading gap exists, plus the number of contiguous fragments received for
    /// that head frame. Enables sliding-window ACKs during 40+ fragment
    /// keyframes so the camera does not stall after filling its send window.
    fn contiguous_ack(&self) -> Option<(u16, usize)> {
        let first = self.pending.front()?;
        if self.next_sequence.is_some_and(|next| next != first.origin) {
            return None;
        }
        let contiguous = first.contiguous;
        if contiguous == 0 {
            return None;
        }
        Some((first.origin.wrapping_add((contiguous - 1) as u16), contiguous))
    }

    fn take_dropped_ack(&mut self) -> Option<u16> {
        self.dropped_ack.take()
    }

    fn add(&mut self, command: &[u8]) -> Option<(u16, Vec<u8>)> {
        let now = Instant::now();
        self.insert(command, now);
        self.ready(now)
    }

    fn insert(&mut self, command: &[u8], now: Instant) {
        let Some((is_video, sequence, count, index, data)) = Self::piece(command) else {
            self.discarded += 1;
            return;
        };
        let origin = sequence.wrapping_sub(index as u16);
        if data.len() > MAX_FRAME
            || self.next_sequence.is_some_and(|next| {
                seq_before(origin, next) || origin.wrapping_sub(next) > 16384
            })
        {
            self.discarded += 1;
            return;
        }
        let position = self
            .pending
            .iter()
            .position(|part| !seq_before(part.origin, origin))
            .unwrap_or(self.pending.len());
        // The 16-bit sequence ordering is meaningful over half its range. A
        // wildly displaced packet cannot be allowed to push out current frames.
        if self.pending.front().is_some_and(|first| {
            position == 0
                && seq_before(origin, first.origin)
                && first.origin.wrapping_sub(origin) > MAX_SEQ_DISTANCE
        }) {
            self.discarded += 1;
            return;
        }
        let current = self.pending.get(position).filter(|part| part.origin == origin);
        if current.is_some_and(|part| {
            part.count != count
                || part.parts.contains_key(&index)
                || part.bytes + data.len() > MAX_FRAME
        }) {
            self.discarded += 1;
            return;
        }
        let new = current.is_none();
        if new {
            let new_end = origin.wrapping_add(count as u16);
            let overlaps_prev = position > 0 && {
                let prev = &self.pending[position - 1];
                let prev_end = prev.origin.wrapping_add(prev.count as u16);
                seq_before(origin, prev_end)
            };
            let overlaps_next = position < self.pending.len() && {
                let next = &self.pending[position];
                seq_before(next.origin, new_end)
            };
            if overlaps_prev || overlaps_next {
                self.discarded += 1;
                return;
            }
            let reordered = position < self.pending.len() || index != 0;
            self.pending.insert(
                position,
                Fragments {
                    origin,
                    is_video,
                    count,
                    bytes: 0,
                    parts: BTreeMap::new(),
                    contiguous: 0,
                    arrived: now,
                    reordered,
                },
            );
        }
        let part = &mut self.pending[position];
        part.is_video |= is_video;
        part.reordered |= index != part.parts.len() || position != 0;
        part.bytes += data.len();
        self.bytes += data.len();
        self.fragments += 1;
        part.parts.insert(index, data.to_vec());
        // Never rescan acknowledged fragments on every UDP packet. Filling a
        // hole also advances past any out-of-order pieces that followed it.
        if index == part.contiguous {
            part.contiguous += 1;
            while part.contiguous < count && part.parts.contains_key(&part.contiguous) {
                part.contiguous += 1;
            }
        }
    }

    fn take_first(&mut self) -> Option<Fragments> {
        let frame = self.pending.pop_front()?;
        self.bytes -= frame.bytes;
        self.fragments -= frame.parts.len();
        Some(frame)
    }

    fn ready(&mut self, now: Instant) -> Option<(u16, Vec<u8>)> {
        loop {
            let first = self.pending.front()?;
            let complete = first.parts.len() == first.count;
            let gap = self.next_sequence.is_some_and(|next| next != first.origin);
            // Use the head frame's own deadline once it is the expected
            // frame. Later queued frames cannot cut its recovery window short.
            let oldest = if gap {
                self.pending.iter().map(|frame| frame.arrived).min().unwrap_or(now)
            } else {
                first.arrived
            };
            let expired = now.saturating_duration_since(oldest) >= REORDER_WAIT;
            let full = self.pending.len() > REORDER_FRAMES
                || self.bytes > REORDER_BYTES
                || self.fragments > 2 * MAX_FRAGMENTS;
            if gap && expired && !full && !complete && first.contiguous > 0 {
                // A whole preceding frame was missed. The sender may be waiting
                // for this keyframe's first window to be ACKed. Skip only the
                // gap and give the remaining fragments one bounded window.
                self.next_sequence = Some(first.origin);
                self.dropped_ack = Some(first.origin.wrapping_sub(1));
                self.discontinuity = true;
                self.pending.front_mut()?.arrived = now;
                return None;
            }
            if complete && (!gap || expired || full) && first.bytes >= FRAME_HEADER + 8 {
                let frame = self.take_first()?;
                let next = frame.origin.wrapping_add(frame.count as u16);
                self.next_sequence = Some(next);
                self.dropped_ack = None;
                self.discontinuity |= gap;
                self.reordered += u64::from(frame.reordered);
                // Session 25 places the MISS header after the encrypted frame.
                let mut result = Vec::with_capacity(frame.bytes);
                for part in frame.parts.into_values() {
                    result.extend(part);
                }
                result.rotate_right(FRAME_HEADER);
                return Some((next.wrapping_sub(1), result));
            }
            if !(expired || full || complete && first.bytes < FRAME_HEADER + 8) {
                return None;
            }
            let lost = self.take_first()?;
            let next = lost.origin.wrapping_add(lost.count as u16);
            self.next_sequence = Some(next);
            self.dropped_ack = Some(next.wrapping_sub(1));
            self.discarded += lost.parts.len() as u64;
            if lost.is_video {
                self.discontinuity = true;
            }
        }
    }

    fn piece(command: &[u8]) -> Option<(bool, u16, usize, usize, &[u8])> {
        let kind = *command.first()?;
        if !matches!(kind, 0x03 | 0x05 | 0x07) {
            return None;
        }
        let flags = *command.get(1)?;
        let body = command.get(if flags & 8 == 0 { 8.. } else { 16.. })?;
        let header = body.get(..20)?;
        let count = usize::from(LE16(&header[4..6]));
        if !(1..=MAX_FRAGMENTS).contains(&count) {
            return None;
        }
        let final_piece = flags & 1 != 0;
        let wire_index = usize::from(LE16(&header[6..8]));
        let index = if wire_index == 0x20 && final_piece {
            count - 1
        } else {
            wire_index
        };
        if index >= count || final_piece != (index + 1 == count) {
            return None;
        }
        let payload = body.get(20..)?;
        if payload.is_empty() {
            return None;
        }
        Some((
            kind != 0x03,
            LE16(&header[2..4]),
            count,
            index,
            payload,
        ))
    }
}

const LEGACY_PENDING_FRAMES: usize = 4;

#[derive(Default)]
struct LegacyAssembly {
    pending: VecDeque<LegacyFrame>,
    last_sequence: Option<u16>,
    discarded: u64,
    discontinuity: bool,
}

struct LegacyFrame {
    since: Instant,
    sequence: u16,
    total: usize,
    payload_size: usize,
    bytes: usize,
    parts: BTreeMap<u16, Vec<u8>>,
}

impl LegacyAssembly {
    fn frame(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        if let Some(audio) = self.insert(data) {
            return Some(audio);
        }
        self.ready()
    }

    fn ready(&mut self) -> Option<Vec<u8>> {
        self.ready_at(Instant::now())
    }

    fn ready_at(&mut self, now: Instant) -> Option<Vec<u8>> {
        while let Some(front) = self.pending.front() {
            if front.bytes < front.total {
                if now.saturating_duration_since(front.since) < REORDER_WAIT {
                    return None;
                }
                self.last_sequence = Some(front.sequence);
                self.pending.pop_front();
                self.discarded += 1;
                self.discontinuity = true;
                continue;
            }
            let frame = self.pending.pop_front()?;
            self.last_sequence = Some(frame.sequence);
            if !frame
                .parts
                .keys()
                .enumerate()
                .all(|(expected, &actual)| usize::from(actual) == expected)
            {
                self.discarded += 1;
                self.discontinuity = true;
                continue;
            }
            let mut assembled = Vec::with_capacity(frame.total);
            for part in frame.parts.into_values() {
                assembled.extend_from_slice(&part);
            }
            // Legacy video puts the fixed media header after the payload.
            // Move it to the front without allocating a second full frame.
            assembled.rotate_right(FRAME_HEADER);
            return Some(assembled);
        }
        None
    }

    fn insert(&mut self, body: &[u8]) -> Option<Vec<u8>> {
        const HEADER: usize = 24;
        if body.len() < HEADER {
            self.discarded += 1;
            return None;
        }
        let info_size = usize::from(LE16(&body[14..16]));
        if info_size != FRAME_HEADER {
            self.discarded += 1;
            return None;
        }
        let data = &body[HEADER..];
        if body[1] == 4 {
            // Audio packets are independent of in-flight video reassembly; a
            // truncated audio packet must never clear pending video fragments.
            if data.len() < info_size + 8 {
                self.discarded += 1;
                return None;
            }
            return Some(data.to_vec());
        }
        let sequence = LE16(&body[4..6]);
        let index = LE16(&body[12..14]);
        let payload_size = u32::from_le_bytes(body[8..12].try_into().unwrap()) as usize;
        let Some(total) = payload_size.checked_add(info_size) else {
            self.discarded += 1;
            return None;
        };
        if !(FRAME_HEADER + 8..=MAX_FRAME).contains(&total)
            || data.is_empty()
            || usize::from(index) >= MAX_FRAGMENTS
        {
            self.discarded += 1;
            return None;
        }
        if self
            .last_sequence
            .is_some_and(|last| !seq_before(last, sequence))
        {
            self.discarded += 1;
            return None;
        }
        let position = self
            .pending
            .iter()
            .position(|frame| !seq_before(frame.sequence, sequence))
            .unwrap_or(self.pending.len());
        if self.pending.front().is_some_and(|first| {
            position == 0
                && seq_before(sequence, first.sequence)
                && first.sequence.wrapping_sub(sequence) > MAX_SEQ_DISTANCE
        }) {
            self.discarded += 1;
            return None;
        }
        let existing = self
            .pending
            .get(position)
            .is_some_and(|frame| frame.sequence == sequence);
        let target_pos = if existing {
            position
        } else {
            if self.pending.len() >= LEGACY_PENDING_FRAMES {
                if position == 0 {
                    self.discarded += 1;
                    return None;
                }
                self.last_sequence = self.pending.pop_front().map(|old| old.sequence);
                self.discarded += 1;
                self.discontinuity = true;
                position.saturating_sub(1)
            } else {
                position
            }
        };
        if !existing {
            self.pending.insert(
                target_pos,
                LegacyFrame {
                    since: Instant::now(),
                    sequence,
                    total,
                    payload_size,
                    bytes: 0,
                    parts: BTreeMap::new(),
                },
            );
        }
        let frame = &mut self.pending[target_pos];
        if frame.total != total || frame.payload_size != payload_size {
            self.pending.remove(target_pos);
            self.discarded += 1;
            self.discontinuity = true;
            return None;
        }
        if frame.parts.contains_key(&index) {
            // Duplicate UDP retransmit: ignore without discarding the frame.
            return None;
        }
        if frame.bytes + data.len() > total {
            self.pending.remove(target_pos);
            self.discarded += 1;
            self.discontinuity = true;
            return None;
        }
        frame.bytes += data.len();
        frame.parts.insert(index, data.to_vec());
        None
    }
}

fn dafang_command(command: u32, arguments: &[u8]) -> Vec<u8> {
    let mut icam = [0; 23];
    icam[..4].copy_from_slice(b"ICAM");
    icam[4..8].copy_from_slice(&command.to_le_bytes());
    icam[15] = arguments.len() as u8;
    let mut payload = 0x7fffffffu32.to_be_bytes().to_vec();
    for byte in icam.iter().chain(arguments) {
        const HEX: &[u8] = b"0123456789abcdef";
        payload.extend_from_slice(&[HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 15)]]);
    }
    payload
}

#[derive(Clone, Copy)]
pub(super) enum Dialect<'a> {
    Miss { allow_18: bool },
    Legacy { username: Option<&'a str> },
}

impl Dialect<'_> {
    fn accepts(self, version: u8, relayed: bool) -> bool {
        match self {
            Self::Miss { allow_18 } => version == 25 || version == 18 && allow_18 && !relayed,
            // The transport is known. The AV login runs only on the verified
            // 18 profile. On another generation stop after transport discovery.
            Self::Legacy { .. } => matches!(version, 16 | 18 | 25),
        }
    }
}

pub(super) struct Connection {
    socket: UdpSocket,
    relay: Option<remote::Relay>,
    session: [u8; 16],
    channel_seq: [u16; 2],
    speaker: talk::Speaker,
    connection_seq: u16,
    control_seq: u16,
    legacy_ack: Option<u16>,
    counter_seq: u16,
    received_control: u16,
    previous_packet: u16,
    received_packet: u16,
    acked_any: bool,
    received_bytes: u64,
    packets: u64,
    first_packet: Option<Instant>,
    first_control: Option<Instant>,
    first_video: Option<Instant>,
    last_video: Option<Instant>,
    video_run_started: Option<Instant>,
    video_only: bool,
    seen_audio: bool,
    version: u8,
    client_start_ms: Option<u64>,
    same_subnet: Option<bool>,
    network: CameraNetworkEvidence,
    #[cfg(windows)]
    health_interface: Option<super::lan::Interface>,
    last_ack: Instant,
    legacy: LegacyAssembly,
    assembly: Assembly,
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(relay) = &self.relay {
            relay.close(&self.socket);
        }
    }
}

impl Connection {
    pub(super) fn local(
        host: Ipv4Addr,
        uid: &str,
        dialect: Dialect<'_>,
        stop: &AtomicBool,
    ) -> Result<Self> {
        let mut network = CameraNetworkEvidence::tutk();
        if !(host.is_private() || host.is_link_local()) {
            network.path = CameraNetworkPath::MissingHost;
            return Err(super::connect::tutk_failure(connection_error("videoTransportUnavailable"), network));
        }

        #[cfg(windows)]
        let routes = super::lan::discover(host);
        #[cfg(windows)]
        if let Some(routes) = &routes {
            network.same_subnet = Some(routes.same_subnet);
            network.candidates_count = Some(routes.candidates_count);
            network.path = if !routes.same_subnet {
                CameraNetworkPath::CrossSubnet
            } else if routes.ambiguous {
                CameraNetworkPath::Ambiguous
            } else if routes.best.is_empty() {
                CameraNetworkPath::NoOnLink
            } else {
                CameraNetworkPath::OnLink
            };
        }

        #[cfg(windows)]
        let unique = routes.as_ref().and_then(super::lan::Routes::unique);
        #[cfg(windows)]
        let primary_iface = unique.or_else(|| {
            routes
                .as_ref()
                .and_then(|routes| routes.probe_interfaces.first().copied())
        });

        let result = (|| {
            if stop.load(Ordering::Acquire) {
                return Err(AppError::stale());
            }
            validate_discovery_route(&network)?;
            #[cfg(windows)]
            let probes = {
                let Some(routes) = routes
                    .as_ref()
                    .filter(|routes| !routes.probe_interfaces.is_empty())
                else {
                    network.path = CameraNetworkPath::NoOnLink;
                    return Err(connection_error("videoTransportUnavailable"));
                };
                let probes: Vec<_> = routes
                    .probe_interfaces
                    .iter()
                    .filter_map(|&interface| {
                        let socket = UdpSocket::bind((interface.source, 0)).ok()?;
                        let _ = socket2::SockRef::from(&socket).set_recv_buffer_size(256 * 1024);
                        Some(DiscoveryProbe {
                            socket,
                            interface: Some(interface),
                        })
                    })
                    .collect();
                if probes.is_empty() {
                    network.path = CameraNetworkPath::NoOnLink;
                    return Err(connection_error("videoTransportUnavailable"));
                }
                probes
            };
            #[cfg(not(windows))]
            let probes = {
                let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
                    .map_err(|_| connection_error("videoNetwork"))?;
                let _ = socket2::SockRef::from(&socket).set_recv_buffer_size(256 * 1024);
                vec![DiscoveryProbe { socket }]
            };
            Self::discover_on(
                probes,
                (host, 32761).into(),
                uid,
                dialect,
                stop,
                &mut network,
                |probes, data| {
                    let mut sent_ok = false;
                    #[cfg(windows)]
                    for probe in probes {
                        if let Some(interface) = probe.interface {
                            sent_ok |= interface
                                .send_discovery(&probe.socket, 32761, data)
                                .is_ok();
                        }
                    }
                    #[cfg(not(windows))]
                    for probe in probes {
                        if probe.socket.set_broadcast(true).is_ok() {
                            sent_ok |= probe
                                .socket
                                .send_to(data, (Ipv4Addr::BROADCAST, 32761))
                                .is_ok();
                            let _ = probe.socket.set_broadcast(false);
                        }
                    }
                    if sent_ok {
                        Ok(())
                    } else {
                        Err(io::Error::new(io::ErrorKind::Other, "broadcast failed"))
                    }
                },
            )
        })();

        match result {
            Ok(mut connection) => {
                connection.network = network;
                #[cfg(windows)]
                if connection.health_interface.is_none() {
                    connection.health_interface = primary_iface;
                }
                Ok(connection)
            }
            Err(mut error) => {
                #[cfg(windows)]
                if error.kind != "staleContext"
                    && host.is_private()
                    && network.same_subnet != Some(false)
                    && !stop.load(Ordering::Acquire)
                {
                    network.health = super::network_health::probe(host, primary_iface, stop);
                    if error.kind == "videoConnectTimeout"
                        && network.target_replies == 0
                        && network.health.arp_reachable == Some(true)
                        && network.health.firewall_enabled == Some(true)
                        && network.health.inbound_default_blocked == Some(true)
                        && network.health.inbound_allow_rule == Some(false)
                    {
                        error.message = "局域网摄像机连接超时，Windows 防火墙可能拦截了摄像机回包，请在防火墙中允许「米家Desktop」的局域网访问后重试。".into();
                    }
                }
                Err(super::connect::tutk_failure(error, network))
            }
        }
    }

    #[allow(dead_code)]
    pub(super) fn set_remote_eligibility(&mut self, value: Option<CameraTutkRemote>) {
        self.network.remote_eligibility = value;
    }

    pub(super) fn transport_evidence(&self) -> CameraNetworkEvidence {
        self.network.clone()
    }

    pub(super) fn auth_failure(&self, error: AppError, stop: &AtomicBool) -> AppError {
        if stop.load(Ordering::Acquire) {
            return AppError::stale();
        }
        let mut network = self.network.clone();
        network.phase = CameraTransportPhase::Authentication;
        #[cfg(windows)]
        if error.kind != "staleContext" {
            if let Ok(SocketAddr::V4(peer)) = self.socket.peer_addr() {
                if peer.ip().is_private() {
                    network.health = super::network_health::probe(*peer.ip(), self.health_interface, stop);
                }
            }
        }
        super::connect::tutk_failure(error, network)
    }

    #[cfg(test)]
    fn dial(socket: UdpSocket, target: SocketAddr, uid: &str, stop: &AtomicBool) -> Result<Self> {
        assert!(target.ip().is_loopback());
        Self::discover(socket, target, uid, false, stop, Some(true), |_, _| {})
    }

    #[cfg(test)]
    fn discover(
        socket: UdpSocket,
        target: SocketAddr,
        uid: &str,
        dafang: bool,
        stop: &AtomicBool,
        same_subnet: Option<bool>,
        broadcast: impl FnOnce(&UdpSocket, &[u8]),
    ) -> Result<Self> {
        let mut network = CameraNetworkEvidence::tutk();
        network.same_subnet = same_subnet;
        network.candidates_count = same_subnet.map(u8::from);
        let probes = vec![DiscoveryProbe {
            socket,
            #[cfg(windows)]
            interface: None,
        }];
        let mut once = Some(broadcast);
        match Self::discover_on(
            probes,
            target,
            uid,
            Dialect::Miss { allow_18: dafang },
            stop,
            &mut network,
            |probes, packet| {
                if let Some(send) = once.take() {
                    send(&probes[0].socket, packet);
                }
                Ok(())
            },
        ) {
            Ok(mut connection) => {
                connection.network = network;
                Ok(connection)
            }
            Err(error) => Err(super::connect::tutk_failure(error, network)),
        }
    }

    fn discover_on(
        mut probes: Vec<DiscoveryProbe>,
        target: SocketAddr,
        uid: &str,
        dialect: Dialect<'_>,
        stop: &AtomicBool,
        network: &mut CameraNetworkEvidence,
        mut broadcast: impl FnMut(&[DiscoveryProbe], &[u8]) -> io::Result<()>,
    ) -> Result<Self> {
        network.phase = CameraTransportPhase::Discovery;
        if !valid_uid(uid) {
            return Err(connection_error("videoTransportUnavailable"));
        }
        let timeout = Duration::from_millis((100 / probes.len() as u64).max(20));
        for probe in &probes {
            probe.socket.set_read_timeout(Some(timeout)).map_err(|_| connection_error("videoNetwork"))?;
            probe.socket.set_write_timeout(Some(timeout)).map_err(|_| connection_error("videoNetwork"))?;
        }
        let mut sid = [0; 8];
        use ring::rand::SecureRandom;
        ring::rand::SystemRandom::new()
            .fill(&mut sid)
            .map_err(|_| AppError::protocol())?;
        let discovery = |mode| {
            let mut bytes = [0u8; 68];
            bytes[..4].copy_from_slice(&[4, 2, 25, 2]);
            bytes[4] = 52;
            bytes[8..11].copy_from_slice(&[1, 6, 0x21]);
            bytes[16..16 + uid.len()].copy_from_slice(uid.as_bytes());
            bytes[52..56].copy_from_slice(&[6, 0, 3, 3]);
            bytes[56..64].copy_from_slice(&sid);
            bytes[64] = mode;
            exchange_wire(&bytes, false)
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut sent = None::<Instant>;
        let mut broadcast_attempts = 0u8;
        let mut last_broadcast = None::<Instant>;
        let discover_packet = discovery(1);
        let mut raw = [0; 1501];
        let mut sent_any = false;
        let (index, peer, version) = 'discovery: loop {
            if stop.load(Ordering::Acquire) {
                return Err(AppError::stale());
            }
            if Instant::now() >= deadline {
                return Err(discovery_timeout(network, sent_any));
            }
            if sent.is_none_or(|when| when.elapsed() >= Duration::from_millis(400)) {
                let is_retry = sent.is_some();
                for probe in &probes {
                    sent_any |= probe.send(target, &discover_packet).is_ok();
                }
                if is_retry
                    && broadcast_attempts < 2
                    && last_broadcast.is_none_or(|when| when.elapsed() >= Duration::from_millis(1400))
                {
                    sent_any |= broadcast(&probes, &discover_packet).is_ok();
                    broadcast_attempts += 1;
                    last_broadcast = Some(Instant::now());
                }
                sent = Some(Instant::now());
            }
            let mut receiver_available = false;
            for (index, probe) in probes.iter().enumerate() {
                match probe.socket.recv_from(&mut raw) {
                    Ok((_, peer)) if peer.ip() != target.ip() => receiver_available = true,
                    Ok((len, peer)) => {
                        receiver_available = true;
                        network.target_replies = network.target_replies.saturating_add(1);
                        let message = datagram(&raw[..len]);
                        if let Some(message) = &message {
                            if let Some(version) = message.get(2).copied().filter(|&v| v > 0) {
                                network.observed_version = Some(version);
                                if message.get(8..12) == Some(&[2, 6, 0x12, 0]) {
                                    if !dialect.accepts(version, false) {
                                        return Err(err("videoProtocolUnsupported", "此 TUTK 会话代际尚未接入。"));
                                    }
                                    break 'discovery (index, peer, version);
                                }
                            }
                        }
                        unrecognized(network, len, message.is_some());
                    }
                    #[cfg(windows)]
                    Err(error) if error.raw_os_error()
                        == Some(windows_sys::Win32::Networking::WinSock::WSAECONNRESET) => {
                        // Unconnected UDP can report an ICMP Port Unreachable for a prior probe.
                        network.udp_port_unreachable = true;
                        receiver_available = true;
                    }
                    Err(error) if is_timeout(&error) => receiver_available = true,
                    _ => {}
                }
            }
            if !receiver_available {
                return Err(discovery_timeout(network, false));
            }
        };

        network.phase = CameraTransportPhase::Handshake;
        if stop.load(Ordering::Acquire) {
            return Err(AppError::stale());
        }
        let winning = probes.swap_remove(index);
        let socket = winning.socket;
        #[cfg(windows)]
        let winning_interface = winning.interface;
        drop(probes);
        #[cfg(windows)]
        if let Some(interface) = winning_interface {
            let _ = interface.pin_unicast_if(&socket);
        }
        socket.connect(peer).map_err(|_| connection_error("videoNetwork"))?;
        socket.send(&discovery(2)).map_err(|_| connection_error("videoNetwork"))?;
        // Give client_start its own bounded timeout so late discovery retries do
        // not starve the handshake window.
        let handshake_deadline = Instant::now() + Duration::from_secs(3);
        let mut connection = Self::start_peer(
            socket,
            sid,
            version,
            dialect,
            network.same_subnet,
            stop,
            handshake_deadline,
            None,
        )?;
        #[cfg(windows)]
        {
            connection.health_interface = winning_interface;
        }
        Ok(connection)
    }

    #[allow(dead_code)]
    pub(super) fn is_relay(&self) -> bool {
        self.relay.is_some()
    }

    fn start_peer(
        socket: UdpSocket,
        sid: [u8; 8],
        version: u8,
        dialect: Dialect<'_>,
        same_subnet: Option<bool>,
        stop: &AtomicBool,
        deadline: Instant,
        relay: Option<remote::Relay>,
    ) -> Result<Self> {
        if stop.load(Ordering::Acquire) {
            return Err(AppError::stale());
        }
        let mut session = [0; 16];
        session[..2].copy_from_slice(&sid[..2]);
        session[4] = 0x0c;
        session[8..].copy_from_slice(&sid);
        let _ = socket2::SockRef::from(&socket).set_recv_buffer_size(1024 * 1024);
        let mut connection = Self {
            socket,
            relay,
            session,
            channel_seq: [0; 2],
            speaker: talk::Speaker::default(),
            connection_seq: 0,
            control_seq: 0,
            legacy_ack: None,
            counter_seq: 0,
            received_control: 0,
            previous_packet: 0,
            received_packet: 0,
            acked_any: false,
            received_bytes: 0,
            packets: 0,
            first_packet: None,
            first_control: None,
            first_video: None,
            last_video: None,
            video_run_started: None,
            video_only: false,
            seen_audio: false,
            version,
            client_start_ms: None,
            same_subnet,
            network: CameraNetworkEvidence::tutk(),
            #[cfg(windows)]
            health_interface: None,
            last_ack: Instant::now(),
            legacy: LegacyAssembly::default(),
            assembly: Assembly::default(),
        };
        let fields = match dialect {
            Dialect::Miss { .. } => Some(("Miss", "client")),
            Dialect::Legacy { username } if version == 18 && connection.relay.is_none() =>
                username.map(|username| (username, "")),
            Dialect::Legacy { .. } => None,
        };
        if let Some((username, password)) = fields {
            let client_start = Instant::now();
            connection.client_start(username, password, stop, deadline)?;
            connection.client_start_ms = Some(client_start.elapsed().as_millis() as u64);
        }
        // Normal session polling uses bounded 50ms read timeouts so mid-frame
        // sliding-window ACKs and expired-frame cleanup are never starved.
        connection
            .socket
            .set_read_timeout(Some(Duration::from_millis(50)))
            .map_err(|_| connection_error("videoNetwork"))?;
        Ok(connection)
    }

    fn client_start(&mut self, username: &str, password: &str, stop: &AtomicBool, deadline: Instant) -> Result<()> {
        let start_body = |alternate| {
            let mut body = zeroize::Zeroizing::new(vec![0; 570]);
            body[..4].copy_from_slice(&[0, 0, 0x0b, 0]);
            body[16..18].copy_from_slice(&546u16.to_le_bytes());
            if alternate {
                body[1] = 0x20;
            } else {
                body[18] = 1;
            }
            body[20..24].copy_from_slice(&clock_ms().to_le_bytes());
            body[24..24 + username.len()].copy_from_slice(username.as_bytes());
            body[281..281 + password.len()].copy_from_slice(password.as_bytes());
            body[542] = 4;
            body[546..550].copy_from_slice(&[0xfb, 7, 0x1f, 0]);
            body[560] = 3;
            body
        };
        let starts = [start_body(false), start_body(true)];
        let mut sent = None::<Instant>;
        loop {
            if stop.load(Ordering::Acquire) {
                return Err(AppError::stale());
            }
            if Instant::now() >= deadline {
                return Err(deadline_error());
            }
            if sent.is_none_or(|when| when.elapsed() >= Duration::from_secs(1)) {
                for body in &starts {
                    self.send(0, body)?;
                }
                sent = Some(Instant::now());
            }
            let Some(message) = self.read()? else {
                continue;
            };
            if message.len() >= 84
                && message[8] == 8
                && (username == "Miss" || message[20..28] == self.session[8..16])
                && matches!(message.get(28..30), Some([0, 0x14 | 0x21]))
            {
                self.handle(message)?;
                return Ok(());
            }
            self.handle(message)?;
        }
    }

    fn send(&mut self, channel: u8, body: &[u8]) -> Result<()> {
        if body.len() + HEADER > 1500 || channel > 1 {
            return Err(AppError::protocol());
        }
        let mut message = zeroize::Zeroizing::new(vec![0; HEADER]);
        message[..4].copy_from_slice(&[4, 2, 25, 0x0a]);
        message[4..6].copy_from_slice(&((body.len() + 12) as u16).to_le_bytes());
        let seq = &mut self.channel_seq[usize::from(channel)];
        message[6..8].copy_from_slice(&seq.to_le_bytes());
        *seq = seq.wrapping_add(1);
        message[8..11].copy_from_slice(&[7, 4, 0x21]);
        message[12..].copy_from_slice(&self.session);
        message[14] = channel;
        if let Some(relay) = &self.relay {
            relay.wrap(&mut message);
        }
        message.extend_from_slice(body);
        self.send_packet(&message)
    }

    fn send_packet(&self, message: &[u8]) -> Result<()> {
        let wire = zeroize::Zeroizing::new(exchange_wire(message, false));
        self.socket.send(&wire).map_err(|_| connection_error("videoNetwork"))?;
        Ok(())
    }

    pub(super) fn command(&mut self, data: &[u8]) -> Result<()> {
        let header = data.get(..4).ok_or_else(AppError::protocol)?;
        if data.len() > 1400 {
            return Err(AppError::protocol());
        }
        if self.version == 18 {
            let mut body = vec![0; 24];
            body[..4].copy_from_slice(&[0, 0x70, 0x0b, 0]);
            self.control_seq = self.control_seq.wrapping_add(1);
            body[4..6].copy_from_slice(&self.control_seq.to_le_bytes());
            body[16..18].copy_from_slice(&(data.len() as u16).to_le_bytes());
            body[20..24].copy_from_slice(&clock_ms().to_le_bytes());
            body.extend_from_slice(&u32::from_be_bytes(header.try_into().unwrap()).to_le_bytes());
            body.extend_from_slice(&data[4..]);
            return self.send(0, &body);
        }
        let mut body = vec![0; 28];
        body[..4].copy_from_slice(&[0, 0x70, 0x0b, 0]);
        body[4..6].copy_from_slice(&self.connection_seq.to_le_bytes());
        self.connection_seq = self.connection_seq.wrapping_add(1);
        body[9] = 0x70;
        body[10..12].copy_from_slice(&self.control_seq.to_le_bytes());
        body[12] = 1;
        body[16..18].copy_from_slice(&((data.len() + 4) as u16).to_le_bytes());
        body[20..22].copy_from_slice(&self.control_seq.to_le_bytes());
        self.control_seq = self.control_seq.wrapping_add(1);
        body.extend_from_slice(&u32::from_be_bytes(header.try_into().unwrap()).to_le_bytes());
        body.extend_from_slice(&data[4..]);
        self.send(0, &body)
    }

    fn acknowledge_media(&mut self) -> Result<()> {
        // Sequence zero is legitimate after wrap. It is not a placeholder
        // for a missing first fragment. Control acknowledgements are separate.
        if !self.acked_any { return Ok(()); }
        self.acknowledge()
    }

    fn acknowledge(&mut self) -> Result<()> {
        let mut counters = [0u8; 24];
        counters[..4].copy_from_slice(&[9, 0, 0x0b, 0]);
        counters[4..6].copy_from_slice(&self.connection_seq.to_le_bytes());
        self.connection_seq = self.connection_seq.wrapping_add(1);
        counters[8..10].copy_from_slice(&self.previous_packet.to_le_bytes());
        self.previous_packet = self.received_packet;
        counters[10..12].copy_from_slice(&self.received_packet.to_le_bytes());
        counters[12..14].copy_from_slice(&self.received_control.to_le_bytes());
        counters[18..20].copy_from_slice(&self.counter_seq.to_le_bytes());
        self.counter_seq = self.counter_seq.wrapping_add(1);
        counters[20..22].copy_from_slice(&(clock_ms() as u16).to_le_bytes());
        self.last_ack = Instant::now();
        self.send(0, &counters)
    }

    fn read(&mut self) -> Result<Option<Vec<u8>>> {
        let mut raw = [0; 1501];
        let size = match self.socket.recv(&mut raw) {
            Ok(size) => size,
            Err(error) if is_timeout(&error) => return Ok(None),
            Err(_) => return Err(connection_error("videoNetwork")),
        };
        let mut packet = datagram(&raw[..size]);
        if let (Some(relay), Some(message)) = (&self.relay, &mut packet) {
            if !relay.accept(&self.socket, message)? {
                return Ok(None);
            }
        }
        if packet.is_some() {
            self.first_packet.get_or_insert(Instant::now());
            self.packets = self.packets.saturating_add(1);
            self.received_bytes = self.received_bytes.saturating_add(size as u64);
        }
        Ok(packet)
    }

    fn advance_received_packet(&mut self, seq: u16) -> bool {
        if !self.acked_any || seq_before(self.received_packet, seq) {
            self.received_packet = seq;
            self.acked_any = true;
            true
        } else {
            false
        }
    }

    pub(super) fn next(&mut self) -> Result<Option<(u8, Vec<u8>)>> {
        if let Some(frame) = self.assembly.ready(Instant::now()) {
            return self.accept_frame(frame);
        }
        if let Some(dropped) = self.assembly.take_dropped_ack() {
            self.advance_received_packet(dropped);
            if let Some((contiguous, _)) = self.assembly.contiguous_ack() {
                self.advance_received_packet(contiguous);
            }
            self.acknowledge_media()?;
        }
        if let Some(frame) = self.legacy.ready() {
            return Ok(Some((2, frame)));
        }
        let Some(message) = self.read()? else {
            if self.version != 18 && self.assembly.has_pending() {
                if let Some((contiguous, _)) = self.assembly.contiguous_ack() {
                    self.advance_received_packet(contiguous);
                }
                if self.last_ack.elapsed() >= Duration::from_millis(50) {
                    self.acknowledge_media()?;
                }
            }
            return Ok(None);
        };
        self.handle(message)
    }

    fn accept_frame(&mut self, (sequence, frame): (u16, Vec<u8>)) -> Result<Option<(u8, Vec<u8>)>> {
        self.advance_received_packet(sequence);
        self.acknowledge_media()?;
        Ok(Some((2, frame)))
    }

    pub(super) fn take_media_discontinuity(&mut self) -> bool {
        let assembly = std::mem::take(&mut self.assembly.discontinuity);
        let legacy = std::mem::take(&mut self.legacy.discontinuity);
        assembly || legacy
    }

    fn handle(&mut self, mut message: Vec<u8>) -> Result<Option<(u8, Vec<u8>)>> {
        if message[8] == 0x28 && message.len() == 24 {
            message[8] = 0x27;
            message[10] = 0x21;
            self.send_packet(&message)?;
            return Ok(None);
        }
        if message[8] != 8 {
            return Ok(None);
        }
        let Some(command) = message.get(HEADER..) else {
            return Ok(None);
        };
        let Some(signature) = command.get(..2) else {
            return Ok(None);
        };
        if self.version == 18 && message[14] < 2 {
            return self.handle_legacy(message[14], command);
        }
        match (message[14], signature) {
            (0, [3 | 5 | 7, _]) => {
                match self.assembly.add(command) {
                    Some(frame) => self.accept_frame(frame),
                    None => {
                        let mut should_ack = false;
                        if let Some(dropped) = self.assembly.take_dropped_ack() {
                            self.advance_received_packet(dropped);
                            should_ack = true;
                        }
                        if let Some((contiguous, count)) = self.assembly.contiguous_ack() {
                            let stride_reached = if self.acked_any {
                                seq_before(self.received_packet, contiguous)
                                    && contiguous.wrapping_sub(self.received_packet) >= 8
                            } else {
                                count >= 8
                            };
                            let time_reached = self.last_ack.elapsed() >= Duration::from_millis(60);
                            if (stride_reached || time_reached || should_ack)
                                && self.advance_received_packet(contiguous)
                            {
                                should_ack = true;
                            }
                        }
                        if should_ack
                            || (self.assembly.has_pending()
                                && self.last_ack.elapsed() >= Duration::from_millis(60))
                        {
                            self.acknowledge_media()?;
                        }
                        Ok(None)
                    }
                }
            }
            (0, [0, 0x70]) if command.len() >= 32 => {
                self.first_control.get_or_insert(Instant::now());
                self.received_control = LE16(&command[2..4]);
                self.acknowledge()?;
                let index = HEADER + 28;
                let word: [u8; 4] = message[index..index + 4].try_into().unwrap();
                message[index..index + 4].copy_from_slice(&u32::from_le_bytes(word).to_be_bytes());
                Ok(Some((0, message.split_off(index))))
            }
            (channel @ (0 | 1), [0x0a, 8]) if command.len() >= 10 => {
                let mut body = [0; 20];
                body[..4].copy_from_slice(&[0x0b, 0, 0x0b, 0]);
                body[8..10].copy_from_slice(&command[8..10]);
                self.send(channel, &body)?;
                Ok(None)
            }
            (1, [0, 7]) => {
                let mut body = [0; 28];
                body[..4].copy_from_slice(&[1, 0x0a, 0x0b, 0]);
                body[20] = 1;
                let _ = self.send(1, &body);
                Ok(None)
            }
            (1, [0, 0x20]) if command.len() >= 24 => {
                let mut body = [0; 64];
                body[..4].copy_from_slice(&[0, 0x21, 0x0b, 0]);
                body[16] = 36;
                body[20..24].copy_from_slice(&command[20..24]);
                body[33] = 1;
                body[35] = 1;
                body[36] = 1;
                body[40] = 4;
                body[44..48].copy_from_slice(&[0xfb, 7, 0x1f, 0]);
                body[58] = 3;
                body[60] = 1;
                // A reverse AV subscription belongs to this connected peer only.
                // Its failure cannot invalidate channel zero (the live picture).
                self.speaker.ready = self.send(1, &body).is_ok();
                Ok(None)
            }
            (5, _) if message.len() == 48 => {
                message[8] = 7;
                message[10] = 0x21;
                message[32] = 0x41;
                if let Some(relay) = &self.relay {
                    relay.wrap(&mut message);
                }
                self.send_packet(&message)?;
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    fn handle_legacy(&mut self, channel: u8, body: &[u8]) -> Result<Option<(u8, Vec<u8>)>> {
        if body.len() < 24 {
            return Ok(None);
        }
        match (channel, &body[..2]) {
            (0, [1, 3 | 4]) => Ok(self.legacy.frame(body).map(|packet| (2, packet))),
            (0, [0, 0x70]) if body.len() >= 28 => {
                let mut ack = [0; 24];
                ack[1] = 0x71;
                ack[2..6].copy_from_slice(&body[2..6]);
                ack[20..24].copy_from_slice(&body[20..24]);
                self.send(0, &ack)?;
                self.first_control.get_or_insert_with(Instant::now);
                let mut reply = u32::from_le_bytes(body[24..28].try_into().unwrap())
                    .to_be_bytes()
                    .to_vec();
                reply.extend_from_slice(&body[28..]);
                Ok(Some((0, reply)))
            }
            (0, [0, 0x71]) => {
                self.legacy_ack = Some(LE16(&body[4..6]));
                Ok(None)
            }
            (0, [0, 0x12]) => {
                let mut ack = [0; 44];
                ack[..4].copy_from_slice(&[0, 0x13, 0x0b, 0]);
                ack[16] = 20;
                let count = (body.len() - 24).min(20);
                ack[24..24 + count].copy_from_slice(&body[24..24 + count]);
                self.send(0, &ack)?;
                Ok(None)
            }
            (1, [0, 0]) if body.len() >= 56 => {
                let mut ack = [0; 56];
                ack[..4].copy_from_slice(&[0, 0x14, 0x0b, 0]);
                ack[16] = 32;
                ack[20..24].copy_from_slice(&body[20..24]);
                ack[24..].copy_from_slice(&body[body.len() - 32..]);
                self.send(1, &ack)?;
                let mut sync = [0; 36];
                sync[..4].copy_from_slice(&[0, 0x12, 0x0b, 0]);
                sync[16] = 12;
                sync[24] = 2;
                sync[28] = 1;
                sync[33] = 1;
                self.send(1, &sync)?;
                Ok(None)
            }
            (1, [0, 7 | 8]) => {
                let mut ack = [0; 28];
                ack[..4].copy_from_slice(&[1, if body[1] == 7 { 0x0a } else { 9 }, 0x0b, 0]);
                if body[1] == 7 {
                    ack[20] = 1;
                } else {
                    let count = (body.len() - 20).min(8);
                    ack[20..20 + count].copy_from_slice(&body[20..20 + count]);
                }
                self.send(1, &ack)?;
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    pub(super) fn start_dafang(
        &mut self,
        quality: u8,
        key: &[u8; 32],
        stop: &AtomicBool,
    ) -> Result<()> {
        let command = dafang_command(0xff07d5, &[u8::from(quality == 1)]);
        self.command(&super::encoded_payload(&command, key)?)?;
        let deadline = Instant::now() + Duration::from_secs(2);
        while self.legacy_ack != Some(self.control_seq) {
            if stop.load(Ordering::Acquire) {
                return Err(AppError::stale());
            }
            if Instant::now() >= deadline {
                return Err(err("videoCommandTimeout", "摄像机未确认开流画质。"));
            }
            let _ = self.next()?;
        }
        let command = dafang_command(0xff07d8, &[1, 1]);
        self.command(&super::encoded_payload(&command, key)?)
    }

    pub(super) fn version(&self) -> u8 {
        self.version
    }

    pub(super) fn timestamp(&self) -> u64 {
        epoch_ms()
    }

    pub(super) fn observe_codec(&mut self, codec: u32) {
        if matches!(codec, 4 | 5) {
            let now = Instant::now();
            self.first_video.get_or_insert(now);
            if self
                .last_video
                .is_none_or(|last| now.duration_since(last) > Duration::from_secs(2))
            {
                self.video_run_started = Some(now);
            }
            self.last_video = Some(now);
            self.video_only |= self
                .video_run_started
                .is_some_and(|start| now.duration_since(start) >= Duration::from_secs(10));
        } else if matches!(codec, 1024 | 1026 | 1027 | 1032) {
            self.seen_audio = true;
        }
    }

    pub(super) fn finish_stop(&mut self) {
        // The reference closes the socket; give the final request a bounded
        // chance to be acknowledged without retransmitting a command.
        let _ = self
            .socket
            .set_read_timeout(Some(Duration::from_millis(100)));
        let _ = self.next();
    }

    pub(super) fn received_bytes(&self) -> u64 {
        self.received_bytes
    }

    pub(super) fn diagnostics(&self, started: Instant, queue_drops: u64) -> MediaEvidence {
        MediaEvidence {
            transport: "udp",
            controls: None,
            network_packets: self.packets,
            reassembly_drops: self.assembly.discarded + self.legacy.discarded,
            queue_drops,
            first_packet_ms: self
                .first_packet
                .map(|t| t.saturating_duration_since(started).as_millis() as u64),
            protocol_id: Some(1),
            initial_vendor: None,
            remote_offer: None,
            cloud_read: None,
            tutk_version: Some(self.version),
            route: Some(self.network.route),
            lan_status: None,
            candidates_count: self.network.candidates_count,
            remote_eligibility: self.network.remote_eligibility,
            relay_status: self.network.relay_status,
            same_subnet: self.same_subnet,
            client_start_ms: self.client_start_ms,
            first_control_ms: self
                .first_control
                .map(|t| t.saturating_duration_since(started).as_millis() as u64),
            first_video_packet_ms: self
                .first_video
                .map(|t| t.saturating_duration_since(started).as_millis() as u64),
            reassembly_reordered: Some(self.assembly.reordered),
            video_only: if self.seen_audio {
                Some(false)
            } else {
                self.video_only.then_some(true)
            },
            ..MediaEvidence::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Write,
        process::{Command, Stdio},
    };

    fn bytes(hex: &str) -> Vec<u8> {
        assert_eq!(hex.len() % 2, 0);
        hex.as_bytes()
            .chunks_exact(2)
            .map(|chunk| u8::from_str_radix(std::str::from_utf8(chunk).unwrap(), 16).unwrap())
            .collect()
    }

    #[test]
    fn confirmed_cross_subnet_cannot_enter_udp_discovery() {
        let mut network = CameraNetworkEvidence::tutk();
        assert!(validate_discovery_route(&network).is_ok());
        network.same_subnet = Some(false);
        network.path = CameraNetworkPath::CrossSubnet;
        let error = validate_discovery_route(&network).unwrap_err();
        assert!(!error.retryable);
        assert_eq!(error.kind, "videoTutkRemoteUnavailable");
        let json = serde_json::to_value(super::super::connect::tutk_failure(error, network)).unwrap();
        assert_eq!(json["cameraDiagnostic"]["network"]["sameSubnet"], false);
        assert_eq!(json["cameraDiagnostic"]["network"]["targetReplies"], 0);
    }

    #[test]
    fn discovery_failures_distinguish_empty_udp_from_unrecognized_target_packets() {
        let mut network = CameraNetworkEvidence::tutk();
        assert_eq!(discovery_timeout(&network, true).kind, "videoConnectTimeout");
        network.udp_port_unreachable = true;
        assert_eq!(discovery_timeout(&network, true).kind, "videoNetwork");
        unrecognized(&mut network, 9, false);
        unrecognized(&mut network, 200, true);
        assert_eq!(network.unrecognized_lengths, [1, 0, 1, 0, 0]);
        assert_eq!(network.unidentified_headers, 1);
        assert_eq!(network.tutk_headers, 1);
        assert_eq!(discovery_timeout(&network, true).kind, "videoTutkDiscoveryMismatch");
    }

    #[test]
    fn target_udp_evidence_survives_unsupported_discovery_response() {
        let peer = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let target = peer.local_addr().unwrap();
        let fixture = std::thread::spawn(move || {
            let (_, client) = receive(&peer);
            peer.send_to(&[0xee; 7], client).unwrap();
            let mut reply = vec![0; 200];
            reply[..4].copy_from_slice(&[4, 2, 16, 2]);
            reply[4] = 184;
            reply[8..12].copy_from_slice(&[2, 6, 0x12, 0]);
            peer.send_to(&exchange_wire(&reply, false), client).unwrap();
        });
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let issue = Connection::dial(socket, target, "FIXTURE-UID", &AtomicBool::new(false))
            .err().expect("unsupported generation");
        fixture.join().unwrap();
        assert_eq!(issue.kind, "videoProtocolUnsupported");
        assert!(!issue.retryable);
        let json = serde_json::to_value(issue).unwrap();
        let info = &json["cameraDiagnostic"];
        assert_eq!(info["protocolId"], 1);
        assert_eq!(info["tutkVersion"], 16);
        assert_eq!(info["network"]["path"], "unknown");
        assert_eq!(info["network"]["phase"], "discovery");
        assert_eq!(info["network"]["targetReplies"], 2);
        assert_eq!(info["network"]["unrecognizedLengths"], serde_json::json!([1,0,0,0,0]));
        assert!(!json.to_string().contains("127.0.0.1"));
        assert!(!json.to_string().contains("FIXTURE-UID"));
    }

    #[test]
    fn matches_independent_reference_wire_vectors() {
        // Synthetic inputs encoded by unmodified go2rtc v1.10.0 TransCodePartial.
        for (plain, wire) in [
            (
                "04021902340000000106210000000000464958545552452d5549440000000000000000000000000000000000000000000000000006000303010203040506070801000000",
                "6e4c9d8c40d140ca3d2da82d00e7cada3baa89cc40d140ca6908bc8913b11efc6e2e8d8c40d040ca2d6d280c40e4cad84e0e9d8a44a1104a2d6e280c20e4fad861724268",
            ),
            (
                "0402190a0800000028041200000000000102030405060708",
                "4c6f8d0c40d040ca3d2da82dc0eecad8286976626a626f42",
            ),
            (
                "0402190a060001000704210000000000010203040506",
                "6e6c9dec40d140ca3d2ca82d20eecad8426a6276696f",
            ),
        ] {
            let plain = bytes(plain);
            let wire = bytes(wire);
            assert_eq!(exchange_wire(&plain, false), wire);
            assert_eq!(datagram(&wire), Some(plain));
        }
        assert!(datagram(&[0; 15]).is_none());
        assert!(datagram(&[0; 1501]).is_none());
    }

    pub(super) fn fragment(
        frame: u32,
        sequence: u16,
        count: u16,
        index: u16,
        last: bool,
        payload: &[u8],
    ) -> Vec<u8> {
        let offset = if last { 16 } else { 8 };
        let mut result = vec![0; offset + 20];
        result[0] = 7;
        result[1] = if last { 0x0d } else { 0 };
        result[offset + 2..offset + 4].copy_from_slice(&sequence.to_le_bytes());
        result[offset + 4..offset + 6].copy_from_slice(&count.to_le_bytes());
        result[offset + 6..offset + 8].copy_from_slice(&index.to_le_bytes());
        result[offset + 16..offset + 20].copy_from_slice(&frame.to_le_bytes());
        result.extend_from_slice(payload);
        result
    }

    #[test]
    fn reorders_deduplicates_and_accepts_last_alias_across_counter_rollover() {
        let mut assembly = Assembly::default();
        let first = fragment(u32::MAX, u16::MAX, 2, 0, false, &[0xaa; 50]);
        let last = fragment(u32::MAX, 0, 2, 0x20, true, &[0xbb; 32]);
        assert!(assembly.add(&last).is_none());
        assert!(assembly.add(&last).is_none());
        let (ack, frame) = assembly.add(&first).unwrap();
        assert_eq!(ack, 0);
        assert_eq!(&frame[..32], &[0xbb; 32]);
        assert_eq!(&frame[32..], &[0xaa; 50]);
        assert!(assembly.add(&first).is_none());
        assert_eq!(assembly.discarded, 2);

        let next = fragment(0, 1, 1, 0x20, true, &[0xcc; 41]);
        assert_eq!(assembly.add(&next).unwrap(), (1, vec![0xcc; 41]));
    }

    #[test]
    fn discards_bad_and_overlong_frames_and_continues_after_a_missing_piece() {
        let mut assembly = Assembly::default();
        assert!(assembly.add(&[7, 0]).is_none());
        assert!(assembly
            .add(&fragment(1, 0, u16::MAX, 0, false, &[1]))
            .is_none());
        assert!(assembly.add(&fragment(1, 0, 2, 1, false, &[1])).is_none());
        assert!(assembly.add(&fragment(1, 0, 2, 0, false, &[1])).is_none());
        let next = fragment(2, 2, 1, 0x20, true, &[2; 45]);
        assert!(assembly.add(&next).is_none());
        assert_eq!(assembly.ready(Instant::now() + REORDER_WAIT).unwrap(), (2, vec![2; 45]));
        assert!(assembly.discontinuity);
        assert_eq!(assembly.discarded, 4);
        assert!(assembly
            .add(&fragment(3, 3, 1, 0, true, &[0; MAX_FRAME + 1]))
            .is_none());
        assert!(assembly
            .add(&fragment(4, 4, 1, 0, true, &[0; 39]))
            .is_none());
        assert_eq!(assembly.discarded, 6);
    }

    #[test]
    fn holds_a_later_frame_without_acknowledging_the_missing_predecessor() {
        let mut assembly = Assembly::default();
        let now = Instant::now();
        assert!(assembly.add(&fragment(5, 10, 2, 0, false, &[0x11; 16])).is_none());
        assert!(assembly.add(&fragment(6, 12, 1, 0x20, true, &[0x33; 41])).is_none());
        assert!(assembly.next_sequence.is_none());
        assert!(assembly.add(&fragment(6, 12, 1, 0x20, true, &[0x33; 41])).is_none());
        let (ack, frame) = assembly.add(&fragment(5, 11, 2, 0x20, true, &[0x22; 32])).unwrap();
        assert_eq!(ack, 11);
        assert_eq!(&frame[..32], &[0x22; 32]);
        assert_eq!(assembly.ready(now).unwrap(), (12, vec![0x33; 41]));
        assert_eq!(assembly.reordered, 1);
        assert_eq!(assembly.discarded, 1);
        assert!(!assembly.discontinuity);
        assert_eq!(assembly.bytes, 0);
    }

    #[test]
    fn bounds_pending_frames_and_waits_for_a_hole_even_without_more_datagrams() {
        let mut assembly = Assembly::default();
        let now = Instant::now();
        let total = REORDER_FRAMES as u32 + 8;
        for frame in 1..=total {
            assembly.insert(&fragment(frame, frame as u16 * 2, 2, 0, false, &[0xaa; 90]), now);
            assert!(assembly.ready(now).is_none());
            assert!(assembly.pending.len() <= REORDER_FRAMES);
            assert!(assembly.bytes <= REORDER_BYTES);
        }
        let complete_seq = (total + 1) as u16 * 2;
        assembly.insert(&fragment(total + 1, complete_seq, 1, 0x20, true, &[0xcc; 41]), now);
        assert!(assembly.ready(now).is_none());
        assert_eq!(assembly.ready(now + REORDER_WAIT).unwrap(), (complete_seq, vec![0xcc; 41]));
        assert!(assembly.discontinuity);
        assert_eq!(assembly.discarded, u64::from(total));
        assert!(assembly.pending.is_empty());
    }

    #[test]
    fn interleaved_audio_frames_do_not_evict_inflight_video_frame() {
        let mut assembly = Assembly::default();
        let now = Instant::now();
        assembly.insert(&fragment(1, 10, 3, 0, false, &[0x11; 20]), now);
        assembly.insert(&fragment(1, 11, 3, 1, false, &[0x22; 20]), now);
        for offset in 0..8u32 {
            let frame = 2 + offset;
            let seq = 13 + offset as u16;
            assembly.insert(&fragment(frame, seq, 1, 0x20, true, &[0x44; 41]), now + Duration::from_millis(10));
            assert!(assembly.ready(now + Duration::from_millis(10)).is_none());
        }
        assembly.insert(&fragment(1, 12, 3, 0x20, true, &[0x33; 32]), now + Duration::from_millis(20));
        let (ack, video) = assembly.ready(now + Duration::from_millis(20)).unwrap();
        assert_eq!(ack, 12);
        assert_eq!(&video[..32], &[0x33; 32]);
        for offset in 0..8u16 {
            let (ack, audio) = assembly.ready(now + Duration::from_millis(20)).unwrap();
            assert_eq!(ack, 13 + offset);
            assert_eq!(audio, vec![0x44; 41]);
        }
        assert!(!assembly.discontinuity);
        assert_eq!(assembly.discarded, 0);
        assert!(assembly.pending.is_empty());
    }

    #[test]
    fn interleaved_video_and_audio_with_independent_frame_counters_reassemble_losslessly() {
        // Reproduces chuangmi.camera.v2 (TUTK/25): video (0x05/0x07) and audio (0x03)
        // maintain independent per-media frame indices in header[16..20] while sharing
        // one monotonic channel-0 fragment sequence number in header[2..4].
        let mut assembly = Assembly::default();
        let now = Instant::now();
        let mut seq = u16::MAX - 5;
        let mut video_frame = 0u32;
        let mut audio_frame = 0u32;
        let mut emitted = 0usize;

        let make_piece = |kind: u8, frame: u32, s: u16, count: u16, index: u16, last: bool, payload: &[u8]| {
            let mut p = fragment(frame, s, count, index, last, payload);
            p[0] = kind;
            p
        };

        // Include a 40-fragment HD keyframe (> 32 fragments, exercising index 32 non-final
        // vs wire_index 0x20 final) plus interleaved lower-numbered audio frames.
        for cycle in 0..10u32 {
            let count = if cycle == 0 { 40usize } else { 3usize };
            video_frame += 1;
            let mut chunks = Vec::new();
            for i in 0..count {
                let last = i + 1 == count;
                let wire_idx = if last { 0x20 } else { i as u16 };
                chunks.push(make_piece(
                    if cycle == 0 { 0x05 } else { 0x07 },
                    video_frame,
                    seq,
                    count as u16,
                    wire_idx,
                    last,
                    &[0x10 + (cycle as u8); 40],
                ));
                seq = seq.wrapping_add(1);
            }
            for chunk in &chunks {
                assembly.insert(chunk, now);
                while assembly.ready(now).is_some() {
                    emitted += 1;
                }
            }
            // Send 1 audio frame every 2 video frames so audio_frame lags far behind video_frame.
            if cycle % 2 == 1 {
                audio_frame += 1;
                assert!(audio_frame < video_frame);
                let audio = make_piece(0x03, audio_frame, seq, 1, 0x20, true, &[0xaa; 44]);
                seq = seq.wrapping_add(1);
                assembly.insert(&audio, now);
                while assembly.ready(now).is_some() {
                    emitted += 1;
                }
            }
        }
        assert_eq!(emitted, 15);
        assert_eq!(assembly.discarded, 0);
        assert_eq!(assembly.reordered, 0);
        assert!(!assembly.discontinuity);
        assert!(assembly.pending.is_empty());

        // Dropping a single incomplete audio (0x03) frame must NOT force a video discontinuity.
        let lost_audio = make_piece(0x03, audio_frame + 1, seq, 2, 0, false, &[0xaa; 20]);
        seq = seq.wrapping_add(2);
        let next_video = make_piece(0x07, video_frame + 1, seq, 1, 0x20, true, &[0x77; 44]);
        assembly.insert(&lost_audio, now);
        assembly.insert(&next_video, now);
        assert!(assembly.ready(now).is_none());
        let (ack, payload) = assembly.ready(now + REORDER_WAIT).unwrap();
        assert_eq!(ack, seq);
        assert_eq!(payload, vec![0x77; 44]);
        assert!(!assembly.discontinuity);
        assert_eq!(assembly.discarded, 1);
    }

    #[test]
    fn legacy_tutk18_assembly_reorders_and_deduplicates_fragments() {
        let mut legacy = LegacyAssembly::default();
        let (encrypted, header, _) = fixture_frame(7, 4, &[0x55; 260]);
        let payload_size = (encrypted.len() - header.len()) as u32;
        let parts: Vec<Vec<u8>> = encrypted
            .chunks(100)
            .enumerate()
            .map(|(index, part)| {
                let mut body = vec![0; 24];
                body[0] = 1;
                body[1] = 3;
                body[4..6].copy_from_slice(&7u16.to_le_bytes());
                body[8..12].copy_from_slice(&payload_size.to_le_bytes());
                body[12..14].copy_from_slice(&(index as u16).to_le_bytes());
                body[14..16].copy_from_slice(&(header.len() as u16).to_le_bytes());
                body.extend_from_slice(part);
                body
            })
            .collect();
        assert!(parts.len() >= 3);
        // Deliver out of order with a duplicate fragment.
        assert!(legacy.frame(&parts[2]).is_none());
        assert!(legacy.frame(&parts[2]).is_none());
        assert!(legacy.frame(&parts[0]).is_none());
        let remaining = &parts[1..parts.len()];
        let mut result = None;
        for (i, part) in remaining.iter().enumerate() {
            if i == 1 {
                continue;
            }
            if let Some(frame) = legacy.frame(part) {
                result = Some(frame);
            }
        }
        let frame = result.expect("reordered legacy TUTK/18 frame must assemble");
        assert_eq!(&frame[..32], &header);
        assert_eq!(legacy.discarded, 0);
    }

    #[test]
    fn initial_gap_is_not_an_ack_for_wrapped_sequence_zero() {
        let mut assembly = Assembly::default();
        let now = Instant::now();
        assembly.insert(&fragment(1, 0, 4, 1, false, &[0xaa; 40]), now);
        assert_eq!(assembly.contiguous_ack(), None);
        assembly.insert(&fragment(1, u16::MAX, 4, 0, false, &[0xaa; 40]), now);
        assert_eq!(assembly.contiguous_ack(), Some((0, 2)));
        assert!(seq_before(u16::MAX, 0));
    }

    #[test]
    fn large_keyframe_advances_contiguous_ack_and_expired_drop_exposes_ack() {
        let mut assembly = Assembly::default();
        let now = Instant::now();
        // 40-fragment keyframe starting at seq 100
        for i in 0..16u16 {
            let piece = fragment(1, 100 + i, 40, i, false, &[0xaa; 40]);
            assembly.insert(&piece, now);
            assert_eq!(assembly.contiguous_ack(), Some((100 + i, (i + 1) as usize)));
        }
        // Gap at index 16: fragment 17 must NOT advance contiguous_ack beyond 115
        assembly.insert(&fragment(1, 117, 40, 17, false, &[0xaa; 40]), now);
        assert_eq!(assembly.contiguous_ack(), Some((115, 16)));
        // Filling the gap jumps contiguous_ack across 16 and 17
        assembly.insert(&fragment(1, 116, 40, 16, false, &[0xaa; 40]), now);
        assert_eq!(assembly.contiguous_ack(), Some((117, 18)));
        // Expiring the incomplete frame produces dropped_ack = 139 (100 + 40 - 1)
        assert!(assembly.ready(now + REORDER_WAIT).is_none());
        assert_eq!(assembly.take_dropped_ack(), Some(139));
        assert!(assembly.discontinuity);
    }

    #[test]
    fn missed_predecessor_unblocks_the_next_keyframe_without_acking_holes() {
        let mut a = Assembly::default();
        let now = Instant::now();
        a.next_sequence = Some(65520);
        let origin = 65530u16;
        let piece = |i: u16| fragment(3, origin.wrapping_add(i), 96, i, i == 95, &[0x55; 70]);
        for i in (0..8).chain([9, 10]) {
            a.insert(&piece(i), now);
        }
        assert_eq!(a.contiguous_ack(), None);
        assert!(a.ready(now + Duration::from_millis(50)).is_none());
        assert_eq!(a.take_dropped_ack(), None);
        let retry = now + REORDER_WAIT;
        assert!(a.ready(retry).is_none());
        assert_eq!(a.take_dropped_ack(), Some(origin - 1));
        assert_eq!(a.contiguous_ack(), Some((1, 8)));
        a.insert(&piece(8), retry);
        assert_eq!(a.contiguous_ack(), Some((4, 11)));
        for i in 11..96 {
            a.insert(&piece(i), retry);
        }
        assert_eq!(a.ready(retry), Some((89, vec![0x55; 96 * 70])));
        assert!(a.discontinuity);
        assert_eq!((a.discarded, a.bytes, a.fragments), (0, 0, 0));

        a.insert(&fragment(4, 100, 3, 0, false, &[0; 40]), retry);
        assert!(a.ready(retry + REORDER_WAIT).is_none());
        assert_eq!(a.contiguous_ack(), Some((100, 1)));
        assert!(a.ready(retry + REORDER_WAIT * 2).is_none());
        assert!(!a.has_pending());
    }

    #[test]
    fn legacy_tutk18_survives_cross_frame_reorder_and_bad_audio_and_flags_drop_discontinuity() {
        let mut legacy = LegacyAssembly::default();
        let make_parts = |seq: u16, fill: u8| -> (Vec<Vec<u8>>, [u8; 32]) {
            let (encrypted, header, _) = fixture_frame(u32::from(seq), 4, &[fill; 160]);
            let payload_size = (encrypted.len() - header.len()) as u32;
            let parts = encrypted
                .chunks(100)
                .enumerate()
                .map(|(index, part)| {
                    let mut body = vec![0; 24];
                    body[0] = 1;
                    body[1] = 3;
                    body[4..6].copy_from_slice(&seq.to_le_bytes());
                    body[8..12].copy_from_slice(&payload_size.to_le_bytes());
                    body[12..14].copy_from_slice(&(index as u16).to_le_bytes());
                    body[14..16].copy_from_slice(&(header.len() as u16).to_le_bytes());
                    body.extend_from_slice(part);
                    body
                })
                .collect();
            (parts, header)
        };
        let (f1, h1) = make_parts(10, 0x11);
        let (f2, h2) = make_parts(11, 0x22);
        assert_eq!(f1.len(), 2);
        assert_eq!(f2.len(), 2);
        // Start frame 10, inject malformed audio, deliver all of frame 11 before finishing frame 10.
        assert!(legacy.frame(&f1[0]).is_none());
        let bad_audio = [1, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 32, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
        assert!(legacy.frame(&bad_audio).is_none());
        assert!(legacy.frame(&f2[0]).is_none());
        assert!(legacy.frame(&f2[1]).is_none());
        // Finishing frame 10 emits frame 10, then ready() emits frame 11 with zero discontinuity.
        let out1 = legacy.frame(&f1[1]).expect("frame 10 should complete");
        assert_eq!(&out1[..32], &h1);
        let out2 = legacy.ready().expect("frame 11 should drain right after frame 10");
        assert_eq!(&out2[..32], &h2);
        assert!(!legacy.discontinuity);

        let mut stalled = LegacyAssembly::default();
        for part in [&f1[0], &f2[0], &f2[1]] {
            assert!(stalled.frame(part).is_none());
        }
        let deadline = stalled.pending[0].since + REORDER_WAIT;
        assert!(stalled.ready_at(deadline - Duration::from_millis(1)).is_none());
        assert_eq!(&stalled.ready_at(deadline).unwrap()[..32], &h2);
        assert!(stalled.discontinuity);
        assert_eq!(stalled.discarded, 1);
        assert!(stalled.frame(&f1[1]).is_none());
        assert!(stalled.pending.is_empty());

        // Overflowing pending queue evicts the incomplete oldest frame and sets discontinuity.
        for seq in 12..=(12 + LEGACY_PENDING_FRAMES as u16) {
            let (parts, _) = make_parts(seq, 0x33);
            assert!(legacy.frame(&parts[0]).is_none());
        }
        assert!(legacy.discontinuity);
    }

    pub(super) fn packet(kind: u8, body: &[u8]) -> Vec<u8> {
        let mut packet = vec![0; HEADER];
        packet[..4].copy_from_slice(&[4, 2, 25, 10]);
        packet[4..6].copy_from_slice(&((body.len() + 12) as u16).to_le_bytes());
        packet[8] = kind;
        packet.extend_from_slice(body);
        packet
    }

    pub(super) fn receive(socket: &UdpSocket) -> (Vec<u8>, SocketAddr) {
        let mut raw = [0; 1501];
        let (length, source) = socket.recv_from(&mut raw).unwrap();
        (datagram(&raw[..length]).unwrap(), source)
    }

    #[test]
    fn cancellation_and_other_session_generations_do_not_start_media() {
        let peer = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = peer.local_addr().unwrap();
        peer.set_nonblocking(true).unwrap();
        let client = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let Err(cancelled) =
            Connection::dial(client, address, "FIXTURE-UID", &AtomicBool::new(true))
        else {
            panic!("cancelled handshake must terminate");
        };
        assert_eq!(cancelled.kind, AppError::stale().kind);
        assert_eq!(
            peer.recv_from(&mut [0; 1501]).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );

        peer.set_nonblocking(false).unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(6))).unwrap();
        let fixture = std::thread::spawn(move || {
            let (_, client) = receive(&peer);
            let mut response = packet(2, &[0; 172]);
            response[2] = 18;
            response[8..12].copy_from_slice(&[2, 6, 0x12, 0]);
            peer.send_to(&exchange_wire(&response, false), client)
                .unwrap();
        });
        let client = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let Err(unsupported) =
            Connection::dial(client, address, "FIXTURE-UID", &AtomicBool::new(false))
        else {
            panic!("Session 18 must not enter the Session 25 handshake");
        };
        fixture.join().unwrap();
        assert_eq!(unsupported.kind, "videoProtocolUnsupported");
        assert!(!unsupported.retryable);
    }

    #[test]
    fn loopback_dial_command_ack_and_media_after_handshake_deadline() {
        let started = Instant::now();
        let peer = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
        let address = peer.local_addr().unwrap();
        let fixture = std::thread::spawn(move || {
            let (request, client) = receive(&peer);
            assert_eq!(&request[16..27], b"FIXTURE-UID");
            assert_eq!(request[64], 1);
            let mut response = packet(2, &[0; 172]);
            response[8..12].copy_from_slice(&[2, 6, 0x12, 0]);
            peer.send_to(&exchange_wire(&response, false), client)
                .unwrap();
            assert_eq!(receive(&peer).0[64], 2);
            assert_eq!(&receive(&peer).0[52..56], b"Miss");
            assert_eq!(&receive(&peer).0[52..56], b"Miss");
            let mut ack = [0; 56];
            ack[1] = 0x14;
            peer.send_to(&exchange_wire(&packet(8, &ack), false), client)
                .unwrap();

            let request = receive(&peer).0;
            assert_eq!(&request[56..60], &0x100u32.to_le_bytes());
            assert_eq!(&request[60..], b"fixture-auth");
            let mut reply = vec![0; 28];
            reply[1] = 0x70;
            reply.extend_from_slice(&0x101u32.to_le_bytes());
            reply.extend_from_slice(br#"{"result":"success"}"#);
            peer.send_to(&exchange_wire(&packet(8, &reply), false), client)
                .unwrap();
            assert_eq!(receive(&peer).0[28], 9);

            std::thread::sleep(Duration::from_millis(5200).saturating_sub(started.elapsed()));
            let ping = bytes("0402190a0800000028041200000000000102030405060708");
            peer.send_to(&exchange_wire(&ping, false), client).unwrap();
            let pong = receive(&peer).0;
            assert_eq!((pong[8], pong[10]), (0x27, 0x21));

            let foreign = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let spoofed = fragment(2, 1, 1, 0x20, true, &[0xee; 48]);
            foreign
                .send_to(&exchange_wire(&packet(8, &spoofed), false), client)
                .unwrap();
            let input = fragment(1, 0, 1, 0x20, true, &[0xcc; 48]);
            peer.send_to(&exchange_wire(&packet(8, &input), false), client)
                .unwrap();
            assert_eq!(receive(&peer).0[28], 9);

            // Lose a full frame (1..=3), then model a sender that won't advance
            // its window until the receiver acknowledges the first eight pieces.
            let send_piece = |i: u16| {
                let part = fragment(3, 4 + i, 16, i, i == 15, &[i as u8; 70]);
                peer.send_to(&exchange_wire(&packet(8, &part), false), client)
                    .unwrap();
            };
            let wait_for_ack = |expected| {
                for _ in 0..32 {
                    let ack = receive(&peer).0;
                    assert_eq!(ack[28], 9);
                    let sequence = LE16(&ack[38..40]);
                    assert!(sequence <= expected, "ack crossed missing fragment");
                    if sequence == expected {
                        return;
                    }
                }
                panic!("media window did not advance to {expected}");
            };
            for i in (0..8).chain([9]) {
                send_piece(i);
            }
            wait_for_ack(11);
            for i in [8].into_iter().chain(10..16) {
                send_piece(i);
            }
            wait_for_ack(19);
        });
        let client = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut connection =
            Connection::dial(client, address, "FIXTURE-UID", &AtomicBool::new(false)).unwrap();
        let mut auth = 0x100u32.to_be_bytes().to_vec();
        auth.extend_from_slice(b"fixture-auth");
        connection.command(&auth).unwrap();
        let mut messages = Vec::new();
        while messages.len() < 3 && started.elapsed() < Duration::from_secs(8) {
            if let Some(message) = connection.next().unwrap() {
                messages.push(message);
            }
        }
        fixture.join().unwrap();
        assert_eq!(messages[0].0, 0);
        assert_eq!(&messages[0].1[..4], &0x101u32.to_be_bytes());
        assert_eq!(messages[1], (2, vec![0xcc; 48]));
        // Session 25 transmits the 32-byte header at the end of fragment 15.
        let mut recovered = vec![15; 32];
        recovered.extend((0..15).flat_map(|i| [i; 70]));
        recovered.extend([15; 38]);
        assert_eq!(messages[2], (2, recovered));
        assert!(connection.received_bytes() > 0);
        let stats = connection.diagnostics(started, 0);
        assert_eq!(stats.network_packets, 20);
        assert_eq!(stats.reassembly_drops, 0);
    }

    #[tokio::test]
    async fn signed_miss_authentication_and_first_control_follow_the_selected_transport() {
        use crate::camera::{
            authenticate, negotiate_with_host, session, tests::fixture_cloud, Protocol,
        };
        use crate::models::Device;
        use serde_json::json;

        for (model, fw, version) in [
            ("mijia.camera.v3", "4.1.8_0094", 25),
            ("chuangmi.camera.ipc019", "4.3.9_0448", 25),
            ("chuangmi.camera.v2", "4.0.9_0420", 25),
            ("chuangmi.camera.ipc009", "4.0.9_0409", 18),
            ("isa.camera.df3", "5.5.1_1025", 18),
            ("isa.camera.isc5c1", "5.6.0", 18),
        ] {
            let first_key = std::sync::Mutex::new(None);
            let fixture = fixture_cloud(move |endpoint, body| {
                assert_eq!(endpoint, "/v2/device/miss_get_vendor");
                let body = body.unwrap();
                assert_eq!(body["did"], "fixture");
                let public = body["app_pubkey"].as_str().unwrap();
                if let Some(first) = first_key.lock().unwrap().replace(public.to_owned()) {
                    assert_eq!(model, "mijia.camera.v3");
                    assert_ne!(public, first);
                    assert_eq!(body["support_vendors"], "TUTK_CS2");
                    assert_eq!(body["obsolete_tutk"], "0");
                } else {
                    assert_eq!(body["support_vendors"], "TUTK_CS2_MTP");
                    assert!(body.get("obsolete_tutk").is_none());
                    if model == "mijia.camera.v3" {
                        return Ok(json!({"vendor":{"vendor":6},"sign":"must-not-reuse"}));
                    }
                }
                Ok(
                    json!({"vendor":{"vendor":1,"vendor_params":{"p2p_id":"FIXTURE-UID"}},
                    "public_key":format!("09{}", "00".repeat(31)), "sign":"fixture-signature"}),
                )
            });
            let mut device: Device = serde_json::from_value(json!({
                "did":"fixture","model":model,"name":"fixture","roomId":"","roomName":"","online":true
            })).unwrap();
            device.firmware_version = Some(fw.into());
            let config = negotiate_with_host(&fixture, &device, Some(Ipv4Addr::LOCALHOST), &|| Ok(()))
                .await
                .unwrap();
            assert_eq!(config.protocol, Protocol::Tutk);
            assert_eq!(config.initial_vendor, (model == "mijia.camera.v3").then_some(6));
            let key = *config.miss().unwrap().key;
            let discovery = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            discovery
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            let peer = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            peer.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
            let address = discovery.local_addr().unwrap();
            let task = std::thread::spawn(move || {
                let (_, client) = receive(&discovery);
                let send = |packet: &[u8]| {
                    peer.send_to(&exchange_wire(packet, false), client).unwrap();
                };
                let mut answer = packet(2, &[0; 172]);
                answer[2] = version;
                answer[8..12].copy_from_slice(&[2, 6, 0x12, 0]);
                send(&answer);
                assert_eq!(receive(&peer).0[64], 2);
                assert_eq!(receive(&peer).0[28..32], [0, 0, 0x0b, 0]);
                assert_eq!(receive(&peer).0[28..32], [0, 0x20, 0x0b, 0]);
                let mut ack = [0; 56];
                ack[1] = 0x14;
                send(&packet(8, &ack));
                let prefix = if version == 18 { 24 } else { 28 };
                let (auth, _) = receive(&peer);
                assert_eq!(&auth[28 + prefix..32 + prefix], &0x100u32.to_le_bytes());
                let props: serde_json::Value =
                    serde_json::from_slice(&auth[32 + prefix..]).unwrap();
                assert_eq!(props["sign"], "fixture-signature");
                assert_eq!(props["public_key"].as_str().unwrap().len(), 64);
                let mut reply = vec![0; prefix];
                reply[1] = 0x70;
                reply.extend_from_slice(&0x101u32.to_le_bytes());
                reply.extend_from_slice(br#"{"result":"success"}"#);
                send(&packet(8, &reply));
                let (ack, _) = receive(&peer);
                if version == 18 && uses_dafang_start(model) {
                    assert_eq!(ack[28..30], [0, 0x71]);
                    for (index, expected) in [
                        (0, dafang_command(0xff07d5, &[1])),
                        (1, dafang_command(0xff07d8, &[1, 1])),
                    ] {
                        let (command, _) = receive(&peer);
                        let body = &command[28..];
                        assert_eq!(&body[24..28], &0x1001u32.to_le_bytes());
                        let plain = crate::camera::crypt(&body[36..], &key, &body[28..36]).unwrap();
                        assert_eq!(plain, expected, "command {index}");
                        let mut ack = [0; 24];
                        ack[1] = 0x71;
                        ack[4..6].copy_from_slice(&body[4..6]);
                        send(&packet(8, &ack));
                    }
                } else if version == 18 {
                    assert_eq!(ack[28..30], [0, 0x71]);
                    let (command, _) = receive(&peer);
                    let plain =
                        crate::camera::crypt(&command[64..], &key, &command[56..64]).unwrap();
                    assert_eq!(&plain[..4], &0x102u32.to_be_bytes());
                    assert_eq!(
                        serde_json::from_slice::<serde_json::Value>(&plain[4..]).unwrap()
                            ["enableaudio"],
                        1
                    );
                } else {
                    assert_eq!(ack[28], 9);
                    let (command, _) = receive(&peer);
                    let plain =
                        crate::camera::crypt(&command[68..], &key, &command[60..68]).unwrap();
                    assert_eq!(&plain[..4], &0x102u32.to_be_bytes());
                    assert_eq!(
                        serde_json::from_slice::<serde_json::Value>(&plain[4..]).unwrap()
                            ["enableaudio"],
                        1
                    );
                }
                // Exercise the exact dialect selected from model + firmware through
                // authentication, start and the first three encrypted media frames.
                let mut sequence = 65533;
                for frame in 1u32..=3 {
                    let nonce = u64::from(frame).to_le_bytes();
                    let mut media = nonce.to_vec();
                    media.extend(crate::camera::crypt(&[frame as u8; 160], &key, &nonce).unwrap());
                    let mut info = [0u8; FRAME_HEADER];
                    info[..4].copy_from_slice(&(media.len() as u32).to_le_bytes());
                    info[4..8].copy_from_slice(&4u32.to_le_bytes());
                    info[16..24].copy_from_slice(&(u64::from(frame) * 40).to_le_bytes());
                    media.extend(info);
                    if version == 18 {
                        let size = (media.len() - FRAME_HEADER) as u32;
                        for (index, part) in media.chunks(111).enumerate().rev() {
                            let mut body = vec![0; 24];
                            body[..2].copy_from_slice(&[1, 3]);
                            body[4..6].copy_from_slice(&(frame as u16).to_le_bytes());
                            body[8..12].copy_from_slice(&size.to_le_bytes());
                            body[12..14].copy_from_slice(&(index as u16).to_le_bytes());
                            body[14..16].copy_from_slice(&(FRAME_HEADER as u16).to_le_bytes());
                            body.extend_from_slice(part);
                            send(&packet(8, &body));
                        }
                    } else {
                        for part in fixture_fragments(&mut sequence, frame, &media).iter().rev() {
                            send(&packet(8, part));
                        }
                    }
                }
            });
            let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let stop = AtomicBool::new(false);
            let connection = Connection::discover(
                socket,
                address,
                "FIXTURE-UID",
                supports_miss18(model, Some(fw)),
                &stop,
                Some(true),
                |_, _| {},
            );
            let mut session = session::Connection::Tutk(connection.unwrap());
            let start = Instant::now();
            authenticate(&mut session, &config, &stop, Duration::from_secs(15)).unwrap();
            session
                .start_video(model, &json!({"videoquality":1,"enableaudio":1}), 1, &key, &stop)
                .unwrap();
            for frame in 1u64..=3 {
                let (channel, data) = loop {
                    assert!(start.elapsed() < Duration::from_secs(4), "{model} frame {frame}");
                    if let Some(pair) = session.next().unwrap() { break pair; }
                };
                assert_eq!(channel, 2);
                assert_eq!(data[16..24], (frame * 40).to_le_bytes());
                let plain = crate::camera::crypt(&data[40..], &key, &data[32..40]).unwrap();
                assert_eq!(plain, [frame as u8; 160]);
            }
            task.join().unwrap();
            let evidence = session.diagnostics(start, 0);
            assert_eq!(evidence.reassembly_drops, 0);
            assert_eq!(
                (
                    evidence.protocol_id,
                    evidence.tutk_version,
                    evidence.same_subnet
                ),
                (Some(1), Some(version), Some(true))
            );
            assert!(evidence.first_control_ms.is_some());
        }
    }

    #[test]
    fn remote_eligibility_requires_a_supported_region_firmware_and_uid() {
        let uid = "FIXTURE-UID";
        for (model, firmware) in [
            ("mijia.camera.v1", Some("3.5.8_0999")),
            ("mijia.camera.v3", Some("4.1.8_0094")),
            ("chuangmi.camera.ipc016", None),
            ("chuangmi.camera.ipc019", Some("4.3.9_0448")),
            ("chuangmi.camera.v2", Some("4.0.9")),
            ("chuangmi.camera.ipc009", Some("3.5.3_0399")),
            ("isa.camera.df3", Some("5.5.1_1025")),
            ("unknown.camera.sample", None),
        ] {
            assert_eq!(remote_eligibility("cn", model, firmware, uid), CameraTutkRemote::Eligible);
        }
        for (model, firmware) in [
            ("mijia.camera.v3", Some("3.5.1_0069")),
            ("mijia.camera.v3", None),
            ("chuangmi.camera.v2", Some("3.4.5")),
            ("chuangmi.camera.ipc009", Some("3.5.3_0398")),
        ] {
            assert_eq!(remote_eligibility("cn", model, firmware, uid), CameraTutkRemote::Firmware);
        }
        assert_eq!(remote_eligibility("us", "unknown.camera.sample", None, uid), CameraTutkRemote::Region);
        for uid in ["", "unaligned uid", "FIXTUREUID1234567890XX"] {
            assert_eq!(remote_eligibility("cn", "unknown.camera.sample", None, uid), CameraTutkRemote::PeerFormat);
        }
    }

    fn ffmpeg(arguments: &[&str], input: Option<&[u8]>) -> Vec<u8> {
        let mut tool = Command::new("ffmpeg");
        tool.args(["-hide_banner", "-loglevel", "error", "-xerror"])
            .args(arguments)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = tool.spawn().expect("local FFmpeg with libx264 and libx265");
        let output = std::thread::scope(|scope| {
            if let Some(input) = input {
                let mut stdin = child.stdin.take().unwrap();
                scope.spawn(move || stdin.write_all(input).unwrap());
            }
            child.wait_with_output().unwrap()
        });
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    }

    fn access_units(codec: u32, payload: &[u8]) -> Vec<&[u8]> {
        let mut starts = Vec::new();
        let mut position = 0;
        while position + 4 < payload.len() {
            let tail = &payload[position..];
            let prefix = if tail.starts_with(&[0, 0, 0, 1]) {
                4
            } else if tail.starts_with(&[0, 0, 1]) {
                3
            } else {
                0
            };
            if prefix == 0 {
                position += 1;
                continue;
            }
            let header = tail[prefix];
            let aud = if codec == 4 {
                header & 31 == 9
            } else {
                (header >> 1) & 63 == 35
            };
            if aud {
                starts.push(position);
            }
            position += prefix + 1;
        }
        assert_eq!(starts.first(), Some(&0));
        starts.push(payload.len());
        starts
            .windows(2)
            .map(|pair| &payload[pair[0]..pair[1]])
            .collect()
    }

    fn fixture_frame(frame: u32, codec: u32, content: &[u8]) -> (Vec<u8>, [u8; 32], [u8; 32]) {
        let timestamp = u64::from(frame) * 167;
        let key = [0x23; 32];
        let nonce = u64::from(frame).to_le_bytes();
        let mut encrypted = nonce.to_vec();
        encrypted.extend(super::super::crypt(content, &key, &nonce).unwrap());
        let mut header = [0u8; 32];
        header[..4].copy_from_slice(&(encrypted.len() as u32).to_le_bytes());
        header[4..8].copy_from_slice(&codec.to_le_bytes());
        header[16..24].copy_from_slice(&timestamp.to_le_bytes());
        encrypted.extend(header);
        (encrypted, header, key)
    }

    fn fixture_fragments(sequence: &mut u16, frame: u32, encrypted: &[u8]) -> Vec<Vec<u8>> {
        let count = encrypted.len().div_ceil(111);
        encrypted
            .chunks(111)
            .enumerate()
            .map(|(index, part)| {
                let last = index + 1 == count;
                let packet = fragment(
                    frame,
                    *sequence,
                    count as u16,
                    if last { 0x20 } else { index as u16 },
                    last,
                    part,
                );
                *sequence = sequence.wrapping_add(1);
                packet
            })
            .collect()
    }

    fn transfer_frame(
        assembly: &mut Assembly,
        legacy: &mut Option<LegacyAssembly>,
        sequence: &mut u16,
        frame: u32,
        codec: u32,
        content: &[u8],
    ) -> Vec<u8> {
        let (encrypted, header, key) = fixture_frame(frame, codec, content);
        if let Some(legacy) = legacy {
            if codec == 1027 {
                let mut body = vec![0; 24];
                body[..2].copy_from_slice(&[1, 4]);
                body[14..16].copy_from_slice(&(header.len() as u16).to_le_bytes());
                body.extend_from_slice(&header);
                body.extend_from_slice(&encrypted[..encrypted.len() - header.len()]);
                let data = legacy.frame(&body).unwrap();
                assert_eq!(&data[..32], &header);
                return super::super::crypt(&data[40..], &key, &data[32..40]).unwrap();
            }
            let payload_size = (encrypted.len() - header.len()) as u32;
            let data = encrypted
                .chunks(111)
                .enumerate()
                .find_map(|(index, part)| {
                    let mut body = vec![0, 0x03];
                    body.resize(24, 0);
                    body[0] = 1;
                    body[4..6].copy_from_slice(&(frame as u16).to_le_bytes());
                    body[8..12].copy_from_slice(&payload_size.to_le_bytes());
                    body[12..14].copy_from_slice(&(index as u16).to_le_bytes());
                    body[14..16].copy_from_slice(&(header.len() as u16).to_le_bytes());
                    body.extend_from_slice(part);
                    legacy.frame(&body)
                })
                .unwrap();
            assert_eq!(&data[..32], &header);
            return super::super::crypt(&data[40..], &key, &data[32..40]).unwrap();
        }
        let parts = fixture_fragments(sequence, frame, &encrypted);
        let (_, data) = parts
            .iter()
            .rev()
            .find_map(|piece| assembly.add(piece))
            .unwrap();
        assert_eq!(&data[..32], &header);
        super::super::crypt(&data[40..], &key, &data[32..40]).unwrap()
    }

    fn reordered_motion_gop(codec: u32, units: &[&[u8]], audio: Option<&[u8]>, drop_fragment: bool) -> Vec<u8> {
        let mut assembly = Assembly::default();
        let mut mux = super::super::ts::Mux::default();
        let mut sequence = u16::MAX - 2;
        let now = Instant::now();
        let mut waiting_keyframe = true;
        let mut ts = Vec::new();
        let mut pieces = Vec::new();
        for (i, unit) in units.iter().enumerate() {
            let frame = (2 * i + 1) as u32;
            let (encoded, _, _) = fixture_frame(frame, codec, unit);
            pieces.push(fixture_fragments(&mut sequence, frame, &encoded));
            if let Some(audio) = audio {
                let (encoded, _, _) = fixture_frame(frame + 1, 1027, &audio[160*i..160*(i+1)]);
                pieces.push(fixture_fragments(&mut sequence, frame + 1, &encoded));
            }
        }
        let mut elapsed = Duration::ZERO;
        for (i, pair) in pieces.chunks(2).enumerate() {
            let mut ingest = |packet: Option<&Vec<u8>>| {
                if let Some(packet) = packet {
                    assembly.insert(packet, now + elapsed);
                }
                while let Some((_, frame)) = assembly.ready(now + elapsed) {
                    if std::mem::take(&mut assembly.discontinuity) {
                        waiting_keyframe = true;
                    }
                    let id = u32::from_le_bytes(frame[4..8].try_into().unwrap());
                    let timestamp = u64::from_le_bytes(frame[16..24].try_into().unwrap());
                    let content = super::super::crypt(&frame[40..], &[0x23; 32], &frame[32..40]).unwrap();
                    if id == 1027 {
                        let index = (((timestamp / 167) as usize) - 2) / 2;
                        let expected = audio.unwrap();
                        assert_eq!(content, expected[160*index..160*(index+1)]);
                        continue;
                    }
                    let keyframe = super::super::mp4::has_keyframe(id, &content);
                    if waiting_keyframe && !keyframe { continue; }
                    waiting_keyframe = false;
                    ts.extend(mux.video(id, timestamp, &content, keyframe).unwrap());
                }
            };
            // Start the predecessor, then deliver its final fragment after
            // the following access unit has already completed.
            ingest(pair[0].first());
            if let Some(later) = pair.get(1) {
                for packet in later.iter().rev() { ingest(Some(packet)); }
            }
            for (index, packet) in pair[0].iter().enumerate().skip(1).rev() {
                if !(drop_fragment && i == 2 && index == 1) {
                    ingest(Some(packet));
                }
            }
            drop(ingest);
            elapsed += REORDER_WAIT + Duration::from_millis(1);
        }
        assert!(assembly.reordered > 0);
        if drop_fragment {
            assert!(assembly.discarded > 0);
        } else {
            assert_eq!(assembly.discarded, 0);
        }
        ts
    }

    #[test]
    #[ignore = "requires local FFmpeg with libx264 and libx265, no network or camera"]
    fn motion_gops_decode_every_frame_with_or_without_audio() {
        for (codec, format, encoder, options, parameters) in [
            (
                4,
                "h264",
                "libx264",
                "-x264-params",
                "aud=1:keyint=6:min-keyint=6:scenecut=0:bframes=0",
            ),
            (
                5,
                "hevc",
                "libx265",
                "-x265-params",
                "aud=1:keyint=6:min-keyint=6:scenecut=0:bframes=0:pools=none",
            ),
        ] {
            let raw = ffmpeg(
                &[
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=64x64:rate=6:duration=3",
                    "-c:v",
                    encoder,
                    options,
                    parameters,
                    "-bf",
                    "0",
                    "-threads",
                    "1",
                    "-f",
                    format,
                    "pipe:1",
                ],
                None,
            );
            let audio = ffmpeg(
                &[
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:sample_rate=8000:duration=0.4",
                    "-f",
                    "alaw",
                    "pipe:1",
                ],
                None,
            );
            let units = access_units(codec, &raw);
            assert_eq!(units.len(), 18);
            let keyframes: Vec<_> = units.iter().enumerate()
                .filter(|(_, unit)| super::super::mp4::has_keyframe(codec, unit))
                .map(|(index, _)| index).collect();
            assert_eq!(keyframes, [0, 6, 12]);
            let expected = frame_hashes(format, &raw);
            assert_eq!(expected.len(), 18);
            assert!(expected.windows(2).all(|pair| pair[0] != pair[1]));
            for audio in [None, Some(audio.as_slice())] {
                let reordered = reordered_motion_gop(codec, &units, audio, false);
                assert_eq!(frame_hashes("mpegts", &reordered), expected);
            }
            let dropped = reordered_motion_gop(codec, &units, Some(&audio), true);
            let mut expected_after_loss = expected[..2].to_vec();
            expected_after_loss.extend_from_slice(&expected[6..]);
            assert_eq!(frame_hashes("mpegts", &dropped), expected_after_loss);
            for (version, with_audio) in [(25, false), (25, true), (18, false), (18, true)] {
                if version == 18 && codec != 4 {
                    continue;
                }
                let mut assembly = Assembly::default();
                let mut legacy = (version == 18).then(LegacyAssembly::default);
                let mut mux = super::super::ts::Mux::default();
                let mut sequence = u16::MAX - 2;
                let mut frame = 0;
                let mut ts = Vec::new();
                for (index, unit) in units.iter().enumerate() {
                    frame += 1;
                    let payload = transfer_frame(
                        &mut assembly,
                        &mut legacy,
                        &mut sequence,
                        frame,
                        codec,
                        unit,
                    );
                    ts.extend(
                        mux.video(codec, index as u64 * 167, &payload, keyframes.contains(&index))
                            .unwrap(),
                    );
                    if with_audio {
                        frame += 1;
                        let samples = &audio[index * 160..(index + 1) * 160];
                        assert_eq!(
                            transfer_frame(
                                &mut assembly,
                                &mut legacy,
                                &mut sequence,
                                frame,
                                1027,
                                samples
                            ),
                            samples
                        );
                    }
                }
                assert_eq!(assembly.discarded, 0);
                assert!(legacy.is_none_or(|value| value.discarded == 0));
                assert_eq!(
                    frame_hashes("mpegts", &ts),
                    expected,
                    "{version}: {format}, audio={with_audio}"
                );
            }
        }
    }

    fn frame_hashes(format: &str, input: &[u8]) -> Vec<String> {
        let hashes = ffmpeg(
            &[
                "-f", format, "-i", "pipe:0", "-an", "-f", "framemd5", "pipe:1",
            ],
            Some(input),
        );
        String::from_utf8(hashes)
            .unwrap()
            .lines()
            .filter_map(|line| {
                (!line.starts_with('#')).then(|| line.rsplit(',').next().unwrap().trim().to_owned())
            })
            .collect()
    }
}
