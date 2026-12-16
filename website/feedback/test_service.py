from base64 import b64encode, b64decode
from io import BytesIO
import json
import os
from pathlib import Path
import tempfile
import unittest
import uuid
from PIL import Image
from fastapi.testclient import TestClient
import service as s
from device_icons import device_icon, RULES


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
            snapshot=dict(schemaVersion=2,model="vendor.test.device",os="windows",build=22621,
                version="0.1.6",arch="x86_64",online=False,services=[],truncated=False,
                sharedReadOnly=False,individuallyShared=False,didKind="standard",isSplitChannel=False,
                hasPartner=False,panelSource="none",panelAgeBucket="none",recentErrors=[]))
        self.edit=dict(product="测试产品",summary="无法连接",reply="正在核实",version="",
            status="confirmed",published=True,notes="private note",duplicateOf="",revision=0)

    def login(self):
        password=uuid.uuid4().hex
        os.environ["FEEDBACK_PASSWORD_HASH"]=s.ph.hash(password)
        self.http.headers["origin"]=s.ORIGIN
        r=self.http.post("admin/session",json={"password":password})
        self.assertEqual(r.status_code,200)
        self.http.headers["x-csrf-token"]=r.json()["csrf"]

    def test_health_reports_only_the_accepted_snapshot_version(self):
        response = self.http.get("health")
        self.assertEqual(response.status_code, 200)
        self.assertEqual(response.json(), {"ok": True, "snapshotSchemaVersion": 2})
        version = response.json()["snapshotSchemaVersion"]
        self.assertIs(type(version), int)
        self.assertEqual(self.http.post("reports", json=dict(self.data,
            snapshot=dict(self.data["snapshot"], schemaVersion=version))).status_code, 200)
        self.assertEqual(self.http.get("health").json(), response.json())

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
            for key in ["private","snapshot","notes","description","requestId","duplicateOf"]:
                self.assertNotIn(key,response.text)
            data = response.json()
            if route == public:
                self.assertEqual(data["images"], [])
                self.assertNotIn("version", data)
                self.assertTrue(all("version" not in event for event in data["history"]))
            else:
                self.assertNotIn("images", data["items"][0])
        self.assertTrue(self.http.request("DELETE",path,json={}).is_success)
        self.assertNotIn("snapshot",self.http.get(path).json())
        self.assertTrue(self.http.patch(path,json={**self.edit,"revision":2,"published":False}).is_success)
        self.assertEqual(self.http.get(public).status_code,404)
        self.assertTrue(self.http.request("DELETE",path+"?private=false",json={}).is_success)
        self.assertEqual(self.http.get(path).status_code,404)

    def test_merge_and_snapshot(self):
        self.data["snapshot"] = self.fixture("curtain")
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

    def test_only_v2_submissions(self):
        old = dict(schemaVersion=1,model="vendor.test.device",os="windows",build=22621,
                   version="0.1.6",arch="x86_64",online=False,firmware=None,services=[],truncated=False)
        for snapshot in [old, {}, *[dict(self.data["snapshot"],schemaVersion=v) for v in (1,2.0,"2",True,3)]]:
            self.assertEqual(self.http.post("reports",json=dict(self.data,snapshot=snapshot)).status_code,422)
        self.assertEqual(self.http.post("reports",json=self.data).status_code,200)

    def test_miot_errors_do_not_bypass_private_text_checks(self):
        for code in ("-704083036","-704002000","-704010000","-704030003","-704030013","-704042011","-704220043"):
            text = f"摄像机休眠状态读取失败（代码 {code}）。"
            payload = dict(self.data, description=text, requestId=str(uuid.uuid4()))
            self.assertEqual(self.http.post("reports",json=payload).status_code,200)
        for text in ("-123456789", "704083036", "1-704083036", "-7040830369", "uid=-704083036",
                     "-704083036 13800138000", "Token=CANARY -704083036", "ｄｉｄ：１２３４５６７８９"):
            self.assertEqual(self.http.post("reports",json=dict(self.data,description=text)).status_code,422,text)

    def test_address_in_model_or_spec_never_reaches_public_records(self):
        for value in ("cam_aabbccddeeff","aa-bb_cc-dd_ee-ff","aa_bb_cc_dd_ee_ff","aaBB-ccdd-eeff","camaabbccddeeffpro"):
            for fields in (dict(model="test.camera."+value),
                           dict(specType=f"urn:miot-spec-v2:device:camera:0000A01C:{value}:1")):
                snapshot = dict(self.data["snapshot"], **fields)
                r = self.http.post("reports",json=dict(self.data,snapshot=snapshot))
                self.assertEqual((r.status_code, r.json()), (422, {"error":422}))
        with s.database(True) as db:
            self.assertEqual(db.execute("SELECT count(*) FROM reports").fetchone()[0],0)
            db.execute("""INSERT INTO reports(number,created,updated,model,category,status,published)
                          VALUES('AAAAAAAAAAAA',0,1,'test.camera.cam_aabbccddeeff','other','confirmed',1)""")
        for path in ("public/reports", "public/reports/AAAAAAAAAAAA"):
            r = self.http.get(path)
            self.assertEqual(r.status_code,200)
            self.assertNotIn("aabbccddeeff",r.text)
            self.assertIn('"model":"unknown"',r.text)
        self.assertEqual(self.http.get("public/reports?q=aabbccdd").json()["total"],0)

    def test_retry_does_not_replace_the_first_snapshot(self):
        first = self.http.post("reports",json=self.data)
        self.assertEqual(first.status_code,200)
        self.assertEqual(self.http.post("reports",json=self.data).json(),first.json())
        for edit in (dict(category="other"), dict(images=[]), dict(snapshot=dict(self.data["snapshot"],online=True))):
            self.assertEqual(self.http.post("reports",json=dict(self.data,**edit)).status_code,409)
        with s.database() as db:
            rows = db.execute("SELECT snapshot FROM originals").fetchall()
            self.assertEqual(len(rows),1)
            self.assertFalse(json.loads(rows[0]["snapshot"])["online"])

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
        for stage in VOC["camera"]["stage"]:
            SnapshotV2.model_validate(dict(camera, camera={"stage": stage}))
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

    def test_filtered_counts_ignore_status_and_pagination(self):
        self.login()
        rows = [
            ("camera", "function", "confirmed", True),
            ("camera", "function", "processing", True),
            ("camera", "function", "resolved", True),
            ("camera", "function", "pending", False),
            ("camera", "other", "confirmed", True),
            ("washer", "function", "confirmed", True),
        ]
        for device,category,status,published in rows:
            payload = dict(self.data, requestId=str(uuid.uuid4()), category=category,
                           snapshot=dict(self.data["snapshot"], model=f"x.{device}.v1"))
            number = self.http.post("reports",json=payload).json()["number"]
            self.assertEqual(self.http.patch("admin/reports/"+number, json=dict(
                self.edit, status=status, published=published)).status_code, 200)

        query = "?q=CAMERA&category=function&status=processing"
        visible = self.http.get("public/reports"+query).json()
        self.assertEqual(visible["total"], 1)
        self.assertEqual(visible["counts"], dict(all=3, processing=1, confirmed=1,resolved=1,unsupported=0))
        self.assertEqual([row["status"] for row in visible["items"]], ["processing"])
        later = self.http.get("public/reports"+query+"&page=2").json()
        self.assertEqual(later, dict(visible, items=[]))
        self.assertEqual(self.http.get("public/reports?q=Camera&status=pending").json()["items"], [])
        self.assertEqual(self.http.get("admin/reports"+query).json()["counts"],
                         dict(visible["counts"], all=4,pending=1,duplicate=0,rejected=0))

    def test_reviewed_images_survive_expiry_and_redaction(self):
        candidates = []
        for channel in ("red", "blue", "green"):
            buffer = BytesIO()
            Image.new("RGB", (12,10),color=channel).save(buffer,"JPEG",comment=b"SECRET")
            candidates.append(b64encode(buffer.getvalue()+b"SECRET").decode())
        number = self.http.post("reports",json=dict(self.data,images=candidates)).json()["number"]
        private, public = "admin/reports/"+number, "public/reports/"+number
        self.assertEqual(self.http.patch(private,json=self.edit).status_code,403)
        self.login()
        originals = self.http.get(private).json()["images"]
        self.assertEqual(self.http.get(private).json()["publicImages"], [])
        self.assertEqual(self.http.patch(private,json=self.edit).status_code,200)
        self.assertEqual(self.http.get(public).json()["images"], [])
        for slots in ([True], [0,0], [3], [-1], ["0"], None):
            self.assertEqual(self.http.patch(private,json=dict(
                self.edit,revision=1,publicImageIndices=slots)).status_code,422)
        self.assertEqual(self.http.patch(private,headers={"x-csrf-token":"invalid"},
            json=dict(self.edit,revision=1,publicImageIndices=[0,2])).status_code,403)
        self.assertEqual(self.http.patch(private,
            json=dict(self.edit,revision=0,publicImageIndices=[0,2])).status_code,409)
        self.assertEqual(self.http.get(public).json()["images"], [])
        self.assertEqual(self.http.patch(private,
            json=dict(self.edit,revision=1,publicImageIndices=[2,0])).status_code,200)
        self.assertEqual(self.http.get(public).json()["images"], [originals[0],originals[2]])
        for key in ("images","publicImages","snapshot"):
            self.assertNotIn(key,self.http.get("public/reports").json()["items"][0])
        self.assertEqual(self.http.patch(private,
            json=dict(self.edit,revision=2,published=False)).status_code,200)
        self.assertEqual(self.http.get(public).status_code,404)
        with s.database(True) as db:
            db.execute("UPDATE reports SET created=0 WHERE number=?", (number,))
        s.purge()
        raw = self.http.get(private).json()
        for field in ("snapshot","description","images","notes"):
            self.assertNotIn(field,raw)
        self.assertEqual([image["slot"] for image in raw["publicImages"]],[0,2])
        self.assertEqual(self.http.get(public).status_code,404)
        self.assertEqual(self.http.patch(private,json=dict(
            self.edit,revision=3,summary="已修正公开正文",publicImageIndices=[0,2])).status_code,200)
        self.assertEqual(self.http.get(public).json()["images"], [originals[0],originals[2]])
        self.assertEqual(self.http.get(public).headers["cache-control"],"no-store")
        self.assertEqual(self.http.patch(private,json=dict(self.edit,revision=4,publicImageIndices=[1])).status_code,422)
        self.assertEqual(self.http.get(public).json()["images"], [originals[0],originals[2]])
        self.assertEqual(self.http.patch(private,json=dict(self.edit,revision=4,publicImageIndices=[2])).status_code,200)
        self.assertEqual(self.http.get(public).json()["images"], [originals[2]])
        self.assertEqual(self.http.patch(private,json=dict(self.edit,revision=5,publicImageIndices=[])).status_code,200)
        self.assertEqual(self.http.get(public).json()["images"], [])

    def test_manual_clear_preserves_reviewed_image_until_delete(self):
        number = self.http.post("reports",json=self.data).json()["number"]
        self.login()
        private, public = "admin/reports/"+number,"public/reports/"+number
        self.assertEqual(self.http.patch(private,json=dict(self.edit,publicImageIndices=[1])).status_code,422)
        self.assertEqual(self.http.patch(private,json=dict(self.edit,publicImageIndices=[0])).status_code,200)
        approved = self.http.get(public).json()["images"]
        self.assertEqual(len(approved), 1)
        self.assertEqual(self.http.request("DELETE",private + "?private=true",json={}).status_code,200)
        self.assertNotIn("images",self.http.get(private).json())
        self.assertEqual(self.http.get(public).json()["images"],approved)
        self.assertEqual(self.http.request("DELETE",private + "?private=false",json={}).status_code,200)
        self.assertEqual(self.http.get(public).status_code,404)
        with s.database() as db:
            self.assertEqual(db.execute("SELECT count(*) FROM public_images").fetchone()[0],0)

    def test_old_database_migration(self):
        # Reproduce a pre-V3 schema and a previously published, then withdrawn record.
        with s.database(True) as db:
            db.execute("DROP TABLE public_images")
            for column in ("everPublished","deviceIcon","replyUpdated"):
                db.execute("ALTER TABLE reports DROP COLUMN " + column)
            db.execute("""INSERT INTO reports(number,created,updated,model,category,status,summary,reply)
                          VALUES('AAAAAAAAAAAA',0,1,'lumi.sensor_switch.aq2','other','confirmed','body','reply')""")
            db.execute("INSERT INTO timeline VALUES('AAAAAAAAAAAA',1,'confirmed','0.1.6')")
            db.execute("INSERT INTO originals(number,description,snapshot,images) VALUES(?,?,?,?)",
                       ('AAAAAAAAAAAA','private',json.dumps(self.data['snapshot']),json.dumps(self.data['images'])))
        s.initialize()
        s.initialize()
        self.login()
        self.assertEqual(self.http.get("public/reports/AAAAAAAAAAAA").status_code,404)
        s.purge()
        draft = self.http.get("admin/reports/AAAAAAAAAAAA").json()
        self.assertEqual(draft["deviceIcon"],"switch")
        self.assertEqual(draft["replyUpdated"],1)
        self.assertEqual(draft["publicImages"],[])
        self.assertNotIn("images",draft)
        self.assertEqual(self.http.patch("admin/reports/AAAAAAAAAAAA",json=self.edit).status_code,200)
        self.assertEqual(self.http.get("public/reports/AAAAAAAAAAAA").json()["images"],[])

    def test_standard_category_map_and_model_shortcuts(self):
        capability_rules = Path(__file__).resolve().parents[2] / "src" / "device-capability-rules.json"
        source = json.loads(capability_rules.read_text(encoding="utf-8"))
        self.assertEqual(set(RULES["categories"]),set(source["categories"]) | set(source["aliases"]))
        glyphs = json.loads(Path(__file__).with_name("device-glyphs.json").read_text(encoding="utf-8"))
        self.assertEqual(len(glyphs),20)
        self.assertEqual(set(RULES["icons"]),set(glyphs))
        for mapping in ("categories","modelFamilies","exceptions"):
            self.assertLessEqual(set(RULES[mapping].values()),set(glyphs))
        for family, icon in {
            "airp":"air-purifier","aircondition":"air-conditioner","acpartner":"air-conditioner",
            "derh":"air-purifier","cateye":"camera","bhf":"fan","bhf_light":"fan",
            "wifispeaker":"media","waterpuri":"water","plug":"outlet","enstor":"outlet","sensor_switch":"switch",
        }.items():
            with self.subTest(family=family):
                self.assertEqual(device_icon(f"Sample.{family}.01"), icon)
        self.assertEqual(device_icon("brand.unknown.device",product="Super Fanatic"),"device")
        self.assertEqual(device_icon("brand.unknown.device",product="酷态科 10 号桌面充电站"),"outlet")

    def test_validated_snapshot_icon_survives_clear(self):
        snapshot = dict(self.fixture("curtain"), model="sample.unknown.unit")
        result = self.http.post("reports",json=dict(self.data,snapshot=snapshot))
        self.assertEqual(result.status_code,200,result.text)
        number = result.json()["number"]
        self.login()
        private = "admin/reports/"+number
        self.assertEqual(self.http.patch(private,json=self.edit).status_code,200)
        self.assertEqual(self.http.request("DELETE",private,json={}).status_code,200)
        data = self.http.get("public/reports/"+number).json()
        self.assertEqual(data["deviceIcon"],"curtain")
        self.assertNotIn("snapshot",data)
        self.assertNotIn("specType",data)
