/**
 * The face as a plate from an old anatomy book: the midsagittal section in iron-gall ink on
 * yellowed paper, each tissue shaded the way such plates were coloured by hand (muscle carmine,
 * cartilage blue-grey, bone left pale and cross-hatched, nervous tissue grey), the parts named in
 * Latin (Terminologia Anatomica). Only the look changes: the geometry is the same profile the
 * vector display draws, and the lines go through vector.ts with `ink.on`.
 */
import { INK, PAPER, type Pt } from "./vector.ts";

/** tissue washes, laid under the ink */
export const TISSUE = {
  flesh: "#d9a888",
  fat: "#e8d29a",
  air: "#f6efdd",
  grey: "#a99c88",
  white: "#efe7d3",
  muscle: "#b5432f",
  lip: "#c0675a",
  mucosa: "#c98a7c",
  cartilage: "#8ea3ad",
  nerve: "#b9ad93",
  tooth: "#f8f1df",
  bone: "#f3ead2",
} as const;

let sheet: HTMLCanvasElement | null = null;

/** The paper, in device pixels: toned, a little uneven, darker towards the edges, foxed here and there. */
export function paper(ctx: CanvasRenderingContext2D, W: number, H: number): void {
  if (!sheet || sheet.width !== W || sheet.height !== H) sheet = makeSheet(W, H);
  ctx.save();
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.globalCompositeOperation = "copy";
  ctx.drawImage(sheet, 0, 0);
  ctx.restore();
}

function makeSheet(W: number, H: number): HTMLCanvasElement {
  const c = document.createElement("canvas");
  c.width = W;
  c.height = H;
  const g = c.getContext("2d")!;
  g.fillStyle = PAPER;
  g.fillRect(0, 0, W, H);
  const rnd = seeded(7);
  // grain: a coarse noise, scaled up so it reads as the paper's fibre rather than pixel noise
  const nw = Math.max(1, Math.ceil(W / 3)), nh = Math.max(1, Math.ceil(H / 3));
  const n = document.createElement("canvas");
  n.width = nw;
  n.height = nh;
  const nc = n.getContext("2d")!;
  const img = nc.createImageData(nw, nh);
  for (let i = 0; i < nw * nh; i++) {
    const v = rnd();
    img.data[i * 4] = 90;
    img.data[i * 4 + 1] = 65;
    img.data[i * 4 + 2] = 30;
    img.data[i * 4 + 3] = Math.round(v * v * 34);
  }
  nc.putImageData(img, 0, 0);
  g.imageSmoothingEnabled = true;
  g.drawImage(n, 0, 0, W, H);
  // foxing: a few faint brown spots
  for (let i = 0; i < 14; i++) {
    const x = rnd() * W, y = rnd() * H, r = (6 + rnd() * 28) * (W / 900 + 0.4);
    const sp = g.createRadialGradient(x, y, 0, x, y, r);
    sp.addColorStop(0, `rgba(140, 95, 45, ${0.05 + rnd() * 0.07})`);
    sp.addColorStop(1, "rgba(140, 95, 45, 0)");
    g.fillStyle = sp;
    g.fillRect(x - r, y - r, 2 * r, 2 * r);
  }
  // age: the edges darker than the middle
  const v = g.createRadialGradient(W / 2, H / 2, Math.min(W, H) * 0.3, W / 2, H / 2, Math.hypot(W, H) * 0.6);
  v.addColorStop(0, "rgba(120, 80, 35, 0)");
  v.addColorStop(1, "rgba(120, 80, 35, 0.22)");
  g.fillStyle = v;
  g.fillRect(0, 0, W, H);
  return c;
}

/** a small fixed random sequence, so the paper and the stipple never shimmer */
function seeded(seed: number): () => number {
  let s = seed >>> 0 || 1;
  return () => {
    s ^= s << 13;
    s ^= s >>> 17;
    s ^= s << 5;
    return (s >>> 0) / 4294967296;
  };
}

/** a closed path through screen points */
export function shape(...parts: Pt[][]): Path2D {
  const p = new Path2D();
  for (const pts of parts) {
    if (pts.length < 3) continue;
    p.moveTo(pts[0][0], pts[0][1]);
    for (let i = 1; i < pts.length; i++) p.lineTo(pts[i][0], pts[i][1]);
    p.closePath();
  }
  return p;
}

export function bounds(...parts: Pt[][]): [number, number, number, number] {
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  for (const pts of parts)
    for (const [x, y] of pts) {
      x0 = Math.min(x0, x);
      y0 = Math.min(y0, y);
      x1 = Math.max(x1, x);
      y1 = Math.max(y1, y);
    }
  return [x0, y0, x1, y1];
}

/** a flat wash of colour inside a shape */
export function wash(ctx: CanvasRenderingContext2D, p: Path2D, color: string, alpha: number, rule: CanvasFillRule = "nonzero"): void {
  ctx.save();
  ctx.globalCompositeOperation = "source-over";
  ctx.globalAlpha = alpha;
  ctx.fillStyle = color;
  ctx.fill(p, rule);
  ctx.restore();
}

/**
 * Engraver's hatching inside a shape: parallel lines `gap` px apart at `angle` (radians), laid on
 * a grid fixed to the screen, so a moving shape slides under them like a mask and nothing flickers.
 */
export function hatch(ctx: CanvasRenderingContext2D, p: Path2D, box: [number, number, number, number], angle: number, gap: number, width: number, alpha: number, color: string = INK, rule: CanvasFillRule = "nonzero"): void {
  const [x0, y0, x1, y1] = box;
  if (!(x1 > x0 && y1 > y0)) return;
  const c = Math.cos(angle), s = Math.sin(angle);
  // the lines are u = const in a frame turned by `angle`; cover the box's extent in u and v
  const us = [x0 * -s + y0 * c, x1 * -s + y0 * c, x0 * -s + y1 * c, x1 * -s + y1 * c];
  const vs = [x0 * c + y0 * s, x1 * c + y0 * s, x0 * c + y1 * s, x1 * c + y1 * s];
  const u0 = Math.floor(Math.min(...us) / gap) * gap, u1 = Math.max(...us);
  const v0 = Math.min(...vs), v1 = Math.max(...vs);
  const lines = new Path2D();
  for (let u = u0; u <= u1; u += gap) {
    lines.moveTo(v0 * c - u * s, v0 * s + u * c);
    lines.lineTo(v1 * c - u * s, v1 * s + u * c);
  }
  ctx.save();
  ctx.clip(p, rule);
  ctx.globalCompositeOperation = "source-over";
  ctx.globalAlpha = alpha;
  ctx.strokeStyle = color;
  ctx.lineWidth = width;
  ctx.stroke(lines);
  ctx.restore();
}

/** stipple: dots on a jittered grid fixed to the screen, `gap` px apart */
export function stipple(ctx: CanvasRenderingContext2D, p: Path2D, box: [number, number, number, number], gap: number, r: number, alpha: number, color: string = INK, rule: CanvasFillRule = "nonzero"): void {
  const [x0, y0, x1, y1] = box;
  if (!(x1 > x0 && y1 > y0)) return;
  const dots = new Path2D();
  for (let gy = Math.floor(y0 / gap); gy * gap <= y1; gy++)
    for (let gx = Math.floor(x0 / gap); gx * gap <= x1; gx++) {
      const h = hash(gx, gy);
      const x = (gx + (h & 255) / 255) * gap, y = (gy + ((h >>> 8) & 255) / 255) * gap;
      const rr = r * (0.6 + ((h >>> 16) & 255) / 400);
      dots.moveTo(x + rr, y);
      dots.arc(x, y, rr, 0, Math.PI * 2);
    }
  ctx.save();
  ctx.clip(p, rule);
  ctx.globalCompositeOperation = "source-over";
  ctx.globalAlpha = alpha;
  ctx.fillStyle = color;
  ctx.fill(dots);
  ctx.restore();
}

function hash(x: number, y: number): number {
  let h = (x * 374761393 + y * 668265263) | 0;
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  return (h ^ (h >>> 16)) >>> 0;
}

/** cancellous bone: small irregular rings on a jittered grid fixed to the screen (the trabeculae of a cut bone) */
export function spongy(ctx: CanvasRenderingContext2D, p: Path2D, box: [number, number, number, number], gap: number, alpha: number, color: string = INK, rule: CanvasFillRule = "nonzero"): void {
  const [x0, y0, x1, y1] = box;
  if (!(x1 > x0 && y1 > y0)) return;
  const rings = new Path2D();
  for (let gy = Math.floor(y0 / gap); gy * gap <= y1; gy++)
    for (let gx = Math.floor(x0 / gap); gx * gap <= x1; gx++) {
      const h = hash(gx * 7 + 3, gy * 13 + 1);
      const x = (gx + (h & 255) / 255) * gap, y = (gy + ((h >>> 8) & 255) / 255) * gap;
      const rx = gap * (0.22 + ((h >>> 16) & 255) / 900), ry = rx * (0.6 + ((h >>> 24) & 255) / 600);
      rings.moveTo(x + rx, y);
      rings.ellipse(x, y, rx, ry, ((h >>> 4) & 255) / 40, 0, Math.PI * 2);
    }
  ctx.save();
  ctx.clip(p, rule);
  ctx.globalCompositeOperation = "source-over";
  ctx.globalAlpha = alpha;
  ctx.strokeStyle = color;
  ctx.lineWidth = 0.6;
  ctx.stroke(rings);
  ctx.restore();
}
