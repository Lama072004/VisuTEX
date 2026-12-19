/**
 * Textfarbe zur Akzentfarbe: gleicher Farbton, aber so weit aufgehellt (dunkle Oberfläche) bzw. abgedunkelt
 * (helle Oberfläche), dass der Text auf dem Hintergrund mindestens das WCAG-Verhältnis 4,5 : 1 erreicht.
 * Die Akzentfarbe selbst bleibt für Flächen und Rahmen unverändert.
 */

type Rgb = [number, number, number];

const channel = (value: number) => {
  const v = value / 255;
  return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
};

export function luminance([red, green, blue]: Rgb): number {
  return 0.2126 * channel(red) + 0.7152 * channel(green) + 0.0722 * channel(blue);
}

export function contrastRatio(first: Rgb, second: Rgb): number {
  const [a, b] = [luminance(first), luminance(second)];
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
}

export function parseHex(hex: string): Rgb | null {
  if (!/^#[0-9a-f]{6}$/i.test(hex)) return null;
  return [1, 3, 5].map((offset) => parseInt(hex.slice(offset, offset + 2), 16)) as Rgb;
}

/** Akzentfarbe als Textfarbe auf `background` (Hex `#rrggbb`), mindestens `minimum` : 1. */
export function accentTextColor(accent: Rgb, background: Rgb, minimum = 4.5): string {
  const toward: Rgb = luminance(background) < 0.5 ? [255, 255, 255] : [0, 0, 0];
  for (let step = 0; step <= 20; step += 1) {
    const mix = step / 20;
    const color = accent.map((value, index) => Math.round(value + (toward[index] - value) * mix)) as Rgb;
    if (contrastRatio(color, background) >= minimum) return `rgb(${color.join(", ")})`;
  }
  return `rgb(${toward.join(", ")})`;
}
