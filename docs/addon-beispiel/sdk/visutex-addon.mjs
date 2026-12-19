// VisuTeX-Add-on-SDK für Node.js (nur eingebaute Module, Node >= 18, ES-Modul).
//
// MIT-Lizenz: Diese Datei darf frei in eigene Add-ons kopiert werden.
//
// VisuTeX startet ein Add-on mit Code als eigenen Prozess und spricht mit ihm JSON-RPC 2.0 über
// stdin/stdout, eine Nachricht je Zeile (NDJSON, UTF-8). Diese Datei übernimmt den Rahmen:
//
//     import { Addon } from "./visutex-addon.mjs";
//
//     const addon = new Addon();
//
//     addon.command("hallo", async (ctx) => {
//       await addon.call("ui.notify", { text: "Hallo aus Node!" });
//     });
//
//     addon.on("documentSaved", (params) => addon.log("info", `gespeichert: ${params.path}`));
//
//     addon.run();
//
// Wichtig:
// - stdout gehört dem Protokoll. `console.log` wird deshalb auf stderr umgeleitet.
// - Befehle laufen nebenläufig, Ereignisse nacheinander; beide dürfen `await addon.call(...)`.
//   `initialize` und `shutdown` werden sofort beantwortet und dürfen die Host-API nicht aufrufen.
// - Vor `initialized` (`addon.onReady`) sind keine Host-API-Anfragen erlaubt.

export const API_VERSION = "1.0";

/** Fehlercodes der Host-API (eingefroren für v1). */
export const Codes = Object.freeze({
  PARSE_ERROR: -32700,
  INVALID_REQUEST: -32600,
  METHOD_NOT_FOUND: -32601,
  INVALID_PARAMS: -32602,
  INTERNAL_ERROR: -32603,
  CANCELLED: -32800,
  NOT_INITIALIZED: -32002,
  NO_DOCUMENT_WINDOW: -32010,
  WINDOW_CLOSED: -32011,
  REVISION_CONFLICT: -32012,
  WRONG_MODE: -32013,
  NOT_FOUND: -32014,
  AMBIGUOUS: -32015,
  SPANS_BLOCKS: -32016,
  PATH_NOT_ALLOWED: -32017,
  FILE_IS_OPEN_DOCUMENT: -32018,
  TOO_LARGE: -32019,
  BUSY: -32020,
  TIMEOUT: -32021,
  USER_DECLINED: -32022,
  UNSUPPORTED: -32023,
  IMPORT_FAILED: -32024,
});

/** Fehler der Gegenseite oder eigener Fehler, den ein Befehl an VisuTeX zurückgibt. */
export class RpcError extends Error {
  constructor(code, message, data) {
    super(message);
    this.name = "RpcError";
    this.code = code;
    this.data = data;
  }
}

export class Addon {
  constructor({ input = process.stdin, output = process.stdout } = {}) {
    this.input = input;
    this.output = output;
    if (output === process.stdout) {
      console.log = (...args) => console.error(...args); // verirrte Ausgaben zerstören sonst das Protokoll
    }
    this.initParams = {};
    this.settings = {};
    this.#pending = new Map();
    this.#commands = new Map();
    this.#handlers = new Map();
    this.#cancels = new Map();
    this.#readyHandlers = [];
    this.#shutdownHandlers = [];
    this.#eventChain = Promise.resolve();
    this.#nextId = 1;
    this.#closed = false;
  }

  #pending;
  #commands;
  #handlers;
  #cancels;
  #readyHandlers;
  #shutdownHandlers;
  #eventChain;
  #nextId;
  #closed;

  /** Befehl registrieren; `handler(ctx)` bekommt `{command, window, args, signal}` und liefert das Ergebnis. */
  command(id, handler) {
    this.#commands.set(id, handler);
    return this;
  }

  /** Ereignis abonnieren (muss im Manifest unter `events` stehen); `handler(params)`. */
  on(event, handler) {
    const list = this.#handlers.get(event) ?? [];
    list.push(handler);
    this.#handlers.set(event, list);
    return this;
  }

  /** Läuft einmal nach `initialized`; ab hier ist die Host-API nutzbar. */
  onReady(handler) {
    this.#readyHandlers.push(handler);
    return this;
  }

  /** Läuft bei `shutdown` (kurz halten, Frist 3 s, keine Host-API-Aufrufe). */
  onShutdown(handler) {
    this.#shutdownHandlers.push(handler);
    return this;
  }

  #send(message) {
    this.output.write(JSON.stringify(message) + "\n");
  }

  /** Benachrichtigung ohne Antwort. */
  notify(method, params = {}) {
    this.#send({ jsonrpc: "2.0", method, params });
  }

  /** Host-API-Anfrage; liefert `result` oder wirft RpcError. Optional `{ timeoutMs }`. */
  call(method, params = {}, { timeoutMs } = {}) {
    if (this.#closed) {
      return Promise.reject(new RpcError(Codes.INTERNAL_ERROR, "Die Verbindung zu VisuTeX ist beendet."));
    }
    const id = this.#nextId++;
    return new Promise((resolve, reject) => {
      let timer;
      const settle = (fn) => (value) => {
        clearTimeout(timer);
        fn(value);
      };
      this.#pending.set(id, { resolve: settle(resolve), reject: settle(reject) });
      if (timeoutMs) {
        timer = setTimeout(() => {
          this.#pending.delete(id);
          this.notify("$/cancelRequest", { id });
          reject(new RpcError(Codes.TIMEOUT, "VisuTeX hat nicht rechtzeitig geantwortet."));
        }, timeoutMs);
      }
      this.#send({ jsonrpc: "2.0", id, method, params });
    });
  }

  /** Zeile ins Add-on-Protokoll (level: debug, info, warn, error). */
  log(level, message) {
    this.notify("$/log", { level, message: String(message) });
  }

  #respond(id, result, error) {
    if (error) {
      const body = { code: error.code ?? Codes.INTERNAL_ERROR, message: error.message ?? String(error) };
      if (error.data !== undefined) body.data = error.data;
      this.#send({ jsonrpc: "2.0", id, error: body });
    } else {
      this.#send({ jsonrpc: "2.0", id, result: result ?? null });
    }
  }

  /** Liest stdin bis `exit` oder Ende; die zurückgegebene Zusage endet dann. */
  run() {
    return new Promise((resolve) => {
      let buffer = Buffer.alloc(0);
      let finished = false;
      const finish = () => {
        if (finished) return;
        finished = true;
        this.#closed = true;
        for (const waiting of this.#pending.values()) {
          waiting.reject(new RpcError(Codes.INTERNAL_ERROR, "Die Verbindung zu VisuTeX ist beendet."));
        }
        this.#pending.clear();
        // Ausstehende Ereignisse noch abarbeiten, dann beenden
        this.#eventChain.then(() => resolve());
      };
      this.input.on("data", (chunk) => {
        buffer = Buffer.concat([buffer, chunk]);
        let at;
        while ((at = buffer.indexOf(0x0a)) >= 0) {
          const line = buffer.subarray(0, at).toString("utf8");
          buffer = buffer.subarray(at + 1);
          if (this.#line(line) === false) {
            finish();
            return;
          }
        }
      });
      this.input.on("end", finish);
      this.input.on("close", finish);
    });
  }

  /** Eine Zeile verarbeiten; `false` = `exit`. */
  #line(text) {
    text = text.trim().replace(/^﻿/, "");
    if (!text) return true;
    let message;
    try {
      message = JSON.parse(text);
    } catch {
      console.error("Ungültige Zeile von VisuTeX ignoriert.");
      return true;
    }
    if (message === null || typeof message !== "object" || Array.isArray(message)) return true;
    const { id, method } = message;
    const params = message.params ?? {};
    if (method === undefined) {
      const waiting = this.#pending.get(id);
      if (waiting) {
        this.#pending.delete(id);
        if (message.error) {
          waiting.reject(new RpcError(message.error.code, message.error.message, message.error.data));
        } else {
          waiting.resolve(message.result);
        }
      }
      return true;
    }
    if (id === undefined || id === null) return this.#notification(method, params);
    this.#request(id, method, params);
    return true;
  }

  #notification(method, params) {
    if (method === "initialized") {
      for (const handler of this.#readyHandlers) {
        Promise.resolve()
          .then(() => handler())
          .catch((error) => console.error(error));
      }
    } else if (method === "exit") {
      return false;
    } else if (method === "$/cancelRequest") {
      this.#cancels.get(params.id)?.abort();
    } else if (method.startsWith("event.")) {
      const name = method.slice("event.".length);
      if (name === "settingsChanged") this.settings = params.settings ?? {};
      this.#eventChain = this.#eventChain.then(async () => {
        for (const handler of this.#handlers.get(name) ?? []) {
          try {
            await handler(params);
          } catch (error) {
            console.error(error);
          }
        }
      });
    }
    return true;
  }

  #request(id, method, params) {
    switch (method) {
      case "initialize":
        this.initParams = params;
        this.settings = params.settings ?? {};
        this.#respond(id, { apiVersion: API_VERSION });
        break;
      case "shutdown":
        for (const handler of this.#shutdownHandlers) {
          try {
            handler();
          } catch (error) {
            console.error(error);
          }
        }
        this.#respond(id, null);
        break;
      case "ping":
        this.#respond(id, {});
        break;
      case "command.execute":
        this.#execute(id, params);
        break;
      default:
        this.#respond(id, undefined, new RpcError(Codes.METHOD_NOT_FOUND, `Unbekannte Methode: ${method}`));
    }
  }

  async #execute(id, params) {
    const controller = new AbortController();
    this.#cancels.set(id, controller);
    try {
      const handler = this.#commands.get(params.command);
      if (!handler) throw new RpcError(Codes.NOT_FOUND, `Unbekannter Befehl: ${params.command}`);
      const result = await handler({
        command: params.command,
        window: params.window,
        args: params.args ?? {},
        signal: controller.signal,
      });
      this.#respond(id, result ?? {});
    } catch (error) {
      if (!(error instanceof RpcError)) console.error(error);
      this.#respond(id, undefined, error instanceof RpcError ? error : new RpcError(Codes.INTERNAL_ERROR, `${error?.name ?? "Error"}: ${error?.message ?? error}`));
    } finally {
      this.#cancels.delete(id);
    }
  }
}
