/**
 * Einträge der Code-Add-ons in der Statuszeile (`ui.statusItem`, `ui.progress`; Plan R1 A.4.7): Text
 * des Add-ons als reiner Text, Name des Add-ons im Tooltip; Klick führt den hinterlegten Befehl aus.
 */
import { Loader2 } from "lucide-react";
import type { AddonUiItem } from "../api";

export function AddonStatusItems({ items, onClick, t }: { items: AddonUiItem[]; onClick: (item: AddonUiItem) => void; t: (text: string) => string }) {
  if (items.length === 0) return null;
  return (
    <>
      {items.map((item) => {
        const title = `${t("Add-on")}: ${item.addonName}${item.tooltip ? ` – ${item.tooltip}` : ""}`;
        const className = `addon-status-item level-${item.level}`;
        if (item.kind === "progress") {
          return (
            <span key={`${item.addonId}/p/${item.id}`} className={className} title={title}>
              <Loader2 size={12} className="spin" aria-hidden="true" /> {item.text}
            </span>
          );
        }
        return item.command ? (
          <button key={`${item.addonId}/s/${item.id}`} type="button" className={`${className} clickable`} title={title} onClick={() => onClick(item)}>
            {item.text}
          </button>
        ) : (
          <span key={`${item.addonId}/s/${item.id}`} className={className} title={title}>
            {item.text}
          </span>
        );
      })}
    </>
  );
}
