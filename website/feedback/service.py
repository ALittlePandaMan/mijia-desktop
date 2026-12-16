"""Single worker, bound to loopback behind the site's TLS proxy."""
from contextlib import contextmanager, asynccontextmanager
from collections import OrderedDict
from hashlib import sha256
import json
import logging
import os
import secrets
import sqlite3
import sys
import time
from threading import Lock
from typing import get_args

from argon2 import PasswordHasher
from argon2.exceptions import VerificationError
from fastapi import FastAPI, HTTPException, Request, Response
from fastapi.exceptions import RequestValidationError
from fastapi.responses import JSONResponse
from pydantic import Field, ValidationError
from schema import PUBLIC, Record, Report, Edit, sanitize
from snapshot_v2 import SnapshotV2, public_model
from device_icons import device_icon, UNKNOWN_ICON

DB = os.environ.get("FEEDBACK_DB", "/var/lib/mijia-feedback/reports.sqlite")
ORIGIN = "https://mijia.panda626.site"
PREFIX = "/api/feedback/v1"
SNAPSHOT_SCHEMA_VERSION, = get_args(SnapshotV2.model_fields["schemaVersion"].annotation)
TTL = 90 * 86400
SESSION = "__Host-feedback"
lock = Lock()
sessions = {}
limits = OrderedDict()
salt = secrets.token_bytes(32)
ph = PasswordHasher()
logging.getLogger("uvicorn.access").disabled = True


@contextmanager
def database(write=False):
    db = sqlite3.connect(DB, timeout=5)
    db.row_factory = sqlite3.Row
    db.create_function("public_model", 1, public_model, deterministic=True)
    db.execute("PRAGMA foreign_keys=ON")
    db.execute("PRAGMA secure_delete=ON")
    try:
        with db:
            if write:
                db.execute("BEGIN IMMEDIATE")
            yield db
    finally:
        db.close()


def initialize():
    with database() as db:
        db.executescript("""
        CREATE TABLE IF NOT EXISTS reports(
          number TEXT PRIMARY KEY, request TEXT UNIQUE, fingerprint TEXT,
          created INTEGER NOT NULL, updated INTEGER NOT NULL, revision INTEGER NOT NULL DEFAULT 0,
          model TEXT NOT NULL, category TEXT NOT NULL, status TEXT NOT NULL DEFAULT 'pending',
          published INTEGER NOT NULL DEFAULT 0, product TEXT NOT NULL DEFAULT '',
          summary TEXT NOT NULL DEFAULT '', reply TEXT NOT NULL DEFAULT '',
          version TEXT NOT NULL DEFAULT '', duplicateOf TEXT NOT NULL DEFAULT '',
          everPublished INTEGER NOT NULL DEFAULT 0,
          deviceIcon TEXT NOT NULL DEFAULT 'device', replyUpdated INTEGER NOT NULL DEFAULT 0);
        CREATE INDEX IF NOT EXISTS public_time ON reports(published,updated);
        CREATE TABLE IF NOT EXISTS originals(
          number TEXT PRIMARY KEY REFERENCES reports(number) ON DELETE CASCADE,
          description TEXT NOT NULL, snapshot TEXT NOT NULL, images TEXT NOT NULL, notes TEXT NOT NULL DEFAULT '');
        CREATE TABLE IF NOT EXISTS timeline(
          number TEXT NOT NULL REFERENCES reports(number) ON DELETE CASCADE,
          updated INTEGER NOT NULL, status TEXT NOT NULL, version TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS public_images(
          number TEXT NOT NULL REFERENCES reports(number) ON DELETE CASCADE,
          slot INTEGER NOT NULL CHECK(slot BETWEEN 0 AND 2), image TEXT NOT NULL,
          PRIMARY KEY(number,slot));
        """)
        # Check and migrate under the same writer lock as the daily cleanup job.
        db.execute("BEGIN IMMEDIATE")
        columns = {row["name"] for row in db.execute("PRAGMA table_info(reports)")}
        if "everPublished" not in columns:
            db.execute("ALTER TABLE reports ADD COLUMN everPublished INTEGER NOT NULL DEFAULT 0")
            db.execute("""UPDATE reports SET everPublished=1 WHERE published=1 OR EXISTS
                       (SELECT 1 FROM timeline WHERE timeline.number=reports.number)""")
        if "deviceIcon" not in columns:
            db.execute("ALTER TABLE reports ADD COLUMN deviceIcon TEXT NOT NULL DEFAULT 'device'")
            backfill_device_icons(db)
        if "replyUpdated" not in columns:
            db.execute("ALTER TABLE reports ADD COLUMN replyUpdated INTEGER NOT NULL DEFAULT 0")
            db.execute("UPDATE reports SET replyUpdated=updated WHERE reply!=''")


def backfill_device_icons(db):
    rows = db.execute("""SELECT reports.number,model,originals.snapshot FROM reports
                         LEFT JOIN originals ON originals.number=reports.number AND created>?
                         """, (int(time.time()) - TTL,))
    for row in rows:
        snapshot = None
        if row["snapshot"]:
            try:
                snapshot = SnapshotV2.model_validate_json(row["snapshot"])
            except ValidationError:
                pass  # Historical records may have no usable snapshot.
        icon = device_icon(row["model"], snapshot=snapshot)
        db.execute("UPDATE reports SET deviceIcon=? WHERE number=?", (icon, row["number"]))


def purge():
    cutoff = int(time.time())-TTL
    with database(True) as db:
        db.execute("DELETE FROM originals WHERE number IN (SELECT number FROM reports WHERE created<=?)", (cutoff,))
        db.execute("UPDATE reports SET request=NULL,fingerprint=NULL WHERE created<=? AND request IS NOT NULL", (cutoff,))
        expired = "published=0 AND everPublished=0 AND created<=?"
        db.execute("""UPDATE reports SET duplicateOf='',status='pending',revision=revision+1
            WHERE duplicateOf IN (SELECT number FROM reports WHERE """ + expired + ")", (cutoff,))
        db.execute("DELETE FROM reports WHERE " + expired, (cutoff,))


@asynccontextmanager
async def lifespan(app):
    initialize()
    purge()
    yield


app = FastAPI(lifespan=lifespan, docs_url=None, redoc_url=None, openapi_url=None)


def failure(code):
    return JSONResponse({"error": code}, status_code=code, headers={"Cache-Control":"no-store"})


@app.exception_handler(RequestValidationError)
async def invalid(request, exc):
    # Pydantic's default errors echo input, including private fields.
    return failure(422)


def allow(key, count, duration):
    now = time.monotonic()
    with lock:
        since, used = limits.pop(key, (now, 0))
        if now-since >= duration:
            since, used = now, 0
        limits[key] = (since, used+1)
        if len(limits) > 4096:
            limits.popitem(last=False)
        return used < count


def authenticated(request):
    cookie = request.cookies.get(SESSION, "")
    with lock:
        session = sessions.get(cookie)
    if session and session[0] > time.time():
        return session[1]
    return None


@app.middleware("http")
async def guard(request: Request, call_next):
    path = request.url.path
    login = path == PREFIX+"/admin/session" and request.method == "POST"
    admin = path.startswith(PREFIX+"/admin/")
    writing = request.method not in ("HEAD","GET")
    if writing:
        if request.headers.get("content-type","").split(";")[0] != "application/json":
            return failure(415)
        size = request.headers.get("content-length","")
        if not size.isdigit() or len(size)>9 or int(size)>(32_768 if admin else 10_000_000):
            return failure(413)
        if (admin or "origin" in request.headers) and request.headers.get("origin") != ORIGIN:
            return failure(403)
    if admin and not login:
        csrf = authenticated(request)
        if not csrf:
            return failure(401)
        if writing and not secrets.compare_digest(csrf.encode(),request.headers.get("x-csrf-token","").encode()):
            return failure(403)
    # The proxy overwrites this header. Never log or persist even its salted digest.
    key = sha256(salt+request.headers.get("x-feedback-peer","local").encode()).digest()
    if login and (not allow(("login",key), 6, 600) or not allow("login", 30, 600)):
        return failure(429)
    if not admin and writing and (not allow(("submit",key), 15, 600) or not allow("submit", 120, 3600)):
        return failure(429)
    if not writing and not allow(("read",key), 300, 60):
        return failure(429)
    try:
        result = await call_next(request)
    except Exception:
        return failure(500)
    result.headers["Cache-Control"]="no-store"
    result.headers["X-Content-Type-Options"]="nosniff"
    return result


@app.get(PREFIX+"/health")
def health():
    with database() as db:
        db.execute("SELECT 1 FROM reports LIMIT 1")
    return {"ok": True, "snapshotSchemaVersion": SNAPSHOT_SCHEMA_VERSION}


@app.post(PREFIX+"/reports")
def create(report:Report):
    fingerprint = sha256(report.model_dump_json().encode()).hexdigest()
    if len(report.snapshot.model_dump_json(exclude_unset=True).encode("utf-8")) > 512_000:
        raise HTTPException(413)
    snapshot = report.snapshot.model_dump_json(exclude_none=True)
    if len(snapshot.encode("utf-8")) > 512_000:
        raise HTTPException(413)
    try:
        images = [sanitize(s) for s in report.images]
    except ValueError:
        raise HTTPException(422) from None
    number = secrets.token_hex(6).upper()
    now = int(time.time())
    with database(True) as db:
        existing = db.execute("SELECT number,fingerprint FROM reports WHERE request=?", (report.requestId,)).fetchone()
        if existing:
            if existing["fingerprint"] != fingerprint:
                raise HTTPException(409)
            return {"number":existing["number"]}
        if db.execute("PRAGMA page_size").fetchone()[0] * (
            db.execute("PRAGMA page_count").fetchone()[0]-db.execute("PRAGMA freelist_count").fetchone()[0]
        ) >= 4*1024**3:
            raise HTTPException(507)
        icon = device_icon(report.snapshot.model, snapshot=report.snapshot)
        db.execute("""INSERT INTO reports(number,request,fingerprint,created,updated,model,category,deviceIcon)
                      VALUES(?,?,?,?,?,?,?,?)""",
                   (number,report.requestId,fingerprint,now,now,report.snapshot.model,report.category,icon))
        db.execute("INSERT INTO originals(number,description,snapshot,images) VALUES(?,?,?,?)",
                   (number,report.description,snapshot,json.dumps(images)))
    return {"number":number}


class Credentials(Record):
    password:str = Field(min_length=1, max_length=128)


@app.post(PREFIX+"/admin/session")
def login(data:Credentials, response:Response):
    try:
        ph.verify(os.environ["FEEDBACK_PASSWORD_HASH"],data.password)
    except VerificationError:
        raise HTTPException(401) from None
    session, csrf = secrets.token_urlsafe(32), secrets.token_urlsafe(32)
    with lock:
        if len(sessions)>=16:
            sessions.pop(next(iter(sessions)))
        sessions[session]=(time.time()+8*3600,csrf)
    response.set_cookie(SESSION,session,max_age=8*3600,secure=True,httponly=True,samesite="strict",path="/")
    return {"csrf":csrf}


@app.get(PREFIX+"/admin/session")
def status(request:Request):
    return {"csrf":authenticated(request)}


@app.delete(PREFIX+"/admin/session")
def logout(request:Request,response:Response):
    with lock:
        sessions.pop(request.cookies.get(SESSION),None)
    response.delete_cookie(SESSION,path="/",secure=True,httponly=True,samesite="strict")
    return {"ok":True}


# Strictly separate projections. Originals are never joined to a public query.
# Apply the same projection to historical rows and search, without rewriting originals.
COLUMNS = "number,created,updated,public_model(model) AS model,category,status,product,summary,reply,replyUpdated,deviceIcon"
INTERNAL = "number,created,updated,model,category,status,product,summary,reply,replyUpdated,deviceIcon,version,published,duplicateOf,revision"
VISIBLE = "published=1 AND status IN ('confirmed','processing','resolved','unsupported')"


def report_fields(row):
    report = dict(row)
    if report["deviceIcon"] == UNKNOWN_ICON:
        report["deviceIcon"] = device_icon(report["model"], product=report["product"])
    return report


def listing(admin, q, category, status, page):
    if page<1 or page>100000 or len(q)>100 or len(status)>20 or len(category)>20:
        raise HTTPException(400)
    where = ["1" if admin else VISIBLE]
    params=[]
    if q.strip():
        model = "model" if admin else "public_model(model)"
        where.append(f"instr(lower(product||' '||{model}||' '||summary||' '||number),lower(?))>0")
        params.append(q.strip())
    if category:
        where.append("category=?")
        params.append(category)
    source = " FROM reports WHERE " + " AND ".join(where)
    fields = INTERNAL if admin else COLUMNS
    statuses = (*PUBLIC, "pending", "duplicate", "rejected") if admin else PUBLIC
    with database() as db:
        db.execute("BEGIN")
        counts = dict.fromkeys(statuses, 0)
        for row in db.execute("SELECT status,count(*) AS count" + source + " GROUP BY status", params):
            if row["status"] in counts:
                counts[row["status"]] = row["count"]
        counts["all"] = sum(counts.values())
        total = counts["all"]
        if status:
            total = counts.get(status, 0) if status in statuses else 0
            source += " AND status=?"
            params.append(status)
        items = db.execute("SELECT " + fields + source + " ORDER BY updated DESC,number LIMIT 20 OFFSET ?",
                           [*params, 20*(page-1)])
        return {"total": total, "items": [report_fields(row) for row in items], "counts": counts}


@app.get(PREFIX+"/public/reports")
def public_list(q:str="",category:str="",status:str="",page:int=1):
    return listing(False,q,category,status,page)


@app.get(PREFIX+"/admin/reports")
def admin_list(q:str="",category:str="",status:str="",page:int=1):
    return listing(True,q,category,status,page)


def detail(number,admin):
    fields = INTERNAL if admin else COLUMNS
    with database() as db:
        db.execute("BEGIN")
        row=db.execute("SELECT "+fields+" FROM reports WHERE number=?"+("" if admin else " AND "+VISIBLE),(number,)).fetchone()
        if not row:
            raise HTTPException(404)
        result = report_fields(row)
        history_fields = "updated,status,version" if admin else "updated,status"
        result["history"] = [dict(h) for h in db.execute(
            "SELECT " + history_fields + " FROM timeline WHERE number=? ORDER BY rowid", (number,)
        ) if admin or h["status"] in PUBLIC]
        reviewed = db.execute("SELECT slot,image FROM public_images WHERE number=? ORDER BY slot", (number,)).fetchall()
        if admin:
            result["publicImages"] = [dict(image) for image in reviewed]
        else:
            result["images"] = [image["image"] for image in reviewed]
        if admin and row["created"]+TTL>time.time():
            raw=db.execute("SELECT * FROM originals WHERE number=?",(number,)).fetchone()
            if raw:
                result.update(description=raw["description"],snapshot=json.loads(raw["snapshot"]),
                              images=json.loads(raw["images"]),notes=raw["notes"])
        return result


@app.get(PREFIX+"/public/reports/{number}")
def public_detail(number:str):
    return detail(number,False)


@app.get(PREFIX+"/admin/reports/{number}")
def admin_detail(number:str):
    return detail(number,True)


def save_public_images(db, number, slots, originals_available):
    """Select already-sanitized images from this report within the review transaction."""
    reviewed = {row["slot"] for row in db.execute("SELECT slot FROM public_images WHERE number=?", (number,))}
    new_slots = set(slots) - reviewed
    if new_slots:
        raw = db.execute("SELECT images FROM originals WHERE number=?", (number,)).fetchone() if originals_available else None
        originals = json.loads(raw["images"]) if raw else []
        if max(new_slots) >= len(originals):
            raise HTTPException(422)
        db.executemany("INSERT INTO public_images(number,slot,image) VALUES(?,?,?)",
                       ((number, slot, originals[slot]) for slot in new_slots))
    db.executemany("DELETE FROM public_images WHERE number=? AND slot=?",
                   ((number, slot) for slot in reviewed - set(slots)))


@app.patch(PREFIX+"/admin/reports/{number}")
def edit(number:str, data:Edit):
    if data.published and (data.status not in PUBLIC or not data.product or not data.summary):
        raise HTTPException(422)
    if (data.status=="duplicate") != bool(data.duplicateOf) or data.duplicateOf==number:
        raise HTTPException(422)
    now=int(time.time())
    with database(True) as db:
        old=db.execute("SELECT status,version,published,revision,created,reply,replyUpdated FROM reports WHERE number=?",
                       (number,)).fetchone()
        if not old or old["revision"]!=data.revision:
            raise HTTPException(409)
        if data.duplicateOf and not db.execute("SELECT 1 FROM reports WHERE number=? AND duplicateOf='' AND status!='rejected'",(data.duplicateOf,)).fetchone():
            raise HTTPException(422)
        if data.duplicateOf and db.execute("SELECT 1 FROM reports WHERE duplicateOf=?",(number,)).fetchone():
            raise HTTPException(422)
        if data.publicImageIndices is not None:
            save_public_images(db, number, data.publicImageIndices, old["created"] + TTL > time.time())
        reply_updated = now if old["reply"] != data.reply else old["replyUpdated"]
        db.execute("""UPDATE reports SET status=?,product=?,summary=?,reply=?,version=?,published=?,
            duplicateOf=?,updated=?,revision=revision+1,everPublished=MAX(everPublished,?),
            replyUpdated=? WHERE number=?""",
            (data.status,data.product,data.summary,data.reply,data.version,data.published,
             data.duplicateOf,now,data.published,reply_updated,number))
        db.execute("UPDATE originals SET notes=? WHERE number=?",(data.notes,number))
        if data.published and (not old["published"] or old["status"]!=data.status or old["version"]!=data.version):
            db.execute("INSERT INTO timeline VALUES(?,?,?,?)",(number,now,data.status,data.version))
    return {"ok":True}


@app.delete(PREFIX+"/admin/reports/{number}")
def delete(number:str, private:bool=True):
    with database(True) as db:
        if private:
            db.execute("DELETE FROM originals WHERE number=?",(number,))
            db.execute("UPDATE reports SET fingerprint=NULL,request=NULL,revision=revision+1 WHERE number=?",(number,))
        else:
            db.execute("UPDATE reports SET duplicateOf='',status='pending',revision=revision+1 WHERE duplicateOf=?",(number,))
            db.execute("DELETE FROM reports WHERE number=?",(number,))
    return {"ok":True}


if __name__=="__main__" and sys.argv[1:]==["purge"]:
    initialize()
    purge()
