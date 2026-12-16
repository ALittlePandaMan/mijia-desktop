//! Xiaomi object maps, independent of the Dreame I-frame protocol.
//! Layout evidence: kanso-labs/home-assistant-robot-vacuum-map d05858e,
//! connector/vacuums/xiaomi_miot.py. Raster format: vacuum-map-parser-xiaomi.
use super::*;
use aes::cipher::BlockEncryptMut;

pub(super) struct Binding {
    service: u32,
    fields: Vec<u32>,
    status: Option<crate::models::Property>,
}

pub(super) fn binding(d: &Device, p: &DevicePanel) -> Option<Binding> {
    static PROFILES: OnceLock<BTreeMap<String, u32>> = OnceLock::new();
    let profiles = PROFILES.get_or_init(|| {
        serde_json::from_str(include_str!("../../../src/vacuum-map-profiles.json"))
            .expect("map profiles")
    });
    let id = *profiles.get(&d.model)?;
    if p.route_did.is_some()
        || d.control_service_id.is_some()
        || d.unsupported_reason.is_some()
        || d.spec_type
            .as_ref()
            .is_some_and(|t| Some(t) != p.spec_type.as_ref())
        || d.split_route.is_some()
        || d.did != p.did
        || d.model != p.model
        || p.unsupported_reason.is_some()
        || crate::capabilities::resolve_device_capabilities(p)
            .category
            .as_deref()
            != Some("vacuum")
    {
        return None;
    }
    let mut maps = p
        .services
        .iter()
        .filter(|s| s.siid == id || s.name == "vacuum-map");
    let s = maps.next()?;
    if maps.next().is_some() || s.siid != id || s.name != "vacuum-map" {
        return None;
    }
    let mut fields = Vec::new();
    for (i, name, format) in [
        (1, "map-obj-name", "string"),
        (2, "trajectory-obj-name", "string"),
        (4, "vacuum-position", "string"),
        (6, "current-map-id", "uint32"),
    ] {
        let mut matches = s
            .properties
            .iter()
            .filter(|v| v.piid == i || v.name == name);
        if matches.next().is_some_and(|v| {
            v.siid == id
                && v.piid == i
                && v.name == name
                && v.format == format
                && v.unsupported_reason.is_none()
                && v.access.iter().any(|a| a == "read")
        }) && matches.next().is_none()
        {
            fields.push(i);
        }
    }
    fields.contains(&1).then_some(Binding {
        service: id,
        fields,
        status: status_property(p).cloned(),
    })
}

fn unpack(v: &Value) -> Value {
    match v.as_str() {
        Some(s) if s.len() <= 4096 => serde_json::from_str(s).unwrap_or_else(|_| v.clone()),
        Some(_) => Value::Null,
        None => v.clone(),
    }
}

fn object(uid: &str, did: &str, raw: &Value) -> Option<String> {
    let value = unpack(raw);
    let v = value.get("obj_name").unwrap_or(&value);
    let path = if let Some(n) = v.as_u64() {
        n.to_string()
    } else {
        v.as_str()?.to_owned()
    };
    let root = format!("{uid}/{did}/");
    let name = path.strip_prefix(&root).unwrap_or(&path);
    if !safe_object(name)
        || name.contains('/')
        || name == "."
        || uid.contains('/')
        || did.contains('/')
        || uid.is_empty()
        || did.is_empty()
    {
        return None;
    }
    Some(format!("{root}{name}"))
}

// Status belongs to the vacuum service, not the map service. A docked robot
// may keep reporting the previous job's trajectory and last position.
fn status_property(panel: &DevicePanel) -> Option<&crate::models::Property> {
    let mut services = panel.services.iter().filter(|s| s.name == "vacuum");
    let s = services.next()?;
    let mut fields = s.properties.iter().filter(|p| p.name == "status");
    let p = fields.next()?;
    (services.next().is_none()
        && fields.next().is_none()
        && s.siid != 0
        && s.siid == p.siid
        && p.piid != 0
        && panel
            .services
            .iter()
            .filter(|other| other.siid == s.siid)
            .count()
            == 1
        && s.properties
            .iter()
            .filter(|other| other.piid == p.piid)
            .count()
            == 1
        && p.unsupported_reason.is_none()
        && p.format == "uint8"
        && p.access.iter().any(|a| a == "read")
        && p.value_list.is_some())
    .then_some(p)
}

fn live_value<'a>(rows: &'a [Value], did: &str, siid: u32, piid: u32) -> Option<&'a Value> {
    let mut matches = rows
        .iter()
        .filter(|v| crate::models::id(&v["did"]) == did && v["siid"] == siid && v["piid"] == piid);
    let row = matches.next()?;
    if row["code"] != 0 || matches.next().is_some() {
        return None;
    }
    row.get("value")
}

impl Binding {
    fn params(&self, did: &str, verify: bool) -> Vec<Value> {
        let mut params: Vec<_> = self
            .fields
            .iter()
            .filter(|&&piid| !verify || piid != 4)
            .map(|piid| json!({"did":did,"siid":self.service,"piid":piid}))
            .collect();
        if let Some(p) = &self.status {
            params.push(json!({"did":did,"siid":p.siid,"piid":p.piid}));
        }
        params
    }
    fn field<'a>(&self, rows: &'a [Value], did: &str, piid: u32) -> Option<&'a Value> {
        if !self.fields.contains(&piid) {
            return None;
        }
        live_value(rows, did, self.service, piid)
    }
    fn active_id(&self, rows: &[Value], did: &str) -> Result<Option<u32>> {
        self.field(rows, did, 6)
            .map(|v| {
                v.as_u64()
                    .and_then(|id| u32::try_from(id).ok())
                    .ok_or_else(AppError::protocol)
            })
            .transpose()
    }
    fn active_job(&self, rows: &[Value], did: &str) -> bool {
        let Some(p) = &self.status else { return false };
        let Some(value) = live_value(rows, did, p.siid, p.piid) else {
            return false;
        };
        if crate::spec::validate_value(p, value).is_err() {
            return false;
        }
        let mut matches = p.value_list.iter().flatten().filter(|o| o.value == *value);
        let Some(o) = matches.next() else {
            return false;
        };
        matches.next().is_none()
            && matches!(
                o.description.trim().to_ascii_lowercase().as_str(),
                "sweeping" | "cleaning" | "sweeping and mopping" | "mopping" | "paused" | "busy"
            )
    }
}

fn changed_map() -> AppError {
    AppError::new("vacuumMapChanged", "当前地图已切换。", true)
}

pub(super) async fn load(c: &Cloud, d: &Device, b: Binding) -> Result<Map> {
    let did = d.control_did();
    let rows = c.read(b.params(did, false)).await?;
    let path = |rows: &[Value], i| object(&c.credentials.user_id, did, b.field(rows, did, i)?);
    let name =
        path(&rows, 1).ok_or_else(|| AppError::new("unavailable", "地图尚未生成。", true))?;
    let active = b.active_id(&rows, did)?;
    let job = b.active_job(&rows, did);
    let key = derive_key(&d.model, did)?;
    let bytes = download(c, &name).await?;
    let mut map = decode(&bytes, &key, b.field(&rows, did, 4), active)?;
    let track = path(&rows, 2).filter(|s| job && s != &name);
    if let Some(track) = &track {
        if let Ok(Ok(data)) = tokio::time::timeout(Duration::from_secs(3), download(c, track)).await
        {
            map.path = trajectory(&map, &data, &key).unwrap_or_default();
        }
    }
    // A download can outlive a floor change or the end of a cleaning job.
    let after = c.read(b.params(did, true)).await?;
    if path(&after, 1).as_ref() != Some(&name) || b.active_id(&after, did)? != active {
        return Err(changed_map());
    }
    if !job || !b.active_job(&after, did) {
        map.robot = None;
        map.path.clear();
    } else if track != path(&after, 2) {
        map.path.clear();
    }
    Ok(map)
}

const IV: &[u8; 16] = b"ABCDEF1234123412";
fn derive_key(model: &str, did: &str) -> Result<[u8; 16]> {
    let seed = model
        .as_bytes()
        .get(model.len().saturating_sub(16)..)
        .ok_or_else(AppError::protocol)?;
    let cipher = cbc::Encryptor::<aes::Aes128>::new_from_slices(seed, IV)
        .map_err(|_| AppError::protocol())?;
    let encrypted = cipher.encrypt_padded_vec_mut::<Pkcs7>(&[seed, did.as_bytes()].concat());
    Ok(md5::Md5::digest(encrypted).into())
}
fn inflate(data: &[u8], max: usize) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    let mut reader = flate2::read::ZlibDecoder::new(data);
    (&mut reader)
        .take(max as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|_| AppError::protocol())?;
    if buf.is_empty() || buf.len() > max || reader.total_in() != data.len() as u64 {
        return Err(AppError::protocol());
    }
    Ok(buf)
}
fn payload(data: &[u8], key: &[u8; 16], max: usize) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > MAX_FILE {
        return Err(AppError::protocol());
    }
    if let Ok(bytes) = inflate(data, max) {
        return Ok(bytes);
    }
    let decoded;
    let bytes = if data.iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'{') {
        let envelope: Value = serde_json::from_slice(data).map_err(|_| AppError::protocol())?;
        decoded = STANDARD
            .decode(envelope["data"].as_str().ok_or_else(AppError::protocol)?)
            .map_err(|_| AppError::protocol())?;
        &decoded[..]
    } else if let Ok(bytes) = STANDARD.decode(data) {
        decoded = bytes;
        &decoded[..]
    } else {
        data
    };
    if bytes.len() != data.len() {
        if let Ok(plain) = inflate(bytes, max) {
            return Ok(plain);
        }
    }
    let cipher = cbc::Decryptor::<aes::Aes128>::new_from_slices(key, IV)
        .map_err(|_| AppError::protocol())?;
    let clear = cipher
        .decrypt_padded_vec_mut::<Pkcs7>(bytes)
        .map_err(|_| AppError::protocol())?;
    inflate(&clear, max)
}
fn xy(m: &Map, x: f64, y: f64) -> Option<(f64, f64)> {
    let x = (x - m.origin[0]) / f64::from(m.grid_size);
    let y = (y - m.origin[1]) / f64::from(m.grid_size);
    ((0.0..f64::from(m.width)).contains(&x) && (0.0..f64::from(m.height)).contains(&y))
        .then_some((x, y))
}
fn pose(m: &Map, coords: &Value) -> Option<Point> {
    let (x, y) = xy(m, coords[0].as_f64()?, coords[1].as_f64()?)?;
    let yaw = coords[2].as_f64()?;
    if yaw.abs() > 6284.0 {
        return None;
    }
    Some(Point {
        x,
        y,
        angle: (yaw / 1000.).to_degrees().round() as i16,
    })
}
fn decode(
    bytes: &[u8],
    key: &[u8; 16],
    position: Option<&Value>,
    active: Option<u32>,
) -> Result<Map> {
    let v: Value =
        serde_json::from_slice(&payload(bytes, key, MAX_MAP)?).map_err(|_| AppError::protocol())?;
    let field = |name: &str, max| {
        v[name]
            .as_u64()
            .filter(|n| *n > 0 && *n <= max)
            .map(|n| n as u16)
            .ok_or_else(AppError::protocol)
    };
    let (width, height, grid_size) = (
        field("width", 2048)?,
        field("height", 2048)?,
        field("resolution", 1000)?,
    );
    let count = usize::from(width) * usize::from(height);
    if count > 2_000_000 {
        return Err(AppError::protocol());
    }
    let id = v["map_id"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(AppError::protocol)?;
    if active.is_some_and(|a| a != id) {
        return Err(changed_map());
    }
    let floor_id = i64::from(id);
    let origin = |name: &str| {
        v[name]
            .as_f64()
            .filter(|n| n.abs() <= 1e8)
            .ok_or_else(AppError::protocol)
    };
    let packed = STANDARD
        .decode(v["map_data"].as_str().ok_or_else(AppError::protocol)?)
        .map_err(|_| AppError::protocol())?;
    let mut cells = inflate(&packed, count)?;
    if cells.len() != count {
        return Err(AppError::protocol());
    }
    let mut centers = BTreeMap::<u8, (u64, u64, u64)>::new();
    for (i, c) in cells.iter_mut().enumerate() {
        *c = match *c {
            0 => 0,
            1 | 2 | 53..=63 => 51,
            3..=52 => {
                let (x, y, n) = centers.entry(*c).or_default();
                *x += (i % width as usize) as u64;
                *y += (i / width as usize) as u64;
                *n += 1;
                *c - 2
            }
            _ => 255,
        };
    }
    let mut map = Map {
        width,
        height,
        grid_size,
        floor_id,
        origin: [origin("origin_x")?, origin("origin_y")?],
        timestamp_ms: None,
        rotation: 0,
        empty: !cells.iter().any(|c| matches!(c, 1..=51)),
        cells: STANDARD.encode(cells),
        rooms: vec![],
        path: vec![],
        dock: None,
        robot: None,
    };
    for (grid, (sx, sy, n)) in centers {
        let id = grid - 2;
        let info = v["map_room_info"]
            .as_array()
            .and_then(|rooms| rooms.iter().take(64).find(|r| r["grid_id"] == grid));
        let attrs = info
            .and_then(|info| info["room_id"].as_u64())
            .and_then(|i| {
                v["room_attrs"]
                    .as_array()?
                    .iter()
                    .take(64)
                    .find(|r| r["id"] == i)
            });
        let (x, y) = attrs
            .and_then(|r| xy(&map, r["name_pos_x"].as_f64()?, r["name_pos_y"].as_f64()?))
            .unwrap_or((sx as f64 / n as f64 + 0.5, sy as f64 / n as f64 + 0.5));
        let name = attrs
            .and_then(|r| r["room_name"].as_str())
            .filter(|s| !s.is_empty() && s.len() <= 80 && !s.contains(char::is_control))
            .map(str::to_owned)
            .unwrap_or_else(|| format!("房间 {id}"));
        map.rooms.push(Room { id, name, x, y });
    }
    let live = position.map(unpack);
    map.robot = pose(
        &map,
        live.as_ref()
            .and_then(|p| p.get("position"))
            .unwrap_or(&v["position"]),
    );
    if v["have_pile"] == 1 {
        map.dock = pose(&map, &json!([v["pile_x"], v["pile_y"], v["pile_yaw"]]))
    }
    Ok(map)
}
fn trajectory(map: &Map, raw: &[u8], key: &[u8; 16]) -> Result<Vec<PathPoint>> {
    let data = payload(raw, key, 4 + 9 * 32768)?;
    if data.len() < 4
        || data[..2] != [1, 0]
        || data.len() != 4 + 9 * usize::from(u16::from_le_bytes([data[2], data[3]]))
    {
        return Err(AppError::protocol());
    }
    let mut line = false;
    let mut path = vec![];
    for p in data[4..].chunks_exact(9) {
        let coord = |i: usize| f64::from(i32::from_le_bytes(p[i..i + 4].try_into().unwrap()));
        if !matches!(p[0], 2 | 3) {
            line = false;
            continue;
        }
        let (x, y) = xy(map, coord(1), coord(5)).ok_or_else(AppError::protocol)?;
        path.push(PathPoint {
            x,
            y,
            is_line: line,
        });
        line = true;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_object_and_ov81_specs() {
        assert_eq!(
            object("1", "2", &json!(r#"{"obj_name":"1/2/data"}"#)).as_deref(),
            Some("1/2/data")
        );
        for bad in [
            "2/1/data",
            "1/2/../bad",
            "https://invalid",
            "1/2/",
            "1/3/data",
        ] {
            assert!(object("1", "2", &json!(bad)).is_none())
        }
        let d:Device=serde_json::from_value(json!({"did":"123","name":"fixture","model":"xiaomi.vacuum.ov81cn","online":true,"roomId":"","roomName":""})).unwrap();
        for version in [1, 2] {
            let mut p:DevicePanel=serde_json::from_value(json!({"did":d.did,"model":d.model,"specType":format!("urn:miot-spec-v2:device:vacuum:0000A006:xiaomi-ov81cn:{version}"),
          "services":[{"siid":10,"name":"vacuum-map","description":"","properties":[{"siid":10,"piid":1,"name":"map-obj-name","format":"string","description":"","access":["read"]}],"actions":[]}]})).unwrap();
            assert_eq!(binding(&d, &p).unwrap().fields, vec![1]);
            p.services.push(serde_json::from_value(json!({"siid":2,"name":"vacuum","description":"","actions":[],"properties":[
                {"siid":2,"piid":2,"name":"status","format":"uint8","description":"","access":["read"],"valueList":[
                  {"value":1,"description":"Idle"},{"value":2,"description":"Charging"},{"value":4,"description":"Sweeping"},
                  {"value":5,"description":"Paused"},{"value":9,"description":"Charged"}]}]})).unwrap());
            let b = binding(&d, &p).unwrap();
            for value in [1, 2, 4, 5, 9, 99] {
                let row = json!({"did":"123","siid":2,"piid":2,"code":0,"value":value});
                assert_eq!(
                    b.active_job(std::slice::from_ref(&row), "123"),
                    matches!(value, 4 | 5)
                );
                assert!(!b.active_job(&[row.clone(), row], "123"));
            }
            assert!(!b.active_job(&[], "123"));
            p.services.push(p.services[0].clone());
            assert!(binding(&d, &p).is_none());
        }
    }
    #[test]
    fn raster_track_and_damage() {
        let data=b"eJyrVspNLIjPTFGyUjDUUVAqz0wpyQCyTYDsjNTM9IwSIMcIyClKLc7PKS3JzM8DCpgaAEXyizLTM/PiK4B8XUMDJJFKkAhYCcjolMSSRKCAUqpXRVake5JpVXmWq6NjlKtjuomtUi0ATyUlkg==";
        let track = b"eJxjZGBiYDr3//9/EGZigAIAZmAHng==";
        let key = derive_key("xiaomi.vacuum.ov81cn", "123").unwrap();
        let m = decode(data, &key, Some(&json!({"position":[0,0,1571]})), Some(1)).unwrap();
        assert_eq!(m.rooms.len(), 2);
        let mut fixture: Value =
            serde_json::from_slice(&payload(data, &key, MAX_MAP).unwrap()).unwrap();
        for id in [
            32767_u64,
            32768,
            65535,
            u64::from(u32::MAX),
            u64::from(u32::MAX) + 1,
        ] {
            fixture["map_id"] = json!(id);
            let bytes = flate2::read::ZlibEncoder::new(
                serde_json::to_vec(&fixture).unwrap().as_slice(),
                flate2::Compression::fast(),
            )
            .bytes()
            .collect::<std::io::Result<Vec<_>>>()
            .unwrap();
            let result = decode(&bytes, &key, None, None);
            if id > u64::from(u32::MAX) {
                assert!(result.is_err());
            } else {
                assert_eq!(result.unwrap().floor_id, id as i64);
            }
        }
        assert_eq!(m.robot.as_ref().unwrap().angle, 90);
        let pts = trajectory(&m, track, &key).unwrap();
        assert_eq!((pts[1].x, pts[1].y, pts[1].is_line), (2., 1., true));
        assert!(trajectory(&m, data, &key).is_err());
        assert!(decode(&data[1..], &key, None, None).is_err());
        assert!(decode(data, &key, None, Some(2)).is_err());
        let raw = STANDARD.decode(data).unwrap();
        let cipher = cbc::Encryptor::<aes::Aes128>::new_from_slices(&key, IV).unwrap();
        let encrypted = cipher.encrypt_padded_vec_mut::<Pkcs7>(&raw);
        let envelope = json!({"version":2,"data":STANDARD.encode(encrypted)}).to_string();
        assert_eq!(
            decode(envelope.as_bytes(), &key, None, None).unwrap().cells,
            m.cells
        );
        assert!(decode(envelope.as_bytes(), &[0; 16], None, None).is_err());
    }
}
