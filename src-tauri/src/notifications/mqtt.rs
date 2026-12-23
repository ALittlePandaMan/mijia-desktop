//! Android 11.8.598 MqttPropSubscriber and PropMqttTopicListener. Keep
//! all wire format and authentication assumptions inside this adapter.
use super::{catalog::Kind, directory::Binding, proxy, rules::Report};
use crate::auth::Credentials;
use bytes::BytesMut;
use rumqttc::{
    Connect, ConnectReturnCode, Packet, QoS, Subscribe, SubscribeFilter, SubscribeReasonCode,
    Unsubscribe,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    time::{timeout, Duration, Instant},
};
use zeroize::Zeroize;

pub trait Io: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Io for T {}
pub type Wire = Box<dyn Io>;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fault {
    Network,
    Denied,
    Route,
}
type Result<T> = std::result::Result<T, Fault>;
pub trait NotificationTransport: Send {
    async fn open(&mut self, c: &Credentials) -> Result<()>;
    async fn change(&mut self, b: &[Binding]) -> Result<()>;
    async fn heartbeat(&mut self) -> Result<()>;
    async fn next(&mut self) -> Result<Vec<(String, Report)>>;
    fn ready(&self) -> bool;
    fn status(&self, incomplete: bool) -> &'static str;
    async fn close(&mut self);
}
const MAX: usize = 256 * 1024;
const TIMEOUT: Duration = Duration::from_secs(15);
pub struct Socket {
    pub io: Wire,
    pub buf: BytesMut,
}
impl Socket {
    pub async fn send(&mut self, mut packet: Packet) -> Result<()> {
        let mut buf = BytesMut::new();
        let encoded = packet.write(&mut buf, MAX);
        if let Packet::Connect(ref mut c) = packet {
            if let Some(l) = &mut c.login {
                l.password.zeroize();
                l.username.zeroize()
            }
        }
        encoded.map_err(|_| Fault::Denied)?;
        let r = timeout(TIMEOUT, self.io.write_all(&buf)).await;
        buf.as_mut().zeroize();
        r.map_err(|_| Fault::Network)?.map_err(|_| Fault::Network)
    }
    pub async fn read(&mut self) -> Result<Packet> {
        loop {
            match Packet::read(&mut self.buf, MAX) {
                Ok(p) => return Ok(p),
                Err(rumqttc::mqttbytes::Error::InsufficientBytes(_)) if self.buf.len() <= MAX => {}
                _ => return Err(Fault::Network),
            }
            if self
                .io
                .read_buf(&mut self.buf)
                .await
                .map_err(|_| Fault::Network)?
                == 0
            {
                return Err(Fault::Network);
            }
        }
    }
}
#[derive(Default)]
pub struct Mqtt {
    socket: Option<Socket>,
    topics: BTreeMap<String, Vec<Binding>>,
    pending: BTreeMap<u16, (Vec<String>, Instant)>,
    awaiting: BTreeMap<String, u16>,
    rejected: BTreeSet<String>,
    ping: Option<Instant>,
    last: Option<Instant>,
    counter: u16,
}
fn paths(b: &Binding) -> Vec<String> {
    let s = &b.signal;
    let root = format!("device/{}", b.did);
    let (k, v3) = if s.event() {
        ("event_occured", "event_occurred_v3")
    } else {
        ("properties_changed", "properties_changed_v3")
    };
    let suffix = format!("{}/{}", s.siid, s.iid);
    // v3 keys include a third index. Subscribe to one level under this
    // exact event/property; never use a wildcard for a device or service.
    vec![
        format!("{root}/up/{k}/{suffix}"),
        format!("{root}/up/{v3}/{suffix}/+"),
    ]
}
// Preserve precision. A millisecond timestamp on a whole second is still precise.
fn timestamp(v: &Value) -> Option<(u64, bool)> {
    let t = v.as_u64().or_else(|| v.as_str()?.parse().ok())?;
    match t {
        1_000_000_000..=9_999_999_999 => Some((t * 1000, true)),
        1_000_000_000_000..=9_999_999_999_999 => Some((t, false)),
        _ => None,
    }
}
pub(super) fn decode(p: &rumqttc::Publish, b: &Binding) -> Option<Report> {
    if p.retain || p.dup {
        return None;
    }
    let data: Value = serde_json::from_slice(&p.payload).ok()?;
    let body = data.get("body").unwrap_or(&data);
    let wrong_device =
        |id: &Value| id != &b.did && id.as_u64().map(|v| v.to_string()).as_ref() != Some(&b.did);
    if body.get("did").is_some_and(wrong_device) || data.get("did").is_some_and(wrong_device) {
        return None;
    }
    let v3 = p.topic.contains("_v3/");
    let index = if v3 {
        p.topic.rsplit_once('/')?.1.parse::<u8>().ok()?
    } else {
        0
    };
    let s = &b.signal;
    let key = if s.event() { "event" } else { "prop" };
    let expected = format!("{key}.{}.{}", s.siid, s.iid);
    let mut value = None;
    let mut stamp = None;
    let attrs = body["attrs"].as_array();
    if let Some(rows) = attrs {
        let mut matched = false;
        for row in rows {
            let name = row["key"].as_str().or_else(|| row.get(0)?.as_str());
            let keyed = name.is_some_and(|k| {
                k == expected
                    || k.strip_prefix(&expected)
                        .is_some_and(|rest| v3 && rest == format!(".{index}"))
            });
            let id = if s.event() { "eiid" } else { "piid" };
            if row.get("did").is_some_and(wrong_device)
                || (name.is_some() && !keyed)
                || (row.get("siid").is_some() || row.get(id).is_some() || !keyed)
                    && (row["siid"] != s.siid || row[id] != s.iid)
            {
                continue;
            }
            matched = true;
            value = row
                .get("value")
                .or_else(|| row.get("arguments"))
                .or_else(|| row.get(1))
                .cloned();
            stamp = timestamp(&row["timeMillis"])
                .or_else(|| timestamp(&row["time"]))
                .or_else(|| timestamp(&row[2]));
            break;
        }
        if value.is_none() && !(s.event() && matched) {
            return None;
        }
    } else if let Some(params) = body.get("params").or_else(|| data.get("params")) {
        let row = if let Some(rows) = params.as_array() {
            rows.iter().find(|r| {
                r["siid"] == s.siid && r[if s.event() { "eiid" } else { "piid" }] == s.iid
            })?
        } else {
            params
        };
        if row["siid"] != s.siid
            || row[if s.event() { "eiid" } else { "piid" }] != s.iid
            || row.get("did").is_some_and(wrong_device)
        {
            return None;
        }
        stamp = timestamp(&row["timeMillis"]).or_else(|| timestamp(&row["time"]));
        value = row.get("value").or_else(|| row.get("arguments")).cloned();
    } else {
        if body["siid"] != s.siid || body[if s.event() { "eiid" } else { "piid" }] != s.iid {
            return None;
        }
        value = body.get("value").or_else(|| body.get("arguments")).cloned()
    }
    if !s.event_routes.is_empty() {
        let route = s
            .event_routes
            .iter()
            .find(|r| (r.siid, r.eiid) == (s.siid, s.iid))?;
        if let Some((piid, code)) = route.filter {
            let mut args = value
                .as_ref()?
                .as_array()?
                .iter()
                .filter(|arg| arg["piid"] == piid);
            if args.next()?["value"].as_u64()? != u64::from(code) || args.next().is_some() {
                return None;
            }
        }
    }
    // These rules only consume the verified event type. Never forward
    // identity strings, clip references or task logs to the rule engine.
    if matches!(s.kind, Kind::Camera | Kind::Completion) {
        value = None;
    }
    let (time, seconds) = stamp
        .or_else(|| timestamp(&body["timeMillis"]))
        .or_else(|| timestamp(&body["time"]))
        .or_else(|| timestamp(&body["sndtime"]))
        .or_else(|| timestamp(&data["sndtime"]))?;
    Some(Report {
        instant: s.event(),
        v3,
        seconds,
        index,
        time,
        value: value.unwrap_or(Value::Null),
        retained: false,
        duplicate: false,
    })
}
// MqttConnHelper.configMqttOptions uses the broker's app.xiaomi: namespace
// followed by a 30-character id. Use the generic form (no phone/TV prefix).
// Keep Desktop's installation/account scope independent of mobile sessions.
pub(super) fn client_id(c: &Credentials) -> String {
    let id = super::hash((&c.device_id, &c.region, &c.user_id, "notifications"));
    format!("app.xiaomi:{}", &id[..30])
}

impl Mqtt {
    #[cfg(test)]
    pub fn force_heartbeat(&mut self) {
        self.last = Some(Instant::now() - Duration::from_secs(35))
    }
    pub fn ready(&self) -> bool {
        self.socket.is_some() && self.pending.is_empty()
    }
    pub async fn login(&mut self, io: Wire, c: &Credentials) -> Result<()> {
        let mut socket = Socket {
            io,
            buf: BytesMut::new(),
        };
        let mut connect = Connect::new(client_id(c));
        connect.clean_session = true;
        connect.keep_alive = 60;
        connect.set_login(&c.c_user_id, &c.service_token);
        socket.send(Packet::Connect(connect)).await?;
        match timeout(TIMEOUT, socket.read())
            .await
            .map_err(|_| Fault::Network)??
        {
            Packet::ConnAck(ack)
                if ack.code == ConnectReturnCode::Success && !ack.session_present =>
            {
                self.socket = Some(socket);
                self.last = Some(Instant::now());
                Ok(())
            }
            Packet::ConnAck(ack) if ack.code == ConnectReturnCode::ServiceUnavailable => {
                Err(Fault::Network)
            }
            _ => Err(Fault::Denied),
        }
    }
    async fn command(&mut self, packet: Packet) -> Result<()> {
        // Cancellation or a partial write must drop this connection.
        let mut socket = self.socket.take().ok_or(Fault::Network)?;
        socket.send(packet).await?;
        self.socket = Some(socket);
        self.last = Some(Instant::now());
        Ok(())
    }
    fn ticket(&mut self, topics: Vec<String>) -> u16 {
        loop {
            self.counter = self.counter.wrapping_add(1).max(1);
            if let std::collections::btree_map::Entry::Vacant(slot) =
                self.pending.entry(self.counter)
            {
                for key in &topics {
                    self.awaiting.insert(key.clone(), self.counter);
                }
                slot.insert((topics, Instant::now()));
                return self.counter;
            }
        }
    }
}
impl NotificationTransport for Mqtt {
    fn ready(&self) -> bool {
        self.ready()
    }
    fn status(&self, incomplete: bool) -> &'static str {
        if !self.ready() {
            "connecting"
        } else if self.topics.len() == self.rejected.len() {
            "offline"
        } else if incomplete || !self.rejected.is_empty() {
            "partial"
        } else {
            "connected"
        }
    }
    async fn open(&mut self, c: &Credentials) -> Result<()> {
        if c.c_user_id.is_empty()
            || c.service_token.is_empty()
            || crate::auth::validate_region(&c.region).is_err()
        {
            return Err(Fault::Denied);
        }
        let endpoint = format!("{}.mqtt.io.mi.com", c.region);
        let stream = timeout(TIMEOUT, proxy::connect(&endpoint, 8883))
            .await
            .map_err(|_| Fault::Network)??;
        self.login(stream, c).await
    }
    async fn change(&mut self, b: &[Binding]) -> Result<()> {
        let mut next = BTreeMap::<String, Vec<Binding>>::new();
        for entry in b {
            let mut subscribe = |binding: &Binding| {
                for topic in paths(binding) {
                    next.entry(topic).or_default().push(binding.clone());
                }
            };
            if !entry.signal.event_routes.is_empty() {
                // Route all aliases back to the original rule key, even across services.
                for route in &entry.signal.event_routes {
                    let mut event = entry.clone();
                    event.signal.siid = route.siid;
                    event.signal.iid = route.eiid;
                    subscribe(&event);
                }
                continue;
            }
            subscribe(entry);
            if let Some(iid) = entry.signal.event_iid {
                // Keep id/selection unchanged so the engine sees one logical rule.
                let mut event = entry.clone();
                event.signal.kind = Kind::Event;
                event.signal.iid = iid;
                subscribe(&event);
            }
        }
        let old: BTreeSet<_> = self.topics.keys().cloned().collect();
        let new: BTreeSet<_> = next.keys().cloned().collect();
        self.topics = next;
        let removed = old
            .difference(&new)
            .filter(|key| {
                self.awaiting.remove(*key);
                !self.rejected.remove(*key)
            })
            .cloned()
            .collect::<Vec<_>>();
        for chunk in removed.chunks(64) {
            let pkid = self.ticket(vec![]);
            self.command(Packet::Unsubscribe(Unsubscribe {
                pkid,
                topics: chunk.to_vec(),
            }))
            .await?
        }
        for chunk in new.difference(&old).cloned().collect::<Vec<_>>().chunks(64) {
            let mut packet = Subscribe::new_many(
                chunk
                    .iter()
                    .map(|t| SubscribeFilter::new(t.clone(), QoS::AtMostOnce)),
            );
            packet.pkid = self.ticket(chunk.to_vec());
            self.command(Packet::Subscribe(packet)).await?
        }
        Ok(())
    }
    async fn heartbeat(&mut self) -> Result<()> {
        let now = Instant::now();
        if self
            .pending
            .values()
            .any(|(_, t)| now.duration_since(*t) > TIMEOUT)
            || self.ping.is_some_and(|t| now.duration_since(t) > TIMEOUT)
        {
            return Err(Fault::Network);
        }
        if self.ping.is_none()
            && self
                .last
                .is_some_and(|t| now.duration_since(t) >= Duration::from_secs(30))
        {
            self.command(Packet::PingReq).await?;
            self.ping = Some(now)
        }
        Ok(())
    }
    async fn next(&mut self) -> Result<Vec<(String, Report)>> {
        let Ok(pkt) = timeout(
            Duration::from_secs(5),
            self.socket.as_mut().ok_or(Fault::Network)?.read(),
        )
        .await
        else {
            return Ok(vec![]);
        };
        match pkt? {
            Packet::SubAck(a) => {
                let Some((topics, _)) = self.pending.remove(&a.pkid) else {
                    return Err(Fault::Denied);
                };
                if topics.is_empty() || topics.len() != a.return_codes.len() {
                    return Err(Fault::Network);
                }
                for (key, code) in topics.into_iter().zip(a.return_codes) {
                    if self.awaiting.get(&key) != Some(&a.pkid) {
                        continue;
                    }
                    self.awaiting.remove(&key);
                    if matches!(code, SubscribeReasonCode::Failure) {
                        self.rejected.insert(key);
                    }
                }
            }
            Packet::UnsubAck(a) => {
                if !matches!(self.pending.remove(&a.pkid), Some((keys, _)) if keys.is_empty()) {
                    return Err(Fault::Denied);
                }
            }
            Packet::PingResp => self.ping = None,
            Packet::Publish(p) => {
                if p.qos != QoS::AtMostOnce {
                    return Err(Fault::Denied);
                }
                let key = if p.topic.contains("_v3/") {
                    let Some((root, index)) = p.topic.rsplit_once('/') else {
                        return Ok(vec![]);
                    };
                    if index.parse::<u32>().is_err() {
                        return Ok(vec![]);
                    }
                    format!("{root}/+")
                } else {
                    p.topic.clone()
                };
                // A pending change in another home must not interrupt existing subscriptions.
                if !self.awaiting.contains_key(&key) && !self.rejected.contains(&key) {
                    if let Some(bindings) = self.topics.get(&key) {
                        return Ok(bindings
                            .iter()
                            .filter_map(|b| Some((b.key(), decode(&p, b)?)))
                            .collect());
                    }
                }
            }
            _ => return Err(Fault::Network),
        }
        Ok(vec![])
    }
    async fn close(&mut self) {
        let _ = timeout(Duration::from_millis(300), self.command(Packet::Disconnect)).await;
        *self = Self::default()
    }
}

#[tokio::test]
async fn cancelled_ping_discards_the_partial_frame() {
    use tokio::io::AsyncReadExt;
    let (io, mut peer) = tokio::io::duplex(1);
    let mut mqtt = Mqtt {
        socket: Some(Socket {
            io: Box::new(io),
            buf: Default::default(),
        }),
        ..Default::default()
    };
    mqtt.force_heartbeat();
    tokio::select! {
        biased;
        _ = mqtt.heartbeat() => panic!("one byte cannot hold a ping"),
        byte = peer.read_u8() => assert_eq!(byte.unwrap(),0xc0),
    }
    assert!(!mqtt.ready());
    assert!(mqtt.command(Packet::Disconnect).await.is_err());
    assert!(peer.read_u8().await.is_err());
}
