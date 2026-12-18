"""Builds the SQLite fixtures for Pop's reader and browser tests: python services/pop/fixtures/make.py

Every value is deterministic, so the Rust tests can assert exact rows. Only the Python standard library is used.
"""

import os
import shutil
import sqlite3
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))

# Microseconds since 1601-01-01 (Chrome's clock) for 2023-11-14 22:13:20 UTC (Unix 1700000000).
CHROME_BASE = (1_700_000_000 + 11_644_473_600) * 1_000_000
# Microseconds since 1970 (Firefox's clock) for the same moment.
FIREFOX_BASE = 1_700_000_000 * 1_000_000


def fresh(name):
    path = os.path.join(HERE, name)
    for suffix in ("", "-wal", "-shm", "-journal"):
        if os.path.exists(path + suffix):
            os.remove(path + suffix)
    return path


def chrome():
    """Chrome's History `urls` table: 3000 rows on 4096-byte pages (interior pages), long and Unicode titles."""
    path = fresh("chrome-history.sqlite")
    con = sqlite3.connect(path, isolation_level=None)
    con.execute("PRAGMA page_size=4096")
    con.execute("PRAGMA journal_mode=DELETE")
    con.execute(
        "CREATE TABLE urls(id INTEGER PRIMARY KEY AUTOINCREMENT,url LONGVARCHAR,title LONGVARCHAR,"
        "visit_count INTEGER DEFAULT 0 NOT NULL,typed_count INTEGER DEFAULT 0 NOT NULL,"
        "last_visit_time INTEGER NOT NULL,hidden INTEGER DEFAULT 0 NOT NULL)"
    )
    special = {
        1: ("https://mochi.example/", "Mochi \u2014 \u9905 \U0001f361", 1000, 0),
        2: ("chrome://settings/", "Settings", 999, 0),
        3: ("https://hidden.example/", "Hidden", 998, 1),
        4: ("javascript:alert(1)", "Script", 997, 0),
        5: ("data:text/html,hi", "Data", 996, 0),
        6: ("about:blank", "Blank", 995, 0),
        7: ("edge://flags", "Flags", 994, 0),
        8: ("https://older.example/", "Older tie", 500, 0),
        9: ("https://newer.example/", "Newer tie", 500, 0),
        100: ("https://long.example/a", "Long " + "x" * 5000, 3, 0),
        200: ("https://long.example/b", "Long " + "y" * 20000, 3, 0),
        300: ("https://long.example/c", "\u00fc" * 3000, 3, 0),
    }
    con.execute("BEGIN")
    for i in range(1, 3001):
        url, title, visits, hidden = special.get(i, (f"https://site{i % 97}.example/page/{i}", f"Page {i}", i % 50, 0))
        last = CHROME_BASE + i * 1_000_000
        if i == 9:
            last = CHROME_BASE + 5_000 * 1_000_000
        con.execute(
            "INSERT INTO urls(id,url,title,visit_count,typed_count,last_visit_time,hidden) VALUES(?,?,?,?,?,?,?)",
            (i, url, title, visits, i % 3, last, hidden),
        )
    con.execute("COMMIT")
    con.close()


def firefox():
    """Firefox's places.sqlite on 1024-byte pages, left in WAL mode with three transactions only in the -wal file."""
    work = tempfile.mkdtemp()
    path = os.path.join(work, "places.sqlite")
    con = sqlite3.connect(path, isolation_level=None)
    con.execute("PRAGMA page_size=1024")
    con.execute("PRAGMA journal_mode=WAL")
    con.execute("PRAGMA wal_autocheckpoint=0")
    con.execute(
        "CREATE TABLE moz_origins ( id INTEGER PRIMARY KEY, prefix TEXT NOT NULL, host TEXT NOT NULL, "
        "frecency INTEGER NOT NULL, UNIQUE (prefix, host) )"
    )
    con.execute(
        "CREATE TABLE moz_places (   id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR, "
        "rev_host LONGVARCHAR, visit_count INTEGER DEFAULT 0, hidden INTEGER DEFAULT 0 NOT NULL, "
        "typed INTEGER DEFAULT 0 NOT NULL, frecency INTEGER DEFAULT -1 NOT NULL, last_visit_date INTEGER , "
        "guid TEXT, foreign_count INTEGER DEFAULT 0 NOT NULL, url_hash INTEGER DEFAULT 0 NOT NULL , "
        "description TEXT, preview_image_url TEXT, site_name TEXT, "
        "origin_id INTEGER REFERENCES moz_origins(id), recalc_frecency INTEGER NOT NULL DEFAULT 0, "
        "alt_frecency INTEGER, recalc_alt_frecency INTEGER NOT NULL DEFAULT 0)"
    )
    con.execute(
        "CREATE TABLE moz_bookmarks (  id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER DEFAULT NULL, "
        "parent INTEGER, position INTEGER, title LONGVARCHAR, keyword_id INTEGER, folder_type TEXT, "
        "dateAdded INTEGER, lastModified INTEGER, guid TEXT, syncStatus INTEGER NOT NULL DEFAULT 0, "
        "syncChangeCounter INTEGER NOT NULL DEFAULT 1)"
    )

    def place(i, url, title, visits, hidden=0):
        last = FIREFOX_BASE + i * 1_000_000 if visits else None
        con.execute(
            "INSERT INTO moz_places(id,url,title,visit_count,hidden,last_visit_date,guid) VALUES(?,?,?,?,?,?,?)",
            (i, url, title, visits, hidden, last, f"place{i:07}"),
        )

    def bookmark(i, kind, fk, parent, position, title, guid=None):
        con.execute(
            "INSERT INTO moz_bookmarks(id,type,fk,parent,position,title,guid) VALUES(?,?,?,?,?,?,?)",
            (i, kind, fk, parent, position, title, guid or f"bookmark{i:04}"),
        )

    con.execute("BEGIN")
    place(1, "https://mochi.example/", "Mochi", 30)
    place(2, "https://doc.rust-lang.org/", "Rust Documentation", 20)
    place(3, "https://deep.example/", "Deep page", 0)
    place(4, "https://menu.example/", "Menu", 5)
    place(5, "https://unfiled.example/", "Unfiled", 1)
    place(6, "place:sort=8&maxResults=10", None, 0)
    place(7, "https://hidden.example/", "Hidden", 9, hidden=1)
    place(8, "about:config", "Advanced Preferences", 50)
    for i in range(9, 101):
        place(i, f"https://ff{i}.example/", f"Firefox page {i}", i % 7)
    bookmark(1, 2, None, 0, 0, "", "root________")
    bookmark(2, 2, None, 1, 0, "menu", "menu________")
    bookmark(3, 2, None, 1, 1, "toolbar", "toolbar_____")
    bookmark(4, 2, None, 1, 2, "tags", "tags________")
    bookmark(5, 2, None, 1, 3, "unfiled", "unfiled_____")
    bookmark(6, 2, None, 1, 4, "mobile", "mobile______")
    bookmark(7, 1, 1, 3, 0, "Mochi on the toolbar")
    bookmark(8, 2, None, 3, 1, "Dev")
    bookmark(9, 1, 2, 8, 0, "Rust docs")
    bookmark(10, 2, None, 8, 1, "Deep")
    bookmark(11, 1, 3, 10, 0, None)
    bookmark(12, 3, None, 2, 0, None)
    bookmark(13, 1, 4, 2, 1, "Menu item")
    bookmark(14, 2, None, 4, 0, "rust")
    bookmark(15, 1, 2, 14, 0, None)
    bookmark(16, 1, 6, 5, 0, "Recent tags")
    bookmark(17, 1, 5, 5, 1, "Unfiled one")
    con.execute("COMMIT")
    con.execute("PRAGMA wal_checkpoint(TRUNCATE)")

    # Only in the WAL from here on.
    con.execute("BEGIN")
    for i in range(101, 301):
        place(i, f"https://wal{i}.example/", f"WAL page {i}", 2)
    bookmark(18, 1, 101, 8, 2, "Added in WAL")
    con.execute("COMMIT")
    con.execute("UPDATE moz_places SET title='Mochi (updated in WAL)', visit_count=31 WHERE id=1")
    con.execute("DELETE FROM moz_bookmarks WHERE id=13")

    shutil.copyfile(path, fresh("firefox-places.sqlite"))
    shutil.copyfile(path + "-wal", os.path.join(HERE, "firefox-places.sqlite-wal"))
    con.close()
    shutil.rmtree(work, ignore_errors=True)


def utf16le():
    """2000 rows in UTF-16le on 512-byte pages: a b-tree three levels deep."""
    path = fresh("utf16le.sqlite")
    con = sqlite3.connect(path, isolation_level=None)
    con.execute("PRAGMA page_size=512")
    con.execute("PRAGMA encoding='UTF-16le'")
    con.execute("CREATE TABLE words (n INTEGER, word TEXT)")
    con.execute("BEGIN")
    for i in range(1, 2001):
        con.execute("INSERT INTO words VALUES(?,?)", (i, f"w\u00f6rd {i}"))
    con.execute("COMMIT")
    con.close()


def misc():
    """UTF-16be on 512-byte pages: every serial type, quoted names, generated and added columns, odd primary keys."""
    path = fresh("misc-utf16be.sqlite")
    con = sqlite3.connect(path, isolation_level=None)
    con.execute("PRAGMA page_size=512")
    con.execute("PRAGMA encoding='UTF-16be'")
    con.execute(
        'CREATE TABLE "odd ""table"""  ( -- a comment, with a comma\n'
        '  "quoted ""name""" TEXT NOT NULL DEFAULT \'x,y\',\n'
        "  [bracket col] INTEGER CHECK ([bracket col] > -1000 OR ([bracket col] IS NULL)),\n"
        "  `back tick` REAL,\n"
        "  b BLOB, /* another, comment */ n,\n"
        "  v INTEGER AS (n + 1),\n"
        "  key INTEGER, after TEXT COLLATE NOCASE,\n"
        "  CONSTRAINT pk PRIMARY KEY (key),\n"
        "  UNIQUE (b, n)\n"
        ")"
    )
    rows = [
        ("zero", 0, 1.5, b"\x00\x01\xff", None, 1, "a"),
        ("one", 1, 2.0, b"", 127, 2, "b"),
        ("i16", -129, -0.25, None, 32767, 3, "c"),
        ("i24", 8388607, None, None, -8388608, 4, "d"),
        ("i32", 2147483647, None, None, -2147483648, 5, "e"),
        ("i48", 140737488355327, None, None, -140737488355328, 6, "f"),
        ("i64", 9223372036854775807, None, None, -9223372036854775808, 7, "g"),
    ]
    con.execute("BEGIN")
    for row in rows:
        con.execute(
            'INSERT INTO "odd ""table"""("quoted ""name""",[bracket col],`back tick`,b,n,key,after) '
            "VALUES(?,?,?,?,?,?,?)",
            row,
        )
    con.execute("COMMIT")
    con.execute('ALTER TABLE "odd ""table""" ADD COLUMN later TEXT DEFAULT \'later\'')
    con.execute('ALTER TABLE "odd ""table""" ADD COLUMN neg INTEGER DEFAULT -5')
    con.execute('INSERT INTO "odd ""table"""("quoted ""name""",key,later,neg) VALUES(\'new\',8,NULL,9)')
    con.execute("CREATE TABLE plain (k TEXT PRIMARY KEY, v) WITHOUT ROWID")
    con.execute("INSERT INTO plain VALUES('a', 1)")
    con.execute("CREATE TABLE descending (id INTEGER PRIMARY KEY DESC, t TEXT)")
    con.execute("INSERT INTO descending VALUES(42, 'kept in the record')")
    con.close()


def big_pages():
    """A page size of 65536, stored as 1 in the header."""
    path = fresh("page-65536.sqlite")
    con = sqlite3.connect(path, isolation_level=None)
    con.execute("PRAGMA page_size=65536")
    con.execute("CREATE TABLE t (id INTEGER PRIMARY KEY, text TEXT)")
    con.execute("BEGIN")
    for i in range(1, 11):
        con.execute("INSERT INTO t VALUES(?,?)", (i * 10, f"row {i}"))
    con.execute("COMMIT")
    con.close()


if __name__ == "__main__":
    chrome()
    firefox()
    utf16le()
    misc()
    big_pages()
    for name in sorted(os.listdir(HERE)):
        if not name.endswith(".py"):
            print(f"{name}: {os.path.getsize(os.path.join(HERE, name))} bytes")
