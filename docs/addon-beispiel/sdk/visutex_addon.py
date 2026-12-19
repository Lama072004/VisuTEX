# VisuTeX-Add-on-SDK für Python (nur Standardbibliothek, Python >= 3.8).
#
# MIT-Lizenz: Diese Datei darf frei in eigene Add-ons kopiert werden.
#
# VisuTeX startet ein Add-on mit Code als eigenen Prozess und spricht mit ihm JSON-RPC 2.0 über
# stdin/stdout, eine Nachricht je Zeile (NDJSON, UTF-8). Dieses Modul übernimmt den Rahmen:
#
#     from visutex_addon import Addon
#
#     addon = Addon()
#
#     @addon.command("hallo")
#     def hallo(ctx):
#         addon.call("ui.notify", text="Hallo aus Python!")
#
#     @addon.on("documentSaved")
#     def gespeichert(params):
#         addon.log("info", "gespeichert: %s" % params.get("path"))
#
#     addon.run()
#
# Wichtig:
# - stdout gehört dem Protokoll. Dieses Modul leitet `print()` deshalb auf stderr um;
#   Protokollzeilen schickt nur `addon.call/notify`.
# - Befehle laufen je in einem eigenen Thread, Ereignisse nacheinander in einem Ereignis-Thread;
#   beide dürfen `addon.call(...)` blockierend benutzen. `initialize` und `shutdown` laufen im
#   Lese-Thread und dürfen die Host-API NICHT aufrufen.
# - Vor `initialized` (Rückruf `addon.on_ready`) sind keine Host-API-Anfragen erlaubt.

import json
import queue
import sys
import threading
import traceback

API_VERSION = "1.0"


class Codes(object):
    """Fehlercodes der Host-API (eingefroren für v1)."""

    PARSE_ERROR = -32700
    INVALID_REQUEST = -32600
    METHOD_NOT_FOUND = -32601
    INVALID_PARAMS = -32602
    INTERNAL_ERROR = -32603
    CANCELLED = -32800
    NOT_INITIALIZED = -32002
    NO_DOCUMENT_WINDOW = -32010
    WINDOW_CLOSED = -32011
    REVISION_CONFLICT = -32012
    WRONG_MODE = -32013
    NOT_FOUND = -32014
    AMBIGUOUS = -32015
    SPANS_BLOCKS = -32016
    PATH_NOT_ALLOWED = -32017
    FILE_IS_OPEN_DOCUMENT = -32018
    TOO_LARGE = -32019
    BUSY = -32020
    TIMEOUT = -32021
    USER_DECLINED = -32022
    UNSUPPORTED = -32023
    IMPORT_FAILED = -32024


class RpcError(Exception):
    """Fehler der Gegenseite (oder eigener Fehler, den ein Befehl an VisuTeX zurückgibt)."""

    def __init__(self, code, message, data=None):
        Exception.__init__(self, message)
        self.code = code
        self.message = message
        self.data = data

    def to_dict(self):
        error = {"code": self.code, "message": self.message}
        if self.data is not None:
            error["data"] = self.data
        return error

    def __str__(self):
        return "%s (%s)" % (self.message, self.code)


class Context(object):
    """Aufruf eines Befehls: `command`, `window`, `args` und `cancelled` (threading.Event)."""

    def __init__(self, params, cancelled):
        self.command = params.get("command")
        self.window = params.get("window")
        self.args = params.get("args") or {}
        self.cancelled = cancelled

    def check_cancelled(self):
        """Wirft RpcError(CANCELLED), wenn der Nutzer den Befehl abgebrochen hat."""
        if self.cancelled.is_set():
            raise RpcError(Codes.CANCELLED, "Abgebrochen.")


class Addon(object):
    def __init__(self, stdin=None, stdout=None):
        # Bytes-Ströme: unabhängig von der Konsolenkodierung (Windows!) immer UTF-8
        self._in = stdin if stdin is not None else sys.stdin.buffer
        self._out = stdout if stdout is not None else sys.stdout.buffer
        if stdout is None:
            sys.stdout = sys.stderr  # verirrte print()-Aufrufe zerstören sonst das Protokoll
        self._write_lock = threading.Lock()
        self._pending = {}
        self._pending_lock = threading.Lock()
        self._next_id = 1
        self._commands = {}
        self._handlers = {}
        self._cancel_events = {}
        self._events = queue.Queue()
        self._ready_handlers = []
        self._shutdown_handlers = []
        self._initialized = threading.Event()
        self._closed = False
        self.init_params = {}
        self.settings = {}

    # ----------------------------------------------------------- Registrierung

    def command(self, command_id):
        """Dekorator `@addon.command("id")`: die Funktion bekommt einen Context und liefert das
        Ergebnis (Wörterbuch; Vorgabe `{}`)."""

        def register(function):
            self._commands[command_id] = function
            return function

        return register

    def on(self, event):
        """Dekorator `@addon.on("documentSaved")`: die Funktion bekommt die Parameter des
        Ereignisses. Das Ereignis muss im Manifest unter `events` stehen."""

        def register(function):
            self._handlers.setdefault(event, []).append(function)
            return function

        return register

    def on_ready(self, function):
        """Dekorator: läuft einmal nach `initialized` (die Host-API ist ab hier nutzbar)."""
        self._ready_handlers.append(function)
        return function

    def on_shutdown(self, function):
        """Dekorator: läuft bei `shutdown` (kurz halten, Frist 3 s, keine Host-API-Aufrufe)."""
        self._shutdown_handlers.append(function)
        return function

    # ----------------------------------------------------------- Senden

    def _send(self, message):
        line = json.dumps(message, separators=(",", ":"), ensure_ascii=True) + "\n"
        with self._write_lock:
            self._out.write(line.encode("utf-8"))
            self._out.flush()

    def notify(self, method, **params):
        """Benachrichtigung ohne Antwort."""
        self._send({"jsonrpc": "2.0", "method": method, "params": params})

    def call(self, method, _timeout=None, **params):
        """Host-API-Anfrage: wartet auf die Antwort und liefert `result` oder wirft RpcError.
        Dialoge (`ui.*`) warten auf den Nutzer, darum standardmäßig ohne Frist."""
        if self._closed:
            raise RpcError(Codes.INTERNAL_ERROR, "Die Verbindung zu VisuTeX ist beendet.")
        with self._pending_lock:
            request_id = self._next_id
            self._next_id += 1
            slot = queue.Queue(maxsize=1)
            self._pending[request_id] = slot
        self._send({"jsonrpc": "2.0", "id": request_id, "method": method, "params": params})
        try:
            outcome = slot.get(timeout=_timeout)
        except queue.Empty:
            with self._pending_lock:
                self._pending.pop(request_id, None)
            self.notify("$/cancelRequest", id=request_id)
            raise RpcError(Codes.TIMEOUT, "VisuTeX hat nicht rechtzeitig geantwortet.")
        if "error" in outcome:
            error = outcome["error"] or {}
            raise RpcError(error.get("code", Codes.INTERNAL_ERROR), error.get("message", ""), error.get("data"))
        return outcome.get("result")

    def log(self, level, message):
        """Zeile ins Add-on-Protokoll (level: debug, info, warn, error)."""
        self.notify("$/log", level=level, message=str(message))

    def _respond(self, request_id, result=None, error=None):
        message = {"jsonrpc": "2.0", "id": request_id}
        if error is not None:
            message["error"] = error.to_dict()
        else:
            message["result"] = result
        self._send(message)

    # ----------------------------------------------------------- Hauptschleife

    def run(self):
        """Liest stdin bis `exit` oder bis zum Ende; blockiert."""
        threading.Thread(target=self._event_loop, name="addon-ereignisse", daemon=True).start()
        try:
            for raw in self._in:
                if not self._handle_line(raw):
                    break
        finally:
            self._closed = True
            with self._pending_lock:
                waiting = list(self._pending.values())
                self._pending.clear()
            for slot in waiting:
                try:
                    slot.put_nowait({"error": {"code": Codes.INTERNAL_ERROR, "message": "Die Verbindung zu VisuTeX ist beendet."}})
                except queue.Full:
                    pass
            self._events.put(None)

    def _handle_line(self, raw):
        text = raw.decode("utf-8", "replace").strip().lstrip("﻿")
        if not text:
            return True
        try:
            message = json.loads(text)
        except ValueError:
            sys.stderr.write("Ungültige Zeile von VisuTeX ignoriert.\n")
            return True
        if not isinstance(message, dict):
            return True
        method = message.get("method")
        if method is None:  # Antwort auf eine eigene Anfrage
            with self._pending_lock:
                slot = self._pending.pop(message.get("id"), None)
            if slot is not None:
                slot.put_nowait(message)
            return True
        params = message.get("params") or {}
        request_id = message.get("id")
        if request_id is None:
            return self._notification(method, params)
        self._request(request_id, method, params)
        return True

    def _notification(self, method, params):
        if method == "initialized":
            self._initialized.set()
            threading.Thread(target=self._ready, name="addon-start", daemon=True).start()
        elif method == "exit":
            return False
        elif method == "$/cancelRequest":
            event = self._cancel_events.get(params.get("id"))
            if event is not None:
                event.set()
        elif method.startswith("event."):
            self._events.put((method[len("event."):], params))
        return True

    def _request(self, request_id, method, params):
        if method == "initialize":
            self.init_params = params
            self.settings = params.get("settings") or {}
            self._respond(request_id, {"apiVersion": API_VERSION})
        elif method == "shutdown":
            for handler in self._shutdown_handlers:
                try:
                    handler()
                except Exception:
                    traceback.print_exc()
            self._respond(request_id, None)
        elif method == "ping":
            self._respond(request_id, {})
        elif method == "command.execute":
            cancelled = threading.Event()
            self._cancel_events[request_id] = cancelled
            threading.Thread(
                target=self._run_command,
                args=(request_id, params, cancelled),
                name="addon-befehl",
                daemon=True,
            ).start()
        else:
            self._respond(request_id, error=RpcError(Codes.METHOD_NOT_FOUND, "Unbekannte Methode: %s" % method))

    def _run_command(self, request_id, params, cancelled):
        try:
            function = self._commands.get(params.get("command"))
            if function is None:
                raise RpcError(Codes.NOT_FOUND, "Unbekannter Befehl: %s" % params.get("command"))
            result = function(Context(params, cancelled))
            self._respond(request_id, result if result is not None else {})
        except RpcError as error:
            self._respond(request_id, error=error)
        except Exception as error:  # Fehler im Befehl: Meldung an den Nutzer, das Add-on läuft weiter
            traceback.print_exc()
            self._respond(request_id, error=RpcError(Codes.INTERNAL_ERROR, "%s: %s" % (type(error).__name__, error)))
        finally:
            self._cancel_events.pop(request_id, None)

    def _ready(self):
        for handler in self._ready_handlers:
            try:
                handler()
            except Exception:
                traceback.print_exc()

    def _event_loop(self):
        while True:
            item = self._events.get()
            if item is None:
                return
            name, params = item
            if name == "settingsChanged":
                self.settings = params.get("settings") or {}
            for handler in self._handlers.get(name, []):
                try:
                    handler(params)
                except Exception:
                    traceback.print_exc()
