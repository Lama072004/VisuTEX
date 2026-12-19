#!/usr/bin/env python3
# Probe-Host für VisuTeX-Add-ons (nur Standardbibliothek, Python >= 3.8; MIT-Lizenz).
#
# Startet ein Add-on so, wie VisuTeX es tut (Startbefehl aus dem Manifest, NDJSON über stdin/stdout),
# spricht `initialize`/`initialized`, beantwortet Dokument-, Projekt- und Oberflächen-Methoden mit
# Attrappen, löst Befehle und Ereignisse aus und beendet das Add-on mit `shutdown`/`exit`.
# So lassen sich Add-ons ohne VisuTeX prüfen.
#
#     python probehost.py <Add-on-Ordner> --command zaehlen
#     python probehost.py <Add-on-Ordner> --command zaehlen --doc mein.tex --verbose
#     python probehost.py <Add-on-Ordner> --event documentSaved --setting mindestlaenge=3 --json
#
# Was die Attrappe kann und was nicht, steht in docs/addon-beispiel/sdk/README.md. Sie prüft nur die
# Form der Nachrichten, nicht alle Regeln des echten Hosts (kein Fenster, keine Fristen, kein Undo).

import argparse
import base64
import fnmatch
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time

API_VERSION = "1.0"
EVENT_NAMES = [
    "documentOpened", "documentSaved", "documentChanged", "selectionChanged", "modeChanged",
    "compileStarted", "compileFinished", "windowOpened", "windowClosed", "windowFocused",
    "settingsChanged",
]

# Fehlercodes (wie core/addon_protocol.rs)
PARSE_ERROR, INVALID_REQUEST, METHOD_NOT_FOUND, INVALID_PARAMS, INTERNAL_ERROR = -32700, -32600, -32601, -32602, -32603
NOT_INITIALIZED, NO_DOCUMENT_WINDOW, REVISION_CONFLICT, NOT_FOUND, AMBIGUOUS = -32002, -32010, -32012, -32014, -32015
PATH_NOT_ALLOWED, USER_DECLINED, UNSUPPORTED = -32017, -32022, -32023

SAMPLE_DOCUMENT = (
    "\\section{Einleitung}\n\n"
    "Dies ist ein Beispieltext mit z.B. einer Abkürzung und einem Wort, das öfter vorkommt: Beispiel.\n\n"
    "\\section{Hauptteil}\n\n"
    "Der Hauptteil enthält mehr Wörter als die Einleitung, damit sich das Zählen lohnt. Das heißt, "
    "es gibt mehrere Sätze, d.h. mehrere Zeilen.\n\n"
    "\\subsection{Unterabschnitt}\n\n"
    "Noch ein Absatz im Unterabschnitt.\n"
)


class HostError(Exception):
    def __init__(self, code, message, data=None):
        Exception.__init__(self, message)
        self.code = code
        self.message = message
        self.data = data


# --------------------------------------------------------------------------- Dokument-Attrappe

def split_blocks(source):
    """Grobe Zerlegung in Blöcke (Absätze und Überschriften) – nur für die Attrappe."""
    blocks = []
    for chunk in re.split(r"\n\s*\n", source.strip("\n")):
        chunk = chunk.strip("\n")
        if not chunk.strip():
            continue
        match = re.match(r"\\(part|chapter|section|subsection|subsubsection|paragraph)\*?\{(.*)\}\s*$", chunk, re.S)
        if match:
            level = {"part": 0, "chapter": 0, "section": 1, "subsection": 2, "subsubsection": 3, "paragraph": 4}[match.group(1)]
            blocks.append({"type": "heading", "level": level, "text": match.group(2), "latex": chunk + "\n"})
        elif chunk.startswith("\\begin{"):
            blocks.append({"type": "latex", "text": "", "latex": chunk + "\n"})
        else:
            blocks.append({"type": "paragraph", "text": chunk, "latex": chunk + "\n"})
    return blocks


class FakeDocument(object):
    def __init__(self, source, path=None, project_root=None):
        self.blocks = split_blocks(source)
        self.revision = 1
        self.path = path
        self.project_root = project_root
        self.dirty = False
        self.saved_count = 0

    def latex(self):
        return "\n".join(block["latex"] for block in self.blocks)

    def view(self):
        out = []
        for index, block in enumerate(self.blocks):
            item = {"index": index, "type": block["type"], "text": block["text"], "latex": block["latex"], "exact": True}
            if block["type"] == "heading":
                item["level"] = block["level"]
            out.append(item)
        return out

    def touch(self):
        self.revision += 1
        self.dirty = True

    def reload_from_latex(self, latex):
        self.blocks = split_blocks(latex)


# --------------------------------------------------------------------------- Host

class ProbeHost(object):
    def __init__(self, args, manifest, addon_dir):
        self.args = args
        self.manifest = manifest
        self.addon_dir = addon_dir
        self.data_dir = tempfile.mkdtemp(prefix="visutex-probe-daten-")
        self.project_dir = os.path.abspath(args.project) if args.project else tempfile.mkdtemp(prefix="visutex-probe-projekt-")
        self.own_project_dir = not args.project
        source = SAMPLE_DOCUMENT
        doc_path = None
        if args.doc:
            with open(args.doc, "rb") as handle:
                source = handle.read().decode("utf-8", "replace")
            doc_path = os.path.basename(args.doc)
        self.document = FakeDocument(source, doc_path, self.project_dir)
        self.settings = {}
        for setting in manifest.get("settings", []):
            if "default" in setting:
                self.settings[setting["key"]] = setting["default"]
        for text in args.setting or []:
            key, _, value = text.partition("=")
            self.settings[key] = parse_value(value)
        self.status_items = {}
        self.dynamic_commands = {}
        self.answers = list(args.answer or [])
        self.process = None
        self.write_lock = threading.Lock()
        self.pending = {}
        self.pending_lock = threading.Lock()
        self.next_id = 1000
        self.initialized = False
        self.reader = None
        # Aufzeichnung
        self.calls = []
        self.notifications = []
        self.logs = []
        self.stray_lines = []
        self.stderr_lines = []
        self.dialogs = []
        self.violations = []
        self.stopped = threading.Event()

    # ------------------------------------------------------------- Ausgabe

    def say(self, text):
        if not self.args.json:
            print(text, flush=True)

    def trace(self, direction, message):
        if self.args.verbose and not self.args.json:
            print("%s %s" % (direction, json.dumps(message, ensure_ascii=False)), flush=True)

    # ------------------------------------------------------------- Start

    def start_command(self):
        runs = self.manifest.get("run") or {}
        system = {"Windows": "windows", "Linux": "linux", "Darwin": "macos"}.get(platform.system(), "linux")
        arch = {"AMD64": "x64", "x86_64": "x64", "ARM64": "arm64", "aarch64": "arm64"}.get(platform.machine(), platform.machine().lower())
        chosen = None
        for key in (system + "-" + arch, system, "default"):
            if isinstance(runs.get(key), dict):
                chosen = runs[key]
                break
        if self.args.run:
            program, rest = self.args.run[0], self.args.run[1:]
            if os.path.exists(program):
                program = os.path.abspath(program)
            return [program] + [self.substitute(item, system, arch) for item in rest]
        if chosen is None:
            raise SystemExit("Das Manifest hat keinen Start für diese Plattform (%s-%s)." % (system, arch))
        command = self.substitute(chosen.get("command", ""), system, arch)
        arguments = [self.substitute(item, system, arch) for item in chosen.get("args", [])]
        if os.path.basename(command).lower().split(".")[0] in ("py", "python", "python3"):
            # Der Probe-Host nimmt immer den Python, der ihn selbst gestartet hat (PATH-Suche entfällt)
            arguments = [item for item in arguments if item not in ("-3", "-3.8", "-3.9", "-3.10", "-3.11", "-3.12", "-3.13")]
            command = sys.executable
        elif "/" in command:
            command = os.path.normpath(os.path.join(self.addon_dir, command))
        else:
            found = shutil.which(command)
            if found is None:
                raise SystemExit("Programm „%s“ nicht gefunden (steht unter `requires` im Manifest, was nötig ist)." % command)
            command = found
        return [command] + arguments

    def substitute(self, text, system, arch):
        values = {
            "addonDir": self.addon_dir,
            "dataDir": self.data_dir,
            "os": system,
            "arch": arch,
            "exe": ".exe" if system == "windows" else "",
        }
        return re.sub(r"\$\{(\w+)\}", lambda match: values.get(match.group(1), match.group(0)), text)

    def spawn(self):
        argv = self.start_command()
        runs = self.manifest.get("run") or {}
        cwd = self.data_dir if runs.get("cwd") == "data" else self.addon_dir
        env = dict(os.environ)
        system = platform.system().lower()
        for key, value in (runs.get("env") or {}).items():
            env[key] = self.substitute(value, system, "")
        env.update({
            "VISUTEX_ADDON_ID": self.manifest.get("id", ""),
            "VISUTEX_API_VERSION": API_VERSION,
            "VISUTEX_DATA_DIR": self.data_dir,
            "VISUTEX_APP_VERSION": "0.0.0-probe",
            "VISUTEX_LOCALE": "de",
        })
        self.say("Start: %s" % " ".join(argv))
        self.process = subprocess.Popen(
            argv, cwd=cwd, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        )
        self.reader = threading.Thread(target=self.read_stdout, daemon=True)
        self.reader.start()
        threading.Thread(target=self.read_stderr, daemon=True).start()

    # ------------------------------------------------------------- Senden und Lesen

    def send(self, message):
        self.trace("Host  ->", message)
        line = (json.dumps(message, separators=(",", ":"), ensure_ascii=True) + "\n").encode("utf-8")
        with self.write_lock:
            try:
                self.process.stdin.write(line)
                self.process.stdin.flush()
            except (OSError, ValueError):
                pass

    def request(self, method, params, timeout):
        """Anfrage an das Add-on; liefert (result, error)."""
        with self.pending_lock:
            request_id = self.next_id
            self.next_id += 1
            done = threading.Event()
            slot = {"done": done}
            self.pending[request_id] = slot
        self.send({"jsonrpc": "2.0", "id": request_id, "method": method, "params": params})
        deadline = time.time() + timeout
        while not done.is_set():
            if self.process.poll() is not None and not done.is_set():
                time.sleep(0.2)  # letzte Ausgabe noch einlesen lassen
                if done.is_set():
                    break
                return None, {"code": INTERNAL_ERROR, "message": "Das Add-on hat sich beendet (Code %s)." % self.process.returncode}
            if time.time() > deadline:
                self.send({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": request_id}})
                return None, {"code": -32021, "message": "Keine Antwort innerhalb von %s s." % timeout}
            done.wait(0.05)
        return slot.get("result"), slot.get("error")

    def read_stdout(self):
        stream = self.process.stdout
        while True:
            raw = stream.readline()
            if not raw:
                break
            text = raw.decode("utf-8", "replace").strip().lstrip("\ufeff")
            if not text:
                continue
            try:
                message = json.loads(text)
            except ValueError:
                message = None
            if not isinstance(message, dict) or message.get("jsonrpc") != "2.0":
                self.stray_lines.append(text)
                self.violations.append("Add-on schreibt Text auf die Standardausgabe (stderr benutzen): %s" % text[:80])
                continue
            self.trace("Add-on ->", message)
            try:
                self.handle_message(message)
            except Exception as error:  # Fehler der Attrappe selbst
                self.violations.append("Fehler im Probe-Host: %s" % error)
        self.stopped.set()

    def read_stderr(self):
        for raw in self.process.stderr:
            text = raw.decode("utf-8", "replace").rstrip("\r\n")
            self.stderr_lines.append(text)
            if self.args.verbose and not self.args.json:
                print("stderr  %s" % text, flush=True)

    def handle_message(self, message):
        if "method" not in message:  # Antwort auf unsere Anfrage
            with self.pending_lock:
                slot = self.pending.pop(message.get("id"), None)
            if slot is not None:
                slot["result"] = message.get("result")
                slot["error"] = message.get("error")
                slot["done"].set()
            return
        method = message["method"]
        params = message.get("params")
        if params is None:
            params = {}
        request_id = message.get("id")
        if request_id is None:
            self.notification(method, params)
            return
        if not isinstance(params, dict):
            self.reply(request_id, error={"code": INVALID_PARAMS, "message": "params muss ein Objekt sein."})
            return
        threading.Thread(target=self.serve, args=(request_id, method, params), daemon=True).start()

    def reply(self, request_id, result=None, error=None):
        message = {"jsonrpc": "2.0", "id": request_id}
        if error is not None:
            message["error"] = error
        else:
            message["result"] = result
        self.send(message)

    def notification(self, method, params):
        if method == "$/log":
            self.logs.append({"level": params.get("level"), "message": params.get("message")})
            if not self.args.json:
                print("[Add-on-Protokoll %s] %s" % (params.get("level"), params.get("message")), flush=True)
        else:
            self.notifications.append({"method": method, "params": params})

    # ------------------------------------------------------------- Host-API

    def serve(self, request_id, method, params):
        record = {"method": method, "params": params}
        try:
            if method == "ping":
                result = {}
            elif not self.initialized:
                raise HostError(NOT_INITIALIZED, "Host-API-Anfrage vor „initialized“.")
            else:
                result = self.dispatch(method, params)
            record["result"] = result
            self.calls.append(record)
            self.reply(request_id, result)
        except HostError as error:
            record["error"] = {"code": error.code, "message": error.message}
            self.calls.append(record)
            body = {"code": error.code, "message": error.message}
            if error.data is not None:
                body["data"] = error.data
            self.reply(request_id, error=body)

    def dispatch(self, method, params):
        handler = getattr(self, "api_" + method.replace(".", "_").replace("$/", ""), None)
        if handler is None:
            raise HostError(METHOD_NOT_FOUND, "Unbekannte Methode: %s" % method)
        self.check_window(method, params)
        return handler(params)

    def check_window(self, method, params):
        window = params.get("window")
        needs = method.startswith(("document.", "selection.")) or method in ("compile.run", "compile.messages", "ui.message", "ui.input", "ui.confirm")
        if needs and window not in (None, "main"):
            raise HostError(NO_DOCUMENT_WINDOW, "Unbekanntes Fenster: %s" % window)

    def window_info(self):
        return {
            "window": "main", "title": self.document.path or "Unbenannt", "path": self.document.path,
            "projectRoot": self.project_dir, "mode": "visual", "dirty": self.document.dirty, "active": True, "slidesOpen": False,
        }

    def api_app_info(self, params):
        return {"version": "0.0.0-probe", "apiVersion": API_VERSION, "os": platform.system().lower(), "arch": platform.machine().lower(), "locale": "de", "theme": "light"}

    def api_window_list(self, params):
        return [self.window_info()]

    def api_document_info(self, params):
        words = sum(len(block["text"].split()) for block in self.document.blocks)
        outline = [{"block": i, "level": b["level"], "title": b["text"]} for i, b in enumerate(self.document.blocks) if b["type"] == "heading"]
        return {
            "window": "main", "revision": self.document.revision, "mode": "visual", "path": self.document.path,
            "projectRoot": self.project_dir, "saved": bool(self.document.path), "dirty": self.document.dirty,
            "language": "ngerman", "documentClass": "article", "blockCount": len(self.document.blocks),
            "wordCount": words, "outline": outline,
        }

    def api_document_get(self, params):
        fmt = params.get("format", "blocks")
        if fmt not in ("blocks", "latex", "text", "internal"):
            raise HostError(INVALID_PARAMS, "Unbekanntes Format: %s" % fmt)
        base = {"revision": self.document.revision, "mode": "visual"}
        first = params.get("fromBlock", 0)
        last = params.get("toBlock", len(self.document.blocks) - 1)
        view = [b for b in self.document.view() if first <= b["index"] <= last]
        if fmt == "blocks":
            base.update({"format": 1, "blocks": view, "preambleEnd": 0, "blockLinesLocated": False})
        elif fmt == "latex":
            base["latex"] = self.document.latex()
        elif fmt == "text":
            base["text"] = "\n\n".join(b["text"] for b in view)
        else:
            base.update({"internal": {"type": "doc"}, "note": "Internes Format ohne Kompatibilitätszusage."})
        return base

    def matcher(self, params):
        query = params.get("query")
        if not isinstance(query, str) or not query:
            raise HostError(INVALID_PARAMS, "„query“ ist leer.")
        pattern = query if params.get("regex") else re.escape(query)
        if params.get("wholeWord"):
            pattern = r"\b(?:%s)\b" % pattern
        try:
            return re.compile(pattern, 0 if params.get("caseSensitive") else re.I)
        except re.error as error:
            raise HostError(INVALID_PARAMS, "Ungültiger regulärer Ausdruck: %s" % error)

    def api_document_find(self, params):
        regex = self.matcher(params)
        limit = params.get("limit") or 1000
        matches = []
        for index, block in enumerate(self.document.blocks):
            for found in regex.finditer(block["text"]):
                if len(matches) >= limit:
                    break
                start = max(0, found.start() - 20)
                matches.append({"block": index, "offset": found.start(), "length": found.end() - found.start(), "text": found.group(0), "context": block["text"][start:found.end() + 20]})
        return {"revision": self.document.revision, "matches": matches}

    def check_revision(self, params):
        revision = params.get("revision")
        if revision is not None and revision != self.document.revision:
            raise HostError(REVISION_CONFLICT, "Das Dokument hat sich geändert.", {"revision": self.document.revision})

    def api_document_replaceText(self, params):
        self.check_revision(params)
        regex = self.matcher(params)
        replacement = params.get("replacement")
        if not isinstance(replacement, str):
            raise HostError(INVALID_PARAMS, "„replacement“ fehlt.")
        total = sum(len(regex.findall(block["text"])) for block in self.document.blocks)
        preview = params.get("preview")
        if preview is None:
            preview = bool(params.get("all")) and total > 20
        if preview:
            self.dialogs.append({"kind": "replacePreview", "count": total})
            if self.take_answer("confirm") is False:
                raise HostError(USER_DECLINED, "Die Ersetzung wurde verworfen.")
        replaced = 0
        for block in self.document.blocks:
            count = 1 if not params.get("all") else 0
            new_text, n = regex.subn(replacement, block["text"], count=count)
            if n and block["type"] != "latex":
                block["latex"] = block["latex"].replace(block["text"], new_text, 1)
                block["text"] = new_text
                replaced += n
                if not params.get("all"):
                    break
        if replaced:
            self.document.touch()
        return {"revision": self.document.revision, "replaced": replaced, "skipped": 0}

    def api_document_editLatex(self, params):
        self.check_revision(params)
        old, new = params.get("oldText"), params.get("newText")
        if not isinstance(old, str) or not old or not isinstance(new, str):
            raise HostError(INVALID_PARAMS, "„oldText“/„newText“ fehlen.")
        latex = self.document.latex()
        count = latex.count(old)
        if count == 0:
            raise HostError(NOT_FOUND, "Der Text kommt im Dokument nicht vor.")
        if count > 1:
            raise HostError(AMBIGUOUS, "Der Text kommt mehrfach vor.", {"count": count})
        self.document.reload_from_latex(latex.replace(old, new, 1))
        self.document.touch()
        return {"revision": self.document.revision}

    def api_document_insertText(self, params):
        self.check_revision(params)
        text = params.get("text") if params.get("text") is not None else params.get("latex")
        if not isinstance(text, str):
            raise HostError(INVALID_PARAMS, "„text“ oder „latex“ fehlt.")
        self.document.blocks.append({"type": "paragraph", "text": text, "latex": text + "\n"})
        self.document.touch()
        return {"revision": self.document.revision}

    def api_document_insertBlocks(self, params):
        self.check_revision(params)
        before = params.get("before")
        new = split_blocks(params.get("latex") or "")
        at = len(self.document.blocks) if before in ("end", "cursor") else before
        if not isinstance(at, int) or at < 0 or at > len(self.document.blocks):
            raise HostError(INVALID_PARAMS, "„before“ ist ungültig.")
        self.document.blocks[at:at] = new
        self.document.touch()
        return {"revision": self.document.revision, "newBlocks": [at, at + len(new) - 1], "warnings": []}

    def api_document_replaceBlocks(self, params):
        self.check_revision(params)
        first, last = params.get("fromBlock"), params.get("toBlock")
        if not isinstance(first, int) or not isinstance(last, int) or first < 0 or last < first or last >= len(self.document.blocks):
            raise HostError(NOT_FOUND, "Blockbereich nicht gefunden.")
        new = split_blocks(params.get("latex") or "")
        self.document.blocks[first:last + 1] = new
        self.document.touch()
        return {"revision": self.document.revision, "newBlocks": [first, first + len(new) - 1], "warnings": []}

    def api_document_deleteBlocks(self, params):
        self.check_revision(params)
        first, last = params.get("fromBlock"), params.get("toBlock")
        if not isinstance(first, int) or not isinstance(last, int) or first < 0 or last < first or last >= len(self.document.blocks):
            raise HostError(NOT_FOUND, "Blockbereich nicht gefunden.")
        del self.document.blocks[first:last + 1]
        self.document.touch()
        return {"revision": self.document.revision}

    def api_selection_get(self, params):
        return {"revision": self.document.revision, "empty": True, "text": "", "latex": "", "from": {"block": 0, "offset": 0}, "to": {"block": 0, "offset": 0}, "selection": "s-0"}

    def api_selection_set(self, params):
        return {}

    def api_selection_replace(self, params):
        return {"revision": self.document.revision}

    def api_document_save(self, params):
        self.document.saved_count += 1
        self.document.dirty = False
        return {"path": self.document.path}

    def api_compile_run(self, params):
        return {"ok": True, "durationMs": 1, "messages": []}

    def api_compile_messages(self, params):
        return {"messages": []}

    # --- Projekt

    def project_path(self, relative, must_exist=False):
        if not isinstance(relative, str) or not relative or "\0" in relative:
            raise HostError(INVALID_PARAMS, "Pfad fehlt.")
        text = relative.replace("\\", "/")
        if text.startswith("/") or re.match(r"^[A-Za-z]:", text) or ".." in text.split("/"):
            raise HostError(PATH_NOT_ALLOWED, "Pfad außerhalb des Projektordners: %s" % relative)
        full = os.path.normpath(os.path.join(self.project_dir, text))
        root = os.path.normpath(self.project_dir)
        if not (full == root or full.startswith(root + os.sep)):
            raise HostError(PATH_NOT_ALLOWED, "Pfad außerhalb des Projektordners: %s" % relative)
        if must_exist and not os.path.exists(full):
            raise HostError(NOT_FOUND, "Datei nicht gefunden: %s" % relative)
        return full

    def api_project_root(self, params):
        return {"projectRoot": self.project_dir}

    def api_project_list(self, params):
        base = self.project_path(params["dir"]) if params.get("dir") else self.project_dir
        pattern = params.get("glob")
        limit = params.get("limit") or 5000
        files = []
        for folder, dirs, names in os.walk(base):
            dirs[:] = [d for d in dirs if not d.startswith(".")]
            for name in names:
                if name.startswith("."):
                    continue
                relative = os.path.relpath(os.path.join(folder, name), self.project_dir).replace(os.sep, "/")
                if pattern and not fnmatch.fnmatch(relative, pattern.replace("**/", "*")):
                    continue
                path = os.path.join(folder, name)
                files.append({"path": relative, "size": os.path.getsize(path), "modified": int(os.path.getmtime(path) * 1000)})
        files = files[:limit]
        return {"files": files, "truncated": False}

    def api_project_read(self, params):
        full = self.project_path(params.get("path"), must_exist=True)
        with open(full, "rb") as handle:
            data = handle.read()
        encoding = params.get("encoding", "utf8")
        content = base64.b64encode(data).decode("ascii") if encoding == "base64" else data.decode("utf-8", "replace")
        return {"path": params["path"], "encoding": encoding, "content": content, "size": len(data), "offset": 0, "length": len(data), "eof": True}

    def api_project_write(self, params):
        full = self.project_path(params.get("path"))
        content = params.get("content")
        if not isinstance(content, str):
            raise HostError(INVALID_PARAMS, "„content“ fehlt.")
        if self.document.path and os.path.normpath(full) == os.path.normpath(os.path.join(self.project_dir, self.document.path)):
            raise HostError(-32018, "Das geöffnete Hauptdokument wird nur über „document.*“ geändert.")
        folder = os.path.dirname(full)
        if not os.path.isdir(folder):
            if not params.get("createDirs"):
                raise HostError(NOT_FOUND, "Der Zielordner fehlt – mit „createDirs: true“ wird er angelegt.")
            os.makedirs(folder)
        data = base64.b64decode(content) if params.get("encoding") == "base64" else content.encode("utf-8")
        existed = os.path.exists(full)
        with open(full, "wb") as handle:
            handle.write(data)
        return {"path": params["path"], "size": len(data), "created": not existed}

    def api_project_rename(self, params):
        source = self.project_path(params.get("from"), must_exist=True)
        target = self.project_path(params.get("to"))
        if os.path.exists(target):
            raise HostError(INVALID_PARAMS, "Das Ziel existiert schon.")
        if not os.path.isdir(os.path.dirname(target)):
            if not params.get("createDirs"):
                raise HostError(NOT_FOUND, "Der Zielordner fehlt.")
            os.makedirs(os.path.dirname(target))
        os.rename(source, target)
        return {"from": params["from"], "to": params["to"]}

    # --- Oberfläche (Attrappen: Antworten aus `--answer` oder Vorgaben)

    def take_answer(self, kind):
        if self.answers:
            text = self.answers.pop(0)
            if kind == "confirm":
                return text.lower() in ("ja", "j", "yes", "y", "true", "1")
            if kind == "button":
                return int(text) if text.isdigit() else None
        return True if kind == "confirm" else (0 if kind == "button" else None)

    def api_ui_notify(self, params):
        if not isinstance(params.get("text"), str):
            raise HostError(INVALID_PARAMS, "„text“ fehlt.")
        self.dialogs.append({"kind": "notify", "level": params.get("level", "info"), "text": params["text"]})
        self.say("[Hinweis %s] %s" % (params.get("level", "info"), params["text"]))
        return {}

    def api_ui_message(self, params):
        if not isinstance(params.get("title"), str) or not isinstance(params.get("text"), str):
            raise HostError(INVALID_PARAMS, "„title“ und „text“ sind Pflicht.")
        if len(params.get("buttons") or []) > 3:
            raise HostError(INVALID_PARAMS, "Höchstens 3 Knöpfe.")
        self.dialogs.append({"kind": "message", "title": params["title"], "text": params["text"], "buttons": params.get("buttons", [])})
        self.say("[Dialog] %s\n%s" % (params["title"], params["text"]))
        buttons = params.get("buttons") or []
        return {"button": self.take_answer("button") if buttons else None}

    def api_ui_confirm(self, params):
        self.dialogs.append({"kind": "confirm", "title": params.get("title"), "text": params.get("text")})
        self.say("[Rückfrage] %s – %s" % (params.get("title"), params.get("text")))
        return {"confirmed": self.take_answer("confirm")}

    def api_ui_input(self, params):
        fields = params.get("fields")
        if not isinstance(fields, list) or not fields:
            raise HostError(INVALID_PARAMS, "„fields“ fehlt.")
        values = {}
        for field in fields:
            values[field["key"]] = field.get("default", "" if field.get("type") in ("string", "secret") else None)
        self.dialogs.append({"kind": "input", "title": params.get("title"), "fields": fields})
        return {"values": values}

    def api_ui_statusItem(self, params):
        if not isinstance(params.get("id"), str) or not isinstance(params.get("text"), str):
            raise HostError(INVALID_PARAMS, "„id“ und „text“ sind Pflicht.")
        if len(params["text"]) > 40:
            raise HostError(INVALID_PARAMS, "„text“ ist höchstens 40 Zeichen lang.")
        self.status_items[params["id"]] = params
        self.say("[Statuszeile] %s" % params["text"])
        return {}

    def api_ui_removeStatusItem(self, params):
        self.status_items.pop(params.get("id"), None)
        return {}

    def api_ui_progress(self, params):
        self.say("[Fortschritt] %s" % params.get("text"))
        return {}

    # --- Einstellungen und Befehle

    def api_settings_get(self, params):
        if params.get("key") is not None:
            return {"key": params["key"], "value": self.settings.get(params["key"])}
        return {"settings": dict(self.settings)}

    def api_settings_set(self, params):
        values = params.get("values")
        if not isinstance(values, dict):
            raise HostError(INVALID_PARAMS, "„values“ fehlt.")
        known = {s["key"]: s for s in self.manifest.get("settings", [])}
        for key in values:
            if key not in known:
                raise HostError(INVALID_PARAMS, "Unbekannte Einstellung: %s" % key)
        self.settings.update(values)
        return {"settings": dict(self.settings)}

    def api_commands_register(self, params):
        if not isinstance(params.get("id"), str):
            raise HostError(INVALID_PARAMS, "„id“ fehlt.")
        self.dynamic_commands[params["id"]] = params
        return {}

    def api_commands_unregister(self, params):
        self.dynamic_commands.pop(params.get("id"), None)
        return {}

    # ------------------------------------------------------------- Lauf

    def initialize_params(self):
        return {
            "apiVersion": API_VERSION,
            "app": {"version": "0.0.0-probe", "os": platform.system().lower(), "arch": platform.machine().lower(), "locale": "de", "theme": "light"},
            "addon": {"id": self.manifest.get("id", ""), "version": self.manifest.get("version", "1.0.0"), "addonDir": self.addon_dir, "dataDir": self.data_dir},
            "settings": dict(self.settings),
            "windows": [self.window_info()],
        }

    def run(self):
        results = {"commands": [], "events": []}
        self.spawn()
        result, error = self.request("initialize", self.initialize_params(), 10)
        if error is not None:
            self.violations.append("initialize fehlgeschlagen: %s" % error.get("message"))
            self.finish()
            return self.summary(results)
        if not isinstance(result, dict) or not isinstance(result.get("apiVersion"), str):
            self.violations.append("Das Ergebnis von initialize braucht „apiVersion“ (z. B. \"1.0\").")
        elif result["apiVersion"].split(".")[0] != "1":
            self.violations.append("apiVersion %s wird von diesem Host nicht unterstützt." % result["apiVersion"])
        self.initialized = True
        self.send({"jsonrpc": "2.0", "method": "initialized", "params": {}})
        time.sleep(self.args.warte)
        subscribed = set(self.manifest.get("events", []))
        for text in self.args.event or []:
            name, _, payload = text.partition(":")
            if name not in EVENT_NAMES:
                raise SystemExit("Unbekanntes Ereignis „%s“ (bekannt: %s)." % (name, ", ".join(EVENT_NAMES)))
            params = json.loads(payload) if payload else {"window": "main"}
            if name == "documentSaved" and "path" not in params:
                params.update({"path": self.document.path or "beispiel.tex", "kind": "tex"})
            if name == "settingsChanged":
                params = {"settings": dict(self.settings)}
            sent = name in subscribed
            if sent:
                self.send({"jsonrpc": "2.0", "method": "event." + name, "params": params})
                time.sleep(self.args.warte)
            else:
                self.say("Ereignis „%s“ nicht gesendet: nicht unter `events` im Manifest abonniert." % name)
            results["events"].append({"event": name, "sent": sent})
        for command in self.args.command or []:
            known = [c.get("id") for c in self.manifest.get("commands", [])] + list(self.dynamic_commands)
            if command not in known:
                self.violations.append("Befehl „%s“ steht nicht im Manifest (`commands`)." % command)
            window = "main"
            result, error = self.request("command.execute", {"command": command, "window": window, "args": parse_args(self.args.arg)}, self.args.frist)
            results["commands"].append({"command": command, "result": result, "error": error})
            self.say("Befehl %s: %s" % (command, ("Fehler %s: %s" % (error["code"], error["message"])) if error else "ok"))
        self.finish()
        return self.summary(results)

    def finish(self):
        process = self.process
        if process is None:
            return
        if process.poll() is None:
            result, error = self.request("shutdown", {}, 3)
            if error is not None and error.get("code") != INTERNAL_ERROR:
                self.violations.append("Das Add-on hat auf shutdown nicht innerhalb von 3 s geantwortet.")
            self.send({"jsonrpc": "2.0", "method": "exit", "params": {}})
            try:
                process.stdin.close()
            except OSError:
                pass
            try:
                process.wait(timeout=2)
            except subprocess.TimeoutExpired:
                self.violations.append("Das Add-on hat sich nach exit nicht innerhalb von 2 s beendet (wird hart beendet).")
                process.kill()
                process.wait()
        self.stopped.wait(2)

    def summary(self, results):
        shutil.rmtree(self.data_dir, ignore_errors=True)
        if self.own_project_dir:
            shutil.rmtree(self.project_dir, ignore_errors=True)
        failed = [c for c in results["commands"] if c["error"]]
        return {
            "ok": not failed and not self.violations and self.process.returncode in (0, None),
            "exitCode": self.process.returncode,
            "commands": results["commands"],
            "events": results["events"],
            "calls": self.calls,
            "dialogs": self.dialogs,
            "statusItems": list(self.status_items.values()),
            "logs": self.logs,
            "notifications": self.notifications,
            "violations": self.violations,
            "stderr": self.stderr_lines,
            "document": {"revision": self.document.revision, "latex": self.document.latex(), "blocks": self.document.view()},
        }


def parse_value(text):
    try:
        return json.loads(text)
    except ValueError:
        return text


def parse_args(items):
    out = {}
    for text in items or []:
        key, _, value = text.partition("=")
        out[key] = parse_value(value)
    return out


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Probe-Host: startet ein VisuTeX-Add-on mit Attrappen für Dokument, Projekt und Oberfläche.")
    parser.add_argument("addon", help="Ordner des Add-ons (mit addon.json) oder Pfad zur addon.json")
    parser.add_argument("--command", action="append", help="Befehls-ID auslösen (mehrfach möglich)")
    parser.add_argument("--arg", action="append", metavar="SCHLÜSSEL=WERT", help="Argument für den Befehl (WERT als JSON oder Text)")
    parser.add_argument("--event", action="append", metavar="NAME[:JSON]", help="Ereignis senden, z. B. documentSaved (nur wenn im Manifest abonniert)")
    parser.add_argument("--doc", metavar="DATEI.tex", help="Dokument für die Attrappe (Vorgabe: kleines Beispiel)")
    parser.add_argument("--project", metavar="ORDNER", help="Projektordner für project.* (Vorgabe: leerer temporärer Ordner)")
    parser.add_argument("--setting", action="append", metavar="SCHLÜSSEL=WERT", help="Einstellung überschreiben")
    parser.add_argument("--answer", action="append", metavar="ANTWORT", help="Antwort auf den nächsten Dialog: Knopf-Nummer bzw. ja/nein")
    parser.add_argument("--run", nargs="+", metavar="TEIL", help="Startbefehl statt des Manifests (Programm und Argumente)")
    parser.add_argument("--frist", type=float, default=30, help="Sekunden bis zur Antwort auf einen Befehl (Vorgabe 30)")
    parser.add_argument("--warte", type=float, default=0.3, help="Sekunden Pause nach initialized/Ereignissen (Vorgabe 0.3)")
    parser.add_argument("--verbose", action="store_true", help="alle Nachrichten anzeigen")
    parser.add_argument("--json", action="store_true", help="nur eine JSON-Zusammenfassung ausgeben (für Tests)")
    args = parser.parse_args(argv)
    try:
        sys.stdout.reconfigure(encoding="utf-8")
    except (AttributeError, ValueError):
        pass

    path = os.path.abspath(args.addon)
    manifest_path = path if os.path.isfile(path) else os.path.join(path, "addon.json")
    addon_dir = os.path.dirname(manifest_path)
    try:
        with open(manifest_path, "rb") as handle:
            manifest = json.loads(handle.read().decode("utf-8-sig"))
    except (OSError, ValueError) as error:
        print("addon.json nicht lesbar: %s" % error, file=sys.stderr)
        return 2
    if not manifest.get("run"):
        print("Das Manifest hat kein `run`: kein Add-on mit Code.", file=sys.stderr)
        return 2

    host = ProbeHost(args, manifest, addon_dir)
    summary = host.run()
    if args.json:
        print(json.dumps(summary, ensure_ascii=False, indent=2))
    else:
        for problem in summary["violations"]:
            print("Problem: %s" % problem)
        print("Ergebnis: %s" % ("in Ordnung" if summary["ok"] else "Probleme gefunden"))
    return 0 if summary["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
