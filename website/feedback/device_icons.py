"""Map validated device evidence to one of the website's public icon names."""
import json
from pathlib import Path
import re

RULES = json.loads(Path(__file__).with_name("device-icons.json").read_text(encoding="utf-8"))
UNKNOWN_ICON = "device"


def device_icon(model, *, snapshot=None, product=""):
    parts = model.lower().split(".")
    family = parts[1] if len(parts) == 3 else ""
    if icon := RULES["exceptions"].get(family):
        return icon

    if snapshot is not None and snapshot.schemaVersion == 2:
        if snapshot.specType:
            category = snapshot.specType.split(":")[3]
            if icon := RULES["categories"].get(category):
                return icon
        if snapshot.capabilities and (icon := RULES["categories"].get(snapshot.capabilities.category)):
            return icon

    if icon := RULES["modelFamilies"].get(family) or RULES["categories"].get(family):
        return icon
    name = product.lower()
    for icon, keywords in RULES["keywords"].items():
        for keyword in keywords:
            if keyword.isascii():
                if re.search(r"(?<![a-z0-9])" + re.escape(keyword) + r"(?![a-z0-9])", name):
                    return icon
            elif keyword in name:
                return icon
    return UNKNOWN_ICON
