// Leistungsmessung der Oberfläche im Browser-Modus (`npm run dev`, Adresse mit `?kopien=10`).
// Läuft in der Seite (Entwicklerkonsole oder eingeschleust) und misst Start, Tippen und Scrollen.
(async () => {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const nextFrame = () => new Promise((r) => requestAnimationFrame(() => setTimeout(r, 0)));
  const quantile = (list, q) => [...list].sort((a, b) => a - b)[Math.min(list.length - 1, Math.floor(list.length * q))];
  const ms = (v) => Math.round(v);
  const out = {};
  const phase = async (name) => {
    window.__phase?.(name);
    await sleep(150);
  };

  for (let i = 0; i < 400 && !(document.querySelector(".ProseMirror")?.editor && document.querySelectorAll(".page-sheet").length > 1); i++) await sleep(100);
  out.startMs = ms(performance.now());
  const dom = document.querySelector(".ProseMirror");
  const editor = dom?.editor;
  if (!editor) return (document.title = "R kein Editor");
  await sleep(4000); // nachlaufende Aufgaben nach dem Laden abwarten
  out.seiten = document.querySelectorAll(".page-sheet").length;
  out.domKnoten = dom.querySelectorAll("*").length;

  // Längste Blockade des Hauptfadens in einem Zeitraum (Herzschlag alle 8 ms)
  const watch = () => {
    let last = performance.now();
    let worst = 0;
    let blocked = 0;
    const timer = setInterval(() => {
      const now = performance.now();
      const gap = now - last - 8;
      if (gap > worst) worst = gap;
      if (gap > 50) blocked += gap;
      last = now;
    }, 8);
    return () => {
      clearInterval(timer);
      return { laengsteMs: ms(worst), summeUeber50ms: ms(blocked) };
    };
  };

  await phase("");
  let start = performance.now();
  for (let i = 0; i < 5; i++) JSON.stringify(editor.getJSON());
  out.getJsonMs = ms((performance.now() - start) / 5);

  // Tippen in der Dokumentmitte
  let target = -1;
  const middle = editor.state.doc.content.size / 2;
  editor.state.doc.descendants((node, pos) => {
    if (target < 0 && pos > middle && node.type.name === "paragraph" && node.content.size > 40) target = pos + 20;
    return target < 0;
  });
  editor.commands.focus();
  editor.commands.setTextSelection(target);
  editor.commands.scrollIntoView();
  await sleep(1500);
  await phase("tippen");
  const keys = [];
  let stop = watch();
  for (let i = 0; i < 30; i++) {
    const t0 = performance.now();
    document.execCommand("insertText", false, i % 6 === 5 ? " " : "a");
    await nextFrame();
    keys.push(performance.now() - t0);
    await sleep(90);
  }
  out.tippenMedianMs = ms(quantile(keys, 0.5));
  out.tippenP95Ms = ms(quantile(keys, 0.95));
  out.waehrendTippen = stop();
  await phase("nachTippen");
  stop = watch();
  await sleep(5000);
  out.nachTippen = stop();
  await phase("");

  // Scrollen
  const scroller = document.querySelector(".document-scroller");
  scroller.scrollTop = 0;
  await sleep(500);
  await phase("scrollen");
  const frames = [];
  let last = performance.now();
  const end = last + 3000;
  let direction = 1;
  await new Promise((resolve) => {
    const step = (now) => {
      frames.push(now - last);
      last = now;
      if (scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 2) direction = -1;
      if (scroller.scrollTop <= 0) direction = 1;
      scroller.scrollTop += direction * 60;
      if (now < end) requestAnimationFrame(step);
      else resolve();
    };
    requestAnimationFrame(step);
  });
  await phase("");
  const seen = frames.slice(3);
  out.scrollFps = ms((1000 * seen.length) / seen.reduce((a, b) => a + b, 0));
  out.scrollP95Ms = ms(quantile(seen, 0.95));

  document.title = "R " + JSON.stringify(out);
  window.__leistung = out;
  return out;
})();
