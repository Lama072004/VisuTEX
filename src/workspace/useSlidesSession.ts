// Folien-Editor im Arbeitsbereich: Sitzung mit lokaler Sicherung (`useSlidesSession`, oben im Workspace) und die
// Dateibefehle für Präsentationen (`useSlidesActions`, bei „Präsentationen“). Aus App.tsx ausgelagert; beide Hooks
// stehen an der bisherigen Stelle.
import { useCallback, useEffect, useRef, useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import { api, errorText } from "../api";
import type { BackstageView } from "../components/Backstage";
import type { DialogApi } from "../components/Dialogs";
import { newSlidesSession, normalizeDeck } from "../slides/model";
import type { SlideFileActions, SlidesSession } from "../slides/model";
import { SLIDES_RECOVERY_KEY } from "./windowContext";

export function useSlidesSession() {
  // Folien-Editor: Sitzung bleibt beim Schließen erhalten; ungespeicherte Änderungen
  // werden lokal gesichert (Wiederherstellung nach Absturz/Neustart).
  const [slidesOpen, setSlidesOpen] = useState(false);
  const [slidesSession, setSlidesSession] = useState<SlidesSession | null>(() => {
    try {
      const stored = JSON.parse(localStorage.getItem(SLIDES_RECOVERY_KEY) ?? "null") as SlidesSession | null;
      return stored ? { ...stored, deck: normalizeDeck(stored.deck), dirty: true } : null;
    } catch {
      return null;
    }
  });
  /** Hat dieses Fenster die Folien-Sicherung geschrieben? Nur dann darf es sie auch löschen
   *  (eine unlesbare, beim Start vorgefundene Sicherung bleibt liegen). */
  const slidesKeyWritten = useRef(false);
  useEffect(() => {
    const timer = window.setTimeout(() => {
      try {
        if (slidesSession?.dirty) {
          localStorage.setItem(SLIDES_RECOVERY_KEY, JSON.stringify(slidesSession));
          slidesKeyWritten.current = true;
        } else if (slidesSession || slidesKeyWritten.current) {
          localStorage.removeItem(SLIDES_RECOVERY_KEY);
          slidesKeyWritten.current = false;
        }
      } catch {
        // zu groß (eingebettete Bilder) – Wiederherstellung entfällt
      }
    }, 1500);
    return () => window.clearTimeout(timer);
  }, [slidesSession]);

  return { slidesOpen, setSlidesOpen, slidesSession, setSlidesSession, slidesKeyWritten };
}

export type SlidesActionsContext = {
  dialogs: DialogApi;
  t: (text: string) => string;
  slidesSession: SlidesSession | null;
  setSlidesSession: Dispatch<SetStateAction<SlidesSession | null>>;
  setSlidesOpen: Dispatch<SetStateAction<boolean>>;
  setBackstage: Dispatch<SetStateAction<BackstageView | null>>;
  rememberRecent: (path: string) => void;
};

export function useSlidesActions({ dialogs, t, slidesSession, setSlidesSession, setSlidesOpen, setBackstage, rememberRecent }: SlidesActionsContext) {
  /** Öffnet den Folien-Editor mit einer neuen bzw. der zuletzt bearbeiteten Präsentation. */
  const showSlides = useCallback(() => {
    setSlidesSession((value) => value ?? newSlidesSession());
    setSlidesOpen(true);
    setBackstage(null);
  }, []);

  const slidesRef = useRef(slidesSession);
  slidesRef.current = slidesSession;
  /** Dateibefehle des Folien-Editors (gesetzt, solange er angezeigt wird). */
  const slideActions = useRef<SlideFileActions | null>(null);
  /** Ungespeicherte Präsentation verwerfen? (nur wenn eine andere geladen werden soll) */
  const confirmDiscardSlides = useCallback(async () => {
    if (slideActions.current) return slideActions.current.confirmDiscard();
    if (!slidesRef.current?.dirty) return true;
    const answer = await dialogs.confirm({
      title: t("Präsentation"),
      message: t("Die Präsentation enthält ungespeicherte Änderungen. Verwerfen?"),
      confirmLabel: t("Verwerfen"),
      cancelLabel: t("Abbrechen"),
      danger: true,
    });
    return answer === true;
  }, [dialogs, t]);

  /** Setzt eine neue bzw. geöffnete Präsentation (im laufenden Editor ohne alten Rückgängig-Verlauf). */
  const replaceSlides = useCallback((next: SlidesSession) => {
    if (slideActions.current) slideActions.current.replace(next);
    else setSlidesSession(next);
    setSlidesOpen(true);
    setBackstage(null);
  }, []);

  const newPresentation = useCallback(
    async (layout: "title" | "blank" = "title") => {
      if (!(await confirmDiscardSlides())) return;
      replaceSlides(newSlidesSession(layout));
    },
    [confirmDiscardSlides, replaceSlides],
  );

  const openPresentation = useCallback(
    async (path: string) => {
      if (slidesRef.current?.path !== path && !(await confirmDiscardSlides())) return;
      try {
        const deck = normalizeDeck(await api.slidesLoad(path));
        replaceSlides({ deck, path, dirty: false });
        rememberRecent(path);
      } catch (error) {
        await dialogs.alert(t("Öffnen fehlgeschlagen"), errorText(error));
      }
    },
    [confirmDiscardSlides, dialogs, rememberRecent, replaceSlides, t],
  );

  /**
   * Beamer-Dokument (`.tex`) als Präsentation öffnen. `false`: keine Beamer-Datei mit Folien oder der Nutzer will sie
   * als Dokument öffnen – der Aufrufer öffnet sie dann wie jede `.tex`-Datei.
   */
  const openBeamerFile = useCallback(
    async (path: string): Promise<boolean> => {
      let deck;
      try {
        deck = await api.beamerProbe(path);
      } catch {
        return false;
      }
      if (!deck) return false;
      const answer = await dialogs.confirm({
        title: t("Beamer-Präsentation"),
        message: t("Diese Datei ist eine Beamer-Präsentation. Im Folien-Editor öffnen? Die Präambel und der Text zwischen den Folien bleiben unverändert erhalten."),
        confirmLabel: t("Im Folien-Editor öffnen"),
        cancelLabel: t("Als Dokument öffnen"),
      });
      if (answer !== true) return false;
      if (!(await confirmDiscardSlides())) return true;
      replaceSlides({ deck: normalizeDeck(deck), path: null, dirty: true });
      return true;
    },
    [confirmDiscardSlides, dialogs, replaceSlides, t],
  );

  return { showSlides, slidesRef, slideActions, newPresentation, openPresentation, openBeamerFile };
}
