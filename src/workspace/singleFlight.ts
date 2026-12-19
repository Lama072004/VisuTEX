/**
 * Höchstens ein Lauf zugleich (Kompilieren, Review 2 M4): wer während eines Laufs aufruft, bekommt das
 * Ergebnis des laufenden Laufs, statt einen zweiten zu starten. Die Sperre ist synchron (kein
 * React-Zustand), also auch für zwei Aufrufe im selben Takt wirksam.
 */
export type SingleFlight<T> = {
  /** Startet `run`, falls keiner läuft; sonst das Versprechen des laufenden Laufs. */
  call: (run: () => Promise<T>) => Promise<T>;
  isBusy: () => boolean;
};

export function createSingleFlight<T>(): SingleFlight<T> {
  let current: Promise<T> | null = null;
  return {
    call(run) {
      if (current) return current;
      const started = run().finally(() => {
        current = null;
      });
      current = started;
      return started;
    },
    isBusy: () => current !== null,
  };
}
