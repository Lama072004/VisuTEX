/** Literaturansicht: Einträge der .bib durchsuchen, Probleme sehen, zitieren. */
import { useEffect, useState } from "react";
import { api, errorText } from "../api";
import type { LiteratureReport } from "../api";
import { useT } from "../i18n";
import { Modal } from "./Dialogs";

type Filter = "all" | "problems" | "unused" | "cited";

export function LiteratureDialog({
  projectRoot,
  bibFile,
  cited,
  onInsert,
  onClose,
}: {
  projectRoot: string;
  bibFile: string;
  cited: string[];
  onInsert: (key: string) => void;
  onClose: () => void;
}) {
  const t = useT();
  const [report, setReport] = useState<LiteratureReport | null>(null);
  const [error, setError] = useState("");
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<Filter>("all");

  useEffect(() => {
    let cancelled = false;
    void api
      .bibReport(projectRoot, bibFile, cited)
      .then((result) => !cancelled && setReport(result))
      .catch((reason) => !cancelled && setError(errorText(reason)));
    return () => {
      cancelled = true;
    };
  }, [projectRoot, bibFile]);

  const needle = query.trim().toLowerCase();
  const shown = (report?.entries ?? []).filter(
    (entry) =>
      `${entry.key} ${entry.author} ${entry.title} ${entry.year} ${entry.container}`.toLowerCase().includes(needle) &&
      (filter === "all" || (filter === "cited" && entry.cited) || (filter === "unused" && !entry.cited) || (filter === "problems" && (entry.missing.length > 0 || entry.duplicates.length > 0))),
  );

  return (
    <Modal
      title={t("Literaturansicht")}
      onClose={onClose}
      wide
      footer={
        <button type="button" className="primary" onClick={onClose}>
          {t("Schließen")}
        </button>
      }
    >
      <div className="literature-toolbar">
        <input type="search" value={query} placeholder={t("Suchen …")} aria-label={t("Suchen …")} onChange={(event) => setQuery(event.currentTarget.value)} />
        <select value={filter} aria-label={t("Filter")} onChange={(event) => setFilter(event.currentTarget.value as Filter)}>
          <option value="all">{t("Alle")}</option>
          <option value="problems">{t("Mit Problemen")}</option>
          <option value="unused">{t("Nicht zitiert")}</option>
          <option value="cited">{t("Zitiert")}</option>
        </select>
        <span>{report ? `${shown.length} / ${report.entries.length}` : ""}</span>
      </div>
      {error && <p className="data-dialog-warning">{error}</p>}
      {report && report.unknown.length > 0 && (
        <p className="data-dialog-warning">
          {t("Zitiert, aber nicht in der Literaturdatei:")} {report.unknown.join(", ")}
        </p>
      )}
      {report && report.entries.length === 0 && <p>{t("Die Literaturdatei enthält keine Einträge.")}</p>}
      <ul className="data-list literature-list">
        {shown.map((entry, index) => (
          <li key={`${entry.key}-${index}`}>
            <span className="data-list-name">
              <strong>{entry.title || entry.key}</strong>
              <small>
                {[entry.author, entry.year, entry.container].filter(Boolean).join(" · ")}
              </small>
              <small>
                {entry.key} · @{entry.entryType}
                {entry.cited ? ` · ${t("zitiert")}` : ""}
              </small>
              {entry.missing.length > 0 && (
                <small className="literature-problem">
                  {t("Fehlende Felder:")} {entry.missing.map((name) => name.split("|")[0]).join(", ")}
                </small>
              )}
              {entry.duplicates.length > 0 && (
                <small className="literature-problem">
                  {t("Möglicherweise doppelt:")} {entry.duplicates.join(", ")}
                </small>
              )}
            </span>
            <button type="button" onClick={() => onInsert(entry.key)}>
              {t("Zitieren")}
            </button>
          </li>
        ))}
      </ul>
    </Modal>
  );
}
