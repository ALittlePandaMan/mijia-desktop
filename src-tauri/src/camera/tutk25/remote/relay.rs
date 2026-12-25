//! Extended UDP relay for IOTC 25. Only the directory-selected server may
//! allocate a route. A relay allocation never replaces signed MISS authentication.
//! See docs/CAMERA_COMPATIBILITY_AUDIT.md for wire references and evidence limits.
use super::*;

pub(in crate::camera::tutk25) struct Relay {
    id: [u8; 2],
    sid: [u8; 8],
    node: SocketAddr,
}

fn packet<const N: usize>(kind: [u8; 3]) -> [u8; N] {
    let mut bytes = [0; N];
    bytes[..4].copy_from_slice(&[4, 2, 25, 2]);
    bytes[4..6].copy_from_slice(&((N - 16) as u16).to_le_bytes());
    bytes[8..11].copy_from_slice(&kind);
    bytes
}

impl Attempt<'_> {
    fn relay_request(&self) -> Vec<u8> {
        let mut request = packet::<52>([7, 2, 0x24]);
        request[16..36].copy_from_slice(&self.uid);
        request[36..44].copy_from_slice(&self.sid);
        request[44..48].copy_from_slice(&60u32.to_le_bytes());
        request[48..52].copy_from_slice(&5u32.to_le_bytes());
        exchange_wire(&request, false)
    }

    fn session_request(&self) -> Vec<u8> {
        let mut request = packet::<60>([9, 2, 0x24]);
        request[16..36].copy_from_slice(&self.uid);
        request[36..44].copy_from_slice(&self.sid);
        request[44..48].copy_from_slice(&1u32.to_le_bytes());
        // Extended client dialect in the Mi Home IOTC 25 library. NAT unknown.
        request[48..52].copy_from_slice(&0x03030007u32.to_le_bytes());
        request[52..56].copy_from_slice(&25u32.to_le_bytes());
        exchange_wire(&request, false)
    }

    pub(super) fn decision(&self, b: &[u8]) -> Option<i32> {
        if !matches!(b.get(8..10)?, [6 | 8 | 11, 2])
            || b.get(16..36)? != self.uid
            || b.get(40..48)? != self.sid
        {
            return None;
        }
        Some(i32::from_le_bytes(b[36..40].try_into().ok()?))
    }

    pub(super) fn allocation(&self, b: &[u8], node: SocketAddr) -> Option<Result<Relay>> {
        if b.get(2) != Some(&25)
            || b.get(8..11)? != [3, 3, 0x43]
            || b.get(16..36)? != self.uid
            || b.get(72..80)? != self.sid
            || b.len() < 96
        {
            return None;
        }
        if b[88..92] != 25u32.to_le_bytes() || b[92..96] != 25u32.to_le_bytes() {
            return Some(Err(err(
                "videoProtocolUnsupported",
                "此 TUTK 会话代际尚未接入。",
            )));
        }
        let id = [b[36], b[37]];
        // Mi Home IOTC acknowledges this allocation to the selected sender.
        // Session-info body bytes cannot replace the connected relay endpoint.
        (id != [0, 0]).then_some(Ok(Relay {
            id,
            sid: self.sid,
            node,
        }))
    }

    pub(super) fn relay(
        &self,
        socket: &UdpSocket,
        node: SocketAddr,
        network: &mut CameraNetworkEvidence,
    ) -> Result<Relay> {
        network.direct_phase = Some(network.phase);
        network.route = "relay";
        network.phase = CameraTransportPhase::RelayRequest;
        let mut pending = false;
        let result = self.exchange(
            socket,
            &[node],
            &self.relay_request(),
            Instant::now() + Duration::from_millis(2000),
            network,
            |b, _| match self.decision(b)? {
                -7 => {
                    pending = true;
                    None
                }
                result => Some(result),
            },
        );
        let status = match result {
            Ok(0) => "granted",
            Ok(-5) => "unsupported",
            Ok(-8 | -4 | -6) => "unavailable",
            Ok(_) => "denied",
            Err(ref e) if e.kind == "videoTutkRemoteUnavailable" && pending => "pending",
            Err(ref e) if e.kind == "videoTutkRemoteUnavailable" => "timeout",
            Err(ref e) if e.kind == "videoAuthRejected" => "denied",
            Err(e) => return Err(e),
        };
        network.relay_status = Some(status);
        match result? {
            0 => (),
            -8 | -4 | -6 => {
                return Err(AppError::new(
                    "videoNetwork",
                    "摄像机暂时无法建立中继连接。",
                    false,
                ))
            }
            -5 => return Err(unavailable()),
            _ => return Err(err("videoAuthRejected", "摄像机拒绝了本次视频会话。")),
        }
        network.phase = CameraTransportPhase::RelaySession;
        let mut pending_session = false;
        let allocation = self
            .exchange(
                socket,
                &[node],
                &self.session_request(),
                Instant::now() + Duration::from_millis(1700),
                network,
                |b, source| {
                    if let Some(code) = self.decision(b) {
                        if matches!(code, 0 | -7) { pending_session = true; return None; }
                        return Some(Err(err("videoAuthRejected", "摄像机拒绝了本次视频会话。")));
                    }
                    self.allocation(b, source)
                },
            )
            .and_then(|r| r);
        match &allocation {
            Ok(_) => network.relay_status = Some("allocated"),
            Err(e) if e.kind == "videoAuthRejected" => network.relay_status = Some("denied"),
            Err(e) if e.kind == "videoProtocolUnsupported" => network.relay_status = Some("unsupported"),
            Err(e) if e.kind == "videoTutkRemoteUnavailable" => {
                network.relay_status = Some(if pending_session { "pending" } else { "timeout" });
            }
            _ => (),
        }
        allocation
    }
}

impl Relay {
    pub(super) fn node(&self) -> SocketAddr {
        self.node
    }

    fn send(&self, socket: &UdpSocket, bytes: &mut [u8]) -> Result<()> {
        bytes[12..14].copy_from_slice(&self.id);
        socket
            .send(&exchange_wire(bytes, false))
            .map_err(|_| connection_error("videoNetwork"))?;
        Ok(())
    }

    pub(super) fn ack(&self, socket: &UdpSocket, uid: &[u8; 20]) -> Result<()> {
        let mut reply = packet::<44>([12, 3, 0x24]);
        reply[16..36].copy_from_slice(uid);
        reply[36..44].copy_from_slice(&self.sid);
        self.send(socket, &mut reply)
    }

    pub(in crate::camera::tutk25) fn wrap(&self, b: &mut [u8]) {
        b[8..11].copy_from_slice(&[4, 5, 0x24]);
        b[12..14].copy_from_slice(&self.id);
    }

    fn control(&self, socket: &UdpSocket, kind: u8) -> Result<()> {
        let mut reply = packet::<24>([kind, 5, 0x24]);
        reply[3] |= 8;
        reply[16..24].copy_from_slice(&self.sid);
        self.send(socket, &mut reply)
    }

    pub(in crate::camera::tutk25) fn close(&self, socket: &UdpSocket) {
        let _ = self.control(socket, 0x14);
    }

    // Only this connected UDP socket is read. Check the allocation and full
    // random session ID before any packet can affect counters or the decoder.
    pub(in crate::camera::tutk25) fn accept(
        &self,
        socket: &UdpSocket,
        b: &mut [u8],
    ) -> Result<bool> {
        if b.len() < 24
            || b[2] != 25
            || b[3] & 0x0c != 8
            || b[9..11] != [5, 0x42]
            || b[12..14] != self.id
        {
            return Ok(false);
        }
        match b[8] {
            3 if b.len() > HEADER
                && (b[14] < 2 || (b[14] == 5 && b.len() == 48))
                && b[15] & 3 == 0
                && b[16..20] == 12u32.to_le_bytes()
                && b[20..28] == self.sid =>
            {
                // Only the shared MISS body is interpreted downstream.
                b[8..11].copy_from_slice(&[8, 4, 0x12]);
                Ok(true)
            }
            0x23 if b[16..] == self.sid => {
                self.control(socket, 0x24)?;
                Ok(false)
            }
            0x13 if b[16..] == self.sid => Err(connection_error("videoNetwork")),
            _ => Ok(false),
        }
    }
}
