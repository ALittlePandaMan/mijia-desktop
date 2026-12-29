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
#[cfg(test)]
pub(super) fn decode(p: &rumqttc::Publish, b: &Binding) -> Option<Report> {
    decode_all(p, std::slice::from_ref(b))
        .into_iter()
        .next()
        .map(|(_, r)| r)
}

// Parse the envelope once. A publish may carry several transitions for a
// single topic, including a return to normal before the next alarm.
pub(super) fn decode_all(p: &rumqttc::Publish, bindings: &[Binding]) -> Vec<(String, Report)> {
    if p.retain || p.dup {
        return vec![];
    }
    let Ok(data) = serde_json::from_slice::<Value>(&p.payload) else {
        return vec![];
    };
    let body = data.get("body").unwrap_or(&data);
    let v3 = p.topic.contains("_v3/");
    let index = if v3 {
        let Some(i) = p
            .topic
            .rsplit('/')
            .next()
            .and_then(|v| v.parse::<u8>().ok())
        else {
            return vec![];
        };
        i
    } else {
        0
    };
    let attrs = body.get("attrs");
    let params = body
        .get("params")
        .or_else(|| data.get("params"))
        .unwrap_or(body);
    let rows = if let Some(a) = attrs {
        let Some(rows) = a.as_array() else {
            return vec![];
        };
        rows.as_slice()
    } else {
        params
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(params))
    };
    let fallback = timestamp(&body["timeMillis"])
        .or_else(|| timestamp(&body["time"]))
        .or_else(|| timestamp(&body["sndtime"]))
        .or_else(|| timestamp(&data["sndtime"]));
    let mut out = vec![];
    for b in bindings {
        if !matches_device(body, b) || !matches_device(&data, b) {
            continue;
        }
        let s = &b.signal;
        let key = if s.event() { "event" } else { "prop" };
        let expected = format!("{key}.{}.{}", s.siid, s.iid);
        let indexed = format!("{expected}.{index}");
        let mut reports = rows
            .iter()
            .filter_map(|row| {
                if !matches_device(row, b) || row.get("index").is_some_and(|v| v != index) {
                    return None;
                }
                let name = row["key"].as_str().or_else(|| row.get(0)?.as_str());
                let (id, other) = if s.event() {
                    ("eiid", "piid")
                } else {
                    ("piid", "eiid")
                };
                if row.get(other).is_some()
                    || name.is_some_and(|k| k != expected && !(v3 && k == indexed))
                    || (attrs.is_none()
                        || name.is_none()
                        || row.get("siid").is_some()
                        || row.get(id).is_some())
                        && (row["siid"] != s.siid || row[id] != s.iid)
                {
                    return None;
                }
                let value = row
                    .get("value")
                    .or_else(|| row.get("arguments"))
                    .or_else(|| row.get(1));
                if !s.event() && value.is_none() {
                    return None;
                }
                let stamp = row
                    .get("timeMillis")
                    .or_else(|| row.get("time"))
                    .or_else(|| row.get("sndtime"))
                    .or_else(|| row.get(2));
                let (time, seconds) = match stamp {
                    Some(t) => timestamp(t)?,
                    None => fallback?,
                };
                let value = value.unwrap_or(&Value::Null);
                let argument = |piid: u32| {
                    let mut args = value.as_array()?.iter().filter(|arg| arg["piid"] == piid);
                    let code = args.next()?["value"].as_i64()?;
                    args.next().is_none().then_some(code)
                };
                if s.event()
                    && !s.event_routes.is_empty()
                    && !s.event_routes.iter().any(|r| {
                        (r.siid, r.eiid) == (s.siid, s.iid)
                            && r.filter
                                .is_none_or(|(pi, code)| argument(pi) == Some(code.into()))
                    })
                {
                    return None;
                }
                // Strip identifiers, video references and unrelated arguments here.
                let value = match &s.kind {
                    Kind::Classified(pi, _) | Kind::Fault(pi, _) | Kind::Lock(pi, _) => {
                        serde_json::json!([{"piid":pi,"value":argument(*pi)?}])
                    }
                    Kind::Camera | Kind::Completion | Kind::Router | Kind::Routed(_) => Value::Null,
                    Kind::Event if !s.event_routes.is_empty() => Value::Null,
                    _ => value.clone(),
                };
                Some(Report {
                    instant: s.event(),
                    route: Some((s.siid, s.iid)),
                    v3,
                    seconds,
                    index,
                    time,
                    value,
                    ..Default::default()
                })
            })
            .collect::<Vec<_>>();
        if reports.is_empty() {
            continue;
        }
        reports.sort_by_key(|v| v.time);
        let key = b.key();
        out.extend(reports.into_iter().map(|r| (key.clone(), r)));
    }
    out
}
fn matches_device(row: &Value, b: &Binding) -> bool {
    row.get("did").is_none_or(|id| {
        id == &b.did || id.as_u64().map(|v| v.to_string()).as_ref() == Some(&b.did)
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
        if c.c_user_id.is_empty() || c.service_token.is_empty() {
            return Err(Fault::Denied);
        }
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
                let mut seen = BTreeSet::new();
                for route in &entry.signal.event_routes {
                    if !seen.insert((route.siid, route.eiid)) {
                        continue;
                    }
                    let mut event = entry.clone();
                    if !event.signal.event() {
                        event.signal.kind = Kind::Event;
                    }
                    event.signal.siid = route.siid;
                    event.signal.iid = route.eiid;
                    subscribe(&event);
                }
                if !entry.signal.event() {
                    subscribe(entry);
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
                        return Ok(decode_all(&p, bindings));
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

#[tokio::test]
async fn empty_c_user_id_is_rejected_gracefully_before_connecting() {
    let mut mqtt = Mqtt::default();
    let creds = Credentials {
        user_id: "1".into(),
        security: "AAECAwQFBgcICQoLDA0ODw==".into(),
        service_token: "mock-token".into(),
        region: "de".into(),
        device_id: "dev".into(),
        service_id: "xiaomiio".into(),
        c_user_id: String::new(),
    };
    assert_eq!(mqtt.open(&creds).await, Err(Fault::Denied));
    let (io, _peer) = tokio::io::duplex(64);
    assert_eq!(mqtt.login(Box::new(io), &creds).await, Err(Fault::Denied));
}
