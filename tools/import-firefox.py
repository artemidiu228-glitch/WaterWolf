#!/usr/bin/env python3
"""Import a Firefox profile into Waterwolf.

Reads a Firefox profile directory (places.sqlite, cookies.sqlite, prefs.js,
storage/default/*/ls/data.sqlite, favicons.sqlite, sessionstore-backups) and
merges the data into Waterwolf's profile (%LOCALAPPDATA%/Waterwolf):

  history.json, bookmarks.json, quick_links.json, settings.json, session.json,
  storage/cookie_jar.json, storage/localstorage.json, storage/webstorage/*,
  favicons/*.png

Every file that is overwritten is first copied to
<waterwolf>/backup-firefox-<timestamp>/ so the import can be undone.

Firefox data Waterwolf has no counterpart for (passwords, extensions,
IndexedDB, form autofill, permissions) is skipped. Partitioned cookies and
partitioned/local-file localStorage origins are skipped as well.

Usage:
  python tools/import-firefox.py [--firefox-profile PATH]
                                 [--waterwolf-profile PATH]
                                 [--force-session] [--dry-run]

The cookie jar bucket key mirrors Servo's `reg_host()` and uses the Public
Suffix List copy in tools/public_domains.txt (from publicsuffix.org, MPL 2.0).
"""

import argparse
import collections
import ipaddress
import json
import os
import re
import shutil
import sqlite3
import struct
import sys
import time
import urllib.parse
import uuid
from email.utils import formatdate
from pathlib import Path

WEBSTORAGE_NAMESPACE = uuid.UUID("379e56b0-1a76-44c5-a4db-e218c5c8a35d")
HISTORY_LIMIT = 50_000
MAX_QUICK_LINKS = 12

SEARCH_ENGINES = {
    "Google": ("https://www.google.com/search?q=%s", "Google"),
    "DuckDuckGo": ("https://duckduckgo.com/?q=%s", "DuckDuckGo"),
    "Bing": ("https://www.bing.com/search?q=%s", "Bing"),
}


# ── Public suffix list (mirrors Servo's components/shared/net/pub_domains.rs) ──


class PublicDomains:
    def __init__(self, path):
        self.rules = set()
        self.wildcards = set()
        self.exceptions = set()
        with open(path, encoding="utf-8") as handle:
            for line in handle:
                line = line.strip()
                if not line or line.startswith("//"):
                    continue
                if line.startswith("!"):
                    self.exceptions.add(line[1:])
                elif line.startswith("*."):
                    self.wildcards.add(line[2:])
                else:
                    self.rules.add(line)

    def registrable_suffix(self, domain):
        domain = domain.lstrip(".")
        trailing = 1 if domain.endswith(".") else 0
        body = domain[: len(domain) - trailing] if trailing else domain
        suffix = body
        prev_suffix = body
        index = body.find(".")
        while index != -1:
            next_suffix = body[index + 1 :]
            if suffix in self.exceptions:
                return next_suffix
            if next_suffix in self.wildcards or suffix in self.rules:
                return prev_suffix
            prev_suffix = suffix
            suffix = next_suffix
            index = body.find(".", index + 1)
        return prev_suffix

    def reg_host(self, host):
        host = host.lower()
        raw = host[1:-1] if host.startswith("[") and host.endswith("]") else host
        try:
            return str(ipaddress.ip_address(raw))
        except ValueError:
            pass
        return self.registrable_suffix(host).lower()


def find_public_domains(script_dir, explicit):
    candidates = []
    if explicit:
        candidates.append(Path(explicit))
    env = os.environ.get("SERVO_PUBLIC_DOMAINS")
    if env:
        candidates.append(Path(env))
    candidates.append(script_dir / "public_domains.txt")
    candidates.append(
        Path.home()
        / "Downloads/wolfity/servo/components/default-resources/resources/public_domains.txt"
    )
    candidates.append(
        Path.home()
        / "Documents/wolfity/servo/components/default-resources/resources/public_domains.txt"
    )
    for candidate in candidates:
        if candidate.is_file():
            return candidate
    raise SystemExit(
        "public_domains.txt not found (pass --psl PATH or set SERVO_PUBLIC_DOMAINS)"
    )


# ── Small helpers ─────────────────────────────────────────────────────────


def sqlite_ro(path):
    quoted = urllib.parse.quote(str(path).replace("\\", "/"), safe="/:")
    try:
        return sqlite3.connect(f"file:{quoted}?mode=ro", uri=True)
    except sqlite3.OperationalError:
        return sqlite3.connect(f"file:{quoted}?mode=ro&immutable=1", uri=True)


def load_json(path, default):
    try:
        with open(path, encoding="utf-8") as handle:
            return json.load(handle)
    except (OSError, ValueError):
        return default


def json_compact(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


class Backup:
    def __init__(self, profile, dry_run):
        self.profile = profile
        self.dry_run = dry_run
        self.dir = profile / ("backup-firefox-" + time.strftime("%Y%m%d-%H%M%S"))
        self.seen = set()
        self.any = False

    def file(self, path):
        if self.dry_run:
            return
        try:
            relative = path.relative_to(self.profile)
        except ValueError:
            return
        key = str(relative)
        if key in self.seen or not path.exists():
            return
        self.seen.add(key)
        target = self.dir / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(path, target)
        self.any = True

    def write_text(self, path, text):
        self.file(path)
        if self.dry_run:
            return
        path.parent.mkdir(parents=True, exist_ok=True)
        tmp = path.with_name(path.name + ".tmp")
        with open(tmp, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(text)
        os.replace(tmp, path)


# ── History and bookmarks ─────────────────────────────────────────────────


def import_history(ff, ww, backup, stats):
    places = ff / "places.sqlite"
    if not places.is_file():
        return
    con = sqlite_ro(places)
    rows = con.execute(
        "SELECT url, COALESCE(title, ''), visit_count, last_visit_date "
        "FROM moz_places "
        "WHERE last_visit_date IS NOT NULL AND visit_count > 0 "
        "AND (url LIKE 'http://%' OR url LIKE 'https://%')"
    ).fetchall()
    con.close()

    existing = load_json(ww / "history.json", [])
    merged = {}
    if isinstance(existing, list):
        for entry in existing:
            if not isinstance(entry, dict):
                continue
            url = entry.get("url")
            if not url:
                continue
            merged[url] = {
                "url": url,
                "title": entry.get("title") or "",
                "last_visit": int(entry.get("last_visit") or 0),
                "visits": int(entry.get("visits") or 0),
            }
    before = len(merged)
    for url, title, visits, last_visit in rows:
        last = int(last_visit) // 1_000_000
        current = merged.get(url)
        if current is None:
            merged[url] = {
                "url": url,
                "title": title,
                "last_visit": last,
                "visits": int(visits),
            }
        else:
            current["last_visit"] = max(current["last_visit"], last)
            current["visits"] = max(current["visits"], int(visits))
            if title:
                current["title"] = title
    entries = sorted(merged.values(), key=lambda item: item["last_visit"], reverse=True)
    if len(entries) > HISTORY_LIMIT:
        entries = entries[:HISTORY_LIMIT]
    backup.write_text(ww / "history.json", json_compact(entries))
    stats["history"] = (len(rows), len(entries), max(0, len(merged) - before))


def import_bookmarks(ff, ww, backup, stats):
    places = ff / "places.sqlite"
    if not places.is_file():
        return
    con = sqlite_ro(places)
    rows = con.execute(
        "SELECT COALESCE(b.title, p.title, ''), p.url, b.dateAdded "
        "FROM moz_bookmarks b JOIN moz_places p ON p.id = b.fk "
        "WHERE b.type = 1 AND p.url IS NOT NULL AND p.url != ''"
    ).fetchall()
    con.close()

    existing = load_json(ww / "bookmarks.json", [])
    bookmarks = []
    seen = {}
    if isinstance(existing, list):
        for entry in existing:
            if not isinstance(entry, dict) or not entry.get("url"):
                continue
            url = entry["url"]
            if url in seen:
                continue
            item = {
                "url": url,
                "title": entry.get("title") or "",
                "added": int(entry.get("added") or 0),
            }
            seen[url] = item
            bookmarks.append(item)
    added = 0
    for title, url, date_added in rows:
        added_sec = int(date_added or 0) // 1_000_000
        current = seen.get(url)
        if current is None:
            item = {"url": url, "title": title, "added": added_sec}
            seen[url] = item
            bookmarks.append(item)
            added += 1
        else:
            if title and not current["title"]:
                current["title"] = title
            if added_sec and not current["added"]:
                current["added"] = added_sec
    backup.write_text(ww / "bookmarks.json", json_compact(bookmarks))
    stats["bookmarks"] = (len(rows), len(bookmarks), added)


# ── Preferences: quick links, search engine, homepage ─────────────────────


def read_prefs(ff):
    path = ff / "prefs.js"
    prefs = {}
    if not path.is_file():
        return prefs
    pattern = re.compile(r'user_pref\("([^"]+)",\s*(.*?)\);\s*$')
    with open(path, encoding="utf-8", errors="replace") as handle:
        for line in handle:
            match = pattern.match(line)
            if not match:
                continue
            key, raw = match.group(1), match.group(2)
            try:
                prefs[key] = json.loads(raw)
            except ValueError:
                continue
    return prefs


def host_of(url):
    try:
        parsed = urllib.parse.urlsplit(url)
        return (parsed.hostname or "").lower()
    except ValueError:
        return ""


def import_prefs(ff, ww, backup, stats):
    prefs = read_prefs(ff)

    pinned = prefs.get("browser.newtabpage.pinned")
    links = []
    if isinstance(pinned, str):
        try:
            pinned = json.loads(pinned)
        except ValueError:
            pinned = None
    if isinstance(pinned, list):
        for item in pinned:
            if not isinstance(item, dict):
                continue
            url = item.get("url")
            if not isinstance(url, str) or not url.startswith(("http://", "https://")):
                continue
            name = item.get("label") or item.get("title") or item.get("baseDomain")
            if not isinstance(name, str) or not name.strip():
                name = host_of(url).removeprefix("www.") or url
            links.append({"name": name.strip(), "url": url})
    if links:
        links = links[:MAX_QUICK_LINKS]
        backup.write_text(ww / "quick_links.json", json_compact(links))
        stats["quick_links"] = (len(links), [link["name"] for link in links])

    settings_path = ww / "settings.json"
    settings = load_json(settings_path, None)
    if not isinstance(settings, dict):
        settings = {
            "search_template": "https://duckduckgo.com/?q=%s",
            "search_name": "DuckDuckGo",
            "homepage": "",
        }
    changed = False
    engine_name = prefs.get("browser.urlbar.placeholderName")
    if isinstance(engine_name, str) and engine_name in SEARCH_ENGINES:
        template, name = SEARCH_ENGINES[engine_name]
        if settings.get("search_template") != template or settings.get("search_name") != name:
            settings["search_template"] = template
            settings["search_name"] = name
            changed = True
    homepage = prefs.get("browser.startup.homepage")
    if (
        isinstance(homepage, str)
        and homepage.startswith(("http://", "https://"))
        and settings.get("homepage") != homepage
    ):
        settings["homepage"] = homepage
        changed = True
    vertical = prefs.get("sidebar.verticalTabs")
    if isinstance(vertical, bool) and settings.get("vertical_tabs") != vertical:
        settings["vertical_tabs"] = vertical
        changed = True
    open_new = prefs.get("browser.link.open_newwindow")
    if open_new == 1 and settings.get("open_new_in_current") is not True:
        settings["open_new_in_current"] = True
        changed = True
    if changed:
        backup.write_text(settings_path, json.dumps(settings, ensure_ascii=False, indent=2))
    stats["settings"] = (settings.get("search_name", ""), settings.get("homepage", ""), changed)
    if isinstance(vertical, bool):
        stats["vertical_tabs"] = vertical


# ── Cookies ───────────────────────────────────────────────────────────────

SAME_SITE = {0: "None", 1: "Lax", 2: "Strict"}


def time_from_seconds(secs):
    secs = int(secs)
    return {"secs_since_epoch": secs, "nanos_since_epoch": 0}


def import_cookies(ff, ww, backup, psl, stats):
    source = ff / "cookies.sqlite"
    if not source.is_file():
        return
    con = sqlite_ro(source)
    rows = con.execute(
        "SELECT host, path, expiry, lastAccessed, creationTime, isSecure, "
        "isHttpOnly, sameSite, originAttributes, name, value FROM moz_cookies"
    ).fetchall()
    con.close()

    now_ms = int(time.time() * 1000)
    buckets = collections.defaultdict(list)
    skipped_expired = 0
    skipped_partitioned = 0
    for (
        host,
        path,
        expiry,
        last_accessed,
        created,
        is_secure,
        is_http_only,
        same_site,
        origin_attrs,
        name,
        value,
    ) in rows:
        if origin_attrs:
            skipped_partitioned += 1
            continue
        if expiry and expiry <= now_ms:
            skipped_expired += 1
            continue
        if not name or not host or not path:
            continue
        host_only = not host.startswith(".")
        domain = host[1:] if host.startswith(".") else host
        reg = psl.reg_host(domain)
        expiry_secs = int(expiry) // 1000 if expiry else 0
        parts = [f"{name}={value}"]
        if is_http_only:
            parts.append("HttpOnly")
        mapped_same_site = SAME_SITE.get(same_site)
        if mapped_same_site:
            parts.append(f"SameSite={mapped_same_site}")
        if is_secure or mapped_same_site == "None":
            parts.append("Secure")
        parts.append(f"Path={path}")
        parts.append(f"Domain={domain}")
        if expiry_secs:
            max_age = max(0, expiry_secs - int(time.time()))
            parts.append(f"Max-Age={max_age}")
            parts.append("Expires=" + formatdate(expiry_secs, usegmt=True))
        cookie_string = "; ".join(parts)
        creation = int(created or 0)
        access = int(last_accessed or 0)
        cookie = {
            "cookie": cookie_string,
            "host_only": host_only,
            "persistent": bool(expiry),
            "creation_time": {
                "secs_since_epoch": creation // 1_000_000,
                "nanos_since_epoch": (creation % 1_000_000) * 1000,
            },
            "last_access": {
                "secs_since_epoch": access // 1_000_000,
                "nanos_since_epoch": (access % 1_000_000) * 1000,
            },
            "expiry_time": time_from_seconds(expiry_secs) if expiry_secs else None,
        }
        buckets[reg].append(cookie)

    jar_path = ww / "storage" / "cookie_jar.json"
    jar = load_json(jar_path, None)
    if not isinstance(jar, dict) or not isinstance(jar.get("cookies_map"), dict):
        jar = {"version": 1, "cookies_map": {}, "max_per_host": 150}
    jar.setdefault("version", 1)
    jar.setdefault("max_per_host", 150)
    cookies_map = jar["cookies_map"]
    for reg, cookies in buckets.items():
        cookies.sort(key=lambda item: item["cookie"].split("; ", 1)[0])
        cookies_map[reg] = cookies
    backup.write_text(jar_path, json_compact(jar))
    imported = sum(len(items) for items in buckets.values())
    stats["cookies"] = (
        imported,
        len(buckets),
        skipped_expired,
        skipped_partitioned,
        len(cookies_map),
    )


# ── localStorage ──────────────────────────────────────────────────────────


def _snappy_copy(out, offset, length):
    if offset <= 0 or offset > len(out):
        raise ValueError("invalid snappy offset")
    for _ in range(length):
        out.append(out[-offset])


def snappy_decompress(data):
    """Decompress a raw Snappy block (used by Firefox for large localStorage values)."""
    i = 0
    size = 0
    shift = 0
    while True:
        byte = data[i]
        i += 1
        size |= (byte & 0x7F) << shift
        if not (byte & 0x80):
            break
        shift += 7
    out = bytearray()
    end = len(data)
    while i < end:
        tag = data[i]
        i += 1
        kind = tag & 3
        if kind == 0:
            length = tag >> 2
            if length < 60:
                length += 1
            else:
                extra = length - 59
                length = int.from_bytes(data[i : i + extra], "little") + 1
                i += extra
            out += data[i : i + length]
            i += length
        elif kind == 1:
            length = 4 + ((tag >> 2) & 7)
            offset = ((tag >> 5) << 8) | data[i]
            i += 1
            _snappy_copy(out, offset, length)
        elif kind == 2:
            length = 1 + (tag >> 2)
            offset = int.from_bytes(data[i : i + 2], "little")
            i += 2
            _snappy_copy(out, offset, length)
        else:
            length = 1 + (tag >> 2)
            offset = int.from_bytes(data[i : i + 4], "little")
            i += 4
            _snappy_copy(out, offset, length)
    if len(out) != size:
        raise ValueError("snappy length mismatch")
    return bytes(out)


def import_local_storage(ff, ww, backup, stats):
    base = ff / "storage" / "default"
    if not base.is_dir():
        return
    storage = ww / "storage"
    webstorage = storage / "webstorage"
    origins_imported = 0
    rows_imported = 0
    new_origins = 0
    modified_dbs = set()
    imported_origins = []

    for name in sorted(os.listdir(base)):
        if "+++" not in name or "^" in name:
            continue
        scheme, rest = name.split("+++", 1)
        if scheme not in ("http", "https"):
            continue
        db_path = base / name / "ls" / "data.sqlite"
        if not db_path.is_file():
            continue
        origin = scheme + "://" + rest.replace("+", ":")
        con = sqlite_ro(db_path)
        rows = con.execute(
            "SELECT key, conversion_type, compression_type, value FROM data"
        ).fetchall()
        con.close()
        entries = []
        for key, conversion, compression, value in rows:
            if conversion != 1:
                continue
            if isinstance(value, str):
                raw = value.encode("utf-8")
            elif value is None:
                raw = b""
            else:
                raw = bytes(value)
            if compression == 1:
                raw = snappy_decompress(raw)
            try:
                text = raw.decode("utf-8")
            except UnicodeDecodeError:
                continue
            entries.append((key, text))
        if not entries:
            continue

        origin_uuid = str(uuid.uuid5(WEBSTORAGE_NAMESPACE, origin))
        target = webstorage / origin_uuid / "webstorage.sqlite"
        existed = target.exists()
        if not existed:
            new_origins += 1
        if not backup.dry_run:
            target.parent.mkdir(parents=True, exist_ok=True)
            if existed and target not in modified_dbs:
                backup.file(target)
                modified_dbs.add(target)
            db = sqlite3.connect(str(target))
            db.execute(
                "CREATE TABLE IF NOT EXISTS data "
                "(id INTEGER PRIMARY KEY AUTOINCREMENT, key TEXT, value TEXT);"
            )
            for key, text in entries:
                cursor = db.execute(
                    "UPDATE data SET value = ? WHERE key = ?", (text, key)
                )
                if cursor.rowcount == 0:
                    db.execute(
                        "INSERT INTO data (key, value) VALUES (?, ?)", (key, text)
                    )
            db.commit()
            db.close()
        origins_imported += 1
        rows_imported += len(entries)
        imported_origins.append(origin)

    ls_path = storage / "localstorage.json"
    localstorage = load_json(ls_path, None)
    if not isinstance(localstorage, dict) or not isinstance(
        localstorage.get("origin_descriptors"), dict
    ):
        localstorage = {"origin_descriptors": {}}
    descriptors = localstorage["origin_descriptors"]
    added_descriptors = 0
    for origin in imported_origins:
        if origin not in descriptors:
            descriptors[origin] = {"name": origin}
            added_descriptors += 1
    if added_descriptors:
        backup.write_text(ls_path, json_compact(localstorage))
    stats["localstorage"] = (origins_imported, rows_imported, new_origins, added_descriptors)


# ── Favicons ──────────────────────────────────────────────────────────────


def icon_format(data):
    head = bytes(data[:4])
    if head == b"\x89PNG":
        return "png"
    if head == b"\x00\x00\x01\x00":
        return "ico"
    if head[:3] == b"\xff\xd8\xff":
        return "jpg"
    return None


def import_favicons(ff, ww, backup, stats):
    source = ff / "favicons.sqlite"
    if not source.is_file():
        return
    con = sqlite_ro(source)
    icons = {}
    for icon_id, width, data in con.execute(
        "SELECT id, width, data FROM moz_icons WHERE data IS NOT NULL"
    ):
        if not data:
            continue
        fmt = icon_format(data)
        if fmt is None:
            continue
        icons[icon_id] = (int(width or 0), bytes(data))
    links = con.execute("SELECT page_id, icon_id FROM moz_icons_to_pages").fetchall()
    pages = dict(con.execute("SELECT id, page_url FROM moz_pages_w_icons").fetchall())
    con.close()

    best = {}
    for page_id, icon_id in links:
        icon = icons.get(icon_id)
        if icon is None:
            continue
        page_url = pages.get(page_id)
        if not page_url:
            continue
        host = host_of(page_url)
        if not host:
            continue
        width, data = icon
        current = best.get(host)
        if current is None:
            best[host] = icon
            continue
        cur_width, _ = current

        def rank(item):
            w = item[0]
            if 0 < w <= 256:
                return (1, w)
            if w == 0:
                return (0, 0)
            return (0, -w)

        if rank(icon) > rank(current):
            best[host] = icon

    favdir = ww / "favicons"
    written = 0
    if not backup.dry_run:
        favdir.mkdir(parents=True, exist_ok=True)

    def save(host, data):
        nonlocal written
        if not host or "/" in host or "\\" in host or ":" in host:
            return
        target = favdir / (host + ".png")
        if target.exists():
            return
        if not backup.dry_run:
            tmp = target.with_name(target.name + ".tmp")
            with open(tmp, "wb") as handle:
                handle.write(data)
            os.replace(tmp, target)
        written += 1

    for host, (_, data) in best.items():
        save(host, data)

    quick = load_json(ww / "quick_links.json", [])
    if isinstance(quick, list):
        for link in quick:
            if not isinstance(link, dict) or not isinstance(link.get("url"), str):
                continue
            host = host_of(link["url"])
            if not host or host in best:
                continue
            for alias in (host.removeprefix("www."), "www." + host.removeprefix("www.")):
                if alias in best:
                    save(host, best[alias][1])
                    break
    stats["favicons"] = (len(best), written)


# ── Session (open tabs) ───────────────────────────────────────────────────


def lz4_block_decompress(data):
    out = bytearray()
    i = 0
    end = len(data)
    while i < end:
        token = data[i]
        i += 1
        literal = token >> 4
        if literal == 15:
            while True:
                extra = data[i]
                i += 1
                literal += extra
                if extra != 255:
                    break
        out += data[i : i + literal]
        i += literal
        if i >= end:
            break
        offset = data[i] | (data[i + 1] << 8)
        i += 2
        if offset == 0 or offset > len(out):
            raise ValueError("invalid lz4 offset")
        length = (token & 0x0F) + 4
        if (token & 0x0F) == 15:
            while True:
                extra = data[i]
                i += 1
                length += extra
                if extra != 255:
                    break
        for _ in range(length):
            out.append(out[-offset])
    return bytes(out)


def read_mozlz4(path):
    with open(path, "rb") as handle:
        raw = handle.read()
    if raw[:8] != b"mozLz40\x00":
        raise ValueError("not a mozLz4 file")
    expected = struct.unpack("<I", raw[8:12])[0]
    decoded = lz4_block_decompress(raw[12:])
    if len(decoded) != expected:
        raise ValueError("mozLz4 length mismatch")
    return json.loads(decoded)


def import_session(ff, ww, backup, force, stats):
    candidates = [
        ff / "sessionstore-backups" / "recovery.jsonlz4",
        ff / "sessionstore.jsonlz4",
    ]
    source = next((path for path in candidates if path.is_file()), None)
    if source is None:
        return
    try:
        data = read_mozlz4(source)
    except (OSError, ValueError) as error:
        stats["session"] = ("ошибка чтения: " + str(error), 0)
        return

    tabs = []
    active = 0
    for window_index, window in enumerate(data.get("windows", [])):
        selected = int(window.get("selected", 1)) - 1
        for tab_index, tab in enumerate(window.get("tabs", [])):
            entries = tab.get("entries") or []
            if not entries:
                continue
            index = int(tab.get("index", len(entries))) - 1
            index = max(0, min(index, len(entries) - 1))
            entry = entries[index]
            url = entry.get("url")
            title = entry.get("title") or ""
            if not isinstance(url, str) or not url.startswith(("http://", "https://")):
                continue
            tabs.append({"url": url, "title": title})
            if window_index == 0 and tab_index == selected:
                active = len(tabs) - 1
    if not tabs:
        stats["session"] = ("нет вкладок", 0)
        return

    session_path = ww / "session.json"
    existing = load_json(session_path, None)
    existing_tabs = existing.get("tabs") if isinstance(existing, dict) else None
    added_existing = 0
    if not force and isinstance(existing_tabs, list):
        seen = {tab["url"] for tab in tabs}
        for tab in existing_tabs:
            if not isinstance(tab, dict):
                continue
            url = tab.get("url")
            if not isinstance(url, str) or url in seen:
                continue
            if not url.startswith(("http://", "https://", "waterwolf://")):
                continue
            tabs.append({"url": url, "title": tab.get("title") or ""})
            seen.add(url)
            added_existing += 1
    tabs = tabs[:100]
    active = min(active, len(tabs) - 1)
    backup.write_text(session_path, json_compact({"tabs": tabs, "active": active}))
    stats["session"] = (f"импортировано (+{added_existing} вкладок Waterwolf)", len(tabs))


# ── Entry point ───────────────────────────────────────────────────────────


def default_firefox_profile():
    profiles = Path(__file__).resolve().parent.parent / "Firefox" / "Profiles"
    if profiles.is_dir():
        candidates = sorted(profiles.glob("*.default-release"))
        for candidate in candidates:
            if (candidate / "places.sqlite").is_file():
                return candidate
    local = Path(os.environ.get("APPDATA", "")) / "Mozilla" / "Firefox" / "Profiles"
    if local.is_dir():
        candidates = sorted(local.glob("*.default-release"))
        for candidate in candidates:
            if (candidate / "places.sqlite").is_file():
                return candidate
    return None


def default_waterwolf_profile():
    local = os.environ.get("LOCALAPPDATA")
    if local:
        return Path(local) / "Waterwolf"
    return Path.home() / "AppData" / "Local" / "Waterwolf"


def main():
    parser = argparse.ArgumentParser(description="Import Firefox profile into Waterwolf")
    parser.add_argument("--firefox-profile", default=None)
    parser.add_argument("--waterwolf-profile", default=None)
    parser.add_argument("--psl", default=None, help="public_domains.txt path")
    parser.add_argument("--force-session", action="store_true")
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args()

    script_dir = Path(__file__).resolve().parent
    ff = Path(args.firefox_profile) if args.firefox_profile else default_firefox_profile()
    if ff is None or not ff.is_dir():
        raise SystemExit("Firefox profile not found (pass --firefox-profile PATH)")
    ww = Path(args.waterwolf_profile) if args.waterwolf_profile else default_waterwolf_profile()
    psl = PublicDomains(find_public_domains(script_dir, args.psl))

    print(f"Firefox:   {ff}")
    print(f"Waterwolf: {ww}")
    backup = Backup(ww, args.dry_run)
    stats = {}

    import_history(ff, ww, backup, stats)
    import_bookmarks(ff, ww, backup, stats)
    import_prefs(ff, ww, backup, stats)
    import_cookies(ff, ww, backup, psl, stats)
    import_local_storage(ff, ww, backup, stats)
    import_favicons(ff, ww, backup, stats)
    import_session(ff, ww, backup, args.force_session, stats)

    print("---")
    if "history" in stats:
        imported, total, added = stats["history"]
        print(f"История:     {imported} записей Firefox, всего {total} (новых {added})")
    if "bookmarks" in stats:
        imported, total, added = stats["bookmarks"]
        print(f"Закладки:    {imported} из Firefox, всего {total} (новых {added})")
    if "quick_links" in stats:
        count, names = stats["quick_links"]
        print(f"Быстрые ссылки: {count} — " + ", ".join(names))
    if "settings" in stats:
        engine, homepage, changed = stats["settings"]
        print(
            f"Настройки:   поиск {engine}, домашняя страница "
            f"{homepage or 'стартовая'}" + (" (обновлено)" if changed else "")
        )
    if "cookies" in stats:
        imported, hosts, expired, partitioned, total = stats["cookies"]
        print(
            f"Cookies:     {imported} на {hosts} доменах (пропущено: "
            f"{expired} истёкших, {partitioned} partitioned), в банке {total} доменов"
        )
    if "localstorage" in stats:
        origins, rows, new_origins, descriptors = stats["localstorage"]
        print(
            f"localStorage: {origins} сайтов, {rows} ключей "
            f"(новых сайтов {new_origins}, дескрипторов {descriptors})"
        )
    if "favicons" in stats:
        hosts, written = stats["favicons"]
        print(f"Иконки:      {hosts} сайтов, записано {written} новых файлов")
    if "session" in stats:
        status, count = stats["session"]
        print(f"Вкладки:     {status} ({count})")
    if args.dry_run:
        print("(dry-run: файлы не изменялись)")
    elif backup.any:
        print(f"Резервная копия: {backup.dir}")
    print(
        "Не переносятся (нет поддержки в Waterwolf): пароли, расширения, "
        "IndexedDB, автозаполнение форм, разрешения сайтов."
    )


if __name__ == "__main__":
    main()
