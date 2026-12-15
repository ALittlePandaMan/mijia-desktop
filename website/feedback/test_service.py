from base64 import b64encode, b64decode
from io import BytesIO
import os
import tempfile
import unittest
import uuid
from PIL import Image
from fastapi.testclient import TestClient
import service as s


class Tests(unittest.TestCase):
    def setUp(self):
        folder=tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        s.DB=os.path.join(folder.name,"test.sqlite")
        s.limits.clear()
        s.initialize()
        self.http=TestClient(s.app,base_url=s.ORIGIN+s.PREFIX+"/")
        self.addCleanup(self.http.close)
        buffer=BytesIO()
        Image.new("RGB",(10,10)).save(buffer,"JPEG",comment=b"SECRET")
        self.data=dict(requestId=str(uuid.uuid4()),category="connection",description="private text",
            images=[b64encode(buffer.getvalue()+b"SECRET").decode()],
            snapshot=dict(schemaVersion=1,model="vendor.test.device",os="windows",build=22621,
                version="0.1.6",arch="x86_64",online=False,firmware=None,services=[],truncated=False))
        self.edit=dict(product="测试产品",summary="无法连接",reply="正在核实",version="",
            status="confirmed",published=True,notes="private note",duplicateOf="",revision=0)

    def login(self):
        password=uuid.uuid4().hex
        os.environ["FEEDBACK_PASSWORD_HASH"]=s.ph.hash(password)
        self.http.headers["origin"]=s.ORIGIN
        r=self.http.post("admin/session",json={"password":password})
        self.assertEqual(r.status_code,200)
        self.http.headers["x-csrf-token"]=r.json()["csrf"]

    def test_visibility(self):
        r=self.http.post("reports",json=self.data)
        self.assertEqual(r.status_code,200,r.text)
        self.assertEqual(self.http.post("reports",json=self.data).json(),r.json())
        self.assertEqual(self.http.post("reports",json={**self.data,"description":"changed"}).status_code,409)
        number=r.json()["number"]
        path="admin/reports/"+number
        public="public/reports/"+number
        self.assertEqual(self.http.get(path).status_code,401)
        self.assertEqual(self.http.get(public).status_code,404)
        self.assertEqual(self.http.get("public/reports").json()["total"],0)
        self.login()
        raw=self.http.get(path).json()
        self.assertNotIn(b"SECRET",b64decode(raw["images"][0]))
        self.assertEqual(self.http.patch(path,headers={"x-csrf-token":"wrong"},json=self.edit).status_code,403)
        self.assertEqual(self.http.patch(path,headers={"origin":"https://example.invalid"},json=self.edit).status_code,403)
        self.assertEqual(self.http.patch(path,json={**self.edit,"status":"pending"}).status_code,422)
        self.assertTrue(self.http.patch(path,json=self.edit).is_success)
        self.assertEqual(self.http.patch(path,json=self.edit).status_code,409)
        for route in [public,"public/reports?q=device"]:
            response=self.http.get(route)
            self.assertIn("无法连接",response.text)
            for key in ["private","snapshot","images","notes","description","requestId","duplicateOf"]:
                self.assertNotIn(key,response.text)
        self.assertTrue(self.http.request("DELETE",path,json={}).is_success)
        self.assertNotIn("snapshot",self.http.get(path).json())
        self.assertTrue(self.http.patch(path,json={**self.edit,"revision":2,"published":False}).is_success)
        self.assertEqual(self.http.get(public).status_code,404)
        self.assertTrue(self.http.request("DELETE",path+"?private=false",json={}).is_success)
        self.assertEqual(self.http.get(path).status_code,404)

    def test_merge_and_snapshot(self):
        self.data["snapshot"].update(capabilities=dict(version=2,standard=True,readOnly=False,
            properties=1,actions=0,events=0,privateFeatures=0),
            services=[dict(id=2,name="battery",actions=[],events=[],properties=[
                dict(id=1,name="battery-level",format="uint8",binding="reading",unit="percentage",
                     supported=True,access=["read"],choices=[],range=[0,100,1],cachedReading=0)])])
        first=self.http.post("reports",json=self.data).json()["number"]
        second=self.http.post("reports",json={**self.data,"requestId":str(uuid.uuid4())}).json()["number"]
        self.login()
        merged={**self.edit,"duplicateOf":first,"status":"duplicate","published":False}
        self.assertTrue(self.http.patch("admin/reports/"+second,json=merged).is_success)
        self.assertEqual(self.http.patch("admin/reports/"+first,json={**merged,"duplicateOf":second}).status_code,422)
        self.assertEqual(self.http.get("public/reports").json()["total"],0)
        self.assertEqual(self.http.get("admin/reports/"+second).json()["duplicateOf"],first)
        self.assertTrue(self.http.request("DELETE","admin/reports/"+first+"?private=false",json={}).is_success)
        self.assertEqual(self.http.get("admin/reports/"+second).json()["status"],"pending")

    def test_expiry(self):
        number=self.http.post("reports",json=self.data).json()["number"]
        with s.database() as db:
            db.execute("UPDATE reports SET created=0")
        self.login()
        self.assertNotIn("description",self.http.get("admin/reports/"+number).json())
        s.purge()
        self.assertEqual(self.http.get("admin/reports").json()["total"],0)

    def test_reject_private(self):
        for key in ["uid","did","password","ip","token","home","url","mac"]:
            bad={**self.data["snapshot"],key:"canary"}
            response=self.http.post("reports",json={**self.data,"snapshot":bad})
            self.assertEqual(response.status_code,422)
            self.assertNotIn("canary",response.text)
        for text in ["https://example.invalid","00:11:22:33:44:55","127.0.0.1","Token=CANARY"]:
            self.assertEqual(self.http.post("reports",json={**self.data,"description":text}).status_code,422)
        self.assertEqual(self.http.post("reports",json={**self.data,"images":["invalid"]}).status_code,422)
        self.assertEqual(self.http.post("reports",json={**self.data,"snapshot":{**self.data["snapshot"],"camera":{"codec":"canary"}}}).status_code,422)
        self.http.post("reports",json=self.data)
        self.assertEqual(self.http.post("reports",json=self.data).status_code,429)

    def fixture(self, name):
        import json
        from pathlib import Path
        return json.loads((Path(__file__).parent/"fixtures"/(name+".json")).read_text("utf8"))

    def test_v2_private_admin_and_duplicate(self):
        for name in ("curtain", "outlet", "camera"):
            payload = dict(self.data, requestId=str(uuid.uuid4()), snapshot=self.fixture(name))
            response = self.http.post("reports", json=payload)
            self.assertEqual(response.status_code, 200, response.text)
            self.assertEqual(self.http.post("reports", json=payload).json(), response.json())
            number = response.json()["number"]
            self.assertEqual(self.http.get("admin/reports/"+number).status_code, 401)
            self.login()
            data = self.http.get("admin/reports/"+number).json()
            self.assertEqual(data["snapshot"]["schemaVersion"], 2)
            self.assertTrue(self.http.patch("admin/reports/"+number, json=self.edit).is_success)
            for path in ("public/reports", "public/reports/"+number):
                page = self.http.get(path)
                self.assertTrue(page.is_success)
                for private in ("snapshot", "cachedValue", "recentErrors", "specType", "panelSource", "cloudRead"):
                    self.assertNotIn(private, page.text)
            self.http.cookies.clear()

    def test_v2_contract_and_redaction(self):
        from copy import deepcopy
        from snapshot_v2 import SnapshotV2, VOC
        from pydantic import ValidationError
        curtain = self.fixture("curtain")
        camera = self.fixture("camera")
        outlet = self.fixture("outlet")
        for model in ("qushui.bed.001", "limi.camera.11", "090615.switch.ak03", "xiaomi.watch.band1A"):
            SnapshotV2.model_validate(dict(curtain, model=model, services=[]))
        for fw in ("4.0.9", "v4.0.9_0010", "5.3.1.0383", "4.0.9_0010.0012"):
            SnapshotV2.model_validate(dict(curtain, firmware=fw))
        self.assertEqual(len(VOC["camera"]["stage"]), 13)
        from schema import Snapshot
        for stage in VOC["camera"]["stage"]:
            SnapshotV2.model_validate(dict(camera, camera={"stage": stage}))
            Snapshot.model_validate(dict(self.data["snapshot"], camera={"stage": stage}))
        Snapshot.model_validate(dict(self.data["snapshot"], camera={"stage": "description"}))
        with self.assertRaises(ValidationError):
            Snapshot.model_validate(dict(self.data["snapshot"], camera={"stage": "canary"}))
        bad = [dict(curtain, firmware=x) for x in ("192.0.2.5", "v127.0.0.1", "1.2.3_TOKEN", "1.2.3.456abc")]
        bad += [dict(curtain, model=x) for x in ("a.22.test", "a.sensor.123456789", "a.door.aa-bb-cc-dd-ee-ff",
                                                     "uid.sensor.test", "a.sensor.password", "a.sensor.0a1122334455")]
        bad += [dict(camera, camera=x) for x in (
            {"stage": "canary"}, {"protocol": True}, {"media": {"token": "canary"}},
            {"remoteProbe": {"ip": "192.0.2.1"}}, {"priorError": {"priorError": {}}},
            {"cloudRead": {"url": "https://example.invalid/canary"}},
            {"secondaryPlayback": {"lastPlay": {"key": "canary"}}},
            {"timeline": [{"stage": "firstMedia", "ms": 123456789}]} )]
        bad += [dict(curtain, panelSource="specCache"), dict(curtain, model="abc.lock.001"),
                dict(curtain, model="unknown"), dict(curtain, specType=None),
                dict(curtain, specType=curtain["specType"]+":canary"),
                dict(curtain, specType=curtain["specType"].replace("0000A00C","00000099")),
                dict(curtain, recentErrors=[{"op":"loadPanel", "kind":"network", "ageBucket":"fresh"}]*6)]
        for extra in (dict(unit="watt"),dict(name="contact-state"),dict(name="timestamp"),dict(name="uid"),
                      dict(vendorExtension=True),dict(cachedValue=101),dict(cachedValue=False),
                      dict(cachedValue="canary"),dict(format="string"),dict(code=0),
                      dict(readStatus="reportedFallback",hasReportedFallback=True),
                      dict(range=[1,100,2]),dict(access=["write"]),dict(choices=[dict(value=60,name="canary")])):
            modified = deepcopy(curtain)
            prop = next(p for s in modified["services"] for p in s["properties"] if p["name"]=="target-position")
            prop.update(extra)
            bad.append(modified)
        bad_meter = deepcopy(outlet)
        bad_meter["services"][0]["properties"][0]["meter"]["divisor"]=1
        bad.append(bad_meter)
        for model in ("chuangmi.plug.212a01", "cuco.plug.cp2"):
            # A trusted unit alone cannot admit statistics-only / unverified counters.
            unverified = deepcopy(outlet)
            unverified["model"] = model
            unverified["services"][0]["properties"][0].update(
                name="power-consumption", unit="kWh", id=1, role="power-consumption.power-consumption",
                meter=dict(unit="kWh", divisor=1))
            bad.append(unverified)
        ambiguous = deepcopy(outlet)
        extra = deepcopy(ambiguous["services"][0])
        extra["id"] = 4
        del extra["properties"][0]["meter"]
        del extra["properties"][0]["cachedValue"]
        ambiguous["services"].append(extra)
        bad.append(ambiguous)
        for i, value in enumerate(bad):
            with self.subTest(i=i), self.assertRaises(ValidationError):
                SnapshotV2.model_validate(value)
        result = self.http.post("reports", json=dict(self.data, snapshot=dict(camera, camera={"token":"canary"})))
        self.assertEqual(result.status_code,422)
        self.assertEqual(result.json(),{"error":422})
        with s.database() as db:
            self.assertEqual(db.execute("SELECT count(*) FROM originals").fetchone()[0],0)

    def test_v2_large_snapshot(self):
        from copy import deepcopy
        payload = self.fixture("curtain")
        service = payload["services"][0]
        base = next(p for p in service["properties"] if p["name"]=="target-position")
        service["properties"] = [dict(deepcopy(base), id=i, choices=[{"value": n} for n in range(128)])
                                 for i in range(1, 321)]
        result = self.http.post("reports",json=dict(self.data,snapshot=payload))
        self.assertEqual(result.status_code,413,result.text)
        with s.database() as db:
            self.assertEqual(db.execute("SELECT count(*) FROM originals").fetchone()[0],0)
