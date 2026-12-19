/**
 * Argumente eines unbekannten/eigenen Befehls oder einer Umgebung bearbeiten (R4): je Argument ein Feld,
 * sofortige Vorschau, „Genaue Vorschau“ (Kompilieren) und Rückfall „Als Code bearbeiten“.
 * Zerlegen und Zusammensetzen macht Rust (`parseInvocation`/`replaceArgs`); nur geänderte Argumente
 * werden ersetzt, der Rest des Codes bleibt zeichengleich.
 */
import { useEffect, useMemo, useRef, useState } from "react";
import { api, errorText } from "../api";
import type { Analysis, BlockPreview, ParsedInvocation } from "../api";
import { requestPreview } from "../editor/latexPreview";
import { useT } from "../i18n";
import { buildFields, changesFromFields, extraGroups, fieldError, previewCode } from "../latex/commandForm";
import type { FormField } from "../latex/commandForm";
import { latexToHtml } from "../latex/miniRender";
import { renderContext } from "../state/runtime";
import { Modal } from "./Dialogs";

export type CommandDialogProps = {
  parsed: ParsedInvocation;
  /** Originalcode des Aufrufs (bei Umgebungen nur die Kopfzeile `\begin{name}…`) */
  code: string;
  preamble: string;
  isNew: boolean;
  analysis: Analysis | null;
  /** Neuer Code des Aufrufs (nur die geänderten Argumente sind ersetzt) */
  onApply: (code: string) => void;
  /** „Als Code bearbeiten“ (null: Knopf entfällt) */
  onCode: ((current: string) => void) | null;
  onCancel: () => void;
};


export function CommandDialog({ parsed, code, preamble, isNew, analysis, onApply, onCode, onCancel }: CommandDialogProps) {
  const t = useT();
  const [fields, setFields] = useState<FormField[]>(() => buildFields(parsed, t));
  const [result, setResult] = useState(code);
  const [error, setError] = useState("");
  const [exact, setExact] = useState<BlockPreview | "busy" | null>(null);
  const sequence = useRef(0);
  const busy = useRef(false);
  const { signature } = parsed;
  const isEnvironment = signature.kind === "environment";
  const extras = useMemo(() => extraGroups(parsed), [parsed]);
  const fieldErrors = fields.map((field) => fieldError(field, t));
  const hasFieldError = fieldErrors.some(Boolean);

  // Neuen Code über Rust zusammensetzen (entprellt); nur geänderte Argumente werden ersetzt.
  useEffect(() => {
    const changes = changesFromFields(fields);
    setExact(null);
    if (changes.length === 0) {
      setResult(code);
      setError("");
      return;
    }
    const current = ++sequence.current;
    const timer = window.setTimeout(() => {
      api
        .replaceArgs(code, preamble, changes, null)
        .then((next) => {
          if (current !== sequence.current) return;
          setResult(next);
          setError("");
        })
        .catch((failure) => {
          if (current === sequence.current) setError(errorText(failure));
        });
    }, 120);
    return () => window.clearTimeout(timer);
  }, [fields, code, preamble]);

  const update = (index: number, patch: Partial<FormField>) =>
    setFields((current) => current.map((field) => (field.index === index ? { ...field, ...patch } : field)));

  const apply = async () => {
    // Enter und Klick dürfen nicht doppelt übernehmen, solange Rust noch zusammensetzt
    if (hasFieldError || busy.current) return;
    const changes = changesFromFields(fields);
    if (changes.length === 0) {
      // Neuer Aufruf ohne Änderung (z. B. Befehl ohne Pflichtangaben): trotzdem einfügen
      if (isNew) onApply(code);
      else onCancel();
      return;
    }
    busy.current = true;
    try {
      onApply(await api.replaceArgs(code, preamble, changes, null));
    } catch (failure) {
      setError(errorText(failure));
    } finally {
      busy.current = false;
    }
  };

  const html = useMemo(() => (isEnvironment ? "" : latexToHtml(result, renderContext())), [result, isEnvironment]);
  const origin =
    signature.source === "preamble"
      ? t("Definiert in der Präambel dieses Dokuments")
      : signature.source === "catalog"
        ? t("Bekannter Paketbefehl")
        : signature.source === "addon"
          ? t("Aus einem Add-on")
          : t("Aus der Verwendung im Dokument abgeleitet");
  const heading = signature.label ? `${t(signature.label)} – ` : "";
  const title = `${isNew ? t("Einfügen") : t("Bearbeiten")}: ${isEnvironment ? `\\begin{${signature.name}}` : `\\${signature.name}`}`;
  const labels = analysis?.labels ?? [];
  const citations = analysis?.citationKeys ?? [];

  const showExact = () => {
    setExact("busy");
    const current = sequence.current;
    void requestPreview(previewCode(result, signature, t("Inhalt"))).then((preview) => {
      if (current === sequence.current) setExact(preview);
    });
  };

  return (
    <Modal
      title={title}
      onClose={onCancel}
      className="command-dialog"
      footer={
        <>
          {(error || hasFieldError) && (
            <span className="form-error" role="alert">
              {error || fieldErrors.find(Boolean)}
            </span>
          )}
          {onCode && (
            <button type="button" onClick={() => onCode(result)}>
              {t("Als Code bearbeiten")}
            </button>
          )}
          <button type="button" onClick={onCancel}>
            {t("Abbrechen")}
          </button>
          <button type="button" className="primary" disabled={hasFieldError} onClick={() => void apply()}>
            {isNew ? t("Einfügen") : t("Übernehmen")}
          </button>
        </>
      }
    >
      <p className="form-description">
        {heading}
        {origin}
      </p>
      <div
        className="form-grid command-form"
        onKeyDown={(event) => {
          const target = event.target;
          const inInput = target instanceof HTMLInputElement && target.type !== "checkbox";
          // Einzeilige Felder: Enter übernimmt; mehrzeilige Felder: Enter = Zeilenumbruch, Strg+Enter übernimmt
          const inArea = target instanceof HTMLTextAreaElement && (event.ctrlKey || event.metaKey);
          if (event.key === "Enter" && !event.shiftKey && (inInput || inArea)) {
            event.preventDefault();
            void apply();
          }
        }}
      >
        {fields.length === 0 && <p className="form-info">{t("Dieser Aufruf hat keine änderbaren Argumente.")}</p>}
        {fields.map((field, position) => {
          const listId = `command-list-${field.index}`;
          const message = fieldErrors[position];
          if (field.mode === "toggle") {
            return (
              <label key={field.index} className="command-toggle">
                <input type="checkbox" checked={field.present} onChange={(event) => update(field.index, { present: event.currentTarget.checked })} />
                <span>{field.label}</span>
              </label>
            );
          }
          const disabled = field.mode === "fixed" || (field.optional && !field.present);
          const mono = field.mode === "latex" || field.mode === "fixed";
          return (
            <div key={field.index} className="form-field command-field">
              <span className="command-field-head">
                {field.optional && field.mode !== "fixed" ? (
                  <label className="command-toggle">
                    <input type="checkbox" checked={field.present} onChange={(event) => update(field.index, { present: event.currentTarget.checked })} />
                    <span>{field.label}</span>
                  </label>
                ) : (
                  field.label
                )}
                {field.mode === "latex" && <small>{t("LaTeX-Code")}</small>}
              </span>
              {field.mode === "choice" ? (
                <select value={field.value} disabled={disabled} onChange={(event) => update(field.index, { value: event.currentTarget.value })}>
                  {!field.spec.choices?.includes(field.value) && <option value={field.value}>{field.value}</option>}
                  {field.spec.choices?.map((choice) => (
                    <option key={choice} value={choice}>
                      {choice}
                    </option>
                  ))}
                </select>
              ) : (
                <>
                  {field.mode === "latex" || field.value.includes("\n") ? (
                    // Mehrzeilige Werte behalten ihre Zeilenumbrüche (ein Einzeilenfeld würde sie verlieren)
                    <textarea
                      className={mono ? "mono" : undefined}
                      value={field.value}
                      disabled={disabled}
                      readOnly={field.mode === "fixed"}
                      autoFocus={position === 0}
                      rows={Math.min(8, Math.max(1, field.value.split("\n").length))}
                      aria-invalid={message ? true : undefined}
                      onChange={(event) => update(field.index, { value: event.currentTarget.value, present: field.optional ? true : field.present })}
                    />
                  ) : (
                    <input
                      type="text"
                      className={mono ? "mono" : undefined}
                      value={field.value}
                      disabled={disabled}
                      readOnly={field.mode === "fixed"}
                      autoFocus={position === 0}
                      list={field.fieldType === "label" || field.fieldType === "cite" ? listId : undefined}
                      aria-invalid={message ? true : undefined}
                      onChange={(event) => update(field.index, { value: event.currentTarget.value, present: field.optional ? true : field.present })}
                    />
                  )}
                  {field.fieldType === "label" && (
                    <datalist id={listId}>
                      {labels.map((entry) => (
                        <option key={entry.label} value={entry.label}>
                          {entry.title}
                        </option>
                      ))}
                    </datalist>
                  )}
                  {field.fieldType === "cite" && (
                    <datalist id={listId}>
                      {citations.map((key) => (
                        <option key={key} value={key} />
                      ))}
                    </datalist>
                  )}
                </>
              )}
            </div>
          );
        })}
      </div>
      {extras.length > 0 && (
        <p className="form-info">
          {t("Weitere Gruppen hinter dem Befehl (hier nicht änderbar):")} <code>{extras.map((value) => `{${value}}`).join("")}</code>
        </p>
      )}
      <div className="command-preview-box">
        <div className="command-preview-head">
          <span>{t("Vorschau")}</span>
          <button type="button" disabled={exact === "busy"} onClick={showExact}>
            {exact === "busy" ? t("Wird gesetzt …") : t("Genaue Vorschau")}
          </button>
        </div>
        {!isEnvironment && html && <div className="command-preview" dangerouslySetInnerHTML={{ __html: html }} />}
        <code className="command-code">{result}</code>
        {exact && exact !== "busy" && (exact.image ? <img className="command-exact" src={exact.image} alt={t("Vorschau")} /> : <p className="form-error">{exact.error ?? t("Keine Vorschau.")}</p>)}
      </div>
    </Modal>
  );
}

export default CommandDialog;
