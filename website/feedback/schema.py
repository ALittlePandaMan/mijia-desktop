"""Closed wire format. Never accept free text in the automatic diagnostic."""
from base64 import b64decode, b64encode
from io import BytesIO
import re
import unicodedata
from typing import Annotated, Literal

from PIL import Image
from pydantic import BaseModel, ConfigDict, Field, field_validator

from snapshot_v2 import SnapshotV2


class Record(BaseModel):
    model_config = ConfigDict(extra="forbid", strict=True, allow_inf_nan=False, str_strip_whitespace=True)


Category = Literal["connection", "function", "missing", "other"]
Status = Literal["pending", "confirmed", "processing", "resolved", "unsupported", "duplicate", "rejected"]
PUBLIC = ("confirmed", "processing", "resolved", "unsupported")
# Only exempt verified MIoT errors from the long-number rule. All other
# patterns still inspect the complete text, including credentials and URLs.
MIOT_ERROR = re.compile(r"(?<![a-zA-Z0-9_-])-704(?:002000|010000|030003|030013|042011|083036|220043)(?![a-zA-Z0-9_-])")
PRIVATE = re.compile(r'https?://|www\.|[\w.+-]+@[\w.-]+\.[a-z]+|(?:\d{1,3}\.){3}\d{1,3}|'
                     r'(?:[a-f\d]{2}[:_-]){5}[a-f\d]{2}|(?:[a-f\d]{4}\.){2}[a-f\d]{4}|[a-f\d]{12}|'
                     r'(?:token|password|ssid|cookie|signature|secret|(?:u|d)id|密码|密钥|手机号)\s*[:=：]|'
                     r'[a-z0-9_-]{32}', re.I)


def check_text(text):
    normalized = unicodedata.normalize("NFKC", text)
    if (PRIVATE.search(normalized) or re.search(r"\d{9,}", MIOT_ERROR.sub(" ", normalized))
            or any(ord(c) < 32 and c not in '\r\n\t' for c in text)):
        raise ValueError("private")
    return text


class Report(Record):
    requestId: str = Field(pattern=r"^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$")
    category: Category
    description: str = Field(min_length=1, max_length=500)
    images: list[Annotated[str, Field(max_length=2_800_000)]] = Field(max_length=3)
    snapshot: SnapshotV2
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
