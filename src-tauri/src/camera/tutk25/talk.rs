//! The peer subscribes to reverse AV on channel 1. MISS authentication and
//! speaker commands remain on channel 0, with their own independent counters.
use super::{clock_ms, Connection, Duration, Result, FRAME_HEADER};
use crate::error::AppError;

const FRAGMENT: usize = 1024;
const AUDIO: u8 = 3;

#[derive(Default)]
pub(super) struct Speaker {
    pub(super) ready: bool,
    connection: u16,
    packet: u16,
    frame: u32,
    last_timing: Option<u32>,
}

impl Speaker {
    // Session 25 AVAPI appends frame info to the final packet, even when
    // that requires a separate packet. The enclosing MISS data stays encrypted.
    fn frame(
        &mut self,
        miss: &[u8],
        now: u32,
        mut send: impl FnMut(&[u8]) -> Result<()>,
    ) -> Result<()> {
        if !self.ready
            || !(FRAME_HEADER + 9..=FRAME_HEADER + 8 + 1275).contains(&miss.len())
            || u32::from_le_bytes(miss[..4].try_into().unwrap()) as usize
                != miss.len() - FRAME_HEADER
        {
            return Err(AppError::invalid("对讲音频不可用。"));
        }
        let (info, mut payload) = miss.split_at(FRAME_HEADER);
        let count = miss.len().div_ceil(FRAGMENT);
        self.frame = self.frame.wrapping_add(1);
        for index in 0..count {
            let last = index + 1 == count;
            let chunk = payload.len().min(FRAGMENT);
            let timing = self
                .last_timing
                .is_none_or(|then| now.wrapping_sub(then) >= 200);
            let offset = if timing { 16 } else { 8 };
            let mut body = [0u8; 16 + 20 + FRAGMENT];
            body[0] = AUDIO;
            body[1] = u8::from(last) | 4 | if timing { 8 } else { 0 };
            body[2] = 11;
            body[4..6].copy_from_slice(&self.connection.to_le_bytes());
            self.connection = self.connection.wrapping_add(1);
            if timing {
                self.last_timing = Some(now);
                body[8..10].copy_from_slice(&(now as u16).to_le_bytes());
            }
            let header = &mut body[offset..offset + 20];
            header[0] = AUDIO;
            header[1] = u8::from(last);
            header[2..4].copy_from_slice(&self.packet.to_le_bytes());
            self.packet = self.packet.wrapping_add(1);
            header[4..6].copy_from_slice(&(count as u16).to_le_bytes());
            let part = if last { FRAME_HEADER } else { index };
            header[6..8].copy_from_slice(&(part as u16).to_le_bytes());
            let size = chunk + if last { FRAME_HEADER } else { 0 };
            header[8..10].copy_from_slice(&(size as u16).to_le_bytes());
            // Only audio is sent on this lane. AV and audio indices advance together.
            header[12..16].copy_from_slice(&self.frame.to_le_bytes());
            header[16..20].copy_from_slice(&self.frame.to_le_bytes());
            let data = &mut body[offset + 20..][..size];
            data[..chunk].copy_from_slice(&payload[..chunk]);
            payload = &payload[chunk..];
            if last {
                data[chunk..].copy_from_slice(info);
            }
            send(&body[..offset + 20 + size])?;
        }
        Ok(())
    }
}

impl Connection {
    pub(in crate::camera) fn speaker_ready(&self) -> bool {
        self.version == 25 && self.speaker.ready
    }

    pub(in crate::camera) fn send_microphone(&mut self, data: &[u8]) -> Result<()> {
        if !self.speaker_ready() {
            return Err(super::err("cameraTalkInactive", "对讲通道尚未建立。"));
        }
        let mut speaker = std::mem::take(&mut self.speaker);
        let result = speaker.frame(data, clock_ms(), |body| self.send(1, body));
        self.speaker = speaker;
        result
    }

    pub(in crate::camera) fn set_talk_active(&self, active: bool) -> Result<()> {
        let ms = if active { 10 } else { 200 };
        self.socket
            .set_read_timeout(Some(Duration::from_millis(ms)))
            .map_err(|_| AppError::protocol())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        exchange_wire,
        tests::{packet, receive},
        Assembly, HEADER,
    };
    use super::*;
    use crate::camera::{
        crypt,
        media_control::{Control, LiveControls, Operation, Request},
        session,
    };
    use std::{
        net::UdpSocket,
        sync::{atomic::AtomicBool, mpsc},
        time::Instant,
    };

    fn fixture(size: usize) -> Vec<u8> {
        let mut data = vec![0x5a; FRAME_HEADER + size];
        data[..4].copy_from_slice(&(size as u32).to_le_bytes());
        data
    }

    #[test]
    fn reverse_audio_bounds_timing_and_miss_header_tail() {
        let mut speaker = Speaker::default();
        assert!(speaker.frame(&fixture(168), 0, |_| panic!()).is_err());
        speaker.ready = true;
        for invalid in [vec![], fixture(8), fixture(1284), vec![0; 128]] {
            assert!(speaker.frame(&invalid, 0, |_| panic!()).is_err());
        }
        let mut assembly = Assembly::default();
        for (i, size) in [168, 992, 993, 1024, 1025, 1283].into_iter().enumerate() {
            let data = fixture(size);
            let mut packets = vec![];
            speaker
                .frame(&data, i as u32 * 50, |body| {
                    packets.push(body.to_vec());
                    Ok(())
                })
                .unwrap();
            assert_eq!(packets.len(), if size > 992 { 2 } else { 1 });
            if i == 0 {
                assert_eq!(&packets[0][..8], &[3, 13, 11, 0, 0, 0, 0, 0]);
                assert_eq!(
                    &packets[0][16..36],
                    &[3, 1, 0, 0, 1, 0, 32, 0, 200, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0]
                );
            }
            assert_eq!(packets[0][1] & 8 != 0, i % 4 == 0);
            assert!(packets.last().unwrap().ends_with(&data[..FRAME_HEADER]));
            assert!(packets.iter().all(|p| p.len() <= 1060));
            let (_, decoded) = packets.iter().rev().find_map(|p| assembly.add(p)).unwrap();
            assert_eq!(decoded, data);
        }
        assert_eq!(assembly.discarded, 0);
    }

    #[test]
    fn v3_loopback_waits_for_both_confirmations_then_sends_only_on_reverse_channel() {
        let peer = UdpSocket::bind("127.0.0.1:0").unwrap();
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.connect(peer.local_addr().unwrap()).unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut ack = [0; 56];
        ack[1] = 0x14;
        peer.send_to(
            &exchange_wire(&packet(8, &ack), false),
            socket.local_addr().unwrap(),
        )
        .unwrap();
        let connection = Connection::start_peer(
            socket,
            [1; 8],
            25,
            super::super::Dialect::Miss { allow_18: false },
            Some(true),
            &AtomicBool::new(false),
            Instant::now() + Duration::from_secs(2),
            None,
        )
        .unwrap();
        for _ in 0..2 {
            assert_eq!(receive(&peer).0[14], 0);
        }
        let mut session = session::Connection::Tutk(connection);
        let (tx, rx) = mpsc::sync_channel(4);
        let submit = |operation| {
            let (reply, result) = tokio::sync::oneshot::channel();
            tx.send(Request {
                operation,
                recording: None,
                reply,
            })
            .unwrap();
            result
        };
        let model = "mijia.camera.v3";
        let fw = "4.1.8_0094";
        let controls = LiveControls::resolve(model, Some(fw), false, session.tutk_version());
        let mut control = Control::for_session(rx, model.into(), Some(fw.into()), controls);
        let key = [6; 32];
        // SD indices also use channel 1 on CS2. A stale UI request must never
        // route them into reverse audio or abort the TUTK media worker.
        for request in [Operation::Recordings, Operation::IndexChannel { channel: 0 }] {
            let mut denied = submit(request);
            control.tick(&mut session, &key).unwrap();
            let result = denied.try_recv().unwrap();
            assert_eq!(result.err().unwrap().kind, "cameraFeatureUnsupported");
        }
        let mut starting = submit(Operation::Talk { enabled: true });
        control.tick(&mut session, &key).unwrap();
        let start = receive(&peer).0;
        assert_eq!(start[14], 0);
        assert_eq!(&start[HEADER..HEADER + 2], &[0, 0x70]);
        control
            .receive_command(&[0, 0, 1, 7, 0, 0, 0, 0], &key, session.speaker_ready())
            .unwrap();
        assert!(!control.is_talking());
        let mut early = submit(Operation::Microphone {
            packet: vec![1; 160],
        });
        control.tick(&mut session, &key).unwrap();
        assert!(early.try_recv().unwrap().is_err());
        assert!(starting.try_recv().is_err());
        let session::Connection::Tutk(c) = &mut session else {
            unreachable!()
        };
        let mut subscribe = packet(8, &[0; 24]);
        subscribe[14] = 1;
        subscribe[HEADER + 1] = 0x20;
        c.handle(subscribe).unwrap();
        let ready = receive(&peer).0;
        assert_eq!(ready[14], 1);
        assert_eq!(ready[HEADER + 1], 0x21);
        control.tick(&mut session, &key).unwrap();
        assert_eq!(starting.try_recv().unwrap().unwrap().talk_revision, Some(1));
        let mut sent = submit(Operation::Microphone {
            packet: vec![2; 160],
        });
        control.tick(&mut session, &key).unwrap();
        assert!(sent.try_recv().unwrap().is_ok());
        let audio = receive(&peer).0;
        assert_eq!(audio[14], 1);
        let (_, frame) = Assembly::default().add(&audio[HEADER..]).unwrap();
        assert_eq!(&frame[4..8], &1027u32.to_le_bytes());
        assert_eq!(
            crypt(&frame[40..], &key, &frame[32..40]).unwrap(),
            vec![2; 160]
        );
        let mut stop = submit(Operation::Talk { enabled: false });
        let mut late = submit(Operation::Microphone {
            packet: vec![3; 160],
        });
        control.tick(&mut session, &key).unwrap();
        assert!(stop.try_recv().unwrap().is_ok());
        assert_eq!(receive(&peer).0[14], 0);
        assert!(!control.is_talking());
        assert!(late.try_recv().unwrap().is_err());
    }
}
