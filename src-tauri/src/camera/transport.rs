//! Restricted CS2 LAN transport, derived from MIT go2rtc/Xiaomi Camera Viewer.
use super::{connect::LanStatus, err, Result};
use socket2::{Domain, Protocol, Socket as BoundSocket, Type};
use std::{
    collections::{BTreeMap, VecDeque},
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
enum Socket {
    Udp(UdpSocket, SocketAddr),
    Tcp(TcpStream, Vec<u8>),
}

/// Only the authenticated inventory supplies a destination. A matching subnet
/// permits discovery, but does not identify a camera on an overlapping LAN.
#[derive(Clone, Copy)]
pub(super) struct LocalTarget {
    address: SocketAddrV4,
    source: Ipv4Addr,
    #[cfg(windows)]
    interface: Option<super::lan::Interface>,
}

impl LocalTarget {
    pub(super) fn resolve(host: Option<Ipv4Addr>) -> std::result::Result<Self, LanStatus> {
        let host = host.filter(Ipv4Addr::is_private).ok_or(LanStatus::MissingHost)?;
        #[cfg(windows)]
        let interface = {
            let routes = super::lan::discover(host).ok_or(LanStatus::NoRoute)?;
            if !routes.same_subnet {
                return Err(LanStatus::OffSubnet);
            }
            if routes.ambiguous {
                return Err(LanStatus::Ambiguous);
            }
            routes.unique().ok_or(LanStatus::NoRoute)?
        };
        Ok(Self {
            address: SocketAddrV4::new(host, 32108),
            #[cfg(windows)]
            source: interface.source,
            #[cfg(windows)]
            interface: Some(interface),
            #[cfg(not(windows))]
            source: Ipv4Addr::UNSPECIFIED,
        })
    }

    fn send(self, socket: &UdpSocket, peer: SocketAddr, data: &[u8]) -> std::io::Result<()> {
        #[cfg(windows)]
        if let Some(interface) = self.interface {
            return interface.send_on_link(socket, *self.address.ip(), peer.port(), data);
        }
        socket.send_to(data, peer).map(|_| ())
    }

    fn tcp(self, peer: SocketAddr, timeout: Duration) -> std::io::Result<TcpStream> {
        let socket = BoundSocket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))?;
        socket.bind(&SocketAddr::from((self.source, 0)).into())?;
        socket.connect_timeout(&peer.into(), timeout)?;
        Ok(socket.into())
    }
}
// An invalid media message may be drained without decoding it. Never reserve
// its advertised length or search encrypted bytes for the next length prefix.
pub(super) const MEDIA_LIMIT: usize = 2 * 1024 * 1024;
const BUFFER_LIMIT: usize = 8 * 1024 * 1024;

#[derive(Default)]
struct Channel {
    skip_remaining: usize,
    sequence: u16,
    early: BTreeMap<u16, Vec<u8>>,
    early_bytes: usize,
    bytes: Vec<u8>,
    discarded: u64,
}
impl Channel {
    fn push(
        &mut self,
        sequence: Option<u16>,
        data: &[u8],
        output: &mut VecDeque<(u8, Vec<u8>)>,
        channel: u8,
    ) -> Result<()> {
        if let Some(sequence) = sequence {
            let delta = sequence.wrapping_sub(self.sequence) as i16;
            if delta < 0 || self.early.contains_key(&sequence) {
                self.discarded = self.discarded.saturating_add(1);
                return Ok(());
            }
            if delta > 0 {
                if self.early.len() >= 250 {
                    return Err(err("videoPacketLoss", "视频分包缺失，已停止会话。"));
                }
                if !self.early.contains_key(&sequence) {
                    if self.early_bytes + data.len() > 2 * 1024 * 1024 {
                        return Err(err("videoPacketLoss", "视频乱序缓冲超过限制。"));
                    }
                    self.early_bytes += data.len();
                    self.early.insert(sequence, data.to_vec());
                }
                return Ok(());
            }
            self.sequence = self.sequence.wrapping_add(1);
        }
        self.bytes.extend_from_slice(data);
        if sequence.is_some() {
            while let Some(next) = self.early.remove(&self.sequence) {
                self.early_bytes = self.early_bytes.saturating_sub(next.len());
                self.bytes.extend(next);
                self.sequence = self.sequence.wrapping_add(1);
            }
        }
        let buffer_limit = if channel == 1 { 20 * 1024 * 1024 + 65536 } else { BUFFER_LIMIT };
        if self.bytes.len() > buffer_limit {
            return Err(err("videoProtocol", "视频消息超过安全长度。"));
        }
        self.drain(output, channel)
    }
    // Reassembly may release hundreds of complete messages after one missing
    // fragment arrives. Leave them in the bounded channel and consume on demand.
    // A burst is not a broken connection, and encoded fragments must not be dropped.
    fn drain(&mut self, output: &mut VecDeque<(u8, Vec<u8>)>, channel: u8) -> Result<()> {
        if self.skip_remaining > 0 {
            let consumed = self.skip_remaining.min(self.bytes.len());
            self.bytes.drain(..consumed);
            self.skip_remaining -= consumed;
        }
        let limit = if channel == 1 { 20 * 1024 * 1024 } else { MEDIA_LIMIT };
        while self.bytes.len() >= 4 && output.is_empty() {
            let len = u32::from_be_bytes(self.bytes[..4].try_into().unwrap()) as usize;
            if channel == 2 && len > limit && len <= BUFFER_LIMIT - 4 {
                // Report the gap exactly once, even when the body spans many reads.
                let consumed = (4 + len).min(self.bytes.len());
                self.bytes.drain(..consumed);
                self.skip_remaining = 4 + len - consumed;
                self.discarded = self.discarded.saturating_add(1);
                return Err(super::oversized_media_packet());
            }
            if len > limit {
                return Err(err("videoProtocol", "视频消息长度无效。"));
            }
            if self.bytes.len() < len + 4 {
                break;
            }
            output.push_back((channel, self.bytes[4..len + 4].to_vec()));
            self.bytes.drain(..len + 4);
        }
        Ok(())
    }
}
pub struct Connection {
    socket: Socket,
    channels: [Channel; 3],
    output: VecDeque<(u8, Vec<u8>)>,
    sequence: [u16; 4],
    ping: Instant,
    retry: Option<(Vec<u8>, Instant, u8)>,
    retry_fatal: bool,
    received_bytes: u64,
    packets: u64,
    first_packet: Option<Instant>,
}
fn retryable(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::TimedOut
            | std::io::ErrorKind::WouldBlock
            | std::io::ErrorKind::Interrupted
    )
}
impl Connection {
    pub fn finish_stop(&mut self) {
        self.flush_command();
        for _ in 0..3 {
            let _ = self.send(&[0xf1, 0xf0, 0, 0]);
        }
    }
    pub fn flush_command(&mut self) {
        // Give the reliable channel time to acknowledge VideoStop before
        // closing its relay socket. Abrupt socket disposal can retain a stale
        // camera session and makes an immediate reopen fail.
        let deadline = Instant::now() + Duration::from_millis(1400);
        while self.retry.is_some() && Instant::now() < deadline {
            if self.next().is_err() {
                break;
            }
        }
    }
    pub fn from_relay((socket, peer): (UdpSocket, SocketAddr)) -> Result<Self> {
        socket
            .set_read_timeout(Some(Duration::from_millis(200)))
            .map_err(|_| super::AppError::protocol())?;
        Ok(Self {
            socket: Socket::Udp(socket, peer),
            channels: Default::default(),
            output: VecDeque::new(),
            sequence: [0; 4],
            ping: Instant::now(),
            retry: None,
            retry_fatal: true,
            received_bytes: 0,
            packets: 0,
            first_packet: None,
        })
    }
    pub(super) fn connect(
        target: LocalTarget,
        expected: Option<[u8; 20]>,
        budget: Duration,
        stop: &AtomicBool,
    ) -> Result<Self> {
        let udp = UdpSocket::bind((target.source, 0))
            .map_err(|_| err("videoNetwork", "无法创建视频连接。"))?;
        udp.set_read_timeout(Some(Duration::from_millis(100)))
            .map_err(|_| super::AppError::protocol())?;
        let mut peer = SocketAddr::V4(target.address);
        let mut request = vec![0xf1, 0x30, 0, 0];
        let deadline = Instant::now() + budget;
        let mut next_send = Instant::now();
        let mut probes = 0;
        let mut punched = false;
        let mut buffer = [0u8; 65535];
        let tcp = loop {
            if stop.load(Ordering::Acquire) {
                return Err(super::AppError::stale());
            }
            if Instant::now() > deadline {
                return Err(err(
                    "videoConnectTimeout",
                    "摄像机局域网连接超时。请确认电脑与摄像机处于同一网络。",
                ));
            }
            if Instant::now() >= next_send {
                target.send(&udp, peer, &request)
                    .map_err(|_| err("videoNetwork", "视频握手发送失败。"))?;
                // One directed discovery on the selected link only, after unicast.
                #[cfg(windows)]
                if !punched && probes == 1 {
                    if let Some(interface) = target.interface {
                        let _ = interface.send_discovery(&udp, target.address.port(), &request);
                    }
                }
                probes += 1;
                next_send = Instant::now() + if probes <= 2 {
                    Duration::from_millis(350)
                } else {
                    Duration::from_secs(1)
                };
            }
            match udp.recv_from(&mut buffer) {
                Ok((len, address))
                    if address.ip() == std::net::IpAddr::V4(*target.address.ip())
                        && len >= 16
                        && buffer[0] == 0xf1
                        && usize::from(u16::from_be_bytes([buffer[2], buffer[3]])) == len - 4 =>
                {
                    if !punched && buffer[1] == 0x41 {
                        if expected.is_some_and(|uid| buffer[..len].get(4..24) != Some(&uid[..])) {
                            return Err(err("videoLanMismatch", "局域网摄像机身份不匹配。"));
                        }
                        peer = address;
                        request = buffer[..len].to_vec();
                        punched = true;
                        next_send = Instant::now();
                    } else if punched && address == peer && matches!(buffer[1], 0x42 | 0x43) {
                        break buffer[1] == 0x43;
                    }
                }
                Ok(_) => {}
                Err(error) if retryable(&error) => {}
                Err(_) => return Err(err("videoNetwork", "视频握手读取失败。")),
            }
        };
        if stop.load(Ordering::Acquire) {
            return Err(super::AppError::stale());
        }
        let socket = if tcp {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let stream = target.tcp(peer, remaining.min(Duration::from_secs(3)))
                .map_err(|_| err("videoNetwork", "无法连接摄像机视频端口。"))?;
            stream
                .set_read_timeout(Some(Duration::from_millis(200)))
                .map_err(|_| super::AppError::protocol())?;
            stream
                .set_write_timeout(Some(Duration::from_secs(2)))
                .map_err(|_| super::AppError::protocol())?;
            Socket::Tcp(stream, Vec::new())
        } else {
            udp.set_read_timeout(Some(Duration::from_millis(200)))
                .map_err(|_| super::AppError::protocol())?;
            Socket::Udp(udp, peer)
        };
        Ok(Self {
            socket,
            channels: Default::default(),
            output: VecDeque::new(),
            sequence: [0; 4],
            ping: Instant::now(),
            retry: None,
            retry_fatal: true,
            received_bytes: 0,
            packets: 0,
            first_packet: None,
        })
    }
    fn send(&mut self, data: &[u8]) -> Result<()> {
        match &mut self.socket {
            Socket::Udp(socket, peer) => {
                socket
                    .send_to(data, *peer)
                    .map_err(|_| err("videoNetwork", "视频连接已中断。"))?;
            }
            Socket::Tcp(socket, _) => {
                let len = u16::try_from(data.len()).map_err(|_| super::AppError::protocol())?;
                let mut header = [0u8; 8];
                header[..2].copy_from_slice(&len.to_be_bytes());
                header[2] = 0x68;
                socket
                    .write_all(&header)
                    .and_then(|_| socket.write_all(data))
                    .map_err(|_| err("videoNetwork", "视频连接已中断。"))?;
            }
        }
        Ok(())
    }
    pub fn command(&mut self, data: &[u8]) -> Result<()> {
        self.write_channel(0, data, true)
    }
    pub fn control_command(&mut self, data: &[u8]) -> Result<()> {
        self.command(data)?;
        self.retry_fatal = false;
        Ok(())
    }
    pub fn write_channel(&mut self, channel: u8, data: &[u8], reliable: bool) -> Result<()> {
        if data.len() > 32000 || channel > 3 {
            return Err(super::AppError::protocol());
        }
        let mut packet = vec![0xf1, 0xd0];
        packet.extend_from_slice(&((data.len() + 8) as u16).to_be_bytes());
        packet.extend_from_slice(&[0xd1, channel]);
        packet.extend_from_slice(&self.sequence[channel as usize].to_be_bytes());
        self.sequence[channel as usize] = self.sequence[channel as usize].wrapping_add(1);
        packet.extend_from_slice(&(data.len() as u32).to_be_bytes());
        packet.extend_from_slice(data);
        self.send(&packet)?;
        if reliable && matches!(self.socket, Socket::Udp(..)) {
            self.retry = Some((packet, Instant::now(), 0));
            self.retry_fatal = true;
        }
        Ok(())
    }
    pub fn received_bytes(&self) -> u64 {
        self.received_bytes
    }
    pub(super) fn diagnostics(&self, started: Instant, queue_drops: u64) -> super::MediaEvidence {
        super::MediaEvidence {
            transport: if matches!(self.socket, Socket::Tcp(..)) { "tcp" } else { "udp" },
            network_packets: self.packets,
            reassembly_drops: self.channels.iter().map(|channel| channel.discarded).sum(),
            queue_drops,
            first_packet_ms: self.first_packet.map(|packet| packet.duration_since(started).as_millis() as u64),
            protocol_id: Some(4),
            ..super::MediaEvidence::default()
        }
    }
    pub fn set_talk_active(&self, active: bool) -> Result<()> {
        // A serialized 20ms microphone sender must not wait behind the normal
        // 200ms receive timeout when video packets temporarily stop arriving.
        let timeout = Some(Duration::from_millis(if active { 10 } else { 200 }));
        match &self.socket {
            Socket::Udp(socket, _) => socket.set_read_timeout(timeout),
            Socket::Tcp(socket, _) => socket.set_read_timeout(timeout),
        }
        .map_err(|_| super::AppError::protocol())
    }
    fn receive(&mut self) -> Result<Option<Vec<u8>>> {
        match &mut self.socket {
            Socket::Udp(socket, peer) => {
                let mut data = vec![0u8; 65535];
                match socket.recv_from(&mut data) {
                    Ok((len, address)) if address == *peer => {
                        self.received_bytes = self.received_bytes.saturating_add(len as u64);
                        data.truncate(len);
                        Ok(Some(data))
                    }
                    Ok(_) => Ok(None),
                    Err(error) if retryable(&error) => Ok(None),
                    Err(_) => Err(err("videoNetwork", "视频连接已中断。")),
                }
            }
            Socket::Tcp(socket, buffer) => {
                if buffer.len() < 8
                    || buffer.len()
                        < 8 + u16::from_be_bytes(buffer[..2].try_into().unwrap()) as usize
                {
                    let mut data = [0u8; 65535];
                    match socket.read(&mut data) {
                        Ok(0) => return Err(err("videoNetwork", "摄像机已关闭视频连接。")),
                        Ok(len) => {
                            self.received_bytes = self.received_bytes.saturating_add(len as u64);
                            buffer.extend_from_slice(&data[..len]);
                        }
                        Err(error) if retryable(&error) => return Ok(None),
                        Err(_) => return Err(err("videoNetwork", "视频连接已中断。")),
                    }
                }
                if buffer.len() < 8 {
                    return Ok(None);
                }
                let len = u16::from_be_bytes(buffer[..2].try_into().unwrap()) as usize;
                if len < 4 {
                    return Err(super::AppError::protocol());
                }
                if buffer.len() < 8 + len {
                    return Ok(None);
                }
                let packet = buffer[8..8 + len].to_vec();
                buffer.drain(..8 + len);
                Ok(Some(packet))
            }
        }
    }
    pub fn next(&mut self) -> Result<Option<(u8, Vec<u8>)>> {
        self.next_at(Instant::now())
    }

    fn next_at(&mut self, now: Instant) -> Result<Option<(u8, Vec<u8>)>> {
        // Send on UDP as well as TCP, including while media is queued.
        if now.duration_since(self.ping) >= Duration::from_secs(1) {
            self.send(&[0xf1, 0xe0, 0, 0])?;
            self.ping = now;
        }
        for (channel, buffer) in self.channels.iter_mut().enumerate() {
            buffer.drain(&mut self.output, channel as u8)?;
        }
        if let Some(message) = self.output.pop_front() {
            return Ok(Some(message));
        }
        if let Some((data, time, count)) = &self.retry {
            if time.elapsed() >= Duration::from_secs(1) {
                if *count >= 5 {
                    if self.retry_fatal {
                        return Err(err("videoCommandTimeout", "摄像机未确认视频请求。"));
                    }
                    self.retry = None;
                    return Ok(None);
                }
                let data = data.clone();
                let count = count + 1;
                self.send(&data)?;
                self.retry = Some((data, Instant::now(), count));
            }
        }
        let Some(packet) = self.receive()? else {
            return Ok(None);
        };
        if packet.len() < 4 || packet[0] != 0xf1 {
            return Err(super::AppError::protocol());
        }
        self.packets = self.packets.saturating_add(1);
        self.first_packet.get_or_insert(now);
        match packet[1] {
            0x28 => {
                if let Socket::Udp(socket, _) = &self.socket {
                    if let Ok(local) = socket.local_addr() {
                        if let Some(reply) = super::relay_list::link_reply(&packet[4..], local) {
                            self.send(&reply)?;
                        }
                    }
                }
            }
            0xe0 => self.send(&[0xf1, 0xe1, 0, 0])?,
            0xd1 => {
                if packet.len() >= 10
                    && self.retry.as_ref().is_some_and(|(data, _, _)| {
                        packet[5] == data[5] && packet[8..10] == data[6..8]
                    })
                {
                    self.retry = None;
                }
            }
            0xd0 => {
                if packet.len() < 8 || packet[4] != 0xd1 {
                    return Err(super::AppError::protocol());
                }
                let channel = packet[5];
                let seq = u16::from_be_bytes(packet[6..8].try_into().unwrap());
                let udp = matches!(self.socket, Socket::Udp(..));
                if udp {
                    self.send(&[0xf1, 0xd1, 0, 6, 0xd1, channel, 0, 1, packet[6], packet[7]])?;
                }
                if matches!(channel, 0..=2) {
                    self.channels[channel as usize].push(
                        if udp { Some(seq) } else { None },
                        &packet[8..],
                        &mut self.output,
                        channel,
                    )?;
                }
            }
            _ => {}
        }
        Ok(self.output.pop_front())
    }
}
impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.send(&[0xf1, 0xf0, 0, 0]);
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn local_fixture() -> (LocalTarget, UdpSocket) {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let target = LocalTarget {
            address: SocketAddrV4::new(Ipv4Addr::LOCALHOST, socket.local_addr().unwrap().port()),
            source: Ipv4Addr::LOCALHOST,
            #[cfg(windows)]
            interface: None,
        };
        (target, socket)
    }

    #[test]
    fn cs2_direct_validates_peer_then_retains_udp_and_tcp_support() {
        for tcp in [false, true] {
            let (target, socket) = local_fixture();
            let listener = tcp.then(|| std::net::TcpListener::bind(target.address).unwrap());
            let mock = std::thread::spawn(move || {
                let mut buffer = [0; 48];
                let (len, client) = socket.recv_from(&mut buffer).unwrap();
                assert_eq!(&buffer[..len], &[0xf1, 0x30, 0, 0]);
                let mut reply = [7; 24];
                reply[..4].copy_from_slice(&[0xf1, 0x41, 0, 20]);
                socket.send_to(&reply, client).unwrap();
                let (len, from) = socket.recv_from(&mut buffer).unwrap();
                assert_eq!(from, client);
                assert_eq!(&buffer[..len], &reply);
                // A packet from a different port cannot select the transport.
                let other = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
                reply[1] = if tcp { 0x42 } else { 0x43 };
                other.send_to(&reply, client).unwrap();
                reply[1] = if tcp { 0x43 } else { 0x42 };
                socket.send_to(&reply, client).unwrap();
            });
            let connection = Connection::connect(target, Some([7; 20]), Duration::from_secs(2), &AtomicBool::new(false)).unwrap();
            assert_eq!(matches!(connection.socket, Socket::Tcp(..)), tcp);
            mock.join().unwrap();
            drop(listener);
        }
    }

    #[test]
    fn cs2_wrong_camera_on_overlapping_lan_is_not_sent_authentication() {
        let (target, socket) = local_fixture();
        let mock = std::thread::spawn(move || {
            let mut buffer = [0; 48];
            let (_, client) = socket.recv_from(&mut buffer).unwrap();
            let mut reply = [9; 24];
            reply[..4].copy_from_slice(&[0xf1, 0x41, 0, 20]);
            socket.send_to(&reply, client).unwrap();
            socket.set_read_timeout(Some(Duration::from_millis(140))).unwrap();
            assert!(socket.recv_from(&mut buffer).is_err());
        });
        let error = Connection::connect(target, Some([7; 20]), Duration::from_secs(2), &AtomicBool::new(false)).err().unwrap();
        assert_eq!(error.kind, "videoLanMismatch");
        mock.join().unwrap();
    }

    #[test]
    fn cs2_local_attempt_is_bounded_and_only_accepts_inventory_private_ips() {
        for address in [None, Some(Ipv4Addr::LOCALHOST), Some(Ipv4Addr::BROADCAST), Some(Ipv4Addr::new(203, 0, 113, 1))] {
            assert!(matches!(LocalTarget::resolve(address), Err(LanStatus::MissingHost)));
        }
        let (target, _unresponsive) = local_fixture();
        let start = Instant::now();
        let error = Connection::connect(target, None, Duration::from_millis(120), &AtomicBool::new(false)).err().unwrap();
        assert_eq!(error.kind, "videoConnectTimeout");
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn burst_of_complete_messages_is_consumed_without_queue_overflow() {
        let mut channel = Channel::default();
        let mut output = VecDeque::new();
        let wire: Vec<u8> = (0..180u8).flat_map(|n| [0, 0, 0, 1, n]).collect();
        channel.push(Some(1), &wire[3..], &mut output, 2).unwrap();
        channel.push(Some(0), &wire[..3], &mut output, 2).unwrap();
        for expected in 0..180u8 {
            channel.drain(&mut output, 2).unwrap();
            assert_eq!(output.pop_front(), Some((2, vec![expected])));
        }
        assert!(channel.bytes.is_empty());
        assert!(channel.early.is_empty());
    }
    #[test]
    fn a_missing_control_transport_ack_does_not_kill_live_video() {
        let peer = UdpSocket::bind("127.0.0.1:0").unwrap();
        let client = UdpSocket::bind("127.0.0.1:0").unwrap();
        let mut c = Connection::from_relay((client, peer.local_addr().unwrap())).unwrap();
        c.control_command(&[0, 0, 1, 9]).unwrap();
        c.retry.as_mut().unwrap().1 = Instant::now() - Duration::from_secs(2);
        c.retry.as_mut().unwrap().2 = 5;
        assert!(c.next().unwrap().is_none());
        assert!(c.retry.is_none());
        c.command(&[0, 0, 1, 2]).unwrap();
        c.retry.as_mut().unwrap().1 = Instant::now() - Duration::from_secs(2);
        c.retry.as_mut().unwrap().2 = 5;
        assert!(c.next().is_err());
    }
    #[test]
    fn udp_keepalive_runs_at_one_second_without_displacing_media_or_ack() {
        let peer = UdpSocket::bind("127.0.0.1:0").unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let client = UdpSocket::bind("127.0.0.1:0").unwrap();
        let client_addr = client.local_addr().unwrap();
        let mut conn = Connection::from_relay((client, peer.local_addr().unwrap())).unwrap();
        let start = conn.ping;
        let mut read = [0; 32];
        let frame = [0xf1, 0xd0, 0, 9, 0xd1, 2, 0, 0, 0, 0, 0, 1, 42];
        peer.send_to(&frame, client_addr).unwrap();
        assert_eq!(conn.next_at(start + Duration::from_millis(999)).unwrap(), Some((2, vec![42])));
        let (n, _) = peer.recv_from(&mut read).unwrap();
        assert_eq!(&read[..n], &[0xf1, 0xd1, 0, 6, 0xd1, 2, 0, 1, 0, 0]);

        for offset in (1..=12).map(|second| second * 1000) {
            conn.output.push_back((2, vec![43]));
            assert_eq!(conn.next_at(start + Duration::from_millis(offset)).unwrap(), Some((2, vec![43])));
            let (n, _) = peer.recv_from(&mut read).unwrap();
            assert_eq!(&read[..n], &[0xf1, 0xe0, 0, 0]);
        }
        assert!(conn.retry.is_none());
        drop(conn);
        let (n, _) = peer.recv_from(&mut read).unwrap();
        assert_eq!(&read[..n], &[0xf1, 0xf0, 0, 0]);
    }

    #[test]
    fn the_tcp_keepalive_keeps_its_existing_length_header() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = udp.local_addr().unwrap();
        let mut connection = Connection::from_relay((udp, addr)).unwrap();
        connection.socket = Socket::Tcp(client, Vec::new());
        connection.output.push_back((2, vec![42]));
        let now = connection.ping + Duration::from_secs(1);
        assert_eq!(connection.next_at(now).unwrap(), Some((2, vec![42])));
        let mut received = [0; 12];
        peer.read_exact(&mut received).unwrap();
        assert_eq!(received, [0, 4, 0x68, 0, 0, 0, 0, 0, 0xf1, 0xe0, 0, 0]);
    }

    #[test]
    fn stop_is_acknowledged_before_repeated_close() {
        let peer = UdpSocket::bind("127.0.0.1:0").unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let client = UdpSocket::bind("127.0.0.1:0").unwrap();
        let address = peer.local_addr().unwrap();
        let mock = std::thread::spawn(move || {
            let mut packet = [0u8; 2048];
            let (len, from) = peer.recv_from(&mut packet).unwrap();
            assert!(len >= 12);
            assert_eq!(packet[1], 0xd0);
            let ack = [
                0xf1, 0xd1, 0, 6, 0xd1, packet[5], 0, 1, packet[6], packet[7],
            ];
            peer.send_to(&ack, from).unwrap();
            for _ in 0..3 {
                let (len, _) = peer.recv_from(&mut packet).unwrap();
                assert_eq!(&packet[..len], &[0xf1, 0xf0, 0, 0]);
            }
        });
        let mut connection = Connection::from_relay((client, address)).unwrap();
        connection.command(&0x103u32.to_be_bytes()).unwrap();
        connection.finish_stop();
        assert!(connection.retry.is_none());
        mock.join().unwrap();
    }
    #[test]
    fn reordered_fragmented_length_prefix_and_duplicates() {
        let mut channel = Channel::default();
        let mut out = VecDeque::new();
        channel.push(Some(1), &[3, 1, 2, 3], &mut out, 2).unwrap();
        assert!(out.is_empty());
        channel.push(Some(0), &[0, 0, 0], &mut out, 2).unwrap();
        assert_eq!(out.pop_front(), Some((2, vec![1, 2, 3])));
        channel.push(Some(1), &[3, 1, 2, 3], &mut out, 2).unwrap();
        assert!(out.is_empty());
    }
    #[test]
    fn oversized_media_is_drained_once_across_fragment_boundaries() {
        let mut c = Channel::default();
        let mut output = VecDeque::new();
        let n = MEDIA_LIMIT + 1;
        let length = (n as u32).to_be_bytes();
        c.push(Some(1), &length[2..], &mut output, 2).unwrap();
        let err = c.push(Some(0), &length[..2], &mut output, 2).unwrap_err();
        assert_eq!(err.kind, "videoMediaPacketTooLarge");
        assert_eq!(c.skip_remaining, n);
        for i in 2..34 {
            c.push(Some(i), &[0xff; 65536], &mut output, 2).unwrap();
            assert!(c.bytes.is_empty() && output.is_empty());
        }
        c.push(Some(34), &[0xff, 0,0,0,2, 5,6], &mut output, 2).unwrap();
        assert_eq!(output.pop_front(), Some((2, vec![5,6])));
        assert_eq!((c.skip_remaining, c.discarded), (0, 1));
    }

    #[test]
    fn limits_are_enforced_per_channel_and_exact_media_limit_is_accepted() {
        let mut output = VecDeque::new();
        let mut c = Channel::default();
        for (channel, len) in [(0, MEDIA_LIMIT+1), (2, BUFFER_LIMIT), (1, 20*1024*1024+1)] {
            let error = Channel::default().push(None, &(len as u32).to_be_bytes(), &mut output, channel).unwrap_err();
            assert_eq!(error.kind, "videoProtocol");
        }
        let mut wire = (MEDIA_LIMIT as u32).to_be_bytes().to_vec();
        wire.resize(4 + MEDIA_LIMIT, 42);
        c.push(None, &wire, &mut output, 2).unwrap();
        assert_eq!(output.pop_front().unwrap().1.len(), MEDIA_LIMIT);
        wire[..4].copy_from_slice(&((MEDIA_LIMIT + 1) as u32).to_be_bytes());
        wire.extend([1, 0,0,0,1, 7]);
        assert_eq!(c.push(None, &wire, &mut output, 2).unwrap_err().kind, "videoMediaPacketTooLarge");
        c.drain(&mut output, 2).unwrap();
        assert_eq!(output.pop_front(), Some((2, vec![7])));
    }

    #[test]
    fn rejects_unbounded_message() {
        assert!(Channel::default()
            .push(None, &[0xff, 0xff, 0xff, 0xff], &mut VecDeque::new(), 2)
            .is_err());
    }
}
