/**
 * Kurzbeschreibung beim Überfahren (und bei Tastaturfokus): Name, aktuelles Tastenkürzel, ein Satz zur Wirkung.
 * Ein einziges Element für alle Schaltflächen mit `data-tip="<Kennung>"`; die Texte stehen in `commandHints.ts`.
 *
 *   data-tip        Kennung in COMMAND_HINTS bzw. Befehl aus shortcuts.ts
 *   data-tip-text   fertiger (übersetzter) Text statt des Eintrags, z. B. bei Add-ons
 *   data-tip-title  Überschrift, sonst `aria-label` bzw. die Beschriftung
 */
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../i18n";
import { bindingsFor, formatCombo } from "../shortcuts/shortcuts";
import type { ShortcutOverrides } from "../shortcuts/shortcuts";
import { COMMAND_HINTS } from "./commandHints";

/** Wartezeit bis zur ersten Beschreibung; danach erscheinen die nächsten sofort. */
const SHOW_DELAY = 450;
const FOLLOW_WINDOW = 500;
const MARGIN = 8;
const TIP_ID = "hover-tip";
/** Bereiche, in denen auch gesperrte Schaltflächen eine Beschreibung bekommen (innerster zuerst). */
const AREAS = ".ribbon-popover, .ribbon-more-popover, .ribbon-content, .titlebar, .slide-editor-header";

type Tip = { element: HTMLElement; title: string; text: string; keys: string; note: string };

/** Gesperrte Schaltflächen lösen nicht in jeder WebView Mausereignisse aus; sie werden über ihre Lage gefunden. */
function tipElement(event: PointerEvent): HTMLElement | null {
  const target = event.target instanceof Element ? event.target : null;
  if (!target) return null;
  const direct = target.closest<HTMLElement>("[data-tip]");
  if (direct) return direct;
  for (const element of target.closest(AREAS)?.querySelectorAll<HTMLElement>("[data-tip]:disabled") ?? []) {
    const box = element.getBoundingClientRect();
    if (event.clientX >= box.left && event.clientX <= box.right && event.clientY >= box.top && event.clientY <= box.bottom) return element;
  }
  return null;
}

type Props = {
  shortcuts: ShortcutOverrides;
  language: string;
  /** Code-Ansicht: gesperrte Schaltflächen bekommen den Hinweis auf die visuelle Ansicht */
  codeView: boolean;
};

export function HoverTip({ shortcuts, language, codeView }: Props) {
  const t = useT();
  const [tip, setTip] = useState<Tip | null>(null);
  const [place, setPlace] = useState<{ left: number; top: number } | null>(null);
  const boxRef = useRef<HTMLDivElement>(null);

  const describe = (element: HTMLElement): Tip | null => {
    const id = element.dataset.tip ?? "";
    const hint = COMMAND_HINTS[id];
    const text = element.dataset.tipText || (hint ? t(hint) : "");
    if (!text || !element.isConnected || element.getAttribute("aria-expanded") === "true") return null;
    const combo = bindingsFor(id, shortcuts)[0];
    const locked = codeView && element.matches(":disabled") && id !== "file.compile";
    return {
      element,
      title: element.dataset.tipTitle || element.getAttribute("aria-label") || element.textContent?.trim() || "",
      text,
      keys: combo ? formatCombo(combo, language) : "",
      note: locked ? t("Nur in der visuellen Ansicht verfügbar") : "",
    };
  };
  const describeRef = useRef(describe);
  describeRef.current = describe;

  useEffect(() => {
    let current: HTMLElement | null = null;
    let timer = 0;
    let lastShown = 0;
    const hide = () => {
      window.clearTimeout(timer);
      if (current?.getAttribute("aria-describedby") === TIP_ID) {
        current.removeAttribute("aria-describedby");
        lastShown = performance.now();
      }
      setTip(null);
    };
    const show = (element: HTMLElement) => {
      const next = describeRef.current(element);
      if (!next) return;
      element.setAttribute("aria-describedby", TIP_ID);
      setPlace(null);
      setTip(next);
    };
    const enter = (element: HTMLElement | null) => {
      if (element === current) return;
      hide();
      current = element;
      if (!element) return;
      const delay = performance.now() - lastShown < FOLLOW_WINDOW ? 0 : SHOW_DELAY;
      timer = window.setTimeout(() => show(element), delay);
    };
    const move = (event: PointerEvent) => {
      if (event.pointerType !== "touch") enter(tipElement(event));
    };
    const focus = (event: FocusEvent) => {
      const element = event.target instanceof HTMLElement ? event.target : null;
      if (element?.dataset.tip && element.matches(":focus-visible")) enter(element);
    };
    const leave = () => enter(null);
    const key = (event: KeyboardEvent) => {
      // Umschalt/Strg allein (Beginn eines Kürzels) lässt die Beschreibung stehen
      if (!["Shift", "Control", "Alt", "Meta"].includes(event.key)) hide();
    };
    document.addEventListener("pointermove", move, { passive: true });
    document.addEventListener("pointerdown", hide, true);
    document.documentElement.addEventListener("pointerleave", leave);
    document.addEventListener("focusin", focus);
    document.addEventListener("focusout", leave);
    document.addEventListener("keydown", key, true);
    window.addEventListener("scroll", hide, true);
    window.addEventListener("blur", leave);
    return () => {
      hide();
      document.removeEventListener("pointermove", move);
      document.removeEventListener("pointerdown", hide, true);
      document.documentElement.removeEventListener("pointerleave", leave);
      document.removeEventListener("focusin", focus);
      document.removeEventListener("focusout", leave);
      document.removeEventListener("keydown", key, true);
      window.removeEventListener("scroll", hide, true);
      window.removeEventListener("blur", leave);
    };
  }, []);

  // unter der Schaltfläche, im Fenster gehalten; unten kein Platz → darüber
  useLayoutEffect(() => {
    const box = boxRef.current;
    if (!tip || !box) return;
    const anchor = tip.element.getBoundingClientRect();
    const left = Math.max(MARGIN, Math.min(anchor.left, window.innerWidth - box.offsetWidth - MARGIN));
    const below = anchor.bottom + 6;
    const top = below + box.offsetHeight + MARGIN > window.innerHeight ? Math.max(MARGIN, anchor.top - box.offsetHeight - 6) : below;
    setPlace({ left, top });
  }, [tip]);

  if (!tip) return null;
  return (
    <div ref={boxRef} id={TIP_ID} role="tooltip" className="hover-tip" style={place ?? { left: 0, top: 0, visibility: "hidden" }}>
      <div className="hover-tip-title">
        <strong>{tip.title}</strong>
        {tip.keys && <kbd>{tip.keys}</kbd>}
      </div>
      <div>{tip.text}</div>
      {tip.note && <div className="hover-tip-note">{tip.note}</div>}
    </div>
  );
}
