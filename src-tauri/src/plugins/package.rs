use super::{invalid, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Read},
};
use wasmi::{Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder};

pub(super) const MAX_ZIP: usize = 5 * 1024 * 1024;
const MAX_MANIFEST: usize = 1024 * 1024;
const MAX_WASM: usize = 1024 * 1024;
const MAX_MESSAGE: usize = 32 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub plugin_api: u16,
    pub id: String,
    pub name: String,
    pub version: String,
    pub host: String,
    pub description: String,
    #[serde(default)]
    pub devices: Vec<Model>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub extensions: Option<super::extensions::Extensions>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub probes: Vec<Probe>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    report_profiles: HashMap<String, Vec<Report>>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub interfaces: Vec<Selector>,
    #[serde(default)]
    pub reports: Vec<Report>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_profile: Option<String>,
    pub controls: Vec<Control>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_type: Option<DeviceType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<Connection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bluetooth_names: Vec<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DeviceType {
    Mouse,
    Keyboard,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Connection {
    Usb,
    Receiver,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Probe {
    pub id: String,
    pub reports: Vec<Report>,
}
#[derive(Clone, Debug, Eq, PartialEq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Selector {
    pub vendor_id: u16,
    pub product_id: u16,
    pub usage_page: u16,
    pub usage: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all="camelCase")]
struct CollectionRule{ vendor:u16, product:u16, product_prefix:Option<String> }

impl Selector {
    fn same_collection(&self, other: &Self) -> bool {
        self.vendor_id == other.vendor_id
            && self.product_id == other.product_id
            && self.usage_page == other.usage_page
            && self.usage == other.usage
    }

    pub fn matches(&self, actual: &Self) -> bool {
        self.same_collection(actual)
            && self.product_name.as_ref().is_none_or(|expected| {
                actual
                    .product_name
                    .as_ref()
                    .is_some_and(|name| name.eq_ignore_ascii_case(expected))
            })
    }

    fn reviewed_collection(&self) -> Option<&'static CollectionRule> {
        static RULES: std::sync::LazyLock<Vec<CollectionRule>>=std::sync::LazyLock::new(||
            serde_json::from_slice(include_bytes!("../../../plugins/compat/hid-collections.json")).expect("reviewed HID collections"));
        if self.usage_page!=1||self.usage!=0{return None;}
        RULES.iter().find(|rule|rule.vendor==self.vendor_id&&rule.product==self.product_id)
    }
    pub fn restricted_collection(&self)->bool { self.usage_page==1 && self.usage==0 }

    fn valid(&self, reports: &[Report], reviewable:bool) -> bool {
        self.vendor_id != 0
            && self.product_id != 0
            && self
                .product_name
                .as_ref()
                .is_none_or(|name| label(name, 120))
            && ((self.usage_page >= 0xff00 && self.usage != 0)
                || ((reviewable && self.usage_page==1 && self.usage==0 && self.reviewed_collection().is_none() || self.reviewed_collection().is_some_and(|rule|rule.product_prefix.as_ref().is_none_or(|prefix|
                    self.product_name.as_ref().and_then(|name|name.get(..prefix.len())).is_some_and(|s|s.eq_ignore_ascii_case(prefix)))))
                    && reports.iter().all(|report| {
                        report.id == 0
                            && report.length == 65
                            && matches!(report.direction, Direction::Input | Direction::Output)
                            && (!report.direction.sends()
                                || (report.prefix.len() >= 2 && report.prefix[0] == 0x55))
                    })))
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    GetFeature,
    SetFeature,
    Input,
    Output,
}
impl Direction {
    pub fn sends(self) -> bool {
        matches!(self, Self::SetFeature | Self::Output)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Operation {
    Read,
    Write,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Report {
    pub direction: Direction,
    pub id: u8,
    pub length: usize,
    pub operations: Vec<Operation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prefix: Vec<u8>,
}
impl Report {
    fn valid(&self) -> bool {
        (1..=1024).contains(&self.length)
            && !self.operations.is_empty()
            && self.operations.len() <= 2
            && (self.operations.len() == 1 || self.operations[0] != self.operations[1])
            && (self.direction.sends() || self.prefix.is_empty())
            && self.prefix.len() < self.length
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Switch,
    Enum,
    Range,
    Reading,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OptionItem {
    pub label: String,
    pub value: i32,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NumericRange {
    pub min: i32,
    pub max: i32,
    pub step: i32,
}
impl NumericRange {
    fn valid(&self) -> bool {
        self.min <= self.max
            && self.step > 0
            && (i64::from(self.max) - i64::from(self.min)) % i64::from(self.step) == 0
    }
    fn contains(&self, n: i64) -> bool {
        (i64::from(self.min)..=i64::from(self.max)).contains(&n)
            && (n - i64::from(self.min)) % i64::from(self.step) == 0
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Control {
    pub id: String,
    pub label: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ranges: Vec<NumericRange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<OptionItem>,
}
pub(super) fn identifier(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && !text.starts_with(['.', '-'])
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.'))
}
pub(super) fn digest_valid(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub(super) fn label(text: &str, limit: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= limit && !text.chars().any(char::is_control)
}
impl Control {
    fn valid(&self) -> bool {
        if !identifier(&self.id)
            || !label(&self.label, 72)
            || self.unit.as_ref().is_some_and(|unit| !label(unit, 16))
        {
            return false;
        }
        match self.kind {
            Kind::Range => {
                (1..=8).contains(&self.ranges.len())
                    && self.ranges.iter().all(NumericRange::valid)
                    && self.ranges.windows(2).all(|w| w[0].max < w[1].min)
                    && self.options.is_empty()
            }
            kind => {
                if !self.ranges.is_empty() {
                    return false;
                }
                if kind != Kind::Enum {
                    return self.options.is_empty();
                }
                let mut values = HashSet::new();
                (1..=32).contains(&self.options.len())
                    && self
                        .options
                        .iter()
                        .all(|item| label(&item.label, 72) && values.insert(item.value))
            }
        }
    }
    pub fn accepts(&self, value: &Value) -> bool {
        match self.kind {
            Kind::Switch => value.is_boolean(),
            Kind::Enum => value
                .as_i64()
                .is_some_and(|n| self.options.iter().any(|item| i64::from(item.value) == n)),
            Kind::Range => value
                .as_i64()
                .is_some_and(|n| self.ranges.iter().any(|range| range.contains(n))),
            Kind::Reading => {
                value.as_i64().is_some()
                    || value.as_bool().is_some()
                    || value.as_str().is_some_and(|v| label(v, 128))
            }
        }
    }
}
impl Manifest {
    fn expand_report_profiles(&mut self) -> Result<()> {
        let profiles = std::mem::take(&mut self.report_profiles);
        if profiles.len() > 16
            || profiles.iter().any(|(id, reports)| {
                !identifier(id)
                    || reports.is_empty()
                    || reports.len() > 48
                    || !reports.iter().all(Report::valid)
            })
        {
            return Err(invalid("共享报文权限声明无效。"));
        }
        for model in &mut self.devices {
            if let Some(id) = model.report_profile.take() {
                let Some(profile) = profiles.get(&id).filter(|_| model.reports.is_empty()) else {
                    return Err(invalid("外设共享报文权限未找到或重复声明。"));
                };
                model.reports.clone_from(profile);
            }
        }
        Ok(())
    }

    fn validate(&self) -> Result<()> {
        let version = semver::Version::parse(env!("CARGO_PKG_VERSION"))
            .map_err(|_| invalid("应用版本无效。"))?;
        if self.host.len() > 160 {
            return Err(invalid("插件的应用版本范围无效。"));
        }
        let host = semver::VersionReq::parse(&self.host)
            .map_err(|_| invalid("插件的应用版本范围无效。"))?;
        if !matches!(self.plugin_api,1|2) || !host.matches(&version) {
            return Err(invalid("此插件版本与当前应用不兼容。"));
        }
        if !identifier(&self.id)
            || semver::Version::parse(&self.version).is_err()
            || self.version.len() > 64
            || !label(&self.name, 72)
            || !label(&self.description, 300)
            || self.devices.len()>192 || (self.plugin_api==1 && (self.devices.is_empty() || self.extensions.is_some()))
        {
            return Err(invalid("插件清单无效。"));
        }
        if self.plugin_api==2 { self.extensions.as_ref().ok_or_else(||invalid("缺少 extensions 声明。"))?.validate(self)?; }
        let mut models = HashSet::new();
        let mut selectors = Vec::<(&Selector, Option<&str>)>::new();
        let mut bluetooth_names = HashSet::new();
        let mut probes = HashSet::new();
        if self.probes.len() > 16
            || !self.probes.iter().all(|probe| {
                identifier(&probe.id)
                    && probes.insert(probe.id.as_str())
                    && (1..=16).contains(&probe.reports.len())
                    && probe.reports.iter().any(|report| !report.direction.sends())
                    && probe.reports.iter().all(|report| {
                        report.valid()
                            && report.operations == [Operation::Read]
                            && (!report.direction.sends() || !report.prefix.is_empty())
                    })
            })
        {
            return Err(invalid("设备识别报文声明无效。"));
        }
        let mut used_probes = HashSet::new();
        for model in &self.devices {
            let probe = model.probe.as_deref();
            let mut interfaces = HashSet::new();
            if !identifier(&model.id)
                || !models.insert(&model.id)
                || !label(&model.name, 72)
                || probe.is_some_and(|id| !probes.contains(id))
                || !(1..=12).contains(&model.interfaces.len())
                || !model.interfaces.iter().all(|s| {
                    let reports_allowed = |reports| s.valid(reports,self.plugin_api==2);
                    let probe_allowed = self
                        .probes
                        .iter()
                        .find(|rule| Some(rule.id.as_str()) == probe)
                        .is_none_or(|rule| reports_allowed(&rule.reports));
                    let overlaps = |other: &Selector| s.matches(other) || other.matches(s);
                    if !s.valid(&model.reports,self.plugin_api==2)
                        || !probe_allowed
                        || !interfaces.insert(s)
                        || selectors.iter().any(|(other, previous)| {
                            overlaps(other) && (probe.is_none() || probe != *previous)
                        })
                    {
                        return false;
                    }
                    selectors.push((s, probe));
                    true
                })
                || model.bluetooth_names.len() > 12
                || !model.bluetooth_names.iter().all(|name| {
                    label(name, 120) && bluetooth_names.insert(name.to_ascii_lowercase())
                })
                || model.reports.len() > 48
                || !model.reports.iter().all(Report::valid)
                || model.controls.len() > 32
                || (!model.controls.is_empty() && model.reports.is_empty())
            {
                return Err(invalid("设备接口或报文声明无效。"));
            }
            used_probes.extend(probe);
            let mut controls = HashSet::new();
            if !model
                .controls
                .iter()
                .all(|c| c.valid() && controls.insert(&c.id))
            {
                return Err(invalid("设备控件声明无效。"));
            }
        }
        if used_probes != probes {
            return Err(invalid("设备识别规则未绑定型号。"));
        }
        Ok(())
    }
}

pub(super) struct Package {
    pub manifest: Manifest,
    pub adapter: Vec<u8>,
}
pub(super) fn read_member(
    zip: &mut zip::ZipArchive<Cursor<&[u8]>>,
    name: &str,
    limit: usize,
) -> Result<Vec<u8>> {
    let file = zip
        .by_name(name)
        .map_err(|_| invalid("插件包缺少必要文件。"))?;
    if !file.is_file() || file.is_symlink() {
        return Err(invalid(&format!("插件包中的 {name} 必须是普通文件。")));
    }
    if file.size() > limit as u64 {
        return Err(invalid(&format!("插件包中的 {name} 超过 {} KiB。", limit / 1024)));
    }
    let mut data = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| invalid("无法读取插件包。"))?;
    if data.len() > limit {
        return Err(invalid("插件包文件过大。"));
    }
    Ok(data)
}

impl Package {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let package = Self::decode(bytes)?;
        Guest::new(&package.adapter)?;
        Ok(package)
    }

    // The digest already identifies a package validated at installation. Read only the module on each invocation.
    pub fn adapter_at(root:&std::path::Path, origin:&super::store::Origin)->Result<Vec<u8>>{
        let bytes=super::store::read_limited(&root.join(format!("{}.zip",origin.digest())),MAX_ZIP)?;
        if super::github::sha256(&bytes)!=origin.digest(){return Err(super::storage_error());}
        let mut zip=zip::ZipArchive::new(Cursor::new(bytes.as_slice())).map_err(|_|super::storage_error())?;
        read_member(&mut zip,"adapter.wasm",MAX_WASM)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_ZIP {
            return Err(invalid("插件包超过 5 MiB。"));
        }
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
            .map_err(|_| invalid("插件包不是有效的 ZIP。"))?;
        if !(2..=194).contains(&zip.len()) { return Err(invalid("插件包成员数量无效。")); }
        let json=read_member(&mut zip,"manifest.json",MAX_MANIFEST)?;
        let parse_error=|e:serde_json::Error|invalid(&format!("manifest.json 第 {} 行第 {} 列的字段或类型无效。",e.line(),e.column()));
        let mut manifest:Manifest=serde_json::from_slice(&json).map_err(parse_error)?;
        if manifest.plugin_api==2{
            let raw:Value=serde_json::from_slice(&json).map_err(parse_error)?;
            super::extensions::validate_members(&raw["extensions"])?;
        }
        manifest.expand_report_profiles()?;
        manifest.validate()?;
        super::assets::validate(&mut zip,&manifest)?;
        let adapter = read_member(&mut zip, "adapter.wasm", MAX_WASM)?;
        if manifest.plugin_api==1 {manifest.extensions=super::assets::legacy(bytes); }
        Ok(Self { manifest, adapter })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", tag = "type", deny_unknown_fields)]
pub(super) enum Step {
    Exchange {
        direction: Direction,
        id: u8,
        length: usize,
        #[serde(default)]
        data: Vec<u8>,
    },
    Value {
        value: Value,
        #[serde(default)]
        options: Option<Vec<i32>>,
    },
    ScopedValue {
        value: Value,
        #[serde(default)]
        options: Option<Vec<i32>>,
        scope: String,
    },
    ScopedSubmitted {
        scope: String,
    },
    Submitted,
    Unavailable,
}

pub(super) struct Guest {
    store: Store<StoreLimits>,
    memory: wasmi::Memory,
    step: wasmi::TypedFunc<i32, i32>,
    pointer: usize,
}
fn runtime_error() -> super::AppError {
    super::AppError::new("offline", "插件适配器无法完成请求。", false)
}
impl Guest {
    pub fn new(bytes: &[u8]) -> Result<Self> {
        let mut config = Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let module = Module::new(&engine, bytes).map_err(|_| runtime_error())?;
        if module.imports().next().is_some() {
            return Err(invalid("插件适配器不能导入外部能力。"));
        }
        let limits = StoreLimitsBuilder::new()
            .memory_size(8 * 1024 * 1024)
            .table_elements(256)
            .instances(1)
            .memories(1)
            .tables(1)
            .build();
        let mut store = Store::new(&engine, limits);
        store.limiter(|limit| limit);
        store.set_fuel(100_000).map_err(|_| runtime_error())?;
        let instance = Linker::new(&engine)
            .instantiate(&mut store, &module)
            .map_err(|_| runtime_error())?
            .ensure_no_start(&mut store)
            .map_err(|_| invalid("插件适配器不能包含自动执行入口。"))?;
        let memory = instance
            .get_memory(&store, "memory")
            .ok_or_else(runtime_error)?;
        let getter = instance
            .get_typed_func::<(), i32>(&store, "plugin_buffer_v1")
            .map_err(|_| runtime_error())?;
        let pointer = usize::try_from(getter.call(&mut store, ()).map_err(|_| runtime_error())?)
            .map_err(|_| runtime_error())?;
        if pointer
            .checked_add(MAX_MESSAGE)
            .is_none_or(|end| end > memory.data(&store).len())
        {
            return Err(runtime_error());
        }
        let step = instance
            .get_typed_func::<i32, i32>(&store, "plugin_step_v1")
            .map_err(|_| runtime_error())?;
        Ok(Self {
            store,
            memory,
            step,
            pointer,
        })
    }
    pub fn step(&mut self, input: &impl Serialize) -> Result<Step> { self.invoke(input) }
    pub fn invoke<T: serde::de::DeserializeOwned>(&mut self, input:&impl Serialize)->Result<T> {
        let input = serde_json::to_vec(input).map_err(|_| runtime_error())?;
        if input.len() > MAX_MESSAGE {
            return Err(runtime_error());
        }
        self.memory
            .write(&mut self.store, self.pointer, &input)
            .map_err(|_| runtime_error())?;
        self.store
            .set_fuel(1_000_000)
            .map_err(|_| runtime_error())?;
        let size = usize::try_from(
            self.step
                .call(&mut self.store, input.len() as i32)
                .map_err(|_| runtime_error())?,
        )
        .map_err(|_| runtime_error())?;
        if size == 0 || size > MAX_MESSAGE {
            return Err(runtime_error());
        }
        let mut reply = vec![0; size];
        self.memory
            .read(&self.store, self.pointer, &mut reply)
            .map_err(|_| runtime_error())?;
        serde_json::from_slice(&reply).map_err(|_| runtime_error())
    }
}
