// Formulare zum Einfügen und Bearbeiten (Fußnote, Abkürzung, Querverweis, Abschnittsumbruch, Größe mit Einheit,
// vertikaler Abstand, Umgebung). Aus App.tsx ausgelagert; wird wie bisher bei jedem Render neu gebaut.
import type { Editor } from "@tiptap/core";
import type { Analysis } from "../api";
import type { DialogApi } from "../components/Dialogs";
import { COMMON_UNITS, formatQuantity, isSiunitxNumber } from "../latex/siunitx";
import type { DocumentSettings } from "../latex/settings";
import { labelPattern } from "./documentState";

export type InsertFormsContext = {
  editor: Editor | null;
  dialogs: DialogApi;
  t: (text: string) => string;
  analysis: Analysis | null;
  customPreamble: string | null;
  settings: DocumentSettings;
};

export function createInsertForms({ editor, dialogs, t, analysis, customPreamble, settings }: InsertFormsContext) {
  const footnoteForm = (text = "") =>
    dialogs.form({ title: t("Fußnote"), fields: [{ kind: "text", name: "text", label: t("Fußnotentext"), value: text, multiline: true, required: true, autoFocus: true }] });

  const acronymForm = async (initial?: { key: string; short: string; long: string; command: string }) => {
    const known = analysis?.acronyms ?? [];
    const values = await dialogs.form({
      title: t("Abkürzung"),
      description: t("Beim ersten Vorkommen wird die Langform ausgeschrieben; das Abkürzungsverzeichnis entsteht automatisch."),
      fields: [
        { kind: "text", name: "short", label: t("Abkürzung"), value: initial?.short ?? "", required: true, list: known.map((entry) => entry.short) },
        { kind: "text", name: "long", label: t("Langform"), value: initial?.long ?? "" },
        { kind: "text", name: "key", label: t("LaTeX-Schlüssel (optional)"), value: initial?.key ?? "", pattern: labelPattern, patternMessage: t("Nur Buchstaben, Ziffern, : . _ -") },
        {
          kind: "select",
          name: "command",
          label: t("Darstellung"),
          value: initial?.command ?? "ac",
          options: [
            { value: "ac", label: t("Automatisch (\\ac)") },
            { value: "acs", label: t("Immer kurz (\\acs)") },
            { value: "acl", label: t("Immer lang (\\acl)") },
            { value: "acf", label: t("Lang mit Kurzform (\\acf)") },
            { value: "acp", label: t("Plural (\\acp)") },
          ],
        },
      ],
    });
    if (!values) return null;
    const short = String(values.short).trim();
    const existing = known.find((entry) => entry.short === short);
    const long = String(values.long).trim() || existing?.long || "";
    if (!long) {
      await dialogs.alert(t("Abkürzung"), t("Bitte die Langform angeben."));
      return null;
    }
    const key = String(values.key).trim() || existing?.key || short.replace(/[^A-Za-z0-9:._-]/g, "") || "abk";
    return { key, short, long, command: String(values.command) };
  };

  const glossaryForm = async (initial?: { key: string; name: string; description: string; command: string; symbol?: boolean }) => {
    const known = analysis?.glossary ?? [];
    const values = await dialogs.form({
      title: t("Glossarbegriff"),
      description: t("Der Begriff erscheint im Text; das Glossar mit allen Beschreibungen entsteht automatisch (Verzeichnisse → Glossar)."),
      fields: [
        {
          kind: "select",
          name: "kind",
          label: t("Art"),
          value: initial?.symbol ? "symbol" : "term",
          options: [
            { value: "term", label: t("Begriff (Glossar)") },
            { value: "symbol", label: t("Formelzeichen (Symbolverzeichnis)") },
          ],
        },
        { kind: "text", name: "name", label: t("Begriff bzw. Symbol (bei Symbolen LaTeX, z. B. \\omega)"), value: initial?.name ?? "", required: true, list: known.map((entry) => entry.name) },
        { kind: "text", name: "description", label: t("Beschreibung"), value: initial?.description ?? "", multiline: true },
        { kind: "text", name: "key", label: t("LaTeX-Schlüssel (optional)"), value: initial?.key ?? "", pattern: labelPattern, patternMessage: t("Nur Buchstaben, Ziffern, : . _ -") },
        {
          kind: "select",
          name: "command",
          label: t("Darstellung"),
          value: initial?.command ?? "gls",
          options: [
            { value: "gls", label: t("Begriff (\\gls)") },
            { value: "Gls", label: t("Begriff, Anfang groß (\\Gls)") },
            { value: "glspl", label: t("Plural (\\glspl)") },
            { value: "Glspl", label: t("Plural, Anfang groß (\\Glspl)") },
            { value: "glsdesc", label: t("Nur die Beschreibung (\\glsdesc)") },
          ],
        },
      ],
    });
    if (!values) return null;
    const name = String(values.name).trim();
    const existing = known.find((entry) => entry.name === name);
    const description = String(values.description).trim() || existing?.description || "";
    if (!description) {
      await dialogs.alert(t("Glossarbegriff"), t("Bitte eine Beschreibung angeben."));
      return null;
    }
    const key = String(values.key).trim() || existing?.key || name.replace(/[^A-Za-z0-9:._-]/g, "") || (values.kind === "symbol" ? "symbol" : "begriff");
    return { key, name, description, command: String(values.command), symbol: values.kind === "symbol" ? true : null };
  };

  const crossReferenceForm = async (initial?: { label: string; kind: string }) => {
    const labels = analysis?.labels ?? [];
    const kindNames: Record<string, string> = { heading: t("Kapitel"), figure: t("Abbildung"), table: t("Tabelle"), equation: t("Formel"), drawing: t("Zeichnung"), raw: "LaTeX" };
    const values = await dialogs.form({
      title: t("Querverweis"),
      description: labels.length ? undefined : t("Noch keine Labels vorhanden – Labels bei Überschriften, Bildern, Tabellen oder nummerierten Formeln vergeben."),
      fields: [
        labels.length
          ? {
              kind: "select",
              name: "label",
              label: t("Ziel"),
              value: initial?.label ?? labels[0]?.label,
              options: labels.map((entry) => ({ value: entry.label, label: `${kindNames[entry.kind] ?? entry.kind}: ${entry.title || entry.label} (${entry.label})` })),
            }
          : { kind: "text", name: "label", label: t("Label"), value: initial?.label ?? "", required: true, pattern: labelPattern },
        {
          kind: "select",
          name: "kind",
          label: t("Verweis auf"),
          value: initial?.kind ?? "ref",
          options: [
            { value: "ref", label: t("Nummer (\\ref)") },
            { value: "pageref", label: t("Seitenzahl (\\pageref)") },
            { value: "eqref", label: t("Formelnummer in Klammern (\\eqref)") },
            { value: "autoref", label: t("Mit Bezeichnung, z. B. „Abbildung 3“ (\\autoref)") },
          ],
        },
      ],
    });
    return values ? { label: String(values.label), kind: String(values.kind) } : null;
  };

  const sectionBreakForm = (initial?: { columns: number; orientation: string }) =>
    dialogs.form({
      title: t("Abschnittsumbruch"),
      description: t("Ab hier gelten neue Spalten bzw. eine neue Seitenausrichtung (neue Seite)."),
      fields: [
        { kind: "select", name: "columns", label: t("Spalten"), value: String(initial?.columns ?? 2), options: ["1", "2", "3"].map((value) => ({ value, label: value })) },
        {
          kind: "select",
          name: "orientation",
          label: t("Ausrichtung"),
          value: initial?.orientation ?? "keep",
          options: [
            { value: "keep", label: t("Unverändert") },
            { value: "portrait", label: t("Hochformat") },
            { value: "landscape", label: t("Querformat") },
          ],
        },
      ],
    });

  /** Einheiten-Kurzformen in siunitx-Befehle (Ω → \ohm, µ → \micro, …). */
  const normalizeUnit = (unit: string) =>
    unit
      .trim()
      .replace(/Ω|Ohm\b|ohm\b/g, "\\ohm")
      .replace(/µ|μ/g, "\\micro")
      .replace(/°C/g, "\\degreeCelsius")
      .replace(/°/g, "\\degree")
      .replace(/%/g, "\\percent");

  const quantityForm = async (initial?: Record<string, unknown>) => {
    const values = await dialogs.form({
      title: t("Größe mit Einheit"),
      description: t("Zahl und Einheit werden wie in LaTeX (siunitx) gesetzt, z. B. 4,7 kΩ. Einheiten als siunitx-Befehle (\\kilo\\ohm) oder Kurzform (kΩ, mV)."),
      fields: [
        {
          kind: "select",
          name: "command",
          label: t("Art"),
          value: String(initial?.command ?? (customPreamble?.includes("\\SI{") ? "SI" : "qty")),
          options: [
            { value: "qty", label: t("Zahl mit Einheit (\\qty)") },
            { value: "SI", label: t("Zahl mit Einheit (\\SI)") },
            { value: "num", label: t("Nur Zahl (\\num)") },
            { value: "unit", label: t("Nur Einheit (\\unit)") },
            { value: "si", label: t("Nur Einheit (\\si)") },
            { value: "qtyrange", label: t("Bereich (\\qtyrange)") },
            { value: "ang", label: t("Winkel (\\ang)") },
          ],
        },
        { kind: "text", name: "value", label: t("Zahl"), value: String(initial?.value ?? ""), placeholder: "4.7  ·  1e-3  ·  1{,}5", autoFocus: true },
        { kind: "text", name: "value2", label: t("Bis (nur bei Bereich)"), value: String(initial?.value2 ?? "") },
        { kind: "text", name: "unit", label: t("Einheit"), value: String(initial?.unit ?? "\\volt"), mono: true, list: COMMON_UNITS.map((unit) => unit.latex) },
        { kind: "info", text: COMMON_UNITS.slice(0, 20).map((unit) => `${unit.label} = ${unit.latex}`).join("   ") },
      ],
      validate: (input) => {
        const command = String(input.command);
        if (!["unit", "si"].includes(command) && !String(input.value).trim()) return t("Bitte eine Zahl angeben.");
        const numbers = command === "ang" ? String(input.value).split(";").filter((part) => part.trim()) : [String(input.value), ...(command === "qtyrange" ? [String(input.value2)] : [])];
        if (!["unit", "si"].includes(command) && !numbers.every(isSiunitxNumber)) {
          return t("Bitte eine Zahl angeben (z. B. 4.7, 1,5 oder 1e-3) – siunitx akzeptiert hier keinen Text.");
        }
        if (["qty", "SI", "unit", "si", "qtyrange"].includes(command) && !String(input.unit).trim()) return t("Bitte eine Einheit angeben.");
        return null;
      },
    });
    if (!values) return null;
    const attrs = {
      command: String(values.command),
      value: String(values.value).trim(),
      value2: String(values.value2).trim(),
      unit: normalizeUnit(String(values.unit)),
    };
    return { ...attrs, preview: formatQuantity(attrs, settings.language) };
  };

  const verticalSpaceForm = (initial?: Record<string, unknown>) =>
    dialogs.form({
      title: t("Vertikaler Abstand"),
      fields: [
        {
          kind: "select",
          name: "command",
          label: t("Art"),
          value: String(initial?.command ?? "vspace"),
          options: [
            { value: "vspace", label: t("Fester Abstand (\\vspace)") },
            { value: "vspace*", label: t("Auch am Seitenanfang (\\vspace*)") },
            { value: "smallskip", label: t("Klein (\\smallskip)") },
            { value: "medskip", label: t("Mittel (\\medskip)") },
            { value: "bigskip", label: t("Groß (\\bigskip)") },
            { value: "vfill", label: t("Rest der Seite füllen (\\vfill)") },
          ],
        },
        { kind: "text", name: "size", label: t("Größe (bei festem Abstand)"), value: String(initial?.size ?? "1cm"), mono: true, list: ["0.5cm", "1cm", "2cm", "1em", "\\baselineskip", "-0.5cm"] },
      ],
    });

  /** Umgebung einfügen bzw. die markierten Absätze damit umschließen. */
  const insertEnvironment = async (kind: "box" | "columns" | "abstract" | "center" | "minipage" | "custom") => {
    if (!editor) return;
    let name = "";
    let args = "";
    if (kind === "box") {
      const values = await dialogs.form({
        title: t("Box (tcolorbox)"),
        fields: [
          { kind: "text", name: "title", label: t("Titel (optional)"), value: "", autoFocus: true },
          {
            kind: "select",
            name: "color",
            label: t("Farbe"),
            value: "blue",
            options: [
              { value: "blue", label: t("Blau") },
              { value: "green", label: t("Grün") },
              { value: "red", label: t("Rot") },
              { value: "orange", label: t("Orange") },
              { value: "gray", label: t("Grau") },
            ],
          },
        ],
      });
      if (!values) return;
      const title = String(values.title).trim().replace(/[{}\\]/g, "");
      const color = String(values.color);
      args = `[${title ? `title={${title}}, ` : ""}colback=${color}!5!white, colframe=${color}!60!black]`;
      name = "tcolorbox";
    } else if (kind === "columns") {
      const values = await dialogs.form({
        title: t("Mehrspaltiger Bereich"),
        description: t("Nur dieser Bereich wird mehrspaltig gesetzt (multicols)."),
        fields: [{ kind: "select", name: "columns", label: t("Spalten"), value: "2", options: ["2", "3", "4", "5"].map((value) => ({ value, label: value })) }],
      });
      if (!values) return;
      name = "multicols";
      args = `{${values.columns}}`;
    } else if (kind === "minipage") {
      const values = await dialogs.form({
        title: t("Minipage"),
        fields: [{ kind: "number", name: "width", label: t("Breite"), value: 48, min: 5, max: 100, unit: "%" }],
      });
      if (!values) return;
      name = "minipage";
      args = `{${(Number(values.width) / 100).toFixed(2)}\\linewidth}`;
    } else if (kind === "custom") {
      const values = await dialogs.form({
        title: t("Eigene Umgebung"),
        description: t("Beliebige LaTeX-Umgebung, z. B. eine Box aus der eigenen Präambel."),
        fields: [
          { kind: "text", name: "name", label: t("Name"), value: "", required: true, pattern: /^[A-Za-z]+\*?$/, patternMessage: t("Nur Buchstaben (optional *)"), autoFocus: true },
          { kind: "text", name: "args", label: t("Argumente (optional)"), value: "", mono: true, placeholder: "[Titel] oder {2}" },
        ],
      });
      if (!values) return;
      name = String(values.name);
      args = String(values.args).trim();
    } else {
      name = kind;
    }
    const attrs = { name, args };
    const { empty } = editor.state.selection;
    if (!empty && editor.can().wrapIn("environmentBlock", attrs)) {
      editor.chain().focus().wrapIn("environmentBlock", attrs).run();
    } else {
      editor.chain().focus().insertContent({ type: "environmentBlock", attrs, content: [{ type: "paragraph" }] }).run();
    }
  };

  return { footnoteForm, acronymForm, glossaryForm, crossReferenceForm, sectionBreakForm, quantityForm, verticalSpaceForm, insertEnvironment };
}
