/**
 * Sicherheitsabfrage vor dem Installieren eines Add-ons (wie bei Office-Add-ins): zeigt, was die
 * Add-on-Datei (`.vtxaddon`), das ZIP bzw. der Ordner mitbringt – geprüft in Rust, noch nicht
 * installiert. Geöffnet per Doppelklick auf die Datei, über Datei → Öffnen oder die Add-on-Verwaltung.
 *
 * Add-ons mit Programmcode (`run`): deutlicher, nicht einklappbarer Warnblock oben, Liste dessen, was
 * ausgeführt wird, Pflicht-Häkchen (ohne Häkchen ist „Installieren“ nie aktiv). Danach ist das Add-on
 * ausgeschaltet; die Frage „Jetzt aktivieren?“ steht auf „Später“. Alle Texte stammen aus den
 * Übersetzungen, nie aus dem Add-on; Namen und Beschreibungen erscheinen nur als gekürzter Text.
 */
import { useEffect, useRef, useState } from "react";
import { AlertTriangle, Check, Package, Puzzle, ShieldAlert, ShieldCheck, X } from "lucide-react";
import { api, errorText } from "../api";
import type { AddonManifest, AddonPreview } from "../api";
import { useT } from "../i18n";
import { AddonIcon } from "./AddonIcon";
import { asksToActivate, canInstall, clip } from "./addonInstallLogic";

type Props = {
  path: string;
  onInstalled: (manifest: AddonManifest) => void;
  onClose: () => void;
};

function formatSize(bytes: number) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;

export function AddonInstallDialog({ path, onInstalled, onClose }: Props) {
  const t = useT();
  const [preview, setPreview] = useState<AddonPreview | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  /** Pflicht-Häkchen bei Add-ons mit Programmcode */
  const [acknowledged, setAcknowledged] = useState(false);
  /** Nach der Installation eines Code-Add-ons: Frage „Jetzt aktivieren?“ */
  const [installed, setInstalled] = useState<AddonManifest | null>(null);
  const primary = useRef<HTMLButtonElement>(null);
  const later = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    let cancelled = false;
    setPreview(null);
    setError("");
    setAcknowledged(false);
    setInstalled(null);
    api
      .addonsInspect(path)
      .then((result) => !cancelled && setPreview(result))
      .catch((failure) => !cancelled && setError(errorText(failure)));
    return () => {
      cancelled = true;
    };
  }, [path]);
  useEffect(() => primary.current?.focus(), [preview]);
  // „Jetzt aktivieren?“: Vorgabe ist „Später“
  useEffect(() => {
    if (installed) later.current?.focus();
  }, [installed]);
  useEffect(() => {
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || busy) return;
      if (installed) onInstalled(installed); // Escape = „Später“ (installiert ist es bereits)
      else onClose();
    };
    window.addEventListener("keydown", escape);
    return () => window.removeEventListener("keydown", escape);
  }, [busy, installed, onClose, onInstalled]);

  const install = async () => {
    if (!canInstall(preview, acknowledged, busy)) return;
    setBusy(true);
    setError("");
    try {
      const manifest = await api.addonsInstall(path);
      if (asksToActivate(preview)) {
        setInstalled(manifest);
        setBusy(false);
      } else {
        onInstalled(manifest);
      }
    } catch (failure) {
      setError(errorText(failure));
      setBusy(false);
    }
  };

  /** Code des gerade installierten Add-ons einschalten – nur auf ausdrückliches „Aktivieren“. */
  const activate = async () => {
    if (!installed) return;
    setBusy(true);
    setError("");
    try {
      await api.addonsSetCodeEnabled(installed.id, true);
      onInstalled(installed);
    } catch (failure) {
      setError(errorText(failure));
      setBusy(false);
    }
  };

  const manifest = preview?.manifest;
  /** Anzahl mit Einzahl bzw. Mehrzahl */
  const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
  return (
    <div
      className="modal-backdrop"
      onMouseDown={(event) => {
        if (event.target !== event.currentTarget || busy) return;
        if (installed) onInstalled(installed);
        else onClose();
      }}
    >
      <div className="modal addon-install-dialog" role="dialog" aria-modal="true" aria-label={t("Add-on installieren")}>
        <div className="modal-header">
          <h2>
            <Puzzle size={18} /> {t("Add-on installieren")}
          </h2>
        </div>
        <div className="modal-body">
          <p className="muted small">
            <code>{fileName(path)}</code>
          </p>
          {installed && (
            <div className="addon-activate-question">
              <p>
                <Check size={16} /> <strong>{t("Installiert.")}</strong> {clip(installed.name, 80)} {clip(installed.version, 20)}
              </p>
              <p>{t("Dieses Add-on ist ausgeschaltet und führt noch keinen Code aus. Jetzt aktivieren?")}</p>
              <p className="muted small">{t("Sie können es jederzeit in der Add-on-Verwaltung ein- und ausschalten.")}</p>
            </div>
          )}
          {!installed && !preview && !error && <p className="muted">{t("Add-on wird geprüft …")}</p>}
          {!installed && !preview && error && (
            <p className="share-warning">
              <AlertTriangle size={16} />
              <span>
                {t("Diese Datei ist kein gültiges VisuTeX-Add-on:")} {error}
              </span>
            </p>
          )}
          {!installed && preview && manifest && (
            <>
              {preview.code && (
                <div className="addon-code-warning" role="alert">
                  <p className="addon-code-warning-title">
                    <ShieldAlert size={18} /> {t("Dieses Add-on führt Programmcode mit Ihren Rechten aus.")}
                  </p>
                  <p>
                    {t(
                      "Es führt Programme auf Ihrem Computer aus und hat die vollen Rechte Ihres Benutzerkontos: Es kann Dateien lesen und ändern, Daten ins Internet senden und andere Programme starten. VisuTeX schränkt das nicht ein. Installieren Sie es nur aus Quellen, denen Sie vertrauen.",
                    )}
                  </p>
                  <label className="addon-code-ack">
                    <input type="checkbox" checked={acknowledged} onChange={(event) => setAcknowledged(event.currentTarget.checked)} disabled={busy} />
                    <span>{t("Ich verstehe das und vertraue dem Autor")}</span>
                  </label>
                </div>
              )}
              <div className="addon-install-card">
                <span className="icon-preview large">
                  <AddonIcon icon={manifest.icon ?? ""} icons={preview.icons} fallback={<Package size={26} />} className="addon-list-icon" />
                </span>
                <div>
                  <strong>{clip(manifest.name, 80)}</strong> <small>{clip(manifest.version, 20)}</small>
                  {manifest.author && (
                    <div className="muted small">
                      {t("von")} {clip(manifest.author, 80)}
                    </div>
                  )}
                  {manifest.description && <p>{clip(manifest.description, 400)}</p>}
                </div>
              </div>
              <p className="addon-install-heading">{t("Das Add-on bringt mit:")}</p>
              <ul className="addon-install-contents">
                <li>
                  {count(manifest.ribbon.length, t("Schaltfläche im Menüband (Reiter „Add-ons“)"), t("Schaltflächen im Menüband (Reiter „Add-ons“)"))}
                  {manifest.ribbon.length > 0 && (
                    <span className="addon-install-ribbon">
                      {manifest.ribbon.map((entry) => (
                        <span key={`${entry.snippet}-${entry.label}`} title={entry.label}>
                          <AddonIcon icon={entry.icon} icons={preview.icons} /> {entry.label}
                        </span>
                      ))}
                    </span>
                  )}
                </li>
                <li>{count(manifest.snippets.length, t("Baustein"), t("Bausteine"))}</li>
                <li>
                  {count(manifest.templates.length, t("Vorlage unter Datei → Neu"), t("Vorlagen unter Datei → Neu"))}
                  {manifest.templates.length > 0 && `: ${manifest.templates.map((template) => template.name).join(", ")}`}
                </li>
                <li>
                  {count(manifest.texFiles.length, t("TeX-Datei"), t("TeX-Dateien"))}
                  {manifest.texFiles.length > 0 && (
                    <>
                      {": "}
                      <code>{manifest.texFiles.map(fileName).join(", ")}</code>
                    </>
                  )}
                </li>
                <li>
                  {count(manifest.preamble.length, t("Präambelzeile für jedes Dokument"), t("Präambelzeilen für jedes Dokument"))}
                  {manifest.preamble.length > 0 && (
                    <details>
                      <summary>{t("Anzeigen")}</summary>
                      <pre className="addon-install-preamble">{manifest.preamble.join("\n")}</pre>
                    </details>
                  )}
                </li>
                <li className="muted">
                  {count(preview.fileCount, t("Datei"), t("Dateien"))} · {formatSize(preview.size)}
                </li>
              </ul>
              {preview.code && <CodeDetails code={preview.code} />}
              {preview.inPlace ? (
                <p className="muted">{t("Dieses Add-on liegt bereits im Add-on-Ordner – es wird nur geprüft und neu geladen.")}</p>
              ) : preview.installedVersion !== null ? (
                <p className="share-warning">
                  <AlertTriangle size={16} />
                  <span>
                    {preview.installedBuiltin
                      ? `${t("Ein mitgeliefertes Add-on mit derselben ID ist vorhanden – das neue hat Vorrang. Mitgelieferte Version:")} ${preview.installedVersion}`
                      : `${t("Ersetzt die installierte Version")} ${preview.installedVersion}.`}
                  </span>
                </p>
              ) : null}
              {!preview.code && (
                <p className="addon-install-trust">
                  <ShieldCheck size={16} />
                  <span>
                    {t("Add-ons enthalten keinen ausführbaren Code. Die TeX-Dateien laufen aber beim Kompilieren mit – installieren Sie nur Add-ons aus vertrauenswürdigen Quellen.")}
                  </span>
                </p>
              )}
            </>
          )}
          {(preview || installed) && error && <p className="setup-error">{error}</p>}
        </div>
        {installed ? (
          <div className="modal-footer">
            <button ref={later} type="button" onClick={() => onInstalled(installed)} disabled={busy}>
              {t("Später")}
            </button>
            <button type="button" className="primary" onClick={() => void activate()} disabled={busy}>
              {t("Aktivieren")}
            </button>
          </div>
        ) : (
          <div className="modal-footer">
            <button type="button" onClick={onClose} disabled={busy}>
              {t("Abbrechen")}
            </button>
            <button ref={primary} type="button" className="primary" onClick={() => void install()} disabled={!canInstall(preview, acknowledged, busy)}>
              {preview?.inPlace ? t("Neu laden") : preview && preview.installedVersion !== null && !preview.installedBuiltin ? t("Ersetzen") : t("Installieren")}
            </button>
          </div>
        )}
      </div>
    </div>
  );
}

/** Was ein Code-Add-on ausführt: Startbefehl, benötigte Laufzeiten, Befehle, Ereignisse … (nur Text). */
function CodeDetails({ code }: { code: NonNullable<AddonPreview["code"]> }) {
  const t = useT();
  const changes = code.changes;
  const updateNotes: string[] = [];
  if (changes) {
    if (!changes.previousHadCode) updateNotes.push(t("Die installierte Fassung enthielt keinen Programmcode."));
    if (changes.previousHadCode && changes.commandChanged) updateNotes.push(t("Der Startbefehl hat sich geändert."));
    if (changes.newCommands.length > 0) updateNotes.push(`${t("Neue Befehle:")} ${changes.newCommands.map((id) => clip(id, 40)).join(", ")}`);
    if (changes.newEvents.length > 0) updateNotes.push(`${t("Neue Ereignisse:")} ${changes.newEvents.map((id) => clip(id, 40)).join(", ")}`);
  }
  return (
    <div className="addon-code-details">
      <p className="addon-install-heading">{t("Das wird ausgeführt:")}</p>
      {updateNotes.length > 0 && (
        <div className="share-warning">
          <AlertTriangle size={16} />
          <div>
            <strong>{t("Update – das hat sich geändert:")}</strong>
            <ul>
              {updateNotes.map((note) => (
                <li key={note}>{note}</li>
              ))}
            </ul>
          </div>
        </div>
      )}
      {code.thisPlatform ? (
        <pre className="addon-install-preamble addon-code-command">{clip(code.command, 600)}</pre>
      ) : (
        <p className="share-warning">
          <AlertTriangle size={16} />
          <span>{t("Nicht für diese Plattform verfügbar – das Add-on lässt sich installieren, aber nicht einschalten.")}</span>
        </p>
      )}
      <ul className="addon-install-contents">
        <li>
          {t("Plattformen:")} {code.platforms.map((platform) => clip(platform, 30)).join(", ")}
        </li>
        <li>
          {code.start === "onCommand" ? t("Startet erst beim ersten Befehl.") : t("Startet beim Einschalten des Add-ons und beim Start von VisuTeX.")}{" "}
          {code.cwd === "data" ? t("Arbeitsordner: Daten-Ordner des Add-ons.") : t("Arbeitsordner: Ordner des Add-ons.")}
        </li>
        {code.requires.map((requirement) => (
          <li key={`${requirement.command}-${requirement.name}`} className={requirement.found ? "addon-req-ok" : "addon-req-missing"}>
            {requirement.found ? <Check size={14} /> : <X size={14} />} {clip(requirement.name, 80)} (<code>{clip(requirement.command, 60)}</code>){" "}
            {requirement.found ? t("gefunden") : t("nicht gefunden – das Add-on startet erst, wenn es installiert ist")}
            {!requirement.found && requirement.hint && <span className="muted"> – {clip(requirement.hint, 200)}</span>}
          </li>
        ))}
        {code.commands.length > 0 && (
          <li>
            {code.commands.length === 1 ? t("Befehl:") : t("Befehle:")} {code.commands.map((command) => clip(command.title || command.id, 60)).join(", ")}
          </li>
        )}
        {code.events.length > 0 && (
          <li>
            {t("Ereignisse:")} {code.events.map((event) => clip(event, 40)).join(", ")}
          </li>
        )}
        {code.settings.length > 0 && (
          <li>
            {code.settings.length} {code.settings.length === 1 ? t("Einstellung") : t("Einstellungen")}
          </li>
        )}
        {code.executables.length > 0 && (
          <li>
            {t("Dateien mit Ausführungsrecht:")} <code>{code.executables.map((file) => clip(file, 80)).join(", ")}</code>
          </li>
        )}
      </ul>
      <p className="muted small">{t("Nach der Installation ist das Add-on ausgeschaltet.")}</p>
    </div>
  );
}
