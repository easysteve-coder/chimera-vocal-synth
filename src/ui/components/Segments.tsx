/**
 * A 16-segment LED readout (the plate's look): each character a cell of sixteen bars, the unlit ones
 * faintly visible as on a real display, a decimal point sharing the cell before it. Cells have one
 * width, so a value's width depends only on how many characters it has (segWidth).
 */

// a cell is 10 x 16 units: corners at x 1 / 9, y 1 / 8 / 15, centre x 5
const BARS: Record<string, [number, number, number, number]> = {
  a1: [1.9, 1, 4.3, 1],
  a2: [5.7, 1, 8.1, 1],
  b: [9, 1.9, 9, 7.1],
  c: [9, 8.9, 9, 14.1],
  d2: [5.7, 15, 8.1, 15],
  d1: [1.9, 15, 4.3, 15],
  e: [1, 8.9, 1, 14.1],
  f: [1, 1.9, 1, 7.1],
  g1: [1.9, 8, 4.3, 8],
  g2: [5.7, 8, 8.1, 8],
  h: [2.1, 2.4, 4.2, 6.6],
  i: [5, 1.9, 5, 7.1],
  j: [7.9, 2.4, 5.8, 6.6],
  k: [5.8, 9.4, 7.9, 13.6],
  l: [5, 8.9, 5, 14.1],
  m: [4.2, 9.4, 2.1, 13.6],
};
const ALL = Object.keys(BARS);

const O = "a1 a2 b c d1 d2 e f";
const GLYPHS: Record<string, string> = {
  "0": `${O} j m`,
  "1": "j b c",
  "2": "a1 a2 b g1 g2 e d1 d2",
  "3": "a1 a2 b g2 c d1 d2",
  "4": "f g1 g2 b c",
  "5": "a1 a2 f g1 g2 c d1 d2",
  "6": "a1 a2 f e d1 d2 c g1 g2",
  "7": "a1 a2 b c",
  "8": `${O} g1 g2`,
  "9": "a1 a2 b c d1 d2 f g1 g2",
  "-": "g1 g2",
  "−": "g1 g2",
  "+": "g1 g2 i l",
  "/": "j m",
  "=": "g1 g2 d1 d2",
  "_": "d1 d2",
  "'": "i",
  "%": "a1 f g1 i j m l g2 c d2",
  "#": "b c g1 g2 i l d1 d2",
  "♯": "b c g1 g2 i l d1 d2",
  "♭": "e f g1 d1 l",
  "×": "h j k m",
  A: "a1 a2 b c e f g1 g2",
  B: "a1 a2 b c d1 d2 g2 i l",
  C: "a1 a2 f e d1 d2",
  D: "a1 a2 b c d1 d2 i l",
  E: "a1 a2 f e d1 d2 g1",
  F: "a1 a2 f e g1",
  G: "a1 a2 f e d1 d2 c g2",
  H: "f e b c g1 g2",
  I: "a1 a2 i l d1 d2",
  J: "b c d1 d2 e",
  K: "f e g1 j k",
  L: "f e d1 d2",
  M: "f e b c h j",
  N: "f e b c h k",
  O,
  P: "a1 a2 b f e g1 g2",
  Q: `${O} k`,
  R: "a1 a2 b f e g1 g2 k",
  S: "a1 a2 f g1 g2 c d1 d2",
  T: "a1 a2 i l",
  U: "f e d1 d2 c b",
  V: "f e m j",
  W: "f e b c m k",
  X: "h j k m",
  Y: "h j l",
  Z: "a1 a2 j m d1 d2",
};

/** a cell's advance, in units of a 16-unit-high cell */
const ADVANCE = 12;
const isPoint = (ch: string) => ch === "." || ch === ",";

/** the cells of a string: each character with the decimal point that follows it */
function cells(text: string): { ch: string; dot: boolean }[] {
  const out: { ch: string; dot: boolean }[] = [];
  for (const ch of text.toUpperCase()) {
    if (isPoint(ch) && out.length && !out[out.length - 1].dot) out[out.length - 1].dot = true;
    else out.push({ ch: isPoint(ch) ? " " : ch, dot: isPoint(ch) });
  }
  return out;
}

/** the width a string takes at `height` px */
export function segWidth(text: string, height: number): number {
  return (Math.max(1, cells(text).length) * ADVANCE * height) / 16;
}

export function Segments(props: { text: string; height: number; className?: string }) {
  const cs = cells(props.text);
  const n = Math.max(1, cs.length);
  const w = n * ADVANCE;
  return (
    <svg className={`segments${props.className ? ` ${props.className}` : ""}`} width={segWidth(props.text, props.height)} height={props.height} viewBox={`-0.5 -0.5 ${w} 17`} aria-hidden="true">
      <g transform="skewX(-7) translate(1.6 0)">
        {cs.map(({ ch, dot }, i) => {
          const on = new Set((GLYPHS[ch] ?? "").split(" ").filter(Boolean));
          return (
            <g key={i} transform={`translate(${i * ADVANCE} 0)`}>
              {ALL.map((s) => {
                const [x1, y1, x2, y2] = BARS[s];
                return <line key={s} className={on.has(s) ? "seg-on" : "seg-off"} x1={x1} y1={y1} x2={x2} y2={y2} />;
              })}
              <circle className={dot ? "seg-on" : "seg-off"} cx={10.6} cy={15} r={0.75} />
            </g>
          );
        })}
      </g>
    </svg>
  );
}
