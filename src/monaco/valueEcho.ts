/**
 * Unterscheidet eigene, verspätet zurückkommende Texte von echten Änderungen der App.
 *
 * Die Code-Ansicht meldet jede Eingabe an die App und bekommt den Text als `value` zurück. Ist der Rechner
 * ausgelastet, wurde inzwischen weitergetippt: `value` ist dann ein älterer Stand des eigenen Texts. Ihn in den
 * Editor zu schreiben, würde Zeichen löschen oder verdrehen (P-022).
 */
export class ValueEcho {
  /** Gemeldete Texte, die noch nicht zurückgekommen sind (ältester zuerst). */
  private sent: string[] = [];

  /** Der Editor hat `text` an die App gemeldet. */
  report(text: string): void {
    this.sent.push(text);
  }

  /** Muss `value` in den Editor geschrieben werden (Text des Editors: `current`)? */
  isForeign(value: string, current: string): boolean {
    const index = this.sent.lastIndexOf(value);
    if (index >= 0) {
      // React fasst Änderungen zusammen: ältere Meldungen kommen nicht mehr einzeln zurück
      this.sent.splice(0, index + 1);
      return false;
    }
    // Text von außen (Datei geladen, Version wiederhergestellt): offene Meldungen sind damit überholt
    this.sent = [];
    return value !== current;
  }
}
