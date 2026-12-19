// Wortziel und Tagesfortschritt je Dokument (nur lokal gespeichert).

export type WordGoal = {
  /** Zielwortzahl (0: keins) */
  goal: number;
  /** Tag der Messung (JJJJ-MM-TT) */
  day: string;
  /** Wörter zu Beginn dieses Tages */
  start: number;
};

/** Stand für heute fortschreiben; liefert auch den Zuwachs seit Tagesbeginn. */
export function progress(stored: Partial<WordGoal> | null, words: number, today: string): { state: WordGoal; today: number } {
  const goal = Math.max(0, Math.round(Number(stored?.goal) || 0));
  const start = stored?.day === today && Number.isFinite(stored.start) ? Number(stored.start) : words;
  return { state: { goal, day: today, start }, today: words - start };
}

export function dayOf(date: Date): string {
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

const key = (document: string) => `visutex-wortziel:${document}`;

export function loadGoal(document: string): Partial<WordGoal> | null {
  try {
    return JSON.parse(localStorage.getItem(key(document)) ?? "null") as Partial<WordGoal> | null;
  } catch {
    return null;
  }
}

export function saveGoal(document: string, state: WordGoal): void {
  localStorage.setItem(key(document), JSON.stringify(state));
}
