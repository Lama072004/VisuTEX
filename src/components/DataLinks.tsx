/** Hinweisleiste und Liste der verknüpften Daten (CSV/Excel). */
import { RefreshCw } from "lucide-react";
import { useT } from "../i18n";
import type { DataLinks } from "../data/useDataLinks";
import type { LinkedItem } from "../data/links";
import { Modal } from "./Dialogs";

export function DataBar({ data }: { data: DataLinks }) {
  const t = useT();
  if (!data.showBar) return null;
  return (
    <div className="data-bar" role="status">
      <span>
        {data.changed.length > 0 && `${data.changed.length} × ${t("verknüpfte Daten haben sich geändert.")} `}
        {data.missing.length > 0 && `${data.missing.length} × ${t("Datendatei fehlt oder ist nicht lesbar – die Werte im Dokument bleiben erhalten.")}`}
      </span>
      {data.changed.length > 0 && (
        <button type="button" className="primary" onClick={() => void data.update(data.changed)}>
          {t("Aktualisieren")}
        </button>
      )}
      <button type="button" onClick={() => data.setManaging(true)}>
        {t("Anzeigen …")}
      </button>
      <button type="button" onClick={data.dismiss}>
        {t("Später")}
      </button>
    </div>
  );
}

export function DataLinksDialog({
  data,
  autoUpdate,
  onAutoUpdate,
  onJump,
}: {
  data: DataLinks;
  autoUpdate: boolean;
  onAutoUpdate: (value: boolean) => void;
  onJump: (pos: number) => void;
}) {
  const t = useT();
  if (!data.managing) return null;
  const close = () => data.setManaging(false);
  const kinds: Record<LinkedItem["kind"], string> = { table: t("Tabelle"), chart: t("Diagramm"), value: t("Wert im Text") };
  const states = { ok: t("aktuell"), changed: t("geändert"), missing: t("Datei fehlt"), error: t("Fehler") };
  return (
    <Modal
      title={t("Verknüpfte Daten")}
      onClose={close}
      wide
      footer={
        <>
          <button type="button" disabled={data.items.length === 0} onClick={() => void data.update(data.items)}>
            <RefreshCw size={15} /> {t("Alle aktualisieren")}
          </button>
          <button type="button" className="primary" onClick={close}>
            {t("Schließen")}
          </button>
        </>
      }
    >
      {data.items.length === 0 && <p>{t("Das Dokument enthält keine verknüpften Daten.")}</p>}
      <ul className="data-list">
        {data.items.map((item) => {
          const status = data.statusOf(item);
          return (
            <li key={`${item.pos} ${item.kind}`}>
              <span className="data-list-name">
                {kinds[item.kind]}: {item.link.file}
                <small>
                  {[item.link.sheet, item.link.range].filter(Boolean).join("!") || t("ganzes Blatt")}
                  {status ? ` · ${states[status.state]}` : ""}
                  {status?.originNewer ? ` · ${t("Original ist neuer")}` : ""}
                  {status?.message ? ` · ${t(status.message)}` : ""}
                </small>
              </span>
              <button
                type="button"
                onClick={() => {
                  close();
                  onJump(item.pos);
                }}
              >
                {t("Zeigen")}
              </button>
              <button type="button" onClick={() => void data.update([item])}>
                {t("Aktualisieren")}
              </button>
              {item.kind !== "chart" && (
                <button
                  type="button"
                  onClick={() => {
                    close();
                    data.edit(item);
                  }}
                >
                  {t("Bearbeiten …")}
                </button>
              )}
              <button type="button" onClick={() => void data.unlink(item)}>
                {t("Verknüpfung lösen")}
              </button>
            </li>
          );
        })}
      </ul>
      <label className="check">
        <input type="checkbox" checked={autoUpdate} onChange={(event) => onAutoUpdate(event.currentTarget.checked)} /> {t("Beim Öffnen automatisch aktualisieren")}
      </label>
    </Modal>
  );
}
