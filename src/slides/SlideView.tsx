/**
 * Darstellung einer Folie in HTML/SVG – dieselbe Komponente für Arbeitsfläche,
 * Miniaturen und Bildschirmpräsentation. Maße in mm × `scale` (px pro mm);
 * Schriftgrößen in pt wie im Beamer-Export (1 pt = 25,4/72 mm).
 */
import { memo, useMemo } from "react";
import type { CSSProperties, ReactNode } from "react";
import { renderMath } from "../latex/miniRender";
import { documentLanguage } from "../latex/languages";
import { PT, hasText, isMasterSlide, slideSize } from "./model";
import type { Slide, SlideDeck, SlideElement } from "./model";
import { slideTextHtml } from "./textExtensions";

export const FONT_STACK: Record<"sans" | "serif", string> = {
  sans: "\"Latin Modern Sans\", \"Latin Modern Roman\", sans-serif",
  serif: "\"Latin Modern Roman\", serif",
};

type Props = {
  slide: Slide;
  deck: SlideDeck;
  /** px pro mm */
  scale: number;
  /** Platzhalter-Hinweise und leere Rahmen zeigen (nur im Editor) */
  editing?: boolean;
  /** Element, dessen Text gerade bearbeitet wird: `editor` ersetzt den Inhalt */
  editingId?: string | null;
  editor?: ReactNode;
  placeholderText?: (element: SlideElement) => string;
  className?: string;
  children?: ReactNode;
};

/** Pfeilspitze wie `Stealth[length=3mm]` im Export. */
function ArrowHead({ id, color }: { id: string; color: string }) {
  return (
    <defs>
      <marker id={id} viewBox="0 0 10 10" refX="9" refY="5" markerUnits="userSpaceOnUse" markerWidth="3" markerHeight="3" orient="auto-start-reverse">
        <path d="M0,0 L10,5 L0,10 L3,5 z" fill={color} />
      </marker>
    </defs>
  );
}

function ShapeGraphic({ element, scale, accent }: { element: SlideElement; scale: number; accent: string }) {
  const w = element.w * scale;
  const h = element.h * scale;
  const strokeWidth = element.stroke ? Math.max(0.5, element.strokeWidth * PT * scale) : 0;
  const isLine = element.shape === "line" || element.shape === "arrow";
  const stroke = element.stroke || (isLine ? "#1f2937" : "none");
  const fill = isLine ? "none" : element.fill || "none";
  if (!isLine && fill === "none" && stroke === "none") return null;
  const inset = strokeWidth / 2;
  let shape: ReactNode;
  switch (element.shape) {
    case "ellipse":
      shape = <ellipse cx={w / 2} cy={h / 2} rx={Math.max(0, w / 2 - inset)} ry={Math.max(0, h / 2 - inset)} />;
      break;
    case "triangle":
      shape = <polygon points={`${w / 2},${inset} ${w - inset},${h - inset} ${inset},${h - inset}`} />;
      break;
    case "diamond":
      shape = <polygon points={`${w / 2},${inset} ${w - inset},${h / 2} ${w / 2},${h - inset} ${inset},${h / 2}`} />;
      break;
    case "line":
    case "arrow": {
      const x1 = element.flipH ? w : 0;
      const x2 = element.flipH ? 0 : w;
      const y1 = element.flipV ? h : 0;
      const y2 = element.flipV ? 0 : h;
      const markerId = `arrow-${element.id}`;
      const width = Math.max(0.5, element.strokeWidth * PT * scale);
      return (
        <svg className="slide-shape" width={Math.max(w, 1)} height={Math.max(h, 1)} style={{ overflow: "visible" }} aria-hidden="true">
          {element.shape === "arrow" && <ArrowHead id={markerId} color={stroke} />}
          <line x1={x1} y1={y1} x2={x2} y2={y2} stroke={stroke} strokeWidth={width} markerEnd={element.shape === "arrow" ? `url(#${markerId})` : undefined} />
        </svg>
      );
    }
    case "roundRect": {
      const radius = Math.max(0.5, Math.min(element.w, element.h) * 0.15) * scale;
      shape = <rect x={inset} y={inset} width={Math.max(0, w - strokeWidth)} height={Math.max(0, h - strokeWidth)} rx={radius} ry={radius} />;
      break;
    }
    default:
      shape = <rect x={inset} y={inset} width={Math.max(0, w - strokeWidth)} height={Math.max(0, h - strokeWidth)} />;
  }
  return (
    <svg className="slide-shape" width={w} height={h} aria-hidden="true" style={{ "--accent": accent } as CSSProperties}>
      <g fill={fill} stroke={stroke} strokeWidth={strokeWidth}>
        {shape}
      </g>
    </svg>
  );
}

function TextContent({ element, scale }: { element: SlideElement; scale: number }) {
  const html = useMemo(() => slideTextHtml(element.content), [element.content]);
  return <div className="slide-text-content" dangerouslySetInnerHTML={{ __html: html }} style={{ fontSize: element.fontSize * PT * scale }} />;
}

function FormulaContent({ element, scale }: { element: SlideElement; scale: number }) {
  const html = useMemo(() => renderMath(`\\displaystyle ${element.latex || "\\square"}`, false), [element.latex]);
  return <div className="slide-formula" style={{ fontSize: element.fontSize * PT * scale, color: element.color || undefined }} dangerouslySetInnerHTML={{ __html: html }} />;
}

function TableContent({ element, scale }: { element: SlideElement; scale: number }) {
  return (
    <table className="slide-table" style={{ fontSize: element.fontSize * PT * scale, color: element.color || undefined }}>
      <tbody>
        {(element.cells ?? []).map((row, r) => (
          <tr key={r} className={element.header && r === 0 ? "head" : undefined}>
            {row.map((cell, c) => (
              <td key={c}>{cell}</td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

export function elementStyle(element: SlideElement, scale: number): CSSProperties {
  return {
    left: element.x * scale,
    top: element.y * scale,
    width: element.w * scale,
    height: element.h * scale,
    transform: element.rotation ? `rotate(${element.rotation}deg)` : undefined,
  };
}

/** Wie `is_dark` im Export: dunkler Folienhintergrund (`#rrggbb`). */
function isDark(color: string): boolean {
  const match = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(color);
  if (!match) return false;
  const [r, g, b] = match.slice(1).map((part) => parseInt(part, 16));
  return 0.299 * r + 0.587 * g + 0.114 * b < 110;
}

/** Feste Elemente des Layouts (nicht auswählbar) und Fußzeile. */
function Decorations({ slide, deck, scale }: { slide: Slide; deck: SlideDeck; scale: number }) {
  const layout = deck.layouts?.find((item) => item.id === slide.layout);
  if (!layout) return null;
  const master = isMasterSlide(slide);
  const { footer } = layout;
  const position = deck.slides.findIndex((item) => item.id === slide.id);
  const number = master ? "#" : String(deck.slides.slice(0, position + 1).filter((item) => !item.hidden).length);
  const date = deck.date || new Date().toLocaleDateString(documentLanguage(deck.language).bcp47, { day: "numeric", month: "long", year: "numeric" });
  return (
    <>
      {/* in der Master-Ansicht sind die festen Elemente selbst Teil der Folie */}
      {!master &&
        layout.fixed.map((element) => (
          <div key={element.id} className={`slide-element decoration kind-${element.kind}`} style={{ ...elementStyle(element, scale), color: isDark(slide.background) ? "#ffffff" : undefined }}>
            <ElementBody element={element} deck={deck} scale={scale} />
          </div>
        ))}
      {(footer.date || footer.text || footer.number) && (
        <div className="slide-footer" style={{ fontSize: 9 * PT * scale, bottom: 3 * scale, left: 6 * scale, right: 6 * scale, color: isDark(slide.background) ? "#ffffff" : undefined }}>
          <span>{footer.date ? date : ""}</span>
          <span>{footer.text}</span>
          <span>{footer.number ? number : ""}</span>
        </div>
      )}
    </>
  );
}

type BodyProps = {
  element: SlideElement;
  deck: SlideDeck;
  scale: number;
  isEditing?: boolean;
  editor?: ReactNode;
  placeholder?: string | null;
};

function ElementBody({ element, deck, scale, isEditing = false, editor, placeholder = null }: BodyProps) {
  const textCapable = element.kind === "text" || element.kind === "shape";
  const empty = textCapable && !hasText(element.content);
  return (
    <>
      {element.kind === "shape" && <ShapeGraphic element={element} scale={scale} accent={deck.theme.accent} />}
      {element.kind === "text" && (element.fill || element.stroke) && <ShapeGraphic element={{ ...element, shape: element.shape || "rect" }} scale={scale} accent={deck.theme.accent} />}
      {element.kind === "image" && element.src && <img className="slide-image" src={element.src} alt="" draggable={false} />}
      {element.kind === "tikz" &&
        (element.src ? <img className="slide-image" src={element.src} alt="" draggable={false} /> : <div className="slide-object-missing">TikZ</div>)}
      {element.kind === "table" && <TableContent element={element} scale={scale} />}
      {element.kind === "formula" && <FormulaContent element={element} scale={scale} />}
      {textCapable && element.shape !== "line" && element.shape !== "arrow" && (
        <div className={`slide-text valign-${element.verticalAlign}`} style={{ padding: element.padding * scale, color: element.color || undefined }}>
          {isEditing ? (
            <div className="slide-text-content" style={{ fontSize: element.fontSize * PT * scale }}>{editor}</div>
          ) : placeholder !== null ? (
            <div className="slide-placeholder" style={{ fontSize: element.fontSize * PT * scale }}>{placeholder}</div>
          ) : (
            !empty && <TextContent element={element} scale={scale} />
          )}
        </div>
      )}
    </>
  );
}

export const SlideView = memo(function SlideView({ slide, deck, scale, editing = false, editingId = null, editor, placeholderText, className, children }: Props) {
  const size = slideSize(deck.aspect);
  const style: CSSProperties = {
    width: size.w * scale,
    height: size.h * scale,
    background: slide.background || deck.theme.background,
    color: deck.theme.textColor,
    fontFamily: FONT_STACK[deck.theme.font] ?? FONT_STACK.sans,
    ["--slide-accent" as string]: deck.theme.accent,
  };
  return (
    <div className={`slide-view${className ? ` ${className}` : ""}`} style={style}>
      <Decorations slide={slide} deck={deck} scale={scale} />
      {slide.elements.map((element) => {
        const textCapable = element.kind === "text" || element.kind === "shape";
        const isEditing = editingId === element.id;
        const showPlaceholder = editing && !isEditing && textCapable && !hasText(element.content) && element.role !== "";
        return (
          <div
            key={element.id}
            className={`slide-element kind-${element.kind}${showPlaceholder ? " placeholder" : ""}${editing && element.kind === "text" && !element.fill && !element.stroke ? " outline-hint" : ""}`}
            data-element-id={element.id}
            data-reveal={editing && (element.reveal ?? 0) >= 2 ? element.reveal : undefined}
            style={elementStyle(element, scale)}
          >
            <ElementBody
              element={element}
              deck={deck}
              scale={scale}
              isEditing={isEditing}
              editor={editor}
              placeholder={showPlaceholder ? (placeholderText?.(element) ?? "") : null}
            />
          </div>
        );
      })}
      {children}
    </div>
  );
});
