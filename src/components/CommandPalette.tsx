/**
 * Befehlspalette (Strg+Umschalt+P): durchsucht alle Befehle aus `shortcuts/shortcuts.ts`,
 * zeigt das aktuelle Kürzel und führt den gewählten Befehl aus. Zuletzt benutzte stehen oben.
 */
import { useEffect, useMemo, useRef, useState } from "react";
import { useT } from "../i18n";
import { SHORTCUT_COMMANDS, bindingsFor, formatCombo } from "../shortcuts/shortcuts";
import type { ShortcutOverrides } from "../shortcuts/shortcuts";
import { filterPalette, pushRecent } from "../shortcuts/palette";
import { useAddonCommandsContext } from "../addons/useAddonCommands";

const RECENT_KEY = "visutex-palette-recent";

function loadRecent(): string[] {
  try {
    const list = JSON.parse(localStorage.getItem(RECENT_KEY) ?? "[]");
    return Array.isArray(list) ? list.filter((entry): entry is string => typeof entry === "string") : [];
  } catch {
    return [];
  }
}

type Props = {
  shortcuts: ShortcutOverrides;
  language: string;
  /** Befehle, die im aktuellen Zustand nicht gehen (z. B. Formatierung in der Code-Ansicht) */
  isDisabled: (id: string) => boolean;
  onRun: (id: string) => void;
  onClose: () => void;
};

export function CommandPalette({ shortcuts, language, isDisabled, onRun, onClose }: Props) {
  const t = useT();
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const [recent] = useState(loadRecent);
  const listRef = useRef<HTMLUListElement>(null);
  // Befehle der Add-ons („Add-on: Titel“, Kategorie „Add-ons“); passt die Ansicht nicht, ausgegraut mit Hinweis
  const addonCommands = useAddonCommandsContext();
  const all = useMemo(() => [...SHORTCUT_COMMANDS, ...addonCommands.paletteCommands], [addonCommands.paletteCommands]);
  const reasonFor = (id: string) => (id.startsWith("addon:") ? addonCommands.reasonForKey(id) : null);

  const hits = useMemo(
    () => filterPalette(all, query, recent, (command) => t(command.label), (command) => t(command.category)),
    [all, query, recent, t],
  );
  const index = Math.min(active, Math.max(0, hits.length - 1));

  useEffect(() => {
    listRef.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  }, [index, hits]);

  const run = (id: string) => {
    if (isDisabled(id) || reasonFor(id)) return;
    try {
      localStorage.setItem(RECENT_KEY, JSON.stringify(pushRecent(loadRecent(), id)));
    } catch {
      // Merkliste ist optional.
    }
    onClose();
    // nach dem Schließen ausführen, damit Dialoge den Fokus bekommen
    window.setTimeout(() => onRun(id), 0);
  };

  return (
    <div className="modal-backdrop command-palette-backdrop" onMouseDown={(event) => event.target === event.currentTarget && onClose()}>
      <div className="modal command-palette" role="dialog" aria-modal="true" aria-label={t("Befehlspalette")}>
        <input
          className="command-palette-input"
          autoFocus
          value={query}
          placeholder={t("Befehl suchen …")}
          aria-label={t("Befehl suchen …")}
          role="combobox"
          aria-expanded="true"
          aria-controls="command-palette-list"
          onChange={(event) => {
            setQuery(event.currentTarget.value);
            setActive(0);
          }}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.preventDefault();
              onClose();
            } else if (event.key === "ArrowDown") {
              event.preventDefault();
              setActive(Math.min(hits.length - 1, index + 1));
            } else if (event.key === "ArrowUp") {
              event.preventDefault();
              setActive(Math.max(0, index - 1));
            } else if (event.key === "Enter" && hits[index]) {
              event.preventDefault();
              run(hits[index].id);
            }
          }}
        />
        <ul className="command-palette-list" id="command-palette-list" role="listbox" ref={listRef}>
          {hits.length === 0 && <li className="command-palette-empty">{t("Kein passender Befehl.")}</li>}
          {hits.map((command, position) => {
            const reason = reasonFor(command.id);
            const disabled = isDisabled(command.id) || reason !== null;
            const keys = bindingsFor(command.id, shortcuts, addonCommands.shortcutCommands)[0];
            return (
              <li
                key={command.id}
                role="option"
                aria-selected={position === index}
                aria-disabled={disabled || undefined}
                className={`command-palette-item${position === index ? " active" : ""}${disabled ? " disabled" : ""}`}
                onMouseMove={() => setActive(position)}
                title={reason ?? undefined}
                onClick={() => run(command.id)}
              >
                <span className="command-palette-label">{t(command.label)}</span>
                {reason && <span className="command-palette-reason">{reason}</span>}
                <span className="command-palette-category">{t(command.category)}</span>
                {keys && <kbd>{formatCombo(keys, language)}</kbd>}
              </li>
            );
          })}
        </ul>
      </div>
    </div>
  );
}
