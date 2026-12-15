/**
 * A head's own shape, measured from one person (an MRI and photos, made into these numbers by a tool
 * outside this repository): the outline in the midline and the sections' proportions by height, in
 * place of the template's tables (anatomy3d.ts WIDTH, WIDEST, PLANE and the superellipse exponents;
 * profile.ts's face, cranium and front of the neck). Only the shape: colours and tissues stay drawn.
 *
 * It is the user's own data, so it is never in the repository: built in from personal/head-form.json
 * (gitignored, vite.config.ts) when that file is there, worn once "My head" is switched on, or dropped onto the page as a JSON file and kept
 * in this browser's storage (which wins). Worn only by the adult male body (the frame it was measured in).
 */
declare const __BUILTIN_HEAD__: string | null | undefined;
import { bodyWeights, type BodyMix } from "../body.ts";
// the default heads: Blender Studio's Human Base Meshes, the realistic man and woman (one topology) and
// the woman in a child's proportions (CC0, blender.org), cut into rings and kept as a skin mesh by
// tools/head/hbm-head.py, in template cm
import maleHead from "./heads/male.json";
import femaleHead from "./heads/female.json";
import childHead from "./heads/child.json";
import headMesh from "./heads/mesh.json";

/** [x, y] in body cm (male: x forward, y up, the glottis at 0, 0) */
export type Pt = [number, number];
/** [y, value] rows by height, rising */
export type Rows = [number, number][];

/** version 2: the measured skin itself, half-rings by height (polar about x = cx, z = 0: r per angle
 *  from the back's midline (0) to the front's (pi), evenly), and over the mouth the lip-free base */
export interface HeadRings {
  y0: number;
  dy: number;
  cx: number;
  r: number[][];
  /** rows by their height (key: y as written) */
  bare: Record<string, number[]>;
}
/** a thin-plate spline (template body cm -> this head's): the template's cranial contents carried in */
export interface HeadWarp {
  centers: Pt[];
  w: Pt[];
  /** affine part: [a0, ax, ay] for x and y as rows [[a0x, a0y], [axx, axy], [ayx, ayy]] */
  a: Pt[];
}

export interface HeadForm {
  version: 1 | 2;
  /** the front of the neck and the chin, from the neck's lower edge up to the lower lip's outer end */
  neckFront: Pt[];
  /** from the upper lip's outer end over the nose and forehead to the front of the crown */
  face: Pt[];
  /** over the crown and down the back of the head and neck */
  cranium: Pt[];
  /** half-width */
  width: Rows;
  /** where the section is widest, as a fraction from the back to the face */
  widest: Rows;
  /** the face's surface beside the midline feature (x) */
  plane: Rows;
  /** superellipse exponents of the sections' front and back halves */
  pf: Rows;
  pb: Rows;
  /** the eye's centre (the template's moved with the face) */
  eye: Pt;
  /** the cranial vault's growth about the anterior skull base: backwards (from the neck up), upwards,
   *  and backwards over the vault (above the skull base) */
  grow: [number, number, number];
  /** version 2 */
  rings?: HeadRings;
  warp?: HeadWarp;
  /** the eyes' distance from the midline */
  eyeZ?: number;
  /** a blend's warp (headFormFor): in place of `warp`'s spline */
  warpFn?: (x: number, y: number) => [number, number];
  /** the default heads' skin as a mesh (the shaded skin; the rings stay for the lines and the rig):
   *  vertex positions (x, y, z) and their triangles, shared by every default head */
  mesh?: { pos: Float32Array; tris: Uint16Array };
  /** the eyeball's radius (the default heads': the source's own eyes) */
  eyeR?: number;
  /** the mesh's ear in the side view: x0, x1, y0, y1 (where the plate's ear lines go) */
  ear?: [number, number, number, number];
}

const KEY = "chimera.headForm", ON = "chimera.headForm.on";
let current: HeadForm | null = null;
/** kept but not worn (the template's head shown instead): the default, until "My head" is switched on */
let off = true;
let rev = 0;
const listeners = new Set<() => void>();

const finite = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);
const MAX_POINTS = 400;
const pts = (v: unknown, min: number): v is Pt[] => Array.isArray(v) && v.length >= min && v.length <= MAX_POINTS && v.every((p) => Array.isArray(p) && p.length === 2 && finite(p[0]) && finite(p[1]) && Math.abs(p[0]) < 40 && Math.abs(p[1]) < 40);
const rows = (v: unknown, lo: number, hi: number): v is Rows => pts(v, 2) && (v as Rows).every(([, b], i, a) => b >= lo && b <= hi && (i === 0 || a[i - 1][0] < a[i][0]));

/** the form in a JSON text, or null when it isn't one (or not a sound one) */
export function parseHeadForm(text: string): HeadForm | null {
  let o: Record<string, unknown>;
  try {
    o = JSON.parse(text) as Record<string, unknown>;
  } catch {
    return null;
  }
  if (!o || (o.version !== 1 && o.version !== 2)) return null;
  if (!pts(o.neckFront, 4) || !pts(o.face, 4) || !pts(o.cranium, 4)) return null;
  if (!pts([o.eye], 1) || !Array.isArray(o.grow) || o.grow.length !== 3 || !o.grow.every((g) => finite(g) && g >= 0 && g <= 1)) return null;
  if (!rows(o.width, 0.2, 15) || !rows(o.widest, 0, 1) || !rows(o.plane, -20, 20) || !rows(o.pf, 1.2, 6) || !rows(o.pb, 1.2, 6)) return null;
  const f = o as unknown as HeadForm;
  // the outline must run upwards in front and downwards behind, the crown above the face
  const up = (p: Pt[]) => p[p.length - 1][1] > p[0][1];
  if (!up(f.neckFront) || !up(f.face) || up(f.cranium)) return null;
  // it must meet the frame's lips (the lower lip's and upper lip's outer ends at rest), reach down past
  // the mouth's rows to the neck in front and behind, and keep its eye, face plane and growth sane
  const near = (p: Pt, x: number, y: number) => Math.hypot(p[0] - x, p[1] - y) < 1.0;
  const last = (p: Pt[]) => p[p.length - 1];
  if (!near(last(f.neckFront), 6.61, 5.6) || !near(f.face[0], 6.86, 10.4)) return null;
  if (f.neckFront[0][1] > -3 || last(f.cranium)[1] > -3 || Math.hypot(f.cranium[0][0] - last(f.face)[0], f.cranium[0][1] - last(f.face)[1]) > 6) return null;
  const [ex, ey] = f.eye;
  if (ex < 1 || ex > 10 || ey < 11 || ey > 19) return null;
  if (f.plane.some(([, x]) => x < 2 || x > 12) || f.grow[2] > f.grow[0] + 1e-9) return null;
  const base: HeadForm = { version: 1, neckFront: f.neckFront, face: f.face, cranium: f.cranium, width: f.width, widest: f.widest, plane: f.plane, pf: f.pf, pb: f.pb, eye: f.eye, grow: [f.grow[0], f.grow[1], f.grow[2]] };
  if (o.version === 1) return base;
  const rings = checkRings(o.rings), warp = checkWarp(o.warp);
  if (!rings || !warp || !finite(o.eyeZ) || (o.eyeZ as number) < 1 || (o.eyeZ as number) > 6) return null;
  return { ...base, version: 2, rings, warp, eyeZ: o.eyeZ as number };
}

/** the form built in, if any (vite's define; absent under tests) */
const BUILTIN: HeadForm | null = typeof __BUILTIN_HEAD__ === "string" ? parseHeadForm(__BUILTIN_HEAD__) : null;

// (declared, not a const: the built-in form is parsed while this module loads)
function numRow(v: unknown, n: number, lo: number, hi: number): v is number[] {
  return Array.isArray(v) && v.length === n && v.every((x) => finite(x) && x >= lo && x <= hi);
}

function checkRings(v: unknown): HeadRings | null {
  const o = v as HeadRings | undefined;
  if (!o || !finite(o.y0) || !finite(o.dy) || o.dy < 0.05 || o.dy > 2 || !finite(o.cx) || Math.abs(o.cx) > 20) return null;
  if (!Array.isArray(o.r) || o.r.length < 8 || o.r.length > MAX_POINTS) return null;
  const na = Array.isArray(o.r[0]) ? o.r[0].length : 0;
  if (na < 16 || na > 400 || !o.r.every((row) => numRow(row, na, 0, 25))) return null;
  // its heights span a head (the neck's foot to above the eyes at least), its middle rows are rings
  const top = o.y0 + o.dy * (o.r.length - 1);
  if (o.y0 < -10 || o.y0 > 2 || top < 15 || top > 32) return null;
  const inner = o.r.slice(2, -2);
  if (!inner.every((row) => Math.max(...row) > 1 && row.filter((x) => x < 0.2).length < row.length / 4)) return null;
  if (!o.bare || typeof o.bare !== "object" || Object.keys(o.bare).length > o.r.length) return null;
  for (const [k, row] of Object.entries(o.bare)) {
    const i = (Number(k) - o.y0) / o.dy;
    if (!Number.isFinite(i) || Math.abs(i - Math.round(i)) > 0.25 || i < 0 || i > o.r.length - 1 || !numRow(row, na, 0, 25)) return null;
  }
  return { y0: o.y0, dy: o.dy, cx: o.cx, r: o.r, bare: o.bare };
}

function checkWarp(v: unknown): HeadWarp | null {
  const o = v as HeadWarp | undefined;
  if (!o || !pts(o.centers, 3) || !Array.isArray(o.w) || o.w.length !== o.centers.length || !o.w.every((p) => Array.isArray(p) && p.length === 2 && finite(p[0]) && finite(p[1]))) return null;
  if (!Array.isArray(o.a) || o.a.length !== 3 || !o.a.every((p) => Array.isArray(p) && p.length === 2 && finite(p[0]) && finite(p[1]))) return null;
  const w: HeadWarp = { centers: o.centers, w: o.w, a: o.a };
  // over the head's range it must give finite points near where they went in (a warp, not a jump; a
  // child's vault, larger for its face than the template's, moves its back by up to ~10 cm)
  const f = warpOf({ warp: w } as HeadForm)!;
  for (let x = -14; x <= 10; x += 3)
    for (let y = -4; y <= 25; y += 3) {
      const [X, Y] = f(x, y);
      if (!finite(X) || !finite(Y) || Math.hypot(X - x, Y - y) > 12) return null;
    }
  return w;
}

/** the warp of a version-2 form as a function (template body cm -> this head's) */
export function warpOf(f: HeadForm): ((x: number, y: number) => [number, number]) | null {
  if (f.warpFn) return f.warpFn;
  const w = f.warp;
  if (!w) return null;
  return (x, y) => {
    let X = w.a[0][0] + w.a[1][0] * x + w.a[2][0] * y, Y = w.a[0][1] + w.a[1][1] * x + w.a[2][1] * y;
    for (let i = 0; i < w.centers.length; i++) {
      const r = Math.hypot(x - w.centers[i][0], y - w.centers[i][1]);
      if (r <= 0) continue;
      const u = r * r * Math.log(r);
      X += u * w.w[i][0];
      Y += u * w.w[i][1];
    }
    return [X, Y];
  };
}

function load(): void {
  try {
    const t = localStorage.getItem(KEY);
    current = (t ? parseHeadForm(t) : null) ?? BUILTIN;
    off = localStorage.getItem(ON) !== "1";
  } catch {
    current = BUILTIN;
  }
}
load();

/** the form kept (worn or not) */
export function headForm(): HeadForm | null {
  return current;
}

export function headFormWorn(): boolean {
  return !!current && !off;
}

/** wear the kept form, or the template's head instead (the form stays kept) */
export function wearHeadForm(on: boolean): void {
  off = !on;
  rev++;
  try {
    if (off) localStorage.removeItem(ON);
    else localStorage.setItem(ON, "1");
  } catch {
    // no storage: for this page only
  }
  for (const l of listeners) l();
}

/** changes with every new form (shapes built from one are cached by it) */
export function headFormRev(): number {
  return rev;
}

/** what a head is built for: the body's mix, its scale and the pharynx's share (profile.ts bodyPoint) */
export interface HeadBody {
  body: BodyMix;
  tract: { scale: number };
  bodyParams: { pharynx: number };
}

function fromBase64(b64: string): Uint8Array {
  const bin = atob(b64), out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}
/** the shared triangles (little-endian uint16, every index below the vertex count) */
const MESH_TRIS = (() => {
  try {
    const m = headMesh as { n: number; tris: string }, b = fromBase64(m.tris), dv = new DataView(b.buffer);
    const t = new Uint16Array(b.length / 2);
    for (let i = 0; i < t.length; i++) {
      t[i] = dv.getUint16(2 * i, true);
      if (t[i] >= m.n) return null;
    }
    return t.length % 3 === 0 ? { n: m.n, tris: t } : null;
  } catch {
    return null;
  }
})();
/** a default head's vertex positions (little-endian int16, hundredths of a cm), or none */
function meshOf(o: unknown): HeadForm["mesh"] | undefined {
  const s = (o as { mesh?: unknown }).mesh;
  if (!MESH_TRIS || typeof s !== "string") return undefined;
  const b = fromBase64(s), dv = new DataView(b.buffer);
  if (b.length !== 6 * MESH_TRIS.n) return undefined;
  const pos = new Float32Array(3 * MESH_TRIS.n);
  for (let i = 0; i < pos.length; i++) pos[i] = dv.getInt16(2 * i, true) / 100;
  return { pos, tris: MESH_TRIS.tris };
}
const DEFAULTS = (() => {
  const p = (o: unknown): HeadForm | null => {
    const f = parseHeadForm(JSON.stringify({ ...(o as object), mesh: undefined }));
    if (!f) return null;
    const r = (o as { eyeR?: unknown }).eyeR;
    const e = (o as { ear?: unknown }).ear;
    const ear = Array.isArray(e) && e.length === 4 && e.every(finite) && e[1] > e[0] && e[3] > e[2] ? (e as HeadForm["ear"]) : undefined;
    return { ...f, mesh: meshOf(o), eyeR: finite(r) && r > 0.5 && r < 2 ? r : undefined, ear };
  };
  const male = p(maleHead), female = p(femaleHead), child = p(childHead);
  return male?.rings && female?.rings && child?.rings ? { male, female, child } : null;
})();
/** set when a default head couldn't be built: the template's head from then on */
let defaultsOff = false;
export function dropDefaultHeads(): void {
  defaultsOff = true;
  rev++;
  for (const l of listeners) l();
}

let blended: { key: string; form: HeadForm | null } | null = null;
/**
 * The head for a body: the worn form as it is for the adult male (and only there: a measured head
 * isn't made to be stretched into a woman's or a child's); else the default heads blended by the
 * body's mix (bodyWeights, as the voice mixes them) and set into the body's cm.
 */
export function headFormFor(m: HeadBody): HeadForm | null {
  const worn = current && !off ? current : null;
  const w = Object.fromEntries(bodyWeights(m.body)) as Record<"male" | "female" | "child", number>;
  if (worn && w.male === 1) return worn;
  if (!DEFAULTS || defaultsOff) return null;
  const k = m.tract.scale, ph = m.bodyParams.pharynx;
  const key = `${w.male},${w.female},${w.child},${k},${ph},${rev}`;
  if (blended?.key !== key) {
    let form: HeadForm | null = null;
    try {
      form = blendHeads([[DEFAULTS.male, w.male], [DEFAULTS.female, w.female], [DEFAULTS.child, w.child]], k, ph);
    } catch {
      form = null;
    }
    blended = { key, form };
  }
  return blended.form;
}

/** a ring's radii about another axis (cx) and with na angles: re-cast from its outline */
function recentre(r: number[], cx0: number, cx: number, na: number): number[] {
  const n = r.length, xs: number[] = [], zs: number[] = [];
  for (let j = 0; j < n; j++) {
    const ph = (j / (n - 1)) * Math.PI;
    xs.push(cx0 - r[j] * Math.cos(ph));
    zs.push(r[j] * Math.sin(ph));
  }
  const out: number[] = [];
  for (let j = 0; j < na; j++) {
    const ph = (j / (na - 1)) * Math.PI, dx = -Math.cos(ph), dz = Math.sin(ph);
    let best = 0;
    for (let i = 0; i < n - 1; i++) {
      const ex = xs[i + 1] - xs[i], ez = zs[i + 1] - zs[i];
      const det = dx * -ez - dz * -ex;
      if (Math.abs(det) < 1e-12) continue;
      const ax = xs[i] - cx, az = zs[i];
      const s = (ax * -ez - az * -ex) / det, u = (dx * az - dz * ax) / det;
      if (s > best && u >= -1e-9 && u <= 1 + 1e-9) best = s;
    }
    out.push(best);
  }
  return out;
}

type Part = { g: HeadRings; bare: (number[] | undefined)[]; top: number; w: number; f: HeadForm };
function ringAtY(p: Part, Y: number): { r: number[]; b: number[] | undefined } {
  const u = Math.max(0, Math.min(p.g.r.length - 1.0001, (Y - p.g.y0) / p.g.dy)), i = Math.floor(u), t = u - i;
  const a = p.g.r[i], b = p.g.r[i + 1];
  const r = a.map((v, j) => v + (b[j] - v) * t);
  const ba = p.bare[i], bb = p.bare[i + 1];
  return { r, b: ba || bb ? (ba ?? a).map((v, j) => v + ((bb ?? b)[j] - v) * t) : undefined };
}

/** forms (template cm, version 2) blended by weight into one in a body's cm (scale k, pharynx ph) */
export function blendHeads(list: [HeadForm, number][], k: number, ph: number): HeadForm | null {
  const live = list.filter(([f, w]) => w > 1e-6 && f.rings);
  const sum = live.reduce((a, [, w]) => a + w, 0);
  if (!live.length || sum <= 0) return null;
  const na = live[0][0].rings!.r[0].length, cx = live[0][0].rings!.cx;
  const parts: Part[] = live.map(([f, w]) => {
    const g0 = f.rings!;
    const same = g0.cx === cx && g0.r[0].length === na;
    const fix = (r: number[]) => (same ? r : recentre(r, g0.cx, cx, na));
    const g: HeadRings = { ...g0, cx, r: g0.r.map(fix), bare: {} };
    const bare = g0.r.map((_, i) => {
      const key = Object.keys(g0.bare).find((q) => Math.abs(Number(q) - (g0.y0 + i * g0.dy)) < g0.dy / 4);
      return key ? fix(g0.bare[key]) : undefined;
    });
    return { g, bare, top: g.y0 + g.dy * (g.r.length - 1), w: w / sum, f };
  });
  const By = (Y: number) => (Y >= 7 ? Y : 7 - (7 - Y) * ph) * k;
  const unBy = (y: number) => (y / k >= 7 ? y / k : 7 - (7 - y / k) / ph);
  const B = (x: number, Y: number): Pt => [x * k, By(Y)];
  // heights: the face's as they are; over the skull base (13) each vault stretched to the blend's top
  const T = parts.reduce((a, p) => a + p.w * p.top, 0);
  const y0 = Math.max(...parts.map((p) => p.g.y0));
  const local = (Y: number, top: number) => (Y <= 13 ? Y : 13 + ((Y - 13) * (top - 13)) / (T - 13));
  const dy = 0.25 * k, yb0 = By(y0), n = Math.floor((By(T) - yb0) / dy + 1e-6) + 1;
  const r: number[][] = [], bare: Record<string, number[]> = {};
  for (let j = 0; j < n; j++) {
    const yb = yb0 + j * dy, Y = unBy(yb);
    const row = new Array(na).fill(0), brow = new Array(na).fill(0);
    let anyBare = false;
    for (const p of parts) {
      const q = ringAtY(p, local(Y, p.top));
      if (q.b) anyBare = true;
      for (let i = 0; i < na; i++) {
        row[i] += p.w * q.r[i] * k;
        brow[i] += p.w * (q.b ?? q.r)[i] * k;
      }
    }
    r.push(row);
    if (anyBare) bare[yb.toFixed(4)] = brow;
  }
  const rings: HeadRings = { y0: yb0, dy, cx: cx * k, r, bare };
  // the midline outline from the rings, pinned to the template's lip ends (the frame's lips go on there)
  const tpl = DEFAULTS?.male ?? live[0][0];
  const ll = B(...tpl.neckFront[tpl.neckFront.length - 1]), ul = B(...tpl.face[0]);
  const front = (j: number): Pt => [rings.cx + r[j][na - 1], yb0 + j * dy];
  const back = (j: number): Pt => [rings.cx - r[j][0], yb0 + j * dy];
  const thin = (a: Pt[], step: number): Pt[] => {
    const out = [a[0]];
    for (let i = 1; i < a.length - 1; i++) if (Math.hypot(a[i][0] - out[out.length - 1][0], a[i][1] - out[out.length - 1][1]) >= step) out.push(a[i]);
    out.push(a[a.length - 1]);
    return out;
  };
  const idx = [...Array(n).keys()];
  const neckFront = thin([...idx.filter((j) => yb0 + j * dy < ll[1] - 0.15 * k).map(front), ll], 0.35 * k);
  const face = thin([ul, ...idx.filter((j) => yb0 + j * dy > ul[1] + 0.15 * k).map(front)], 0.3 * k);
  const crownY = yb0 + (n - 1) * dy;
  const cranium = thin([[(front(n - 1)[0] + back(n - 1)[0]) / 2, crownY + 0.15 * k], ...idx.slice().reverse().map(back)], 0.45 * k);
  // the eyes and the warp blended in template cm, then set into the body's
  const eyeT = parts.reduce((a, p) => [a[0] + p.w * p.f.eye[0], a[1] + p.w * p.f.eye[1]] as Pt, [0, 0] as Pt);
  const eyeZ = parts.reduce((a, p) => a + p.w * (p.f.eyeZ ?? 3.15), 0) * k;
  const warps = parts.map((p) => warpOf(p.f));
  if (warps.some((w) => !w)) return null;
  const warpFn = (x: number, y: number): [number, number] => {
    let X = 0, Y = 0;
    parts.forEach((p, i) => {
      const [a, b] = warps[i]!(x, y);
      X += p.w * a;
      Y += p.w * b;
    });
    return B(X, Y);
  };
  // the skin mesh, vertex by vertex (when every head has one: they share their triangles)
  let mesh: HeadForm["mesh"];
  if (parts.every((p) => p.f.mesh && p.f.mesh.tris === parts[0].f.mesh!.tris)) {
    const pos = new Float32Array(parts[0].f.mesh!.pos.length);
    for (const p of parts) {
      const q = p.f.mesh!.pos;
      for (let i = 0; i < pos.length; i++) pos[i] += p.w * q[i];
    }
    for (let i = 0; i < pos.length; i += 3) {
      pos[i + 1] = By(pos[i + 1]);
      pos[i] *= k;
      pos[i + 2] *= k;
    }
    mesh = { pos, tris: parts[0].f.mesh!.tris };
  }
  const eyeR = parts.every((p) => p.f.eyeR) ? parts.reduce((a, p) => a + p.w * p.f.eyeR!, 0) * k : undefined;
  let ear: HeadForm["ear"];
  if (parts.every((p) => p.f.ear)) {
    const e = [0, 1, 2, 3].map((i) => parts.reduce((a, p) => a + p.w * p.f.ear![i], 0));
    ear = [e[0] * k, e[1] * k, By(e[2]), By(e[3])];
  }
  const flat: Rows = [[yb0, 1], [crownY, 1]];
  return {
    version: 2, neckFront, face, cranium, width: flat, widest: [[yb0, 0.5], [crownY, 0.5]], plane: [[yb0, 6], [crownY, 6]], pf: [[yb0, 2.2], [crownY, 2.2]], pb: [[yb0, 2.2], [crownY, 2.2]],
    eye: B(...eyeT), eyeZ, grow: [0, 0, 0], rings, warpFn, mesh, eyeR, ear,
  };
}

/** wear a form (null: the template again), kept for next time */
export function setHeadForm(f: HeadForm | null): void {
  current = f ?? BUILTIN;
  off = !f;
  rev++;
  try {
    if (f && f !== BUILTIN) localStorage.setItem(KEY, JSON.stringify(f));
    else localStorage.removeItem(KEY);
    if (f) localStorage.setItem(ON, "1");
    else localStorage.removeItem(ON);
  } catch {
    // no storage (a private window): worn until the page closes
  }
  for (const l of listeners) l();
}

/** why the last file offered wasn't taken (null: it was, or none was offered) */
let refused: string | null = null;
export function headFormRefused(): string | null {
  return refused;
}
/** a file's text offered as a head form: worn when sound, else the kept one stays and the reason is shown */
export function offerHeadForm(text: string): boolean {
  const f = parseHeadForm(text);
  refused = f ? null : "Not a head form, or not one that fits";
  if (f) setHeadForm(f);
  else for (const l of listeners) l();
  return !!f;
}
/** a form that couldn't be built after all: back to the template (kept, but not worn) */
export function refuseWornForm(reason: string): void {
  refused = reason;
  wearHeadForm(false);
}

export function onHeadForm(l: () => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

/** a table's value at y (clamped at its ends) */
/** the outline's extent (x0, x1, y0, y1) */
export function headFormBox(f: HeadForm): { x0: number; x1: number; y0: number; y1: number } {
  let x0 = Infinity, x1 = -Infinity, y0 = Infinity, y1 = -Infinity;
  for (const p of [...f.neckFront, ...f.face, ...f.cranium]) {
    x0 = Math.min(x0, p[0]);
    x1 = Math.max(x1, p[0]);
    y0 = Math.min(y0, p[1]);
    y1 = Math.max(y1, p[1]);
  }
  return { x0, x1, y0, y1 };
}

export function rowAt(t: Rows, y: number): number {
  if (y <= t[0][0]) return t[0][1];
  for (let i = 1; i < t.length; i++) {
    if (y <= t[i][0]) {
      const [y0, a] = t[i - 1], [y1, b] = t[i];
      return a + ((b - a) * (y - y0)) / (y1 - y0);
    }
  }
  return t[t.length - 1][1];
}
