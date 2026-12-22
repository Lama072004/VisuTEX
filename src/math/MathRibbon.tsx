/**
 * Registerkarte *Formel* (kontextbezogen wie „Formel“ in Word/OneNote): Werkzeuge,
 * Symbolgalerie mit Kategorien und Strukturen (Bruch, Skript, Wurzel, Integral …) als
 * ausklappbare Galerien mit gerenderten Vorschauen. Einfügen über `mathBridge` in das
 * gerade bearbeitete Formelfeld.
 */
import { useMemo, useState } from "react";
import katex from "katex";
import { Code2, Omega, PenLine, Radical, Sigma, Type } from "lucide-react";
import { Button, Dropdown, Stack } from "../components/RibbonParts";
import type { RibbonGroupSpec } from "../components/RibbonParts";
import { useT } from "../i18n";
import { useMathTarget } from "./mathBridge";
import { COMMON_FORMULAS, STRUCTURES, SYMBOL_CATEGORIES, previewLatex } from "./mathCatalog";
import type { StructureGroup } from "./mathCatalog";

const cache = new Map<string, string>();

/** KaTeX-Vorschau (zwischengespeichert). */
function Tex({ latex, display = false }: { latex: string; display?: boolean }) {
  const key = `${display ? "D" : "T"}${latex}`;
  let html = cache.get(key);
  if (html === undefined) {
    try {
      html = katex.renderToString(latex, { throwOnError: false, displayMode: display, strict: "ignore" });
    } catch {
      html = latex;
    }
    cache.set(key, html);
  }
  return <span className="math-tex" dangerouslySetInnerHTML={{ __html: html }} />;
}

function StructureGallery({ group, onPick }: { group: StructureGroup; onPick: (latex: string) => void }) {
  const t = useT();
  return (
    <Dropdown label={t(group.label)} tip="math.structure" className="math-structure-button" popoverClassName="math-gallery" icon={<span className="math-structure-icon"><Tex latex={group.icon} /></span>}>
      {(close) =>
        group.sections.map((section) => (
          <div key={section.label} className="math-gallery-section">
            <div className="math-gallery-title">{t(section.label)}</div>
            <div className="math-gallery-grid">
              {section.items.map((item) => (
                <button
                  key={item.latex}
                  type="button"
                  className="math-gallery-item"
                  title={t(item.title)}
                  aria-label={t(item.title)}
                  onClick={() => {
                    onPick(item.latex);
                    close();
                  }}
                >
                  <Tex latex={previewLatex(item.latex)} display />
                </button>
              ))}
            </div>
          </div>
        ))
      }
    </Dropdown>
  );
}

function SymbolGallery({ onPick }: { onPick: (latex: string) => void }) {
  const t = useT();
  const [category, setCategory] = useState(SYMBOL_CATEGORIES[0].id);
  const current = useMemo(() => SYMBOL_CATEGORIES.find((entry) => entry.id === category) ?? SYMBOL_CATEGORIES[0], [category]);
  return (
    <div className="math-symbols">
      <select className="ribbon-select math-symbol-category" data-tip="math.symbols" value={category} aria-label={t("Symbolgruppe")} onChange={(event) => setCategory(event.currentTarget.value)}>
        {SYMBOL_CATEGORIES.map((entry) => (
          <option key={entry.id} value={entry.id}>
            {t(entry.label)}
          </option>
        ))}
      </select>
      <div className="math-symbol-grid" role="listbox" aria-label={t(current.label)}>
        {current.symbols.map((symbol) => (
          <button
            key={symbol.latex}
            type="button"
            className="math-symbol"
            title={symbol.title ? t(symbol.title) : symbol.latex}
            aria-label={symbol.title ? t(symbol.title) : symbol.latex}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => onPick(symbol.latex)}
          >
            <Tex latex={symbol.latex} />
          </button>
        ))}
      </div>
    </div>
  );
}

type Props = {
  /** Neue Formel einfügen (optional mit Vorlage) */
  newFormula: (inline: boolean, template?: string) => void;
};

/** Gruppen der Registerkarte *Formel* (für `add(id, label, content)` im Menüband). */
export function useMathRibbonGroups({ newFormula }: Props): RibbonGroupSpec[] {
  const t = useT();
  const target = useMathTarget();
  const insert = (latex: string) => (target ? target.insert(latex) : newFormula(false, latex));
  return [
    {
      id: "math-tools",
      tone: "violet",
      label: t("Tools"),
      icon: <Sigma size={24} />,
      content: (
        <>
          <Button large label={t("Formel")} tip="insert.blockMath" icon={<Sigma size={24} />} onClick={() => newFormula(false)} />
          <Button large label={t("Im Text")} tip="insert.inlineMath" icon={<Radical size={24} />} onClick={() => newFormula(true)} />
          <Dropdown label={t("Häufige Formeln")} tip="math.common" large className="math-structure-button" popoverClassName="math-gallery wide" icon={<span className="math-structure-icon"><Tex latex="\pi r^2" /></span>}>
            {(close) => (
              <div className="math-common-list">
                {COMMON_FORMULAS.map((formula) => (
                  <button
                    key={formula.latex}
                    type="button"
                    className="math-common-item"
                    onClick={() => {
                      insert(formula.latex);
                      close();
                    }}
                  >
                    <span className="math-common-title">{t(formula.title)}</span>
                    <Tex latex={formula.latex} display />
                  </button>
                ))}
              </div>
            )}
          </Dropdown>
        </>
      ),
    },
    {
      id: "math-edit",
      tone: "blue",
      label: t("Bearbeitung"),
      icon: <PenLine size={24} />,
      content: (
        <Stack>
          <Button label={t("Grafisch")} tip="math.visual" icon={<PenLine size={16} />} active={target?.mode === "visual"} onClick={() => target?.setMode("visual")} />
          <Button label="LaTeX" tip="math.code" icon={<Code2 size={16} />} active={target?.mode === "code"} onClick={() => target?.setMode("code")} />
          <Button label={t("Normaler Text")} tip="math.text" icon={<Type size={16} />} onClick={() => insert(String.raw`\text{#0}`)} />
        </Stack>
      ),
    },
    {
      id: "math-symbols",
      label: t("Symbole"),
      icon: <Omega size={24} />,
      content: <SymbolGallery onPick={insert} />,
    },
    {
      id: "math-structures",
      label: t("Strukturen"),
      icon: <Radical size={24} />,
      content: (
        <div className="math-structures">
          {STRUCTURES.map((group) => (
            <StructureGallery key={group.id} group={group} onPick={insert} />
          ))}
        </div>
      ),
    },
  ];
}
