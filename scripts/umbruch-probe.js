// Regressionsprobe für den Seitenumbruch: nimmt nach mehreren Änderungen die Lage aller Abstandshalter auf.
// Vor und nach einem Umbau von `src/editor/pagination.ts` laufen lassen und die Ausgaben vergleichen:
//   node scripts/leistung.mjs --dist <ordner> --kopien 3 --drossel 1 --probe scripts/umbruch-probe.js
(async () => {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  for (let i = 0; i < 400 && !(document.querySelector(".ProseMirror")?.editor && document.querySelectorAll(".page-sheet").length > 1); i++) await sleep(100);
  const dom = document.querySelector(".ProseMirror");
  const editor = dom.editor;
  await sleep(4000);
  const snapshot = (name) => {
    const top = dom.getBoundingClientRect().top;
    const gaps = [...dom.querySelectorAll(".vtx-page-gap")].map((e) => {
      const rect = e.getBoundingClientRect();
      const kind = e.classList.contains("vtx-page-gap-inline") ? "i" : e.tagName === "TR" ? "r" : "b";
      return `${kind}:${Math.round(rect.top - top)}+${Math.round(rect.height)}`;
    });
    return { name, pages: editor.storage.pagination.pages.length, oversize: dom.querySelectorAll(".vtx-oversize").length, gaps: gaps.join(" ") };
  };
  const words = "Dieser Satz verlängert den Absatz, damit Zeilen und Seiten neu umbrochen werden müssen. ";
  const paragraphAt = (fraction) => {
    const limit = editor.state.doc.content.size * fraction;
    let found = -1;
    editor.state.doc.descendants((node, pos) => {
      if (found < 0 && pos >= limit && node.type.name === "paragraph" && node.content.size > 30) found = pos + 10;
      return found < 0;
    });
    return found;
  };
  const result = [snapshot("geladen")];
  for (const fraction of [0.05, 0.31, 0.52, 0.78]) {
    for (const times of [1, 6, 40]) {
      editor.commands.insertContentAt(paragraphAt(fraction), words.repeat(times));
      await sleep(700);
      result.push(snapshot(`+${times} bei ${fraction}`));
    }
    editor.commands.setTextSelection(paragraphAt(fraction));
    editor.commands.splitBlock();
    await sleep(700);
    result.push(snapshot(`geteilt bei ${fraction}`));
  }
  for (let i = 0; i < 6; i++) editor.commands.undo();
  await sleep(1200);
  result.push(snapshot("rückgängig"));
  return result;
})();
