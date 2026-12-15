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
