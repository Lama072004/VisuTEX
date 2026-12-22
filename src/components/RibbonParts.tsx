/**
 * Bausteine des Menübands, gemeinsam für Dokument, Formel und Folien-Editor.
 *
 * Schaltflächen gibt es in drei Größen: `large` (Symbol über dem Namen), normal (Symbol und Name nebeneinander,
 * bis zu drei übereinander) und `iconOnly` (nur Symbol – für allgemein bekannte Zeichen wie Fett oder Zentriert).
 * `tip` ist die Kennung der Kurzbeschreibung in `commandHints.ts`.
 */
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { MouseEvent as ReactMouseEvent, ReactNode } from "react";
import { ChevronDown } from "lucide-react";
import { useT } from "../i18n";
import { fitGroups } from "./ribbonFit";
import type { GroupSize, RibbonFit } from "./ribbonFit";

/** Farbe der Symbole einer Gruppe (hilft beim Wiederfinden; ohne Angabe Textfarbe). */
export type RibbonTone = "blue" | "green" | "orange" | "violet" | "teal";

export type RibbonGroupSpec = {
  id: string;
  label: string;
  /** Symbol der eingeklappten Gruppe */
  icon: ReactNode;
  content: ReactNode;
  tone?: RibbonTone;
  /** bei wenig Platz vor den anderen einklappen */
  collapseFirst?: boolean;
};

type FaceProps = {
  /** vollständige Bezeichnung (Screenreader, Überschrift der Beschreibung) */
  label: string;
  /** kürzere sichtbare Beschriftung */
  name?: string;
  icon: ReactNode;
  large?: boolean;
  iconOnly?: boolean;
  /** Kennung der Kurzbeschreibung */
  tip?: string;
  /** Text statt des Eintrags in `commandHints.ts` (bereits übersetzt) */
  tipText?: string;
  disabled?: boolean;
};

export function Group({ label, tone, children }: { label: string; tone?: RibbonTone; children: ReactNode }) {
  return (
    <section className={`ribbon-group${tone ? ` tone-${tone}` : ""}`} aria-label={label}>
      <div className="ribbon-group-content">{children}</div>
      <div className="ribbon-group-label">{label}</div>
    </section>
  );
}

export function Stack({ children }: { children: ReactNode }) {
  return <div className="ribbon-stack">{children}</div>;
}

export function Row({ children }: { children: ReactNode }) {
  return <div className="ribbon-row">{children}</div>;
}

/** Umbruch in großen Schaltflächen: „…“ bleibt beim letzten Wort statt allein in der zweiten Zeile zu stehen. */
export const keepEllipsis = (text: string) => text.replace(/ (…|\.\.\.)$/, "\u00a0$1");

function ButtonName({ text, large, iconOnly }: { text: string; large?: boolean; iconOnly?: boolean }) {
  if (large) return <span className="ribbon-button-label">{keepEllipsis(text)}</span>;
  return iconOnly ? null : <span className="ribbon-button-name">{text}</span>;
}

export function Button({
  label,
  name,
  icon,
  onClick,
  active,
  disabled = false,
  large = false,
  iconOnly = false,
  tip,
  tipText,
  onDoubleClick,
}: FaceProps & {
  onClick: () => void;
  /** nur bei Umschaltern angeben */
  active?: boolean;
  onDoubleClick?: () => void;
}) {
  return (
    <button
      type="button"
      className={`ribbon-button${large ? " large" : ""}${iconOnly ? " icon-only" : ""}${active ? " active" : ""}`}
      data-tip={tip}
      data-tip-text={tipText}
      aria-label={label}
      aria-pressed={active}
      disabled={disabled}
      onMouseDown={(event) => event.preventDefault()}
      onClick={onClick}
      onDoubleClick={onDoubleClick}
    >
      {icon}
      <ButtonName text={name ?? label} large={large} iconOnly={iconOnly} />
    </button>
  );
}

/** Klicks in Ausklappbereiche lassen die Markierung im Text stehen; Felder müssen sie dagegen bekommen. */
function keepEditorFocus(event: ReactMouseEvent) {
  if (!(event.target as Element).closest("select, input:not([type=color])")) event.preventDefault();
}

/** Schaltfläche mit Ausklappbereich (fest positioniert, damit das Menüband ihn nicht abschneidet). */
export function Dropdown({
  label,
  name,
  icon,
  children,
  large = false,
  iconOnly = false,
  swatch,
  disabled = false,
  tip,
  tipText,
  className = "",
  popoverClassName = "",
}: FaceProps & {
  children: (close: () => void) => ReactNode;
  swatch?: string;
  className?: string;
  popoverClassName?: string;
}) {
  const [position, setPosition] = useState<{ top: number; left: number } | null>(null);
  const open = position !== null;
  const ref = useRef<HTMLDivElement>(null);
  const popoverRef = useRef<HTMLDivElement>(null);
  // rechts kein Platz: nach links rücken (vor dem ersten Bild)
  useLayoutEffect(() => {
    if (!position || !popoverRef.current) return;
    const left = Math.max(4, Math.min(position.left, window.innerWidth - popoverRef.current.offsetWidth - 6));
    if (left !== position.left) setPosition({ ...position, left });
  }, [position]);
  useEffect(() => {
    if (!open) return;
    const closeOutside = (event: MouseEvent) => {
      if (!ref.current?.contains(event.target as Node)) setPosition(null);
    };
    const closeOnEscape = (event: KeyboardEvent) => {
      if (event.key === "Escape") setPosition(null);
    };
    const close = () => setPosition(null);
    document.addEventListener("mousedown", closeOutside);
    window.addEventListener("keydown", closeOnEscape);
    window.addEventListener("resize", close);
    return () => {
      document.removeEventListener("mousedown", closeOutside);
      window.removeEventListener("keydown", closeOnEscape);
      window.removeEventListener("resize", close);
    };
  }, [open]);
  return (
    <div className="ribbon-dropdown" ref={ref}>
      <button
        type="button"
        className={`ribbon-button with-caret${large ? " large" : ""}${iconOnly ? " icon-only" : ""}${open ? " active" : ""}${className ? ` ${className}` : ""}`}
        data-tip={tip}
        data-tip-text={tipText}
        aria-label={label}
        aria-expanded={open}
        disabled={disabled}
        onMouseDown={(event) => event.preventDefault()}
        onClick={(event) => {
          const rect = event.currentTarget.getBoundingClientRect();
          setPosition((value) => (value ? null : { top: rect.bottom + 4, left: rect.left }));
        }}
      >
        {swatch === undefined ? (
          icon
        ) : (
          <span className="icon-with-swatch">
            {icon}
            <span className="swatch-bar" style={{ background: swatch || "transparent" }} />
          </span>
        )}
        <ButtonName text={name ?? label} large={large} iconOnly={iconOnly} />
        <ChevronDown size={12} className="caret" />
      </button>
      {position && (
        <div className={`ribbon-popover${popoverClassName ? ` ${popoverClassName}` : ""}`} role="menu" ref={popoverRef} style={position} onMouseDown={keepEditorFocus}>
          {children(() => setPosition(null))}
        </div>
      )}
    </div>
  );
}

export function MenuItem({ label, onClick, icon, hint }: { label: string; onClick: () => void; icon?: ReactNode; hint?: string }) {
  return (
    <button type="button" className="menu-item" onClick={onClick} title={hint}>
      {icon}
      <span>{label}</span>
      {hint && <small>{hint}</small>}
    </button>
  );
}

export function ColorGrid({ colors, onPick, automaticLabel }: { colors: string[]; onPick: (color: string | null) => void; automaticLabel: string }) {
  return (
    <div className="color-menu">
      <button type="button" className="menu-item" onClick={() => onPick(null)}>{automaticLabel}</button>
      <div className="color-grid">
        {colors.map((color) => (
          <button key={color} type="button" className="color-cell" style={{ background: color }} title={color} aria-label={color} onClick={() => onPick(color)} />
        ))}
      </div>
      <label className="menu-item color-custom">
        <input type="color" onChange={(event) => onPick(event.currentTarget.value)} />
        …
      </label>
    </div>
  );
}

/**
 * Zahlenfeld im Menüband: übernimmt gültige Werte sofort, behält dabei aber den Fokus
 * (sonst springt nach der ersten Ziffer der Cursor ins Dokument und man kann nicht weitertippen).
 * Ungültige Zwischenstände werden erst beim Verlassen bzw. mit Eingabe korrigiert.
 */
export function RibbonNumber({ value, min, max, label, tip, onCommit }: { value: number; min: number; max: number; label: string; tip?: string; onCommit: (value: number) => void }) {
  const [draft, setDraft] = useState(String(value));
  useEffect(() => setDraft(String(value)), [value]);
  const clamp = (text: string) => {
    const number = Math.round(Number(text.replace(",", ".")));
    return Number.isFinite(number) && text.trim() ? Math.min(max, Math.max(min, number)) : value;
  };
  return (
    <input
      type="number"
      className="ribbon-number"
      min={min}
      max={max}
      value={draft}
      data-tip={tip}
      aria-label={label}
      onChange={(event) => {
        const text = event.currentTarget.value;
        setDraft(text);
        const number = Number(text);
        if (text.trim() && number >= min && number <= max) onCommit(Math.round(number));
      }}
      onBlur={() => {
        const next = clamp(draft);
        setDraft(String(next));
        if (next !== value) onCommit(next);
      }}
      onKeyDown={(event) => {
        if (event.key === "Enter") event.currentTarget.blur();
      }}
    />
  );
}

export type RibbonTabSpec<Id extends string> = { id: Id; label: string; icon: ReactNode; tip: string; contextual?: boolean };

/** Reiterleiste mit „Datei“ links; jeder Reiter mit Symbol, Name und Kurzbeschreibung. */
export function RibbonTabs<Id extends string>({
  file,
  tabs,
  active,
  onSelect,
  className = "",
}: {
  file: { icon: ReactNode; onClick: () => void };
  tabs: Array<RibbonTabSpec<Id>>;
  active: Id;
  onSelect: (id: Id) => void;
  className?: string;
}) {
  const t = useT();
  return (
    <nav className={`ribbon-tabs${className ? ` ${className}` : ""}`} role="tablist">
      <button type="button" className="ribbon-tab file-tab" data-tip="tab.file" onClick={file.onClick}>
        {file.icon}
        {t("Datei")}
      </button>
      {tabs.map((entry) => (
        <button
          key={entry.id}
          type="button"
          role="tab"
          aria-selected={active === entry.id}
          className={`ribbon-tab${active === entry.id ? " active" : ""}${entry.contextual ? " contextual" : ""}`}
          data-tip={entry.tip}
          // der Text behält Fokus und Markierung (wie bei den Schaltflächen): sonst landet das nächste Leerzeichen beim Reiter
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => onSelect(entry.id)}
        >
          {entry.icon}
          {entry.label}
        </button>
      ))}
    </nav>
  );
}

/** Eingeklappte Gruppe: eine Schaltfläche mit dem Gruppennamen, der Inhalt klappt darunter vollständig auf. */
function CollapsedGroup({ group }: { group: RibbonGroupSpec }) {
  return (
    <section className={`ribbon-group collapsed${group.tone ? ` tone-${group.tone}` : ""}`} aria-label={group.label}>
      <Dropdown large label={group.label} tip="ribbon.group" icon={group.icon} popoverClassName={`ribbon-group-popover${group.tone ? ` tone-${group.tone}` : ""}`}>
        {(close) => (
          <div
            className="ribbon-group-content"
            onClick={(event) => {
              // nach einem Befehl schließen; Menüs (aria-expanded), Felder und Kästchen bleiben offen
              const button = (event.target as Element).closest("button");
              if (button && !button.hasAttribute("aria-expanded")) close();
            }}
          >
            {group.content}
          </div>
        )}
      </Dropdown>
    </section>
  );
}

/** Gruppen eines Reiters; bei wenig Platz eingeklappt bzw. im Menü „Weitere“ (siehe `ribbonFit.ts`). */
export function RibbonGroups({ groups }: { groups: RibbonGroupSpec[] }) {
  const t = useT();
  const containerRef = useRef<HTMLDivElement>(null);
  const sizesRef = useRef<GroupSize[]>([]);
  const [measured, setMeasured] = useState<{ key: string; fit: RibbonFit } | null>(null);
  const [anchor, setAnchor] = useState<{ top: number; right: number } | null>(null);
  const key = groups.map((group) => `${group.id}:${group.label}`).join("|");
  // andere Gruppen (Reiter, Sprache): einmal vollständig und eingeklappt zeichnen und messen – noch vor dem Bild
  const fit = measured?.key === key ? measured.fit : null;
  const shape = fit ? `${fit.visible}:${fit.collapsed.map(Number).join("")}` : "";

  useLayoutEffect(() => {
    const container = containerRef.current;
    if (!container) return;
    const wrappers = [...container.querySelectorAll<HTMLElement>(":scope > .ribbon-group-wrapper")];
    const update = () => {
      const style = getComputedStyle(container);
      const width = container.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
      if (width <= 0) return;
      const next = fitGroups(sizesRef.current, width);
      setMeasured((current) =>
        current?.key === key && current.fit.visible === next.visible && current.fit.collapsed.every((value, index) => value === next.collapsed[index])
          ? current
          : { key, fit: next },
      );
    };
    if (!shape) {
      setAnchor(null);
      sizesRef.current = wrappers.map((element, index) => ({
        full: (element.children[0] as HTMLElement).offsetWidth,
        collapsed: (element.children[1] as HTMLElement).offsetWidth,
        first: groups[index].collapseFirst,
      }));
      update();
      return;
    }
    // Fensterbreite und Inhalt (z. B. „12 Änderungen“, „Kompiliere …“) können sich ändern
    const observer = new ResizeObserver(() => {
      wrappers.forEach((element, index) => {
        const section = element.children[0] as HTMLElement;
        const size = sizesRef.current[index];
        if (size && section && !section.classList.contains("collapsed")) size.full = section.offsetWidth;
      });
      update();
    });
    observer.observe(container);
    for (const element of wrappers) observer.observe(element);
    return () => observer.disconnect();
    // `groups` steckt in `key` (Kennungen und Beschriftungen)
  }, [key, shape]);

  const visible = fit ? groups.slice(0, fit.visible) : groups;
  const hidden = fit ? groups.slice(fit.visible) : [];
  return (
    <div className="ribbon-content" ref={containerRef}>
      {visible.map((group, index) => (
        <div key={group.id} className="ribbon-group-wrapper">
          {!fit?.collapsed[index] && <Group label={group.label} tone={group.tone}>{group.content}</Group>}
          {(!fit || fit.collapsed[index]) && <CollapsedGroup group={group} />}
        </div>
      ))}
      {hidden.length > 0 && (
        <div className="ribbon-more">
          <button
            type="button"
            className={`ribbon-button large${anchor ? " active" : ""}`}
            data-tip="ribbon.more"
            onClick={(event) => {
              const rect = event.currentTarget.getBoundingClientRect();
              setAnchor((value) => (value ? null : { top: rect.bottom + 4, right: Math.max(4, window.innerWidth - rect.right) }));
            }}
            aria-expanded={anchor !== null}
          >
            <ChevronDown size={24} />
            <span className="ribbon-button-label">{t("Weitere")}</span>
          </button>
          {anchor && (
            <div className="ribbon-more-popover" style={anchor} onMouseLeave={() => setAnchor(null)}>
              {hidden.map((group) => (
                <Group key={group.id} label={group.label} tone={group.tone}>{group.content}</Group>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
