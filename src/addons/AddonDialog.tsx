/**
 * Dialoge der Code-Add-ons (`ui.message`, `ui.input`, `ui.confirm`; Plan R1 A.4.7). Täuschungsschutz:
 * oben steht immer sichtbar „Add-on: <Name>“ mit dem Symbol des Add-ons; alle Texte des Add-ons sind
 * reiner Text (React-Textknoten, nie HTML/Markdown); Knopfbeschriftungen der App kommen aus i18n.
 * Schließen (Esc, ×) gilt als Abbrechen. Rust schließt den Dialog bei Prozessende/`$/cancelRequest`.
 */
import { useState } from "react";
import { Copy, Package } from "lucide-react";
import { AddonIcon } from "../components/AddonIcon";
import { Modal } from "../components/Dialogs";
import { useT } from "../i18n";
import type { AddonDialogRequest, FieldValue } from "./addonUi";
import { fieldError, initialValues } from "./addonUi";

/** Ergebnis: message → `{button}`, input → `{values}` oder `null` (abgebrochen), confirm → `{confirmed}` */
export type AddonDialogResult = { button: number | null } | { values: Record<string, FieldValue> } | { confirmed: boolean } | null;

export function AddonDialog({ request, onDone }: { request: AddonDialogRequest; onDone: (result: AddonDialogResult) => void }) {
  const t = useT();
  const [values, setValues] = useState<Record<string, FieldValue>>(() => (request.kind === "input" ? initialValues(request.fields) : {}));
  const [error, setError] = useState("");
  const [copied, setCopied] = useState(false);

  const cancel = () => {
    if (request.kind === "message") onDone({ button: null });
    else if (request.kind === "confirm") onDone({ confirmed: false });
    else onDone(null);
  };

  const badge = (
    <div className="addon-dialog-badge" title={t("Dieser Dialog stammt von einem Add-on.")}>
      {request.addon.icon ? <AddonIcon icon="symbol.svg" icons={{ "symbol.svg": request.addon.icon }} /> : <Package size={18} aria-hidden="true" />}
      <span>
        {t("Add-on")}: <strong>{request.addon.name}</strong>
      </span>
    </div>
  );

  const submitInput = () => {
    if (request.kind !== "input") return;
    const message = fieldError(request.fields, values, t);
    if (message) {
      setError(message);
      return;
    }
    onDone({ values });
  };

  let footer;
  if (request.kind === "message") {
    const labels = request.buttons.length ? request.buttons : [t("OK")];
    footer = (
      <>
        {request.copyable && (
          <button
            type="button"
            onClick={() => {
              void navigator.clipboard
                ?.writeText(request.text)
                .then(() => setCopied(true))
                .catch(() => setCopied(false));
            }}
          >
            <Copy size={14} aria-hidden="true" /> {copied ? t("Kopiert") : t("Kopieren")}
          </button>
        )}
        {labels.map((label, index) => (
          <button key={index} type="button" className={index === labels.length - 1 ? "primary" : ""} autoFocus={index === labels.length - 1} onClick={() => onDone({ button: index })}>
            {label}
          </button>
        ))}
      </>
    );
  } else if (request.kind === "confirm") {
    footer = (
      <>
        <button type="button" onClick={() => onDone({ confirmed: false })}>
          {request.cancel ?? t("Abbrechen")}
        </button>
        <button type="button" className="primary" autoFocus onClick={() => onDone({ confirmed: true })}>
          {request.confirm ?? t("OK")}
        </button>
      </>
    );
  } else {
    footer = (
      <>
        {error && (
          <span className="form-error" role="alert">
            {error}
          </span>
        )}
        <button type="button" onClick={() => onDone(null)}>
          {t("Abbrechen")}
        </button>
        <button type="button" className="primary" onClick={submitInput}>
          {t("OK")}
        </button>
      </>
    );
  }

  const set = (key: string, value: FieldValue) => {
    setValues((current) => ({ ...current, [key]: value }));
    setError("");
  };

  return (
    <Modal title={request.title} onClose={cancel} footer={footer} wide={request.kind === "message" && request.copyable} className="addon-dialog">
      {badge}
      {request.kind === "message" &&
        (request.copyable ? <pre className="addon-dialog-copy">{request.text}</pre> : <p className="dialog-message addon-dialog-text">{request.text}</p>)}
      {request.kind === "confirm" && <p className="dialog-message addon-dialog-text">{request.text}</p>}
      {request.kind === "input" && (
        <form
          className="form-grid"
          onSubmit={(event) => {
            event.preventDefault();
            submitInput();
          }}
        >
          {request.text && <p className="form-description addon-dialog-text">{request.text}</p>}
          {request.fields.map((field, index) => {
            if (field.type === "boolean") {
              return (
                <label key={field.key} className="checkbox form-checkbox">
                  <input type="checkbox" checked={values[field.key] === true} onChange={(event) => set(field.key, event.currentTarget.checked)} />
                  {field.label}
                </label>
              );
            }
            return (
              <label key={field.key} className="form-field">
                <span>{field.label}</span>
                {field.type === "choice" ? (
                  <select value={String(values[field.key] ?? "")} onChange={(event) => set(field.key, event.currentTarget.value)}>
                    {(field.choices ?? []).map((choice) => (
                      <option key={choice} value={choice}>
                        {choice}
                      </option>
                    ))}
                  </select>
                ) : field.type === "number" ? (
                  <input
                    type="number"
                    value={Number.isFinite(values[field.key] as number) ? Number(values[field.key]) : ""}
                    min={field.min}
                    max={field.max}
                    autoFocus={index === 0}
                    onChange={(event) => set(field.key, event.currentTarget.value === "" ? Number.NaN : Number(event.currentTarget.value))}
                  />
                ) : (
                  <input
                    type={field.type === "secret" ? "password" : "text"}
                    value={String(values[field.key] ?? "")}
                    autoFocus={index === 0}
                    autoComplete="off"
                    onChange={(event) => set(field.key, event.currentTarget.value)}
                  />
                )}
              </label>
            );
          })}
          <button type="submit" hidden />
        </form>
      )}
    </Modal>
  );
}
