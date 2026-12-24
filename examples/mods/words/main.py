"""Words, an example Mod: turns what you type into other forms of it, and copies the one you press.

Shows a text field that answers as you type, a list, and a command the user allowed, with its answer. Needs a copy of
Python in the folder `python` beside this file, such as the embeddable package from python.org.
"""

import base64
import hashlib
import json
import re
import sys
import unicodedata

# Windows gives pipes the PC's old code page; messages are UTF-8.
sys.stdin.reconfigure(encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")


def slug(text):
    plain = unicodedata.normalize("NFKD", text).encode("ascii", "ignore").decode()
    return re.sub(r"[^a-z0-9]+", "-", plain.lower()).strip("-")


FORMS = {
    "upper": ("CAPITALS", str.upper),
    "title": ("Title", str.title),
    "slug": ("File name", slug),
    "base64": ("Base64", lambda text: base64.b64encode(text.encode()).decode()),
    "sha256": ("SHA-256", lambda text: hashlib.sha256(text.encode()).hexdigest()),
}


def say(**message):
    print(json.dumps(message, ensure_ascii=False), flush=True)


def look(text, note=None):
    rows = [
        {
            "id": form,
            "label": f"Copy as {name}",
            "content": {
                "type": "row",
                "children": [
                    {"type": "text", "text": name, "tone": "muted"},
                    {"type": "text", "text": make(text)[:200], "max_width": 230},
                ],
            },
        }
        for form, (name, make) in FORMS.items()
        if make(text)
    ]
    count = f"{len(text.split())} words, {len(text)} characters"
    say(
        type="look",
        closed={"type": "row", "children": [{"type": "icon", "icon": "E8D2"}, "Words"]},
        open={
            "type": "column",
            "children": [
                {"type": "text", "text": "Words", "heading": True, "size": "subtitle"},
                # Always the same value, so what the user types stays.
                {"type": "input", "id": "text", "width": 300, "label": "Text", "placeholder": "Type something"},
                {"type": "text", "text": note or count, "tone": "accent" if note else "muted", "size": "caption"},
                {"type": "list", "items": rows},
            ],
        },
    )


def main():
    text = ""
    for line in sys.stdin:
        message = json.loads(line)
        kind = message["type"]
        if kind == "hello":
            say(type="ready", protocol=1)
            look(text)
        elif kind == "set":
            text = message["value"]
            look(text)
        elif kind == "submit":
            # Mochi empties the field after Enter.
            text = ""
            look(text)
        elif kind == "press" and message["id"] in FORMS:
            say(type="run", command="text.copy", argument=FORMS[message["id"]][1](text)[:1000], request=1)
        elif kind == "result":
            look(text, message["error"] or "Copied")
        elif kind == "ping":
            say(type="pong", n=message["n"])
        elif kind == "error":
            print("Mochi said:", message["message"], file=sys.stderr, flush=True)
        elif kind == "stop":
            return


main()
