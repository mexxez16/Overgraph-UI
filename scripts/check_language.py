#!/usr/bin/env python3
"""Language linter: the repository is English-only.

Fails (exit 1) when German words or German quotation marks are found in any
tracked text file. Legitimate German lives only in the DE translation table of
src/i18n.rs, which is excluded, as is this script itself (it carries the word
list as data) and legal texts.

Usage:
    python3 scripts/check_language.py            # scan all tracked files
    python3 scripts/check_language.py <path>...  # scan specific files/dirs

Matching is case-sensitive: each word is matched in lowercase and Capitalized
form, never ALL-CAPS, so tokens like "MIT" or "OR" (license spdx expressions)
do not false-positive.
"""

import os
import re
import subprocess
import sys

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

# Files that legitimately contain German or are not prose.
EXCLUDED_FILES = {
    "src/i18n.rs",                  # DE translation table (the only allowed German)
    "scripts/check_language.py",    # this script (word list as data)
    "LICENSE",
    "LICENSE-MIT",
    "LICENSE-APACHE",
    "Cargo.lock",                   # machine-generated
}

BINARY_EXTENSIONS = {
    ".png", ".jpg", ".jpeg", ".gif", ".ico", ".webp",
    ".woff", ".woff2", ".ttf", ".otf", ".pdf", ".zip", ".wasm", ".pyc",
}

# German function words (word-boundary, lowercase + Capitalized forms).
# Deliberately NOT included (collide with English words):
# art, kind, war, mal, tag, tor, den, am, ab, alt, fall, stand, tab, version, hat.
WORDS = [
    # articles / pronouns / prepositions / conjunctions
    "der", "die", "das", "dem", "des", "und", "oder", "aber", "mit", "für",
    "nicht", "kein", "keine", "keinen", "einer", "einen", "einem", "eine", "über",
    "unter", "nach", "bei", "vom", "zum", "zur", "auch", "nur",
    "schon", "noch", "hier", "dort", "jetzt", "dann", "wenn", "weil", "dadurch",
    "deshalb", "sowie", "jedoch", "allerdings", "ich", "wir", "sie", "ist", "sind",
    "waren", "haben", "wird", "werden", "kann", "können", "muss", "müssen", "soll",
    "sollte", "dieser", "diese", "dieses", "jeder", "jede", "alles", "nichts",
    "etwas", "gegen", "ohne", "durch", "gegenüber", "wegen", "trotz", "statt",
    "anstatt", "seit", "bis", "aus", "danach", "davor", "darunter", "darüber",
    "hierzu",
    # nouns
    "knoten", "kante", "kanten", "seite", "seiten", "gruppe", "gruppen", "knopf",
    "knöpfe", "fehler", "meldung", "meldungen", "ansicht", "ansichten",
    "einstellung", "einstellungen", "werkzeug", "werkzeuge", "leiste", "leisten",
    "fenster", "datei", "dateien", "ordner", "verbindung", "verbindungen",
    "datenbank", "datenbanken", "abfrage", "abfragen", "ergebnis", "ergebnisse",
    "eigenschaft", "eigenschaften", "anzahl", "feld", "felder", "ebene", "ebenen",
    "wert", "werte", "zustand", "prüfung", "prüfungen", "richtung", "richtungen",
    "auswahl", "daten", "werteliste", "schlüssel", "bildschirm", "maus",
    "tastatur", "reiter", "bereich", "bereiche", "hinweis", "hinweise",
    "beispiel", "beispiele", "grund", "gründe", "weg", "wege", "schritt",
    "schritte", "runde", "runden",
    # verbs (full forms)
    "laden", "geladen", "lädt", "lud", "halten", "hält", "hielt", "gehalten",
    "holen", "holt", "geholt", "geben", "gibt", "gab", "gegeben", "nehmen",
    "nimmt", "nahm", "genommen", "machen", "macht", "machte", "gemacht",
    "gehen", "geht", "ging", "gegangen", "kommen", "kommt", "kam", "gekommen",
    "lassen", "lässt", "ließ", "gelassen", "stehen", "steht", "gestanden",
    "legen", "legt", "legte", "gelegt", "stellen", "stellt", "stellte", "gestellt",
    "denken", "denkt", "dachte", "gedacht", "wissen", "weiß", "wusste", "gewusst",
    "glauben", "glaubt", "glaubte", "scheinen", "scheint", "schien",
    "gehören", "gehört", "gehörte", "versuchen", "versucht", "versuchte",
    "bedeutet", "bedeutung",
    # adjectives
    "möglich", "unmöglich", "notwendig", "einfach", "schnell", "langsam", "groß",
    "klein", "neu", "gut", "schlecht", "richtig", "falsch", "klar", "fertig",
    "offen", "geschlossen", "aktiv", "inaktiv", "sichtbar", "unsichtbar",
    "verfügbar", "verwendet", "benutzt",
    # modal forms / adverbs
    "könnte", "könntest", "könnten", "würde", "würdest", "würden", "müsste",
    "müsstest", "müssten", "dürfte", "dürftest", "wollte", "wolltest", "wollten",
    "möchte", "möchtest", "möchten", "vielleicht", "eventuell", "wahrscheinlich",
    "gern", "gerne", "bitte", "danke", "weiterhin", "zudem", "außerdem",
    "inzwischen", "derzeit", "momentan", "zuletzt", "zuvor", "mittlerweile",
    "tatsächlich", "eigentlich", "irgendwie", "irgendwo", "niemals", "niemand",
    "manchmal", "oft",
]

# ALL-CAPS German tokens (matched case-sensitively in all-caps only, so spdx
# expressions like "MIT OR Apache-2.0" never false-positive). Kept to
# unambiguous words; common adjectives are deliberately left out.
ALL_CAPS = [
    "FEHLER", "ACHTUNG", "HINWEIS", "WARNUNG", "FEHLGESCHLAGEN", "FEHLT",
    "GELÖSCHT", "GESPERRT", "DEAKTIVIERT", "STARTET", "STOPP", "LÄUFT",
    "MÖGLICH", "UNMÖGLICH", "NOTWENDIG", "VERFÜGBAR", "UNSICHTBAR",
]

# German verb/noun stems (matched as \bstem\w*, lowercase + Capitalized).
# Only stems >= 5 chars that cannot collide with English words.
STEMS = [
    "lösch", "öffn", "schließ", "speicher", "zeig", "versteck", "berechn",
    "zähl", "folg", "normalisier", "prüf", "meld", "entfern", "erstell",
    "beschreib", "änder", "anleg", "setz", "verbind", "datenbank", "abfrag",
    "ergebnis", "eigenscha", "einstell", "werkzeug", "fertig", "sichtbar",
    "verwend", "benutz", "funktionier", "funktion", "implementier",
]

# Distinctly German typography and characters (low quote, low single quote,
# sharp s, umlauts). Umlauts outside the i18n DE table are almost always German
# prose; legitimate cases (e.g. umlaut test data) opt out via noqa:german.
TYPOGRAPHY = ["„", "‚", "ß", "ä", "ö", "ü", "Ä", "Ö", "Ü"]


def build_patterns():
    patterns = []
    for w in WORDS:
        patterns.append((w, re.compile(r"\b" + re.escape(w) + r"\b")))
        cap = w[0].upper() + w[1:]
        if cap != w:
            patterns.append((cap, re.compile(r"\b" + re.escape(cap) + r"\b")))
    for s in STEMS:
        patterns.append((s + "…", re.compile(r"\b" + re.escape(s) + r"\w*")))
        cap = s[0].upper() + s[1:]
        patterns.append((cap + "…", re.compile(r"\b" + re.escape(cap) + r"\w*")))
    for t in TYPOGRAPHY:
        patterns.append((repr(t), re.compile(re.escape(t))))
    for w in ALL_CAPS:
        patterns.append((w, re.compile(r"\b" + re.escape(w) + r"\b")))
    return patterns


def tracked_files():
    # Tracked + untracked-but-not-ignored files: a new file must be linted even
    # before it is git-added (plain `git ls-files` would miss it locally).
    try:
        out = subprocess.run(
            ["git", "ls-files", "--cached", "--others", "--exclude-standard"],
            cwd=REPO_ROOT, capture_output=True, text=True, check=True,
        ).stdout
        return [l for l in out.splitlines() if l.strip()]
    except (subprocess.CalledProcessError, FileNotFoundError):
        files = []
        for root, dirs, names in os.walk(REPO_ROOT):
            dirs[:] = [d for d in dirs if d not in {".git", "target", "dist", "node_modules"}]
            for n in names:
                files.append(os.path.relpath(os.path.join(root, n), REPO_ROOT))
        return files


def iter_scan_files(paths):
    if paths:
        for p in paths:
            full = os.path.join(REPO_ROOT, p)
            if os.path.isfile(full):
                yield p
            elif os.path.isdir(full):
                for root, dirs, names in os.walk(full):
                    dirs[:] = [d for d in dirs if d not in {".git", "target", "node_modules"}]
                    for n in names:
                        yield os.path.relpath(os.path.join(root, n), REPO_ROOT)
        return
    for f in tracked_files():
        yield f


def main():
    paths = sys.argv[1:]
    patterns = build_patterns()
    findings = []
    scanned = 0
    for rel in iter_scan_files(paths):
        rel = rel.replace(os.sep, "/")
        if rel in EXCLUDED_FILES:
            continue
        ext = os.path.splitext(rel)[1].lower()
        if ext in BINARY_EXTENSIONS:
            continue
        full = os.path.join(REPO_ROOT, rel)
        try:
            with open(full, encoding="utf-8") as f:
                content = f.read()
        except (UnicodeDecodeError, OSError):
            continue  # binary or unreadable
        scanned += 1
        for lineno, line in enumerate(content.splitlines(), 1):
            if "noqa:german" in line:
                continue  # explicit opt-out for legitimate German test data
            for label, rx in patterns:
                if rx.search(line):
                    findings.append(f"{rel}:{lineno}: [{label}] {line.strip()[:120]}")
                    break  # one finding per line is enough
    if findings:
        print("Language check FAILED — German found outside src/i18n.rs:")
        for f in findings:
            print("  " + f)
        print(f"\n{len(findings)} finding(s) in {scanned} scanned files.")
        print("Repo rule: everything is English; German UI text belongs only in")
        print("the DE table of src/i18n.rs (keyed by the English UI string).")
        return 1
    print(f"Language check passed: {scanned} files scanned, no German found.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
