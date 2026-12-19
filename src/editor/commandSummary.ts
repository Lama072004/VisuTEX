/**
 * Lesbare Kurzfassung für Chips unbekannter Befehle (R4): „Beschriftung: Wert1 · Wert2“ statt Code.
 * Die Zerlegung macht Rust (`parseInvocation`); Ergebnisse werden je Präambel zwischengespeichert.
 */
import { useEffect, useState } from "react";
import { api } from "../api";
import { summaryOf } from "../latex/commandForm";
import { getRuntime } from "../state/runtime";

const cache = new Map<string, string | null>();
const pending = new Map<string, Promise<string | null>>();
let cachedPreamble = "";
const LIMIT = 500;

function lookup(latex: string, preamble: string, t: (text: string) => string): Promise<string | null> {
  if (preamble !== cachedPreamble) {
    cache.clear();
    pending.clear();
    cachedPreamble = preamble;
  }
  if (cache.has(latex)) return Promise.resolve(cache.get(latex) ?? null);
  const running = pending.get(latex);
  if (running) return running;
  const promise = api
    .parseInvocation(latex, preamble, null)
    .then((parsed) => {
      const summary = parsed && parsed.invocation.spans.some((span) => span.present && span.index !== null) ? summaryOf(parsed, t) : null;
      if (cache.size >= LIMIT) cache.clear();
      cache.set(latex, summary);
      return summary;
    })
    .catch(() => null)
    .finally(() => pending.delete(latex));
  pending.set(latex, promise);
  return promise;
}

/** Kurzfassung oder null (noch unbekannt, nicht zerlegbar, keine Argumente). `latex = null` schaltet ab. */
export function useCommandSummary(latex: string | null, t: (text: string) => string): string | null {
  const preamble = getRuntime().customPreamble ?? "";
  const [summary, setSummary] = useState<string | null>(() => (latex !== null && preamble === cachedPreamble ? cache.get(latex) ?? null : null));
  useEffect(() => {
    if (latex === null) {
      setSummary(null);
      return;
    }
    let cancelled = false;
    void lookup(latex, preamble, t).then((value) => !cancelled && setSummary(value));
    return () => {
      cancelled = true;
    };
  }, [latex, preamble, t]);
  return latex === null ? null : summary;
}
