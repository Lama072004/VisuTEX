/**
 * Platzverteilung im Menüband: Passt nicht alles in die Breite, werden Gruppen von rechts nach links zu einer
 * Schaltfläche mit Symbol und Gruppenname eingeklappt – so bleiben alle Namen lesbar. Reicht auch das nicht,
 * wandern die letzten Gruppen ins Menü „Weitere“.
 */
export type GroupSize = {
  full: number;
  collapsed: number;
  /** vor allen anderen einklappen (selten gebrauchte Gruppen links) */
  first?: boolean;
};

export type RibbonFit = {
  /** so viele Gruppen (von links) stehen im Menüband, der Rest unter „Weitere“ */
  visible: number;
  /** je Gruppe: eingeklappt? */
  collapsed: boolean[];
};

/** Einklappen lohnt sich erst ab dieser Ersparnis in Pixeln. */
const WORTH_IT = 40;

export function fitGroups(sizes: GroupSize[], width: number, gap = 4, moreWidth = 90): RibbonFit {
  const collapsed = sizes.map(() => false);
  let total = sizes.reduce((sum, size) => sum + size.full, 0) + gap * Math.max(0, sizes.length - 1);
  const order = sizes
    .map((size, index) => ({ index, size, saving: size.full - size.collapsed }))
    .filter((entry) => entry.saving >= WORTH_IT)
    .sort((a, b) => Number(b.size.first ?? false) - Number(a.size.first ?? false) || b.index - a.index);
  for (const { index, saving } of order) {
    if (total <= width) break;
    collapsed[index] = true;
    total -= saving;
  }
  if (total <= width) return { visible: sizes.length, collapsed };
  let used = 0;
  let visible = 0;
  for (const [index, size] of sizes.entries()) {
    used += (collapsed[index] ? size.collapsed : size.full) + gap;
    if (used > width - moreWidth && visible > 0) break;
    visible += 1;
  }
  return { visible, collapsed };
}
