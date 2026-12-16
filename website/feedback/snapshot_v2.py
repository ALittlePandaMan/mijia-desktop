"""Private automatic snapshot. No arbitrary labels, identifiers or error text."""
import json
import re
from pathlib import Path
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field, field_validator, model_validator

VOC = json.loads(Path(__file__).with_name("feedback-vocabulary.json").read_text("utf8"))
VOC["prior"] = {k: v for k, v in VOC["camera"].items()
                if k not in {"priorError", "playback", "secondaryPlayback", "timeline",
                             "mediaProfile", "sdProfile", "batteryWake"}}
# Same address formats as the desktop snapshot's embedded_address().
PRIVATE = re.compile(r"[0-9a-f]{12}|(?:[0-9a-f]{2}[.:_-]){5}[0-9a-f]{2}|(?:[0-9a-f]{4}[.:_-]){2}[0-9a-f]{4}|"
                     r"\d{9}|token|password|cookie|signature|secret|ssid|(?:^|[.:_-])(?:uid|did|mac|key|imei|ip)(?:[.:_-]|$)", re.I)
MODEL = re.compile(r"[a-zA-Z0-9_-]{1,32}(?:\.[a-zA-Z0-9_-]{1,32}){2}")
URN = re.compile(r"urn:miot-spec-v2:device:([a-z][a-z0-9-]{0,63}):[0-9A-Fa-f]{8}:[a-zA-Z0-9_-]{1,64}:[0-9]{1,6}(?::[0-9A-Fa-f]{8})?")
FW = re.compile(r"v?[0-9]{1,6}(?:\.[0-9]{1,6}){2}(?:_[0-9]{1,6}(?:\.[0-9]{1,6})?|\.[0-9]{1,6})?")
IID = Annotated[int, Field(ge=1, le=65535)]
Count = Annotated[int, Field(ge=0, le=65535)]
Code = Annotated[int, Field(ge=-2147483648, le=2147483647)]
Number = Annotated[int | float, Field(ge=-1e12, le=1e12)]
Age = Literal["fresh", "recent", "stale", "none"]


def require(test):
    if not test:
        raise ValueError("invalid diagnostic")


def public_model(model):
    if (isinstance(model, str) and MODEL.fullmatch(model) and re.search("[a-zA-Z]", model.split(".")[1])
            and not PRIVATE.search(model)):
        return model
    return "unknown"


def allowed(key, value):
    return value is None or value in VOC[key]


def check_branch(value, rule):
    # Exactly the same finite field tree and bounds as the Rust projection.
    if type(rule) is list:
        require(any(type(x) is type(value) and x == value for x in rule))
    elif type(rule) is int:
        require(type(value) is int and 0 <= value <= rule)
    elif rule == "bool":
        require(type(value) is bool)
    elif rule == "code":
        require(type(value) is int and -(2**31) <= value < 2**31)
    elif rule == "lengths":
        require(type(value) is list and len(value) == 5)
        for n in value:
            check_branch(n, 65535)
    elif rule == "timeline":
        require(type(value) is list and len(value) <= 5)
        for item in value:
            check_branch(item, "timing")
            require(set(item) == {"stage", "ms"})
    elif rule == "mode":
        check_branch(value, VOC[rule])
    else:
        fields = VOC[rule]
        require(type(value) is dict and value.keys() <= fields.keys())
        for key, item in value.items():
            check_branch(item, fields[key])


class Closed(BaseModel):
    model_config = ConfigDict(extra="forbid", strict=True, allow_inf_nan=False)


class Error(Closed):
    op: Literal["loadPanel","setProperty","doAction","energyReport","sensorHistory","vacuumMap","cameraPlay"]
    siid: IID | None = None
    piid: IID | None = None
    aiid: IID | None = None
    kind: str
    businessCode: Code | None = None
    verified: bool | None = None
    ageBucket: Age

    @model_validator(mode="after")
    def valid(self):
        require(self.kind in VOC["kinds"] and not (self.piid and self.aiid))
        return self


class Capabilities(Closed):
    version: Count
    family: str | None = None
    category: str | None = None
    profile: Literal["standard","none"]
    readOnly: bool
    standard: bool
    properties: Count
    actions: Count
    events: Count
    privateFeatures: list[str] = Field(max_length=64)

    @model_validator(mode="after")
    def valid(self):
        require(allowed("family", self.family) and allowed("device", self.category))
        require(all(x in VOC["feature"] for x in self.privateFeatures))
        return self


class Member(Closed):
    id: IID
    name: str | None = None
    vendorExtension: bool = False
    role: str | None = None

    def check(self, kind, service=None):
        require(allowed(kind, self.name) and (self.vendorExtension or self.name is not None))
        if not self.vendorExtension:
            require(self.name in VOC["standardCodes"][kind])
        if self.role is not None:
            require(service and self.name and self.role == service + "." + self.name)


class Choice(Closed):
    value: int = Field(ge=-65535, le=65535)
    name: str | None = None

    @field_validator("name")
    @classmethod
    def valid(cls, v):
        require(allowed("choice", v))
        return v


class Meter(Closed):
    unit: Literal["W", "A", "V", "kWh"]
    divisor: Number = Field(gt=0)


class Property(Member):
    format: Literal["bool","uint8","uint16","uint32","uint64","int","int8","int16","int32","int64","float","double","string","unknown"]
    access: list[Literal["read","write","notify"]] = Field(max_length=3)
    supported: bool
    unit: str | None = None
    range: list[Number] | None = Field(default=None,min_length=3,max_length=3)
    choices: list[Choice] = Field(max_length=128)
    binding: Literal["power","toggle","enum","range","command","reading"] | None = None
    meter: Meter | None = None
    readStatus: Literal["ok","error","unread","reportedFallback"] | None = None
    valueState: Literal["present","null","outOfRange","typeMismatch"] | None = None
    code: Code | None = None
    hasReportedFallback: bool | None = None
    cachedValue: bool | int | float | None = None

    @model_validator(mode="after")
    def valid(self):
        require(allowed("unit", self.unit))
        if "read" not in self.access:
            require(all(v is None for v in (self.readStatus, self.valueState, self.hasReportedFallback,
                                           self.code, self.cachedValue, self.meter)))
            return self
        require(self.readStatus and self.valueState and self.hasReportedFallback is not None)
        require(self.code is None or (self.code != 0 and self.readStatus in ("reportedFallback","error")))
        require(self.readStatus != "reportedFallback" or self.hasReportedFallback)
        if self.cachedValue is not None:
            require(self.readStatus == "ok" and self.valueState == "present" and self.supported)
            v = self.cachedValue
            require((type(v) is bool) == (self.format == "bool"))
            require(self.format not in {"string","unknown"})
            if self.format not in {"float","double","bool"}:
                require(type(v) is int)
                bits = int(self.format.lstrip("uint") or "32")
                require(0 <= v < 2**bits if self.format.startswith("u") else -(2**(bits-1)) <= v < 2**(bits-1))
            if self.choices:
                require(type(v) is int and any(c.value == v for c in self.choices))
            if self.range:
                lo, hi, step = self.range
                require(type(v) is not bool and lo <= v <= hi and step >= 1e-12)
                require(abs((v-lo)/step - round((v-lo)/step)) <= 1e-6)
        return self


class Action(Member):
    inputs: list[IID] = Field(max_length=64)
    outputs: list[IID] = Field(max_length=64)
    supported: bool


class Event(Member):
    arguments: list[IID] = Field(max_length=64)


class Service(Member):
    properties: list[Property] = Field(max_length=1024)
    actions: list[Action] = Field(max_length=1024)
    events: list[Event] = Field(max_length=1024)


def meter_kind(model, urn, service, prop):
    unit = prop.unit or ""
    for m, s, p, sn, pn, fmt, u, kind, div, types in VOC["meterBindings"]:
        if (m,s,p,sn,pn,fmt,u) == (model,service.id,prop.id,service.name,prop.name,prop.format,unit) and urn in types:
            return kind, div
    if service.vendorExtension or prop.vendorExtension:
        return None, None
    kind = VOC["meterStandard"].get(service.name, {}).get(prop.name)
    if not kind or (kind == "energy" and model in VOC["conflicting"]):
        return None, None
    if [model, kind] in VOC["unverifiedMeters"] or any(
            m == model and k == kind for m, *_, k, div, types in VOC["meterBindings"]):
        return None, None
    return kind, VOC["meterUnits"][kind].get(unit)


def check_value(service, prop, sensitive):
    v = prop.cachedValue
    if v is None:
        return
    require(not sensitive)
    if prop.meter:
        require(type(v) in (int,float) and 0 <= v < 1e8)
        return
    require(not service.vendorExtension and not prop.vendorExtension and prop.name in VOC["readingPairs"].get(service.name, []))
    require((prop.unit or "none") in VOC["readingUnits"].get(prop.name, []))
    rule = VOC["readings"].get(prop.name)
    if rule == "bool":
        require(type(v) is bool)
    elif rule == "enum" or (rule == "level" and prop.choices):
        require(type(v) is int and prop.choices)
    elif rule == "level":
        require(type(v) is int and 0 <= v <= 100)
    else:
        require(isinstance(rule,list) and type(v) in (int,float) and rule[0] <= v <= rule[1])


class SnapshotV2(Closed):
    schemaVersion: Literal[2]
    version: str = Field(pattern=r"^[0-9]{1,4}\.[0-9]{1,4}\.[0-9]{1,4}$")
    os: Literal["windows","macos","linux"]
    arch: Literal["x86_64","x86","aarch64","arm"]
    build: int | None = Field(default=None, ge=0, le=999999)
    model: str
    online: bool
    specType: str | None = None
    firmware: str | None = None
    region: Literal["cn","de","us","ru","tw","sg","in","i2"] | None = None
    cameraProfileEligible: bool | None = None
    sharedReadOnly: bool
    individuallyShared: bool
    homeShared: bool | None = None
    virtualShared: bool | None = None
    didKind: Literal["blt","miwifi","ir","group","standard"]
    isSplitChannel: bool
    controlServiceId: IID | None = None
    groupMemberCount: Count | None = None
    hasPartner: bool
    unsupportedKind: Literal["device","panel","readOnly","unsupported"] | None = None
    panelSource: Literal["live","specCache","none"]
    panelAgeBucket: Age
    uiTemplate: str | None = None
    largeCardLayout: str | None = None
    washerDrumsCount: Count | None = None
    hasPurifier: bool | None = None
    hasDispenser: bool | None = None
    services: list[Service] = Field(max_length=128)
    capabilities: Capabilities | None = None
    camera: dict[str, Any] | None = None
    recentErrors: list[Error] = Field(max_length=5)
    truncated: bool

    @model_validator(mode="after")
    def valid(self):
        model = self.model
        require(model == public_model(model))
        if self.firmware is not None:
            require(FW.fullmatch(self.firmware))
            parts = self.firmware.removeprefix("v").split(".")
            require("_" in self.firmware or len(parts) != 4 or any(int(x) > 255 for x in parts))
        category = None
        if self.specType:
            match = URN.fullmatch(self.specType)
            require(match and not PRIVATE.search(self.specType) and match[1] in VOC["device"])
            category = match[1]
            require(self.specType.split(":")[4].upper() in VOC["standardCodes"]["device"].get(category, []))
        elif self.specType is not None:
            raise ValueError("empty spec")
        require(allowed("templates", self.uiTemplate) and allowed("layouts", self.largeCardLayout))
        if self.camera is not None:
            require(category in {"camera","video-doorbell","doorbell"} or
                    any(part in model for part in (".camera.",".cateye.")))
            check_branch(self.camera, "camera")
        sensitive = not category or model == "unknown" or self.unsupportedKind == "panel" or any((c or "").lower() in VOC["sensitiveCategories"] for c in
                        (category, model.split(".")[1] if model != "unknown" else None,
                         self.capabilities.category if self.capabilities else None))
        if self.capabilities and self.capabilities.family in {"security","health"}:
            sensitive = True
        count = 0
        # Re-count all candidates, including channels that carry no meter block.
        candidates = set()
        ambiguous = set()
        for service in self.services:
            for prop in service.properties:
                if prop.supported and "read" in prop.access and "write" not in prop.access and not prop.choices:
                    kind, _ = meter_kind(model, self.specType, service, prop)
                    kind = kind or VOC["meterStandard"].get(service.name, {}).get(prop.name)
                    if kind in candidates:
                        ambiguous.add(kind)
                    candidates.add(kind)
        require(len({s.id for s in self.services}) == len(self.services))
        for service in self.services:
            service.check("service")
            for kind, members in (("property",service.properties),("action",service.actions),("event",service.events)):
                require(len({item.id for item in members}) == len(members))
                count += len(members)
                require(count <= 1024)
                for member in members:
                    member.check(kind,service.name)
            for prop in service.properties:
                if prop.meter:
                    kind, div = meter_kind(model, self.specType, service, prop)
                    require(category and model != "unknown" and self.unsupportedKind != "panel"
                            and prop.supported and prop.format not in {"string","bool","unknown"}
                            and not prop.choices and kind and div and prop.meter.unit == VOC["meters"][kind]
                            and prop.meter.divisor == div and kind not in ambiguous and "write" not in prop.access
                            and sum(s.name == service.name for s in self.services) == 1
                            and sum(p.name == prop.name for p in service.properties) == 1)
                if prop.cachedValue is not None:
                    require(self.panelSource == "live")
                check_value(service, prop, sensitive)
        return self
