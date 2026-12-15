"""Closed wire format. Never accept free text in the automatic diagnostic."""
from base64 import b64decode, b64encode
from io import BytesIO
import re
from typing import Annotated, Literal

from PIL import Image
from pydantic import BaseModel, ConfigDict, Field, field_validator

from snapshot_v2 import SnapshotV2, VOC


class Record(BaseModel):
    model_config = ConfigDict(extra="forbid", strict=True, allow_inf_nan=False, str_strip_whitespace=True)


ID = Annotated[int, Field(ge=0, le=65535)]
Number = Annotated[float, Field(ge=-1e12, le=1e12)]
Code = Annotated[int, Field(ge=-2147483648, le=2147483647)]
Category = Literal["connection", "function", "missing", "other"]
Status = Literal["pending", "confirmed", "processing", "resolved", "unsupported", "duplicate", "rejected"]
PUBLIC = ("confirmed", "processing", "resolved", "unsupported")
UNIT = Literal["watt","milliwatt","kilowatt","kwh","watt-hour","kilowatt-hour","volt","millivolt",
    "ampere","milliampere","percentage","celsius","kelvin","lux","seconds","minutes",
    "W","A","V","kWh","Wh","%","°C","K","mA","mV","mW","none"]
LABEL = Literal["battery","battery-level","environment","temperature","relative-humidity","humidity",
    "power-consumption","electric-power","total-power","current","voltage","power","on",
    "brightness","light","fan","fan-level","mode","air-conditioner","target-temperature",
    "color-temperature","camera","camera-control","switch","outlet","device-information",
    "router","motor-control","curtain","air-purifier","indicator-light","fault","status",
    "illumination","physical-controls-locked","electric-current","electric-voltage"]
PRIVATE = re.compile(r'https?://|www\.|[\w.+-]+@[\w.-]+\.[a-z]+|(?:\d{1,3}\.){3}\d{1,3}|'
                     r'(?:[a-f\d]{2}[:-]){5}[a-f\d]{2}|\d{9,}|(?:token|password|ssid|cookie|signature|'
                     r'secret|(?:u|d)id|密码|密钥|手机号)\s*[:=：]|[a-z0-9_-]{32}', re.I)


def check_text(text):
    if PRIVATE.search(text) or any(ord(c) < 32 and c not in '\r\n\t' for c in text):
        raise ValueError("private")
    return text


class Meter(Record):
    divisor: Annotated[float, Field(gt=0, le=1e12)]
    unit: UNIT


class Property(Record):
    id: ID
    name: LABEL | None
    format: Literal["bool","uint8","uint16","uint32","uint64","int","int8","int16","int32","int64","float","string","unknown"]
    access: list[Literal["read","write","notify"]] = Field(max_length=3)
    unit: UNIT | None
    range: list[Number] | None = Field(min_length=3, max_length=3)
    choices: list[Annotated[int, Field(ge=-65535, le=65535)]] = Field(max_length=128)
    supported: bool
    binding: Literal["power","toggle","enum","range","command","reading"] | None = None
    meter: Meter | None = None
    code: Code | None = None
    cachedReading: Number | None = None


class Action(Record):
    id: ID
    inputs: list[ID] = Field(max_length=64)
    outputs: list[ID] = Field(max_length=64)
    supported: bool


class Event(Record):
    id: ID
    arguments: list[ID] = Field(max_length=64)


class Service(Record):
    id: ID
    name: LABEL | None
    properties: list[Property] = Field(max_length=1024)
    actions: list[Action] = Field(max_length=1024)
    events: list[Event] = Field(max_length=1024)


class Camera(Record):
    decoder: Literal["system","software","opening","failed","keyframe"] | None = None
    codec: Literal["h264","hevc"] | None = None
    route: Literal["lan","relay","punch","cloud"] | None = None
    stage: str | None = None

    @field_validator("stage")
    @classmethod
    def valid_stage(cls, value):
        # Older clients sent these historical labels before stages were unified.
        legacy = {"description", "inventory", "auth", "media", "decode", "vendor", "protocol"}
        if value is not None and value not in VOC["camera"]["stage"] and value not in legacy:
            raise ValueError("invalid diagnostic")
        return value

    transport: Literal["tcp","udp","https"] | None = None
    protocol: Code | None = None
    businessCode: Code | None = None
    queueDrops: Code | None = None
    reassemblyDrops: Code | None = None
    decodeFailures: Code | None = None


class Capabilities(Record):
    version: ID
    readOnly: bool
    standard: bool
    properties: ID
    actions: ID
    events: ID
    privateFeatures: ID


class Snapshot(Record):
    schemaVersion: Literal[1]
    version: str = Field(pattern=r"^\d{1,4}\.\d{1,4}\.\d{1,4}$")
    os: Literal["windows","macos","linux"]
    arch: Literal["x86_64","x86","aarch64","arm"]
    build: int | None = Field(ge=0, le=999999)
    model: str = Field(max_length=80)
    online: bool
    firmware: str | None = Field(pattern=r"^[0-9]{1,6}\.[0-9]{1,6}\.[0-9]{1,6}(_[0-9]{1,6})?$")
    services: list[Service] = Field(max_length=128)
    camera: Camera | None = None
    capabilities: Capabilities | None = None
    truncated: bool

    @field_validator("model")
    @classmethod
    def valid_model(cls, value):
        if value != "unknown" and (value.count('.') != 2 or any(
            not re.fullmatch(r"[a-z0-9_-]{1,32}", s) or not re.search("[a-z]", s)
            for s in value.split('.'))):
            raise ValueError("model")
        return check_text(value)


class Report(Record):
    requestId: str = Field(pattern=r"^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$")
    category: Category
    description: str = Field(min_length=1, max_length=500)
    images: list[Annotated[str, Field(max_length=2_800_000)]] = Field(max_length=3)
    snapshot: Annotated[Snapshot | SnapshotV2, Field(discriminator="schemaVersion")]
    _check = field_validator("description")(check_text)

    @field_validator("snapshot", mode="before")
    @classmethod
    def check_version(cls, value):
        if not isinstance(value, dict) or type(value.get("schemaVersion")) is not int:
            raise ValueError("invalid diagnostic")
        return value


class Edit(Record):
    status: Status
    product: str = Field(max_length=80)
    summary: str = Field(max_length=500)
    reply: str = Field(max_length=1200)
    version: str = Field(pattern=r"^(\d{1,4}\.\d{1,4}\.\d{1,4})?$")
    notes: str = Field(max_length=2000)
    duplicateOf: str = Field(pattern=r"^([A-F0-9]{12})?$")
    published: bool
    revision: int = Field(ge=0)
    publicImageIndices: list[Annotated[int, Field(ge=0, le=2)]] | None = Field(default=None, max_length=3)
    _check = field_validator("product","summary","reply","notes")(check_text)

    @field_validator("publicImageIndices")
    @classmethod
    def unique_public_image_indices(cls, indices):
        if indices is None or len(set(indices)) != len(indices):
            raise ValueError("invalid selection")
        return indices


def sanitize(raw):
    try:
        with Image.open(BytesIO(b64decode(raw, validate=True)), formats=["JPEG"]) as im:
            if max(im.size) > 1920:
                raise ValueError()
            # Copy pixels only, without EXIF, comments, ICC, or trailing data.
            clean = Image.new("RGB", im.size)
            clean.paste(im)
            out = BytesIO()
            clean.save(out, "JPEG", quality=88)
            return b64encode(out.getvalue()).decode("ascii")
    except Exception:
        raise ValueError("image") from None
