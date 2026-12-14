//! One UDP socket from regional directory lookup through the signed MISS session.
//! The directory and rendezvous replies only supply candidates. Neither can
//! authorize playback, select a control profile, or redirect a signed command.
use super::*;
use crate::error::CameraRemoteProbe;
use ring::rand::{SecureRandom, SystemRandom};

mod directory;
mod relay;
pub(super) use relay::Relay;

const MAX_CANDIDATES: usize = 3;

fn unavailable() -> AppError {
    err("videoTutkRemoteUnavailable", "摄像机 TUTK 远程连接未建立。")
}

fn public_peer(ip: Ipv4Addr) -> bool {
    !ip.is_private()
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.is_documentation()
        && !ip.is_multicast()
        && !matches!(
            ip.octets(),
            [0 | 240..=255, ..]
                | [100, 64..=127, ..]
                | [192, 0, 0, _]
                | [192, 88, 99, _]
                | [198, 18..=19, ..]
                | [168, 63, 129, 16]
        )
}

fn candidate(bytes: &[u8]) -> Option<SocketAddr> {
    let ip = Ipv4Addr::from(<[u8; 4]>::try_from(bytes.get(4..8)?).ok()?);
    let port = u16::from_be_bytes(bytes.get(2..4)?.try_into().ok()?);
    if port < 1024 || !(public_peer(ip) || (cfg!(test) && ip == Ipv4Addr::LOCALHOST)) {
        return None;
    }
    Some((ip, port).into())
}

fn io_category(error: &io::Error) -> &'static str {
    use io::ErrorKind::*;
    match error.kind() {
        PermissionDenied => "permissionDenied",
        NetworkUnreachable | HostUnreachable | AddrNotAvailable | NetworkDown => "unreachable",
        ConnectionRefused | ConnectionReset => "portUnreachable",
        TimedOut | WouldBlock => "timeout",
        _ => "other",
    }
}

fn setup_failure(
    network: &mut CameraNetworkEvidence,
    reason: &'static str,
    error: Option<io::Error>,
) -> AppError {
    network.remote_probe = Some(CameraRemoteProbe {
        setup_error: Some(reason),
        io_error: error.as_ref().map(io_category),
        ..CameraRemoteProbe::default()
    });
    unavailable()
}

fn remote_reply(bytes: &[u8]) -> Option<Vec<u8>> {
    decode_datagram(bytes, true)
}

struct Attempt<'a> {
    uid: [u8; REMOTE_UID_BYTES],
    sid: [u8; 8],
    stop: &'a AtomicBool,
}

impl Attempt<'_> {
    fn check(&self) -> Result<()> {
        if self.stop.load(Ordering::Acquire) {
            Err(AppError::stale())
        } else {
            Ok(())
        }
    }

    fn request<const N: usize>(&self, kind: [u8; 3]) -> Vec<u8> {
        let mut data = [0; N];
        data[..4].copy_from_slice(&[4, 2, 25, 2]);
        data[4..6].copy_from_slice(&((N - 16) as u16).to_le_bytes());
        data[8..11].copy_from_slice(&kind);
        data[16..36].copy_from_slice(&self.uid);
        match N {
            54 => data[52] = 6,
            112 => {
                data[100..108].copy_from_slice(&self.sid);
                data[108] = 2;
            }
            44 | 52 => {
                data[36..44].copy_from_slice(&self.sid);
                if N == 52 {
                    data[48..].copy_from_slice(&[6, 0, 3, 3]);
                }
            }
            _ => unreachable!(),
        }
        exchange_wire(&data, false)
    }

    // QueryDeviceInfo response. The independently encoded item lengths are
    // little endian. The nested IPv4 ports are in network byte order.
    fn directory(&self, message: &[u8]) -> Option<Vec<SocketAddr>> {
        if message.get(8..10)? != [8, 16] || message.get(16..36)? != self.uid {
            return None;
        }
        let count = LE16(message.get(70..72)?);
        if !(1..=32).contains(&count) {
            return None;
        }
        let mut rest = message.get(72..)?;
        let mut candidates = Vec::new();
        for _ in 0..count {
            let header = rest.get(..4)?;
            let len = usize::from(LE16(&header[2..]));
            let body = rest.get(4..4 + len)?;
            rest = &rest[4 + len..];
            if header[0] != 2 {
                continue;
            }
            if len == 0 || len % 16 != 0 {
                return None;
            }
            for entry in body.chunks_exact(16) {
                if let Some(addr) = candidate(entry) {
                    if candidates.len() < MAX_CANDIDATES && !candidates.contains(&addr) {
                        candidates.push(addr);
                    }
                }
            }
        }
        (!candidates.is_empty()).then_some(candidates)
    }

    fn rendezvous(&self, message: &[u8]) -> Option<SocketAddr> {
        if message.get(8..11)? != [1, 3, 0x43] || message.get(16..36)? != self.uid {
            return None;
        }
        // Extended replies include the session ID after the connection records.
        if message.len() > 116 && message.get(116..124)? != self.sid {
            return None;
        }
        candidate(message.get(36..)?)
    }

    fn peer(&self, message: &[u8]) -> Option<u8> {
        if message.get(8..11)? != [4, 4, 0x33]
            || message.get(16..36)? != self.uid
            || message.get(36..44)? != self.sid
        {
            return None;
        }
        Some(message[2])
    }

    fn exchange<T>(
        &self,
        socket: &UdpSocket,
        destinations: &[SocketAddr],
        packet: &[u8],
        deadline: Instant,
        network: &mut CameraNetworkEvidence,
        mut accept: impl FnMut(&[u8], SocketAddr) -> Option<T>,
    ) -> Result<T> {
        // Report only the failing stage, never LAN or earlier successful replies.
        *network = CameraNetworkEvidence {
            route: network.route,
            directory_source: network.directory_source,
            directory_count: network.directory_count,
            direct_phase: network.direct_phase,
            relay_status: network.relay_status,
            remote_eligibility: network.remote_eligibility,
            phase: network.phase,
            path: network.path,
            same_subnet: network.same_subnet,
            candidates_count: network.candidates_count,
            health: std::mem::take(&mut network.health),
            ..CameraNetworkEvidence::tutk()
        };
        let mut raw = [0; 1501];
        let started = Instant::now();
        let mut next = started;
        let mut rounds = 0;
        let mut probe = CameraRemoteProbe::default();
        loop {
            self.check()?;
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            if now >= next && rounds < 3 {
                // The client never sends an action here. Only repeat idempotent
                // directory and connection negotiations with the same session ID.
                for addr in destinations {
                    self.check()?;
                    if cfg!(test) && !addr.ip().is_loopback() {
                        return Err(unavailable());
                    }
                    match socket.send_to(packet, addr) {
                        Ok(_) => probe.sent += 1,
                        Err(e) => {
                            probe.send_errors += 1;
                            probe.io_error = Some(io_category(&e));
                        }
                    }
                }
                rounds += 1;
                next = now + Duration::from_millis(550);
            }
            match socket.recv_from(&mut raw) {
                Ok((len, source)) if destinations.contains(&source) => {
                    network.target_replies = network.target_replies.saturating_add(1);
                    let Some(message) = remote_reply(&raw[..len]) else {
                        unrecognized(network, len, false);
                        continue;
                    };
                    if message[3] & 1 != 0 {
                        probe.prefix_replies = probe.prefix_replies.saturating_add(1);
                    }
                    if message.get(16..36) == Some(self.uid.as_slice()) {
                        probe.matching_replies = probe.matching_replies.saturating_add(1);
                    }
                    // Explicit refusal and sleep notifications are terminal. Never
                    // contact a different service to get around either response.
                    if message.get(16..36) == Some(&self.uid[..]) {
                        match &message[8..10] {
                            [0x2e, 2] if message.len() >= 40 => {
                                return Err(err("videoAuthRejected", "摄像机拒绝了本次视频会话。"))
                            }
                            [0x29, 2] if message.len() >= 40 => {
                                return Err(AppError::new("cameraOff", "摄像机休眠中", false))
                            }
                            [0x27, 2] => {
                                return Err(AppError::new("offline", "摄像机离线。", false))
                            }
                            _ => {}
                        }
                    }
                    if let Some(reply) = accept(&message, source) {
                        self.check()?;
                        return Ok(reply);
                    }
                    if !matches!(
                        network.phase,
                        CameraTransportPhase::RelayRequest | CameraTransportPhase::RelaySession
                    ) || !matches!(self.decision(&message), Some(-7 | 0))
                    {
                        unrecognized(network, len, true);
                    }
                }
                Ok((_, source)) => {
                    // Count alternate ports but never use them to redirect this session.
                    let counter = if destinations.iter().any(|addr| addr.ip() == source.ip()) {
                        &mut probe.changed_ports
                    } else {
                        &mut probe.other_sources
                    };
                    *counter = counter.saturating_add(1);
                }
                Err(e) if is_timeout(&e) => {}
                Err(e) => {
                    probe.receive_errors = probe.receive_errors.saturating_add(1);
                    probe.io_error = Some(io_category(&e));
                    // A port error from one directory does not rule out the other.
                    if !matches!(
                        e.kind(),
                        io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionRefused
                    ) {
                        break;
                    }
                    network.udp_port_unreachable = true;
                }
            }
        }
        probe.elapsed_ms = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
        network.remote_probe = Some(probe);
        Err(unavailable())
    }

    fn connect(
        &self,
        socket: UdpSocket,
        masters: &[SocketAddr],
        dialect: Dialect<'_>,
        network: &mut CameraNetworkEvidence,
    ) -> Result<Connection> {
        socket
            .set_read_timeout(Some(Duration::from_millis(80)))
            .and_then(|()| socket.set_write_timeout(Some(Duration::from_millis(100))))
            .map_err(|e| setup_failure(network, "socket", Some(e)))?;
        let began = Instant::now();
        let nodes = self.exchange(
            &socket,
            masters,
            &self.request::<54>([7, 16, 0x18]),
            began + Duration::from_millis(1500),
            network,
            |b, _| self.directory(b),
        )?;
        network.phase = CameraTransportPhase::Rendezvous;
        network.candidates_count = Some(nodes.len() as u8);
        let mut relay_node = nodes[0];
        let direct = self
            .exchange(
                &socket,
                &nodes,
                &self.request::<112>([3, 2, 0x34]),
                Instant::now() + Duration::from_millis(1600),
                network,
                |b, from| self.rendezvous(b).map(|peer| (peer, from)),
            )
            .and_then(|(peer, node)| {
                relay_node = node;
                network.phase = CameraTransportPhase::Punch;
                self.exchange(
                    &socket,
                    &[peer],
                    &self.request::<44>([2, 4, 0x33]),
                    Instant::now() + Duration::from_millis(1900),
                    network,
                    |b, _| self.peer(b).map(|version| (peer, version)),
                )
            });
        let (peer, version, relay) = match direct {
            Ok((peer, version)) => (peer, version, None),
            Err(error) if error.kind == "videoTutkRemoteUnavailable"
                && network.target_replies == 0 && network.unrecognized_replies == 0 => {
                self.check()?;
                let relay = self.relay(&socket, relay_node, network)?;
                (relay.node(), 25, Some(relay))
            }
            Err(error) => return Err(error),
        };
        network.observed_version = Some(version);
        if !dialect.accepts(version, relay.is_some()) {
            return Err(err(
                "videoProtocolUnsupported",
                "此 TUTK 会话代际尚未接入。",
            ));
        }
        self.check()?;
        network.phase = CameraTransportPhase::Handshake;
        socket
            .connect(peer)
            .map_err(|_| connection_error("videoNetwork"))?;
        self.check()?;
        if let Some(route) = &relay {
            route.ack(&socket, &self.uid)?;
        } else {
            socket
                .send(&self.request::<52>([4, 4, 0x33]))
                .map_err(|_| connection_error("videoNetwork"))?;
        }
        let mut connection = Connection::start_peer(
            socket,
            self.sid,
            version,
            dialect,
            network.same_subnet,
            self.stop,
            Instant::now() + Duration::from_secs(3),
            relay,
        )?;
        connection.network = network.clone();
        Ok(connection)
    }
}

impl Connection {
    pub(in crate::camera) fn remote(
        uid: &str,
        local: CameraNetworkEvidence,
        dialect: Dialect<'_>,
        stop: &AtomicBool,
    ) -> Result<Self> {
        let mut network = CameraNetworkEvidence {
            route: "punch",
            phase: CameraTransportPhase::Directory,
            path: local.path,
            same_subnet: local.same_subnet,
            health: local.health,
            remote_eligibility: local.remote_eligibility,
            ..CameraNetworkEvidence::tutk()
        };
        let mut attempt = Attempt {
            uid: [0; REMOTE_UID_BYTES],
            sid: [0; 8],
            stop,
        };
        attempt.check()?;
        let result = (|| {
            if !valid_uid(uid) || uid.len() > attempt.uid.len() {
                return Err(setup_failure(&mut network, "peerFormat", None));
            }
            attempt.uid[..uid.len()].copy_from_slice(uid.as_bytes());
            SystemRandom::new()
                .fill(&mut attempt.sid)
                .map_err(|_| setup_failure(&mut network, "session", None))?;
            let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
                .map_err(|e| setup_failure(&mut network, "socket", Some(e)))?;
            let masters = directory::resolve(stop)?;
            attempt.check()?;
            network.directory_source = Some(masters.source);
            network.directory_count = Some(masters.nodes.len() as u8);
            attempt.connect(socket, &masters.nodes, dialect, &mut network)
        })();
        result.map_err(|e| {
            // Only on a failed UDP exchange. With no local interface the bounded
            // Windows reader checks policy only, without probing the camera by ARP.
            #[cfg(all(windows, not(test)))]
            if !stop.load(Ordering::Acquire)
                && network.target_replies == 0
                && network.health.firewall_enabled.is_none()
                && network
                    .remote_probe
                    .as_ref()
                    .is_some_and(|p| p.sent > 0 || p.send_errors > 0)
            {
                network.health =
                    super::super::network_health::probe(Ipv4Addr::UNSPECIFIED, None, stop);
            }
            super::super::connect::tutk_failure(e, network)
        })
    }
}

#[cfg(test)]
mod tests;
