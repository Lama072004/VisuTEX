/**
 * Nur relative Pfade im Projekt direkt über das Asset-Protokoll anzeigen: absolute Pfade
 * (`C:\…`, `/…`), Netzpfade (`\\rechner\…`, `//rechner/…`) und `file:`-Adressen löst allein
 * `resolve_image` in Rust auf (Netzpfad-Sperre, Prüfung „im Projektordner“, Größengrenze).
 */
export function isProjectRelativePath(path: string): boolean {
  return !/^\s*(?:[a-zA-Z]:|[\\/]|file:)/i.test(path);
}
