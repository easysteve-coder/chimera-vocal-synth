/**
 * The face screen in 3D: the midsagittal anatomy of the 2D view grown into a head you can turn,
 * drawn as glowing lines like everything else.
 *
 * The engine's anatomy is a midsagittal section, so width comes from three places:
 *  - the area function: each line of the airway's measuring grid has a gap and an area, which make
 *    an elliptical cross-section, so the 3D airway is exactly the tube the acoustics see;
 *  - the articulators' midline outlines, swept sideways with anatomical widths: the tongue and soft
 *    palate as ribbed surfaces, the lips as a patch whose opening is the engine's aperture and
 *    spreading;
 *  - fixed proportions for everything else (head, mandible, teeth, larynx, vertebrae, eyes, ears).
 * The jaw turns the mandible, the lower teeth and the lower face (skinned, so the cheeks stretch)
 * about the condyles; the larynx carries its cartilages and the hyoid.
 *
 * Body cm throughout: x forward, y up, z out of the right side of the face (towards the default
 * camera, which looks at the side view the 2D screen shows), glottis at the origin.
 */
import * as THREE from "three";
import { dropDefaultHeads, headFormFor, headFormRev, headFormWorn, refuseWornForm, rowAt, warpOf, type HeadRings } from "./headForm.ts";
import type { HumanArtic, HumanFrame } from "../../wasm/types.ts";
import { NEUTRAL } from "../../wasm/engine.ts";
import type { TelemetryMessage } from "../../worklet/protocol.ts";
import type { VoiceModel } from "../analysis.ts";
import { V, heat, pressureLevel } from "../colors.ts";
import { catmullRom, rotateAbout, type Vec } from "./geom.ts";
import { chaikin, type Pt } from "./vector.ts";
import { Beams, Poly } from "./beams3d.ts";
import { IRIS_COLORS, LIP_COLORS, MeshData, surfaceLights, surfaceMaterial, type SurfacePart } from "./surfaces3d.ts";
import { ATLAS_Y, BODY_D, bodyPoint, buildProfile, CANAL, CORD, DENS_W, Gaze, jawAngle, spineOf } from "./profile.ts";
import { presetOf } from "../body.ts";
import { faceHandles, type FaceView, type ViewFlags } from "./anatomy.ts";
import { Expression } from "./expression.ts";

type Table = readonly (readonly [number, number])[];
type V3 = [number, number, number];

const smooth = (a: number, b: number, x: number): number => {
  const t = Math.max(0, Math.min(1, (x - a) / (b - a)));
  return t * t * (3 - 2 * t);
};
const clamp01 = (x: number) => Math.max(0, Math.min(1, x));

function interp(tab: Table, x: number): number {
  if (x <= tab[0][0]) return tab[0][1];
  for (let i = 1; i < tab.length; i++) {
    if (x <= tab[i][0]) {
      const [x0, y0] = tab[i - 1], [x1, y1] = tab[i];
      return y0 + ((y1 - y0) * (x - x0)) / (x1 - x0);
    }
  }
  return tab[tab.length - 1][1];
}

// ------------------------------------------------------------------ proportions
// template cm (the adult male, before the body's scale), by template height unless noted

/** half-width of the head and neck */
const WIDTH: Table = [[-4.6, 5.3], [0, 5.4], [2.5, 5.5], [4.5, 5.25], [6.5, 5.5], [8.5, 6.1], [10.5, 6.6], [12.5, 7.0], [15, 7.3], [17.5, 7.65], [19.5, 7.4], [21, 6.5], [22.2, 4.6], [23.0, 1.0]];
/** the face's surface beside the midline features (chin, lips, nose), as body x */
const PLANE: Table = [[3.4, 5.9], [4.6, 6.2], [5.7, 6.15], [6.5, 6.2], [8.0, 6.35], [9.5, 6.35], [10.6, 6.55], [11.6, 6.75], [12.6, 6.9], [13.9, 7.15], [15.0, 7.45], [16.1, 7.95]];
/** half-width of the midline feature: the chin, then the nose */
const FEATURE: Table = [[3.4, 2.0], [4.6, 2.2], [5.7, 2.4], [6.5, 2.6], [10.6, 1.7], [11.0, 1.75], [11.65, 1.2], [12.6, 0.95], [13.9, 0.75], [15.0, 0.9], [16.1, 1.6]];
/** where the head is widest, as a fraction of the way from the back to the face */
const WIDEST: Table = [[-4.6, 0.5], [3.0, 0.5], [6.0, 0.42], [12, 0.42], [16, 0.45], [23, 0.45]];
/** the jaw's lower border in the side view (x → y): the skin below it is the neck's */
const JAW_BORDER: Table = [[-3, 8.5], [-1.6, 8.0], [-0.6, 6.4], [1.2, 4.6], [3.5, 3.6], [5.3, 3.0], [7.3, 3.3], [8.6, 4.4]];
/** the back edge of the ramus (y → x): the skin behind it stays with the skull */
const RAMUS_BACK: Table = [[6.0, -0.6], [7.4, -0.8], [9.6, -1.9], [10.6, -2.5], [12, -2.6]];
const BRAIN_WIDTH: Table = [[12.3, 4.0], [13.0, 5.6], [14.5, 6.4], [16.5, 6.9], [18.5, 6.6], [20.0, 5.4], [21.0, 3.6], [21.45, 0.5]];
/** the tongue's half-width and how far its sides fall below the midline, root (0) to tip (1) */
const TONGUE_W: Table = [[0, 1.5], [0.15, 1.9], [0.35, 2.35], [0.6, 2.45], [0.8, 2.2], [0.92, 1.5], [1, 0.55]];
const TONGUE_H: Table = [[0, 1.3], [0.35, 1.1], [0.7, 0.9], [0.9, 0.55], [1, 0.25]];
/** teeth from the midline back, upper and lower: crown width along the arch, height, thickness */
const UPPER_TEETH = [[0.85, 1.05, 0.7], [0.68, 0.95, 0.65], [0.78, 1.1, 0.8], [0.7, 0.85, 0.9], [0.68, 0.8, 0.9], [1.0, 0.75, 1.1], [0.92, 0.7, 1.05]] as const;
const LOWER_TEETH = [[0.54, 0.9, 0.6], [0.6, 0.92, 0.62], [0.7, 1.0, 0.75], [0.7, 0.85, 0.8], [0.72, 0.8, 0.85], [1.1, 0.72, 1.05], [1.05, 0.7, 1.0]] as const;
/** the lips' patch reaches this far to each side (template cm), past the widest mouth */
const LIP_HALF = 3.0;
/** a measured head's eyes are brought forward until this much of the eyeball's 1.05 cm radius lies
 *  behind the skin's surface (a display choice: at its CT depth, under the lids, the eye hardly shows) */
const EYE_SHOWS = 0.8;
/** superellipse exponent of the back half of a cross-section */
const PB = 2.2;
/** the ear in the side view (template x, y): the helix's rim from its root over the top and down to
 *  the lobe, the antihelix, the tragus, and the concha's centre; and how far the rim stands off the
 *  skin along its length (fraction 0..1 → template cm) */
const EAR_HELIX: [number, number][] = [[-2.55, 13.4], [-2.85, 14.75], [-3.65, 15.45], [-4.6, 15.25], [-5.2, 14.25], [-5.4, 12.8], [-5.05, 11.3], [-4.55, 10.2], [-3.95, 9.55], [-3.35, 9.65], [-3.0, 10.35]];
const EAR_ANTIHELIX: [number, number][] = [[-3.15, 14.3], [-3.95, 14.45], [-4.55, 13.5], [-4.6, 12.1], [-4.15, 11.05]];
const EAR_TRAGUS: [number, number][] = [[-2.7, 11.2], [-2.55, 11.85], [-2.75, 12.35]];
const EAR_CONCHA: [number, number] = [-3.5, 12.0];
const earRimOff = (u: number) => 0.25 + 1.2 * Math.sin(Math.PI * u) ** 1.5;

/** a head (or brain) cross-section at one height: front and back on the midline, the bare front
 *  beside the midline feature, half-width, where it is widest, the feature's size and width, and
 *  the superellipse exponent of the front half (the back half pb, the template's PB) */
interface Section {
  F: number;
  Bk: number;
  Fs: number;
  W: number;
  xw: number;
  E: number;
  wf: number;
  pf: number;
  pb: number;
  /** a measured head's section (headForm.ts version 2): its half-ring as x, z pairs from the back's
   *  midline round to the front's, evenly by angle about x = cx; the superellipse's numbers above are
   *  then only its extent (F, Bk, W, xw) */
  ring?: Float32Array;
  /** the same over the mouth without the lips (the lips' patch lies on it) */
  bare?: Float32Array;
  cx?: number;
}

/** x of a measured half-ring's front part at lateral z (the frontmost where it crosses z twice) */
function ringFrontX(r: Float32Array, z: number): number {
  const n = r.length / 2;
  let iw = 0;
  for (let i = 1; i < n; i++) if (r[2 * i + 1] > r[2 * iw + 1]) iw = i;
  if (z >= r[2 * iw + 1]) return r[2 * iw];
  let best = -Infinity;
  for (let i = iw; i < n - 1; i++) {
    const z0 = r[2 * i + 1], z1 = r[2 * i + 3];
    if ((z0 - z) * (z1 - z) > 0 || z0 === z1) continue;
    const u = (z - z0) / (z1 - z0);
    best = Math.max(best, r[2 * i] + u * (r[2 * i + 2] - r[2 * i]));
  }
  return Number.isFinite(best) ? best : r[2 * (n - 1)];
}

/** a measured half-ring's point at angle phi about its centre (0: the back's midline, pi: the front's) */
function ringAt(r: Float32Array, phi: number): [number, number] {
  const n = r.length / 2, u = (Math.max(0, Math.min(Math.PI, phi)) / Math.PI) * (n - 1), i = Math.min(n - 2, Math.floor(u)), t = u - i;
  return [r[2 * i] + t * (r[2 * i + 2] - r[2 * i]), r[2 * i + 1] + t * (r[2 * i + 3] - r[2 * i + 1])];
}

/** a section drawn in by t all round (the skull under the scalp) */
function insetSection(sec: Section, t: number): Section {
  if (!sec.ring) return { ...sec, F: sec.F - t, Bk: sec.Bk + t, Fs: sec.Fs - t, W: sec.W - t, E: 0 };
  const cx = sec.cx ?? (sec.F + sec.Bk) / 2, r = sec.ring, o = new Float32Array(r.length);
  for (let i = 0; i < r.length / 2; i++) {
    const dx = r[2 * i] - cx, dz = r[2 * i + 1], d = Math.hypot(dx, dz) || 1, k = Math.max(0.05, d - t) / d;
    o[2 * i] = cx + dx * k;
    o[2 * i + 1] = dz * k;
  }
  return measured(o, undefined, cx);
}

/** a section from a measured half-ring: its extent read off the ring */
function measured(ring: Float32Array, bare: Float32Array | undefined, cx: number): Section {
  const n = ring.length / 2;
  let iw = 0;
  for (let i = 1; i < n; i++) if (ring[2 * i + 1] > ring[2 * iw + 1]) iw = i;
  const F = ring[2 * (n - 1)], Bk = ring[0];
  return { F, Bk, Fs: F, W: ring[2 * iw + 1], xw: ring[2 * iw], E: 0, wf: 1, pf: 2.2, pb: 2.2, ring, bare, cx };
}

/** a measured head's sections by height (headForm.ts version 2), as half-rings of x, z pairs */
function ringTable(rg: HeadRings): { at: (y: number) => Section } {
  const na = rg.r[0].length, phi = (j: number) => (j / (na - 1)) * Math.PI;
  const toXZ = (r: number[]) => {
    const o = new Float32Array(2 * na);
    for (let j = 0; j < na; j++) {
      o[2 * j] = rg.cx - r[j] * Math.cos(phi(j));
      o[2 * j + 1] = r[j] * Math.sin(phi(j));
    }
    return o;
  };
  const rows = rg.r.map(toXZ);
  const bare = rg.r.map((_, i) => {
    const key = Object.keys(rg.bare).find((k) => Math.abs(Number(k) - (rg.y0 + i * rg.dy)) < rg.dy / 4);
    return key ? toXZ(rg.bare[key]) : undefined;
  });
  const lerp = (a: Float32Array, b: Float32Array, t: number) => {
    const o = new Float32Array(a.length);
    for (let i = 0; i < a.length; i++) o[i] = a[i] + (b[i] - a[i]) * t;
    return o;
  };
  return {
    at: (y: number) => {
      const u = Math.max(0, Math.min(rows.length - 1.0001, (y - rg.y0) / rg.dy)), i = Math.floor(u), t = u - i;
      // (a row without its own lip-free base lends its ring, so the base doesn't jump at the band's ends)
      const ba = bare[i], bb = bare[i + 1];
      return measured(lerp(rows[i], rows[i + 1], t), ba || bb ? lerp(ba ?? rows[i], bb ?? rows[i + 1], t) : undefined, rg.cx);
    },
  };
}

const bump = (u: number) => (Math.abs(u) < 1 ? (1 - u * u) ** 2 : 0);

/** x of the front surface at lateral z (without the midline feature when bare) */
function frontX(s: Section, z: number, bare = false): number {
  if (s.ring) return ringFrontX(bare && s.bare ? s.bare : s.ring, Math.abs(z));
  const u = Math.min(1, Math.abs(z) / s.W);
  const c = Math.pow(1 - Math.pow(u, s.pf), 1 / s.pf);
  return s.xw + (s.Fs - s.xw) * c + (bare ? 0 : s.E * bump(z / s.wf));
}

/** half-width of the surface at x (for things on the side of the head) */
function sideZ(s: Section, x: number): number {
  if (s.ring) {
    const r = s.ring;
    let best = 0;
    for (let i = 0; i < r.length / 2 - 1; i++) {
      const x0 = r[2 * i], x1 = r[2 * i + 2];
      if ((x0 - x) * (x1 - x) > 0 || x0 === x1) continue;
      best = Math.max(best, r[2 * i + 1] + ((x - x0) / (x1 - x0)) * (r[2 * i + 3] - r[2 * i + 1]));
    }
    return best;
  }
  const front = x > s.xw;
  const c = front ? (x - s.xw) / Math.max(1e-6, s.Fs - s.xw) : (s.xw - x) / Math.max(1e-6, s.xw - s.Bk);
  const p = front ? s.pf : s.pb;
  return s.W * Math.pow(Math.max(0, 1 - Math.pow(Math.min(1, c), p)), 1 / p);
}

/** one side of a cross-section, from the back (z = 0) round to the front (z = 0), as x, z pairs */
function halfRing(s: Section, zf: number, out: number[]): void {
  out.length = 0;
  if (s.ring) {
    for (let i = 0; i < s.ring.length; i++) out.push(s.ring[i]);
    return;
  }
  const NB = 12, NF = 10, NP = 16;
  for (let i = 0; i < NB; i++) {
    const th = Math.PI - (i / NB) * (Math.PI / 2);
    out.push(s.xw - (s.xw - s.Bk) * Math.pow(Math.abs(Math.cos(th)), 2 / s.pb), s.W * Math.pow(Math.sin(th), 2 / s.pb));
  }
  const thf = Math.asin(Math.min(1, Math.pow(zf / s.W, s.pf / 2)));
  for (let i = 0; i < NF; i++) {
    const th = Math.PI / 2 - (i / NF) * (Math.PI / 2 - thf);
    const z = s.W * Math.pow(Math.sin(th), 2 / s.pf);
    out.push(s.xw + (s.Fs - s.xw) * Math.pow(Math.cos(th), 2 / s.pf) + s.E * bump(z / s.wf), z);
  }
  for (let i = 0; i <= NP; i++) {
    const z = zf * (1 - i / NP);
    out.push(frontX(s, z), z);
  }
}

/** A closed outline's cross-sections by height, tabulated (rest shapes are built once per body). */
class Shape {
  private readonly rows: (Section | null)[] = [];
  readonly y0: number;
  readonly y1: number;

  constructor(outline: Vec[], private readonly dy: number, make: (y: number, F: number, Bk: number) => Section) {
    let lo = Infinity, hi = -Infinity;
    for (const p of outline) {
      lo = Math.min(lo, p.y);
      hi = Math.max(hi, p.y);
    }
    this.y0 = lo;
    this.y1 = hi;
    for (let y = lo; y <= hi; y += dy) {
      let F = -Infinity, Bk = Infinity;
      for (let i = 0; i < outline.length - 1; i++) {
        const a = outline[i], b = outline[i + 1];
        if (a.y > y === b.y > y) continue;
        const x = a.x + ((b.x - a.x) * (y - a.y)) / (b.y - a.y);
        F = Math.max(F, x);
        Bk = Math.min(Bk, x);
      }
      this.rows.push(F > Bk ? make(y, F, Bk) : null);
    }
  }

  at(y: number): Section | null {
    const u = (y - this.y0) / this.dy;
    const i = Math.floor(u);
    if (i < 0 || i >= this.rows.length - 1) return null;
    const a = this.rows[i], b = this.rows[i + 1];
    if (!a || !b) return a ?? b;
    const t = u - i, l = (p: number, q: number) => p + (q - p) * t;
    if (a.ring && b.ring) {
      const mix = (p: Float32Array, q: Float32Array) => {
        const o = new Float32Array(p.length);
        for (let j = 0; j < p.length; j++) o[j] = p[j] + (q[j] - p[j]) * t;
        return o;
      };
      return measured(mix(a.ring, b.ring), a.bare || b.bare ? mix(a.bare ?? a.ring, b.bare ?? b.ring) : undefined, a.cx ?? 0);
    }
    return { F: l(a.F, b.F), Bk: l(a.Bk, b.Bk), Fs: l(a.Fs, b.Fs), W: l(a.W, b.W), xw: l(a.xw, b.xw), E: l(a.E, b.E), wf: l(a.wf, b.wf), pf: l(a.pf, b.pf), pb: l(a.pb, b.pb) };
  }
}

/** polylines in flat xyz arrays */
class Lines {
  readonly lines: Float32Array[] = [];
  private cur: number[] = [];
  p(x: number, y: number, z: number): this {
    this.cur.push(x, y, z);
    return this;
  }
  end(close = false): void {
    if (close && this.cur.length >= 3) this.cur.push(this.cur[0], this.cur[1], this.cur[2]);
    if (this.cur.length >= 6) this.lines.push(new Float32Array(this.cur));
    this.cur = [];
  }
  /** an ellipse c + u·cos + v·sin from angle a0 to a1 */
  ellipse(c: V3, u: V3, v: V3, n = 24, a0 = 0, a1 = Math.PI * 2): void {
    for (let i = 0; i <= n; i++) {
      const an = a0 + ((a1 - a0) * i) / n, cs = Math.cos(an), sn = Math.sin(an);
      this.p(c[0] + u[0] * cs + v[0] * sn, c[1] + u[1] * cs + v[1] * sn, c[2] + u[2] * cs + v[2] * sn);
    }
    this.end();
  }
}

/** static lines in one style */
interface Group {
  lines: Float32Array[];
  color: string;
  width: number;
  alpha: number;
  hot?: boolean;
  /** what part of the head it is, for how bright it's drawn (HeadDrawing): outside it (the ears),
   *  a feature of the face (the nose), bone (the teeth); none: inside it */
  kind?: "outer" | "feature" | "bone" | "brain" | "spine";
}

/** a polyline whose points the jaw carries by weight w (the lower face's skin), and the cheeks' puff by c */
interface Skinned {
  a: Float32Array;
  w: Float32Array;
  c: Float32Array;
}

/** everything that only depends on the body, in the rest pose (jaw closed) */
interface Rest {
  model: VoiceModel;
  head: Shape;
  condyle: Vec;
  /** the lips' patch reaches this far to each side (the shell leaves a hole for it), between these heights */
  lipHalf: number;
  lipTop: number;
  lipBottom: number;
  center: THREE.Vector3;
  shell: Skinned[];
  fixed: Group[];
  /** carried by the jaw */
  jaw: Group[];
  /** the chin's midline outline (rest pose): part of the midsagittal section */
  chin: Float32Array;
  eyes: V3[];
  eyeR: number;
  /** the skin is a mesh (a default head's), not rings */
  meshSkin: boolean;
  /** the parts as surfaces (see surfaces3d.ts), the outer shells cut to their far half or whole */
  surfaces: (cut: boolean) => SurfaceSet;
}

/** The head's surfaces, as built for one body: fixed to the skull, carried by the jaw, and the skin
 *  (its rest positions, and how much of the jaw's turn and the cheeks' puff each vertex takes). */
interface SurfaceSet {
  fixed: [SurfacePart, MeshData][];
  jaw: [SurfacePart, MeshData][];
  skin: { data: MeshData; rest: Float32Array; w: Float32Array; c: Float32Array; follow?: MouthRing };
}

/** the lips' patch for a frame: its points, the opening's half-width, the patch's, and whether
 *  the lips are apart */
type LipPatch = { pt: (upper: boolean, t: number, z: number, seam?: boolean) => V3; Wm: number; Wl: number; open: boolean };

/** The lips' patch for a frame: its points (`pt`), the opening's half-width, the patch's, and
 *  whether the lips are apart (in the engine's frame) */
function lipPatchOf(rest: Pick<Rest, "head" | "condyle" | "lipHalf">, model: VoiceModel, f: HumanFrame, a: HumanArtic, phi: number, puff: number): LipPatch {
  const k = model.tract.scale, C = rest.condyle, head = rest.head;
  const ph = model.bodyParams.pharynx;
  const Wl = rest.lipHalf;
  const Wm = Math.max(0.3 * k, ((1.1 + (model.bodyParams.lipWidth - 1.1) * clamp01(a.lipWidth)) * k) / 2);
  const up = f.upperLip.slice(6); // edge → nose
  const lo = f.lowerLip.slice(6).map((p) => rotateAbout(p, C, -phi)); // edge → chin, as if the jaw were closed
  const cu = cumulative(up), cl = cumulative(lo);
  const ul = up[0], ll = lo[0];
  const yc = (ul.y + ll.y) / 2;
  const base = (y: number, z: number): number => {
    const s = head.at(y);
    return s ? frontX(s, z, true) : 0;
  };
  const bulge0u = ul.x - base(ul.y, 0), bulge0l = ll.x - base(ll.y, 0), avg0 = (bulge0u + bulge0l) / 2;
  const yTop = up[up.length - 1].y, yBot = lo[lo.length - 1].y;
  /** a point of the patch: upper or lower lip, t from the edge (0) to the patch's far edge (1), at z */
  /** `seam`: running into the skin's own surface toward the patch's far edge and sides (the
   *  surface's patch meets the skin there); the outline drawing leaves it out */
  const pt = (upper: boolean, t: number, z: number, seam = false): V3 => {
    const sz = Math.sqrt(Math.max(0, 1 - (z / Wm) ** 2));
    const M = along(upper ? up : lo, upper ? cu : cl, t);
    const edge = upper ? ul : ll, far = upper ? yTop : yBot;
    const ye = yc + (edge.y - yc) * sz;
    const span = far - edge.y;
    const y = ye + ((M.y - edge.y) * (far - ye)) / (Math.abs(span) < 1e-4 ? 1e-4 : span);
    const g = Math.pow(Math.max(0, 1 - (z / Wl) ** 2), 1.5);
    const bulge = M.x - base(M.y, 0) + (avg0 - (upper ? bulge0u : bulge0l)) * (1 - sz) * (1 - t);
    let x = base(y, z) + bulge * g;
    if (seam) {
      const s = head.at(y);
      // (to the sides only past the corners, so the opening stays where its outline is drawn)
      if (s) x += (frontX(s, z) - x) * Math.max(smooth(0.8, 1, t), smooth(Math.max(Wm, 0.85 * Wl), Wl, Math.abs(z)));
    }
    const natural = upper ? 0.5 * (1 - sz) * (1 - t) : 0.5 * (1 + sz) + 0.5 * (1 - sz) * t;
    const w = natural + (jawWeight(k, ph, x, y) - natural) * smooth(Wm, Wl, Math.abs(z));
    // the cheeks' puff, as the shell beside the patch takes it
    const [dx, dz] = puffAt(k, cheekWeight(k, ph, x, y), z, puff);
    const [rx, ry] = w ? rotXY(x + dx, y, C, phi * w) : [x + dx, y];
    return [rx, ry, z + dz];
  };
  // are the lips apart in the engine's frame (lo is in the jaw's rest pose)
  const open = f.upperLip[6].y - f.lowerLip[6].y > 0.02 * k;
  return { pt, Wm, Wl, open };
}

/** A skin mesh's edge round its hole at the lips (the mouth's inside, its own lips and their
 *  corners), laid each frame on the lips' outline, and the skin round it carried along (mouthRingNow) */
interface MouthRing {
  /** the edge's points in order round the hole, whether on the upper lip, and where along it (0 at
   *  the corner on +z, 1 at the one on -z, by the edge's own length) */
  loop: Int32Array;
  upper: Uint8Array;
  u: Float32Array;
  /** the skin round it that moves with it: its points, their neighbours (CSR: off, nb, edge weights
   *  nw) and how much of the move each takes (fall) */
  free: Int32Array;
  off: Int32Array;
  nb: Int32Array;
  nw: Float32Array;
  fall: Float32Array;
  /** next to the edge, how far each point is evened out among its neighbours (its fold under the lip smoothed) */
  soft: Float32Array;
  /** each point's move off the skin's own pose, as last solved (the next frame starts from it) */
  disp: Float32Array;
  primed: boolean;
}

/** how much of the jaw's rotation a point of the face's skin follows (rest pose, body cm) */
function jawWeight(k: number, ph: number, x: number, y: number): number {
  const X = x / k, Yb = y / k;
  const Y = Yb >= 7 ? Yb : 7 - (7 - Yb) / ph;
  const wv = 1 - smooth(7.6, 9.1, Y); // the cheek above the mouth's corners stays with the skull
  const yb = interp(JAW_BORDER, X);
  // The neck below the jaw stays, and so do the ear and the back of the neck behind the ramus.
  // Wide open, the jaw's angle swings back and down by over a centimetre: the skin between it and
  // what stays takes the stretch over ~5 cm there, or the turned edge runs over the skin that stays
  // and folds under it. Under the chin the band narrows to ~2.5 cm, so the throat stays in front
  // of the larynx. All of the jaw's turn reaches a little past the bone's border at the angle, or
  // the bone shows through.
  const front = smooth(0.5, 2.5, X);
  const wl = smooth(yb - 5.3 + 2.8 * front, yb - 0.3 + 0.45 * front, Y);
  const xr = interp(RAMUS_BACK, Y);
  const wb = smooth(xr - 5, xr - 0.3, X);
  return wv * wl * wb;
}

/** the neck below this (template cm, as jawWeight's Y) stays when the jaw turns (a mesh's skin) */
const JAW_NECK = -3.5;

/** how far the cheeks push out at full puff (template cm): to the side, and a little forward */
const PUFF_OUT = 1.7, PUFF_FWD = 0.55;

/**
 * How much of the cheeks' puff a point of the face's skin takes (rest pose, body cm): a mound
 * behind the mouth's corners, over the buccinators, fading out before the lips, the nose and
 * the jaw's lower border; the midline itself only comes forward.
 */
function cheekWeight(k: number, ph: number, x: number, y: number): number {
  const X = x / k, Yb = y / k;
  const Y = Yb >= 7 ? Yb : 7 - (7 - Yb) / ph;
  const r2 = ((X - 5.2) / 2.3) ** 2 + ((Y - 8.3) / 2.4) ** 2;
  return r2 < 1 ? (1 - r2) ** 2 : 0;
}

/** the cheeks' push at a point (rest pose): [dx, dz] for its weight c, side of the face z and the puff */
function puffAt(k: number, c: number, z: number, puff: number): [number, number] {
  if (c === 0 || puff === 0) return [0, 0];
  const m = c * puff * k;
  return [PUFF_FWD * m, Math.sign(z) * PUFF_OUT * m * smooth(0.4 * k, 2.6 * k, Math.abs(z))];
}

/** split a polyline (flat xyz) into the runs whose points are kept */
function keptRuns(pts: number[], keep: boolean[], closed: boolean): number[][] {
  const n = keep.length;
  if (keep.every(Boolean)) return [closed ? [...pts, pts[0], pts[1], pts[2]] : pts];
  const out: number[][] = [];
  // a closed loop starts just after a dropped point, so no run wraps round the seam
  const start = closed ? keep.indexOf(false) + 1 : 0;
  let run: number[] = [];
  for (let j = 0; j < n; j++) {
    const i = (start + j) % n;
    if (keep[i]) run.push(pts[3 * i], pts[3 * i + 1], pts[3 * i + 2]);
    else {
      if (run.length >= 6) out.push(run);
      run = [];
    }
  }
  if (run.length >= 6) out.push(run);
  return out;
}

/** a polyline resampled to n points evenly along its length */
function resample(p: Vec[], n: number): Vec[] {
  const cum = [0];
  for (let i = 1; i < p.length; i++) cum.push(cum[i - 1] + Math.hypot(p[i].x - p[i - 1].x, p[i].y - p[i - 1].y));
  const L = cum[cum.length - 1];
  const out: Vec[] = [];
  let j = 0;
  for (let i = 0; i < n; i++) {
    const s = (L * i) / (n - 1);
    while (j < p.length - 2 && cum[j + 1] < s) j++;
    const t = (s - cum[j]) / Math.max(1e-9, cum[j + 1] - cum[j]);
    out.push({ x: p[j].x + (p[j + 1].x - p[j].x) * t, y: p[j].y + (p[j + 1].y - p[j].y) * t });
  }
  return out;
}

/** the point at fraction t of a polyline's length */
function along(p: Vec[], cum: number[], t: number): Vec {
  const s = t * cum[cum.length - 1];
  let j = 0;
  while (j < p.length - 2 && cum[j + 1] < s) j++;
  const u = (s - cum[j]) / Math.max(1e-9, cum[j + 1] - cum[j]);
  return { x: p[j].x + (p[j + 1].x - p[j].x) * u, y: p[j].y + (p[j + 1].y - p[j].y) * u };
}
const cumulative = (p: Vec[]): number[] => {
  const c = [0];
  for (let i = 1; i < p.length; i++) c.push(c[i - 1] + Math.hypot(p[i].x - p[i - 1].x, p[i].y - p[i - 1].y));
  return c;
};

// ------------------------------------------------------------------ the rest pose

function buildRest(model: VoiceModel): Rest {
  const t = model.tract;
  const k = t.scale;
  const ph = model.bodyParams.pharynx;
  const B = bodyPoint(model);
  const By = (Y: number) => B(0, Y).y;
  const unBy = (y: number) => (y / k >= 7 ? y / k : 7 - (7 - y / k) / ph);
  const P = (x: number, y: number) => t.P(x, y);
  // jaw closed, lips together
  const artic = REST_ARTIC;
  const frame = model.frame(artic);
  const prof = buildProfile(model, frame, artic);
  const skin = [...prof.skinLower, ...prof.skinUpper];
  // a measured head's proportions (headForm.ts: the adult male's, in body cm) or the template's
  const form = headFormFor(model);
  const measuredRows = form?.rings ? ringTable(form.rings) : null;
  const head = new Shape(skin, 0.08 * k, (y, F, Bk) => {
    if (measuredRows) return measuredRows.at(y);
    const Y = unBy(y);
    const plane = form ? (Y >= form.plane[0][0] && Y <= form.plane[form.plane.length - 1][0] ? rowAt(form.plane, Y) : Infinity) : Y >= 3.4 && Y <= 16.1 ? interp(PLANE, Y) * k : Infinity;
    const Fs = Math.min(F, plane);
    const pf = form ? rowAt(form.pf, Y) : 2.2 + 0.4 * smooth(2.5, 3.5, Y) * (1 - smooth(17, 18.5, Y));
    const W = form ? rowAt(form.width, Y) : interp(WIDTH, Y) * k;
    const widest = form ? rowAt(form.widest, Y) : interp(WIDEST, Y);
    return { F, Bk, Fs, W, xw: Bk + (Fs - Bk) * widest, E: F - Fs, wf: interp(FEATURE, Y) * k, pf, pb: form ? rowAt(form.pb, Y) : PB };
  });
  const condyle = P(-2.5, 10.5);
  const lipTop = frame.upperLip[frame.upperLip.length - 1].y;
  const lipBottom = frame.lowerLip[frame.lowerLip.length - 1].y;
  const lipHalf = LIP_HALF * k;
  const inLips = (x: number, y: number, z: number, s: Section) => y > lipBottom && y < lipTop && Math.abs(z) < lipHalf && x > s.xw;

  // ---- the head's shell: rings by height, verticals over the face, meridians round the back
  const shell: Skinned[] = [];
  const addShell = (pts: number[], keep: boolean[], closed: boolean) => {
    for (const run of keptRuns(pts, keep, closed)) {
      const n = run.length / 3;
      const w = new Float32Array(n), c = new Float32Array(n);
      for (let i = 0; i < n; i++) {
        w[i] = jawWeight(k, ph, run[3 * i], run[3 * i + 1]);
        c[i] = cheekWeight(k, ph, run[3 * i], run[3 * i + 1]);
      }
      shell.push({ a: new Float32Array(run), w, c });
    }
  };
  const half: number[] = [];
  const ringStep = 1.4 * k;
  for (let y = head.y0 + 0.25 * k; y < head.y1 - 0.2 * k; y += ringStep) {
    const s = head.at(y);
    if (!s || s.W < 0.2 * k) continue;
    halfRing(s, Math.min(0.6 * s.W, 3.6 * k), half);
    const pts: number[] = [], keep: boolean[] = [];
    const n = half.length / 2;
    // right side from the back to the front, then the left side back again (no doubled ends)
    for (let i = 0; i < n; i++) pts.push(half[2 * i], y, half[2 * i + 1]);
    for (let i = n - 2; i > 0; i--) pts.push(half[2 * i], y, -half[2 * i + 1]);
    for (let i = 0; i < pts.length / 3; i++) keep.push(!inLips(pts[3 * i], y, pts[3 * i + 2], s));
    addShell(pts, keep, true);
  }
  const vstep = 0.3 * k;
  for (const z of [-3.6, -2.4, -1.2, 1.2, 2.4, 3.6].map((v) => v * k)) {
    let pts: number[] = [], keep: boolean[] = [];
    for (let y = head.y0 + 0.1 * k; y <= head.y1; y += vstep) {
      const s = head.at(y);
      if (!s || Math.abs(z) > 0.97 * s.W) {
        addShell(pts, keep, false);
        pts = [];
        keep = [];
        continue;
      }
      const x = frontX(s, z);
      pts.push(x, y, z);
      keep.push(!inLips(x, y, z, s));
    }
    addShell(pts, keep, false);
  }
  for (const th of [0.5, 0.8].map((v) => v * Math.PI)) {
    for (const side of [1, -1]) {
      const pts: number[] = [], keep: boolean[] = [];
      for (let y = head.y0 + 0.1 * k; y <= head.y1; y += vstep) {
        const s = head.at(y);
        if (!s || s.W < 0.2 * k) continue;
        if (s.ring) {
          const [x, z] = ringAt(s.ring, Math.PI - th);
          pts.push(x, y, side * z);
        } else pts.push(s.xw - (s.xw - s.Bk) * Math.pow(Math.abs(Math.cos(th)), 2 / s.pb), y, side * s.W * Math.pow(Math.sin(th), 2 / s.pb));
        keep.push(true);
      }
      addShell(pts, keep, false);
    }
  }

  const fixed: Group[] = [];
  const jaw: Group[] = [];
  const group = (into: Group[], color: string, width: number, alpha: number, fill: (L: Lines) => void, hot = false, kind?: Group["kind"]) => {
    const L = new Lines();
    fill(L);
    into.push({ lines: L.lines, color, width, alpha, hot, kind });
  };
  /** a template outline on the side of the head, standing out from it by `off` (body cm) */
  // a measured head carries the template's ears (and what else sits on the skull) by its warp
  const warp = form ? warpOf(form) : null;
  const onHead = (x: number, y: number): Vec => {
    if (!warp) return B(x, y);
    const [X, Y] = warp(x, y);
    return { x: X, y: Y };
  };
  // (a head with a skin mesh has its own ears: the template's set onto the mesh's, box onto box)
  const EB = [-5.4, -2.55, 9.55, 15.45];
  const onEar = (x: number, y: number): Vec => {
    const e = form?.ear;
    if (!e) return onHead(x, y);
    return { x: e[0] + ((x - EB[0]) / (EB[1] - EB[0])) * (e[1] - e[0]), y: e[2] + ((y - EB[2]) / (EB[3] - EB[2])) * (e[3] - e[2]) };
  };
  const onSide = (L: Lines, pts: [number, number][], off: (i: number, n: number) => number, side: number) => {
    const curve = catmullRom(pts.map(([x, y]) => onEar(x, y)), 4);
    curve.forEach((p, i) => {
      const s = head.at(p.y);
      L.p(p.x, p.y, side * ((s ? sideZ(s, p.x) : 0) + off(i, curve.length)));
    });
    L.end();
  };

  // ---- ears
  group(fixed, V.blueDim, 1.05, 0.9, (L) => {
    for (const side of [1, -1]) {
      onSide(L, EAR_HELIX, (i, n) => earRimOff(i / (n - 1)) * k, side);
      onSide(L, EAR_ANTIHELIX, () => 0.55 * k, side);
      onSide(L, EAR_TRAGUS, () => 0.35 * k, side);
      const concha: [number, number][] = [];
      for (let i = 0; i <= 16; i++) concha.push([EAR_CONCHA[0] + 0.6 * Math.cos((i / 16) * Math.PI * 2), EAR_CONCHA[1] + 0.85 * Math.sin((i / 16) * Math.PI * 2)]);
      onSide(L, concha, () => 0.12 * k, side);
    }
  }, false, "outer");
  // ---- the nose's sides and wings, so it reads from the front (a measured nose shows its own)
  if (!measuredRows) group(fixed, V.blueMid, 1.0, 0.8, (L) => {
    for (const side of [1, -1]) {
      for (let Y = 14.6; Y >= 11.3; Y -= 0.15) {
        const y = By(Y), s = head.at(y);
        if (!s) continue;
        const z = side * (0.3 + (1.05 * (14.6 - Y)) / 3.3) * k;
        L.p(frontX(s, z), y, z);
      }
      L.end();
      const wing: [number, number, number][] = [[7.95, 11.05, 0.95], [7.4, 11.15, 1.45], [7.25, 11.6, 1.55], [7.55, 12.1, 1.35], [8.2, 12.15, 1.0]];
      for (const [x, Y, z] of wing) L.p(x * k, By(Y), side * z * k);
      L.end();
    }
  }, false, "feature");
  // ---- nostrils, under the tip of the nose
  if (!measuredRows) group(fixed, V.blueMid, 1.0, 0.9, (L) => {
    for (const side of [1, -1]) L.ellipse([8.05 * k, By(10.98), side * 0.62 * k], [0.42 * k, 0.04 * k, 0], [0, 0, 0.26 * k], 16);
  }, false, "feature");

  // ---- brain: rings and meridians over the 2D outline, the skull and its base stay on the midline
  // (inside a measured head no wider than its skull: the skin's half-width less scalp and bone)
  const brainW = (y: number) => {
    const w = interp(BRAIN_WIDTH, unBy(y)) * k, s = measuredRows ? head.at(y) : null;
    return s ? Math.min(w, Math.max(0.3 * k, s.W - 1.1 * k)) : w;
  };
  const brain = new Shape(prof.brain, 0.08 * k, (y, F, Bk) => ({ F, Bk, Fs: F, W: brainW(y), xw: Bk + (F - Bk) * 0.48, E: 0, wf: 1, pf: 2.3, pb: PB }));
  group(fixed, V.blueMid, 0.85, 0.32, (L) => {
    for (let y = brain.y0 + 0.6 * k; y < brain.y1 - 0.15 * k; y += 1.5 * k) {
      const s = brain.at(y);
      if (!s) continue;
      for (let i = 0; i <= 48; i++) {
        const th = (i / 48) * Math.PI * 2, c = Math.cos(th), sn = Math.sin(th);
        const p = c >= 0 ? s.pf : s.pb;
        const x = c >= 0 ? s.xw + (s.Fs - s.xw) * Math.pow(c, 2 / p) : s.xw - (s.xw - s.Bk) * Math.pow(-c, 2 / p);
        L.p(x, y, Math.sign(sn) * s.W * Math.pow(Math.abs(sn), 2 / p));
      }
      L.end();
    }
    for (const th of [0.3, 0.7].map((v) => v * Math.PI)) {
      for (const side of [1, -1]) {
        for (let y = brain.y0; y <= brain.y1; y += 0.3 * k) {
          const s = brain.at(y);
          if (!s) continue;
          const c = Math.cos(th), sn = Math.sin(th);
          const p = c >= 0 ? s.pf : s.pb;
          const x = c >= 0 ? s.xw + (s.Fs - s.xw) * Math.pow(c, 2 / p) : s.xw - (s.xw - s.Bk) * Math.pow(-c, 2 / p);
          L.p(x, y, side * s.W * Math.pow(sn, 2 / p));
        }
        L.end();
      }
    }
  }, false, "brain");

  // ---- cervical vertebrae (profile.ts SPINE): bodies, arches, processes; the atlas a ring round
  // the dens; the spinal cord through the canals, rising into the medulla oblongata
  group(fixed, V.blueDim, 0.9, 0.6, (L) => {
    const S = spineOf(k), h = S.bodyH / 2;
    S.levels.forEach((lv, i) => {
      const lo = P(lv.front, lv.y - h), hi = P(lv.front, lv.y + h);
      const cx = P(lv.front - BODY_D / 2, 0).x, rx = (BODY_D / 2) * k, rz = (0.85 + 0.04 * i) * k;
      for (const y of [lo.y, hi.y]) L.ellipse([cx, y, 0], [rx, 0, 0], [0, 0, rz], 24);
      for (const a of [0.25, 0.75, 1.25, 1.75].map((v) => v * Math.PI)) L.p(cx + rx * Math.cos(a), lo.y, rz * Math.sin(a)).p(cx + rx * Math.cos(a), hi.y, rz * Math.sin(a)).end();
      const ym = (lo.y + hi.y) / 2, ax = P(lv.front - BODY_D - CANAL / 2, 0).x, ar = (CANAL / 2 + 0.22) * k;
      L.ellipse([ax, ym, 0], [ar, 0, 0], [0, 0, 0.95 * k], 20);
      for (const sd of [1, -1]) {
        L.p(cx - rx * 0.9, ym, sd * 0.55 * k).p(ax + ar * 0.6, ym, sd * 0.75 * k).end();
        L.p(cx - rx * 0.6, ym, sd * rz * 0.95).p(cx - rx * 1.1, ym - 0.1 * k, sd * (2.0 + 0.05 * i) * k).end();
      }
      const tip = P(lv.front - BODY_D - CANAL - lv.spine, lv.y - 0.45 - 0.3 * lv.spine);
      L.p(ax - ar, ym, 0).p(tip.x, tip.y, 0).end();
      if (i === 0) {
        // the dens
        const d0 = P(S.densFront - DENS_W / 2, 0).x, top = P(0, S.densTop).y;
        L.ellipse([d0, top - 0.1 * k, 0], [(DENS_W / 2) * k, 0, 0], [0, 0, (DENS_W / 2) * k], 16);
        for (const sd of [1, -1]) L.p(d0, hi.y, sd * (DENS_W / 2) * k).p(d0, top - 0.1 * k, sd * (DENS_W / 2) * k).end();
      }
    });
    // the atlas: a ring from its anterior arch round the canal to its posterior arch, wide transverse processes
    const ya = P(0, ATLAS_Y).y, front = P(S.densFront + 0.66, 0).x, back = P(S.levels[0].front - BODY_D - CANAL - 0.95, 0).x;
    L.ellipse([(front + back) / 2, ya, 0], [(front - back) / 2, 0, 0], [0, 0, 1.35 * k], 32);
    for (const sd of [1, -1]) L.p((front + back) / 2 + 0.3 * k, ya, sd * 1.3 * k).p((front + back) / 2 + 0.2 * k, ya - 0.1 * k, sd * 2.5 * k).end();
  }, false, "spine");
  group(fixed, V.blueDim, 0.85, 0.5, (L) => {
    const S = spineOf(k), top = 9.8;
    for (let y = -4.4; y <= top; y += 1.6) {
      const w = CORD / 2 + (y > 9.4 ? Math.min(0.25, (y - 9.4) * 0.12) : 0);
      L.ellipse([P(S.canalMid(y) - (y > 8.5 ? (y - 8.5) * 0.12 : 0), 0).x, P(0, y).y, 0], [w * k, 0, 0], [0, 0, w * 1.3 * k], 16);
    }
    for (const sd of [1, -1]) {
      for (let y = -4.6; y <= top; y += 0.4) L.p(P(S.canalMid(y) - (y > 8.5 ? (y - 8.5) * 0.12 : 0), 0).x, P(0, y).y, sd * (CORD / 2) * 1.3 * k);
      L.end();
    }
  }, false, "spine");

  // ---- nasal cavity: the septum is the 2D outline; its side walls and the turbinates beside it
  group(fixed, V.blueDim, 0.9, 0.7, (L) => {
    for (const s of [1, -1]) {
      for (const p of prof.nasal) L.p(p.x, p.y, s * 1.2 * k);
      L.end(true);
      for (const tb of prof.turbinates) {
        for (const p of tb) L.p(p.x, p.y, s * 0.95 * k);
        L.end();
      }
    }
  });

  // ---- upper teeth on their arch, the palate's vault between them
  const arch = (front: number, depth: number, halfW: number) => {
    // x(z) = front − depth·(|z|/halfW)^1.85, sampled along its length
    const pts: Vec[] = [];
    for (let i = 0; i <= 60; i++) {
      const z = (halfW * i) / 60;
      pts.push({ x: front - depth * Math.pow(z / halfW, 1.85), y: z });
    }
    return { pts, cum: cumulative(pts) };
  };
  const teeth = (L: Lines, front: number, depth: number, halfW: number, spec: readonly (readonly [number, number, number])[], occ: (u: number) => number, dir: 1 | -1, M?: MeshData, far = false) => {
    const a = arch(front, depth, halfW);
    const len = a.cum[a.cum.length - 1];
    const total = spec.reduce((s, q) => s + q[0], 0);
    const scale = (0.97 * len) / (total * k);
    for (const side of [1, -1]) {
      let s0 = 0;
      for (const [w0, h0, th0] of spec) {
        const w = w0 * k * scale, h = h0 * k, th = th0 * k;
        const tc = (s0 + w / 2) / len;
        s0 += w;
        const c = along(a.pts, a.cum, tc);
        const c1 = along(a.pts, a.cum, Math.min(1, tc + 0.01)), c0 = along(a.pts, a.cum, Math.max(0, tc - 0.01));
        // tangent along the arch (x, z) and the outward normal
        let tx = c1.x - c0.x, tz = c1.y - c0.y;
        const tl = Math.hypot(tx, tz) || 1;
        tx /= tl;
        tz /= tl;
        const nx = tz, nz = -tx; // outward (front at the midline)
        const y0 = occ(c.y / halfW);
        const P3 = (u: number, v: number, inward = 0): V3 => [c.x + tx * u - nx * inward, y0 + dir * v, side * (c.y + tz * u - nz * inward)];
        // the face towards the lips and cheeks: flat biting edge, narrowing to the gum
        const face = ([[-0.5, 0], [-0.5, 0.55], [-0.38, 1], [0, 1.08], [0.38, 1], [0.5, 0.55], [0.5, 0]] as const).map(([u, v]) => P3(u * w, v * h));
        for (const q of face) L.p(...q);
        L.end(true);
        // as a solid: the face pushed inward by the tooth's thickness
        if (!(far && side > 0)) M?.prism(face, [-nx, 0, -side * nz], th);
        // the biting surface
        for (const [u, v] of [[-0.45, 0.1], [0.45, 0.1], [0.45, 0.9], [-0.45, 0.9]] as const) L.p(...P3(u * w, 0, v * th));
        L.end(true);
      }
    }
  };
  const upFront = P(7.3, 0).x, upDepth = 4.2 * k, upHalf = 2.65 * k;
  group(fixed, V.blue, 1.0, 0.8, (L) => teeth(L, upFront, upDepth, upHalf, UPPER_TEETH, (u) => (7.95 + 0.3 * u * u) * k, 1), false, "bone");
  group(fixed, V.blueMid, 1.0, 0.6, (L) => {
    for (const i of [0, 2, 4, 5, 6, 7]) {
      const m = prof.palOral[i];
      // the arch's half-width at this depth, inside the teeth
      const u = Math.max(0, (upFront - m.x) / upDepth);
      const za = (u >= 1 ? upHalf : upHalf * Math.pow(u, 1 / 1.85)) - 0.45 * k;
      const ya = (8.95 + 0.3 * Math.min(1, za / upHalf) ** 2) * k;
      if (za < 0.6 * k || m.y < ya + 0.15 * k) continue;
      for (let j = 0; j <= 20; j++) {
        const z = za * (j / 10 - 1);
        L.p(m.x, ya + (m.y - ya) * Math.pow(1 - Math.pow(Math.abs(z) / za, 2.4), 0.7), z);
      }
      L.end();
    }
  });

  // ---- the mandible (rest pose; the jaw turns it about the condyles)
  const M = (x: number, y: number, z: number): V3 => {
    const p = P(x, y);
    // kept under the skin (a measured or default head can be narrower at the jaw's angle than the template's mandible)
    const s = head.at(p.y), zMax = s ? sideZ(s, p.x) - 0.45 * k : Infinity;
    return [p.x, p.y, zMax > 0 && Math.abs(z * k) > zMax ? Math.sign(z) * zMax : z * k];
  };
  /** a smooth curve through mandible landmarks (template x, y and z) */
  const mline = (L: Lines, pts: [number, number, number][], side: number) => {
    const q = pts.map(([x, y, z]) => M(x, y, side * z));
    for (let i = 0; i < q.length - 1; i++) {
      const p0 = q[Math.max(0, i - 1)], p1 = q[i], p2 = q[i + 1], p3 = q[Math.min(q.length - 1, i + 2)];
      for (let j = 0; j < 4; j++) {
        const t = j / 4, t2 = t * t, t3 = t2 * t;
        const c = (a: number, b: number, cc: number, d: number) => 0.5 * (2 * b + (-a + cc) * t + (2 * a - 5 * b + 4 * cc - d) * t2 + (-a + 3 * b - 3 * cc + d) * t3);
        L.p(c(p0[0], p1[0], p2[0], p3[0]), c(p0[1], p1[1], p2[1], p3[1]), c(p0[2], p1[2], p2[2], p3[2]));
      }
    }
    L.p(...q[q.length - 1]);
    L.end();
  };
  group(jaw, V.red, 1.25, 0.9, (L) => {
    for (const side of [1, -1]) {
      // lower border, then the ramus up to the condyle
      mline(L, [[6.4, 4.6, 0], [5.6, 4.45, 1.5], [4.5, 4.4, 2.6], [3.2, 4.5, 3.5], [1.8, 4.85, 4.15], [0.4, 5.6, 4.6], [-0.55, 6.6, 4.85], [-0.9, 7.6, 4.9], [-1.45, 8.9, 4.95], [-1.9, 9.7, 5.0], [-2.15, 10.2, 5.0]], side);
      // condyle neck forward, the notch, the coronoid and the ramus' front edge down to the teeth
      mline(L, [[-1.8, 10.25, 4.95], [-0.9, 9.4, 4.85], [0.15, 10.1, 4.6], [0.6, 8.9, 4.35], [1.1, 7.7, 4.0], [1.9, 7.2, 3.55]], side);
      const c = M(-2.5, 10.5, side * 4.95);
      L.ellipse(c, [0.45 * k, 0, 0], [0, 0.12 * k, 0.85 * k], 16);
    }
  });
  group(jaw, V.red, 1.0, 0.55, (L) => {
    for (const side of [1, -1]) {
      // the alveolar border along the lower teeth, and the body's height at a few places
      mline(L, [[1.9, 7.2, 3.55], [3.0, 7.15, 3.15], [4.3, 7.1, 2.6], [5.4, 7.05, 1.85], [6.2, 7.05, 1.05], [6.72, 7.15, 0]], side);
      for (const [xa, za, xb, yb, zb] of [[3.0, 3.15, 3.2, 4.5, 3.5], [5.4, 1.85, 5.6, 4.45, 1.5], [1.9, 3.55, 1.8, 4.85, 4.15]]) mline(L, [[xa, 7.15, za], [(xa + xb) / 2, 5.9, (za + zb) / 2 + 0.15], [xb, yb, zb]], side);
    }
  });
  // the chin on the midline: the 2D view's jaw outline
  const chinL = new Lines();
  mline(chinL, [[7.25, 6.75, 0], [7.4, 5.4, 0], [6.4, 4.6, 0], [5.6, 5.0, 0], [5.9, 6.2, 0], [6.45, 6.55, 0]], 1);
  const chin = chinL.lines[0];
  const loFront = P(6.98, 0).x, loDepth = 4.0 * k, loHalf = 2.5 * k;
  group(jaw, V.blue, 1.0, 0.8, (L) => teeth(L, loFront, loDepth, loHalf, LOWER_TEETH, (u) => (7.75 + 0.45 * Math.pow(u, 1.5)) * k, -1));

  // eyes: the 2D view draws one on the midline; here they sit either side of the nose
  // (a measured head's eye at the form's height, sunk into its own cheek's surface 0.9 cm, a little
  // less than the template's 1.0: a broad face closes round the eye sooner)
  // (a measured head's from its CT, where they are; showing at least as far as the template's do)
  const eyeZ = form?.eyeZ ?? 3.15 * k;
  const eyeQ = form ? head.at(form.eye[1] - 0.05) : null;
  // (a head with a skin mesh has its own eyes' place and size: lids round them, nothing to bring forward)
  const eyeC = form?.mesh && form.eyeR ? { x: form.eye[0], y: form.eye[1] } : form && eyeQ ? { x: form.eyeZ ? Math.max(form.eye[0], frontX(eyeQ, eyeZ, true) - EYE_SHOWS * k) : frontX(eyeQ, 3.15 * k, true) - 0.9, y: form.eye[1] - (form.eyeZ ? 0 : 0.05) } : B(6.15, 15.35);
  const center = new THREE.Vector3(0.3 * k, (head.y0 + head.y1) / 2, 0);
  const eyes: V3[] = [[eyeC.x, eyeC.y, eyeZ], [eyeC.x, eyeC.y, -eyeZ]], eyeR = form?.mesh && form.eyeR ? form.eyeR : 1.05 * k;

  // ---- the same parts as surfaces
  /** a curve through mandible landmarks, as points */
  const mpts = (pts: [number, number, number][], side: number): V3[] => {
    const L = new Lines();
    mline(L, pts, side);
    const l = L.lines[0], out: V3[] = [];
    for (let i = 0; i < l.length; i += 3) out.push([l[i], l[i + 1], l[i + 2]]);
    return out;
  };
  /** n points evenly along a polyline */
  const even = (p: V3[], n: number): V3[] => {
    const cum = [0];
    for (let i = 1; i < p.length; i++) cum.push(cum[i - 1] + Math.hypot(p[i][0] - p[i - 1][0], p[i][1] - p[i - 1][1], p[i][2] - p[i - 1][2]));
    const len = cum[cum.length - 1], out: V3[] = [];
    let j = 0;
    for (let i = 0; i < n; i++) {
      const s = (len * i) / (n - 1);
      while (j < p.length - 2 && cum[j + 1] < s) j++;
      const t = (s - cum[j]) / Math.max(1e-9, cum[j + 1] - cum[j]);
      out.push([p[j][0] + (p[j + 1][0] - p[j][0]) * t, p[j][1] + (p[j + 1][1] - p[j][1]) * t, p[j][2] + (p[j + 1][2] - p[j][2]) * t]);
    }
    return out;
  };
  const surfaces = (cut: boolean): SurfaceSet => {
    const ringOf = (sec: Section, zf: number): number[] => {
      halfRing(sec, zf, half);
      const n = half.length / 2, pts: number[] = [];
      if (cut) {
        // the far half only: back to front at z ≤ 0
        for (let i = 0; i < n; i++) pts.push(half[2 * i], 0, -half[2 * i + 1]);
      } else {
        for (let i = 0; i < n; i++) pts.push(half[2 * i], 0, half[2 * i + 1]);
        for (let i = n - 2; i > 0; i--) pts.push(half[2 * i], 0, -half[2 * i + 1]);
      }
      return pts;
    };
    const lift = (pts: number[], y: number) => {
      for (let i = 1; i < pts.length; i += 3) pts[i] = y;
      return pts;
    };
    // skin: rings up the head; the lips' patch left open (the lips draw themselves)
    const skin = new MeshData();
    const rows: number[][] = [];
    // rows by height, with one exactly at each of the lips' patch's top and bottom: the hole's edge
    const heights: number[] = [];
    for (let y = head.y0 + 0.1 * k; y < head.y1 - 0.08 * k; y += 0.25 * k) if (Math.abs(y - lipTop) > 0.05 * k && Math.abs(y - lipBottom) > 0.05 * k) heights.push(y);
    heights.push(lipTop, lipBottom);
    heights.sort((p, q) => p - q);
    if (form?.mesh) {
      // a head with a skin mesh: its own triangles (cut open, the far half's: none reaching past the midline)
      const { pos, tris } = form.mesh;
      for (let i = 0; i < pos.length; i++) skin.pos.push(pos[i]);
      for (let t = 0; t < tris.length; t += 3) {
        const a = tris[t], b = tris[t + 1], c = tris[t + 2];
        if (cut && Math.max(pos[3 * a + 2], pos[3 * b + 2], pos[3 * c + 2]) > 1e-3) continue;
        skin.idx.push(a, b, c);
      }
    } else {
      for (const y of heights) {
        const sec = head.at(y);
        if (!sec || sec.W < 0.15 * k) continue;
        rows.push(lift(ringOf(sec, Math.min(0.6 * sec.W, 3.6 * k)), y));
      }
      skin.grid(rows, !cut);
      if (rows.length) skin.fan(rows[rows.length - 1], true);
    }
    const lipVert = new Set<number>();
    // a skin mesh keeps its own face round the lips: only its lips and the mouth's inside go (the
    // patch draws the lips: lipHoleOf), its edge round them laid each frame on the lips' outline and
    // the skin round it carried along (mouthRingOf, mouthRingNow)
    if (form?.mesh) lipHoleOf({ head, condyle, lipHalf }, model, frame, artic, skin.pos, lipVert);
    const follow = form?.mesh ? mouthRingOf(skin.pos, skin.idx, lipVert, k) : undefined;
    for (let i = 0; !form?.mesh && i < skin.pos.length / 3; i++) {
      const x = skin.pos[3 * i], y = skin.pos[3 * i + 1], z = skin.pos[3 * i + 2], sec = head.at(y);
      if (sec && inLips(x, y, z, sec)) lipVert.add(i);
    }
    const kept: number[] = [];
    for (let t = 0; t < skin.idx.length; t += 3) {
      const a = skin.idx[t], b = skin.idx[t + 1], c = skin.idx[t + 2];
      // any corner inside: the hole runs along the rows at the patch's top and bottom and past its
      // sides, where the patch reaches on over the bare skin (lipSurface)
      if (!(lipVert.has(a) || lipVert.has(b) || lipVert.has(c))) kept.push(a, b, c);
    }
    skin.idx = kept;
    const nv = skin.pos.length / 3, w = new Float32Array(nv), cw = new Float32Array(nv);
    for (let i = 0; i < nv; i++) {
      w[i] = jawWeight(k, ph, skin.pos[3 * i], skin.pos[3 * i + 1]);
      cw[i] = cheekWeight(k, ph, skin.pos[3 * i], skin.pos[3 * i + 1]);
    }
    // A mesh's jaw weight runs along its surface: held where the bone carries the skin all the way
    // (over the mandible), where it stays (above the mouth's corners, behind the ramus, the neck's foot)
    // and round the lips' patch (whose edge takes jawWeight too), and between them the
    // smoothest (harmonic) fill. Set by height and depth alone, it gave the throat and the neck's top
    // a third of the jaw's turn, and the skin under the chin, wide open, folded over the throat.
    if (form?.mesh) {
      const P = form.mesh.pos, nfix = new Uint8Array(nv);
      for (let i = 0; i < nv; i++) {
        const x = P[3 * i], y = P[3 * i + 1], z = P[3 * i + 2], X = x / k, Yb = y / k;
        const Y = Yb >= 7 ? Yb : 7 - (7 - Yb) / ph;
        const nearLips = y > lipBottom - 0.4 * k && y < lipTop + 0.4 * k && Math.abs(z) < lipHalf + 0.5 * k && X > 2;
        // (what stays: above the mouth's corners and behind the ramus; under the jaw, only the neck's foot)
        const stays = 1 - smooth(7.6, 9.1, Y) < 0.002 || smooth(interp(RAMUS_BACK, Y) - 5, interp(RAMUS_BACK, Y) - 0.3, X) < 0.002;
        if (nearLips || stays || Y < JAW_NECK) nfix[i] = 1;
        else if (w[i] > 0.998 && Y > interp(JAW_BORDER, X) - 0.3) nfix[i] = 1;
        if (Y < JAW_NECK) w[i] = 0;
      }
      harmonic(form.mesh.tris, P, nv, w, nfix);
      smoothOver(skin.idx, nv, cw, 3, 30);
    }

    // skull: the vault, under the skin by the scalp's thickness, from the brain's base up
    const skull = new MeshData();
    const t = 0.65 * k, srows: number[][] = [];
    for (let y = brain.y0 - 0.3 * k; y < head.y1 - t; y += 0.25 * k) {
      const sec = head.at(y);
      if (!sec || sec.W - t < 0.3 * k) continue;
      let inset = insetSection(sec, t);
      // a measured skin has the nose in it: the skull under it stops at the bone's front (the 2D skull)
      if (inset.ring) {
        let fx = Infinity;
        for (let i = 0; i < prof.skull.length - 1; i++) {
          const a = prof.skull[i], b = prof.skull[i + 1];
          if ((a.y - y) * (b.y - y) > 0 || a.y === b.y) continue;
          // (only a crossing in the head's front half: the outline is open, and at some heights
          // its one crossing is the back's)
          const x = a.x + ((y - a.y) / (b.y - a.y)) * (b.x - a.x);
          if (x > (sec.F + sec.Bk) / 2) fx = Number.isFinite(fx) ? Math.max(fx, x) : x;
        }
        if (Number.isFinite(fx)) {
          const r = inset.ring.slice();
          for (let i = 0; i < r.length / 2; i++) r[2 * i] = Math.min(r[2 * i], fx);
          inset = measured(r, undefined, inset.cx ?? 0);
        }
      }
      // a skin mesh's ears have their conchas, deeper than the rings (which have no ears) say: the
      // skull keeps under them (by the concha's ~1 cm), not showing through
      const e = form?.mesh ? form.ear : undefined;
      if (e && inset.ring) {
        const wy = smooth(e[2] - 0.5 * k, e[2] + 1.0 * k, y) * (1 - smooth(e[3] - 1.0 * k, e[3] + 0.5 * k, y));
        if (wy > 0) {
          const r = inset.ring.slice();
          for (let i = 0; i < r.length / 2; i++) {
            const wx = smooth(e[0] - 0.5 * k, e[0] + 0.8 * k, r[2 * i]) * (1 - smooth(e[1], e[1] + 1.2 * k, r[2 * i]));
            r[2 * i + 1] = Math.max(0, r[2 * i + 1] - 1.0 * k * wx * wy);
          }
          inset = measured(r, undefined, inset.cx ?? 0);
        }
      }
      srows.push(lift(ringOf(inset, 0.5 * inset.W), y));
    }
    skull.grid(srows, !cut);
    if (srows.length) skull.fan(srows[srows.length - 1], true);
    // cut open, the skull's own section on the midline (the 2D view's: the vault, the occipital bone
    // down to the foramen magnum, the clivus): bone round the brain's section, which lies over it, so
    // the skull's base shows between the brain and the spine instead of the brain sitting on the atlas
    if (cut && prof.skull.length > 3) {
      const o = prof.skull[0], e = prof.skull[prof.skull.length - 1];
      const ring = Math.hypot(o.x - e.x, o.y - e.y) < 1e-6 ? prof.skull.slice(0, -1) : prof.skull;
      const tri = THREE.ShapeUtils.triangulateShape(ring.map((p) => new THREE.Vector2(p.x, p.y)), []);
      const base = skull.pos.length / 3;
      for (const p of ring) skull.v(p.x, p.y, -0.03 * k);
      for (const [a, b, c] of tri) skull.idx.push(base + a, base + b, base + c);
    }

    // brain: its rings, as the wireframe draws them
    const brainM = new MeshData();
    const brows: number[][] = [];
    const N = 48;
    for (let y = brain.y0 + 0.05 * k; y < brain.y1 - 0.02 * k; y += 0.2 * k) {
      const sec = brain.at(y);
      if (!sec) continue;
      const row: number[] = [];
      const n = cut ? N / 2 : N;
      for (let i = 0; i <= n - (cut ? 0 : 1); i++) {
        const th = cut ? Math.PI + (i / n) * Math.PI : (i / n) * Math.PI * 2, c = Math.cos(th), sn = Math.sin(th);
        const pp = c >= 0 ? sec.pf : sec.pb;
        const x = c >= 0 ? sec.xw + (sec.Fs - sec.xw) * Math.pow(c, 2 / pp) : sec.xw - (sec.xw - sec.Bk) * Math.pow(-c, 2 / pp);
        row.push(x, y, Math.sign(sn) * sec.W * Math.pow(Math.abs(sn), 2 / pp));
      }
      brows.push(row);
    }
    brainM.grid(brows, !cut);
    if (brows.length) {
      // (cut open, the closing triangle's straight edge meets the section)
      brainM.fan(brows[0], true);
      brainM.fan(brows[brows.length - 1], true);
    }
    // cut open, the brain shows its section on the midline: the hull's own edge there, filled
    if (cut && brows.length > 2) {
      const outline: Vec[] = [];
      for (const r of brows) outline.push({ x: r[r.length - 3], y: r[r.length - 2] });
      for (let j = brows.length - 1; j >= 0; j--) outline.push({ x: brows[j][0], y: brows[j][1] });
      const tri = THREE.ShapeUtils.triangulateShape(outline.map((p) => new THREE.Vector2(p.x, p.y)), []);
      const base = brainM.pos.length / 3;
      for (const p of outline) brainM.v(p.x, p.y, 0);
      for (const [a, b, c] of tri) brainM.idx.push(base + a, base + b, base + c);
    }

    // a skin mesh's eye sockets go deeper than the rings round them: the skull and brain, inset from
    // the rings, showed through beside the nose (a woman's), so they keep behind the mesh's front
    if (form?.mesh) {
      const under = frontUnder(skin.pos, 0.2 * k);
      under(skull.pos, 0.3 * k);
      under(brainM.pos, 0.6 * k);
    }

    // spine: the vertebral bodies, the dens, and the cord
    const spine = new MeshData();
    const S = spineOf(k), hb = S.bodyH / 2;
    S.levels.forEach((lv, i) => {
      const lo = P(lv.front, lv.y - hb), hi = P(lv.front, lv.y + hb);
      spine.cylinder(P(lv.front - BODY_D / 2, 0).x, 0, (BODY_D / 2) * k, (0.85 + 0.04 * i) * k, lo.y, hi.y);
      if (i === 0) {
        const d0 = P(S.densFront - DENS_W / 2, 0).x, top = P(0, S.densTop).y;
        spine.cylinder(d0, 0, (DENS_W / 2) * k, (DENS_W / 2) * k, hi.y, top - 0.1 * k, 14);
      }
    });
    for (let y = -4.4; y < 9.8; y += 0.4) {
      const at = (yy: number) => P(S.canalMid(yy) - (yy > 8.5 ? (yy - 8.5) * 0.12 : 0), 0).x;
      spine.cylinder(at(y), 0, (CORD / 2) * k, (CORD / 2) * 1.3 * k, P(0, y).y, P(0, y + 0.42).y, 12);
    }

    // teeth: the same prisms as their outlines
    const upper = new MeshData(), lower = new MeshData(), scratch = new Lines();
    teeth(scratch, upFront, upDepth, upHalf, UPPER_TEETH, (u) => (7.95 + 0.3 * u * u) * k, 1, upper, cut);
    teeth(scratch, loFront, loDepth, loHalf, LOWER_TEETH, (u) => (7.75 + 0.45 * Math.pow(u, 1.5)) * k, -1, lower, cut);

    // mandible: a ribbon from its lower border up to the alveolar border, the ramus' front edge,
    // the coronoid, the notch and the condyle
    const mand = new MeshData();
    for (const side of cut ? [-1] : [1, -1]) {
      const lowerB = even(mpts([[6.4, 4.6, 0], [5.6, 4.45, 1.5], [4.5, 4.4, 2.6], [3.2, 4.5, 3.5], [1.8, 4.85, 4.15], [0.4, 5.6, 4.6], [-0.55, 6.6, 4.85], [-0.9, 7.6, 4.9], [-1.45, 8.9, 4.95], [-1.9, 9.7, 5.0], [-2.15, 10.2, 5.0]], side), 48);
      const upperB = even(mpts([[6.72, 7.15, 0], [6.2, 7.05, 1.05], [5.4, 7.05, 1.85], [4.3, 7.1, 2.6], [3.0, 7.15, 3.15], [1.9, 7.2, 3.55], [1.1, 7.7, 4.0], [0.6, 8.9, 4.35], [0.15, 10.1, 4.6], [-0.9, 9.4, 4.85], [-1.8, 10.25, 4.95]], side), 48);
      mand.grid([lowerB.flat(), upperB.flat()], false);
    }

    const eyesM = new MeshData();
    for (const e of eyes) if (!cut || e[2] < 0) eyesM.sphere(e, eyeR, 18);

    // ears, on a head without a skin mesh (a mesh has its own): each a dish inside its outlines,
    // standing off the skin as they do (the rings have none: tools/head/head_tail.py takes them
    // out). The rim runs over the helix and back over the
    // tragus; rings shrink from it to the concha, whose floor lies just on the skin, rising as the
    // square of the way out from a third of it (over the antihelix about where its line runs)
    const earsM = new MeshData();
    for (const side of form?.mesh ? [] : cut ? [-1] : [1, -1]) {
      const helix = catmullRom(EAR_HELIX.map(([x, y]) => onHead(x, y)), 4);
      const front = catmullRom([EAR_HELIX[EAR_HELIX.length - 1], ...EAR_TRAGUS, EAR_HELIX[0]].map(([x, y]) => onHead(x, y)), 4);
      const rim: [Vec, number][] = [...helix.map((p, i): [Vec, number] => [p, earRimOff(i / (helix.length - 1)) * k]), ...front.map((p, i): [Vec, number] => [p, (0.25 + 0.1 * Math.sin((Math.PI * i) / front.length)) * k])];
      const c = onHead(...EAR_CONCHA), floor = 0.12 * k, rows: number[][] = [];
      for (const t of [0.12, 0.25, 0.38, 0.5, 0.62, 0.74, 0.86, 1]) {
        const u = Math.max(0, (t - 0.33) / 0.67), row: number[] = [];
        for (const [p, off] of rim) {
          const x = c.x + t * (p.x - c.x), y = c.y + t * (p.y - c.y), s = head.at(y);
          row.push(x, y, side * ((s ? sideZ(s, x) : 0) + floor + (off - floor) * u * u));
        }
        rows.push(row);
      }
      earsM.grid(rows, true);
      earsM.fan(rows[0], true);
    }

    return {
      fixed: [["skull", skull], ["brain", brainM], ["spine", spine], ["teeth", upper], ["eyes", eyesM], ["ears", earsM]],
      jaw: [["jaw", mand], ["teeth", lower]],
      skin: { data: skin, rest: new Float32Array(skin.pos), w, c: cw, follow },
    };
  };
  return { model, head, condyle, lipHalf, lipTop, lipBottom, center, shell, fixed, jaw, chin, eyes, eyeR, surfaces, meshSkin: !!form?.mesh };
}

// ------------------------------------------------------------------ the renderer

interface Particle {
  s: number;
  u: number;
  v: number;
  life: number;
  px: number;
  py: number;
  pz: number;
}

/** what the tongue, jaw and lips looked like a moment ago */
interface Echo {
  t: number;
  lines: { a: Float32Array; color: string }[];
}
const ECHO_AGES = [0.09, 0.06, 0.03];

/** the head at rest: the jaw and lips closed (what its shapes are built for) */
export const REST_ARTIC: Readonly<HumanArtic> = { ...NEUTRAL, jaw: 0, lipAp: 0, labiodental: 0 };

/** How the head is drawn when a body wears it (src/rig/). As `APP_DRAWING`, it's the app's head. */
export interface HeadDrawing {
  /** how bright the insides are (1: as the app): the cut-away section, the airway and the air in
   *  it, the tongue, velum, epiglottis and larynx, the brain, vertebrae, nasal cavity and palate */
  inner: number;
  /** the jaw and the teeth */
  bone: number;
  /** the skin's profile on the midline (brow, nose, lips, chin, and on over the crown) */
  outline: number;
  /** the head's own wireframe skin */
  shell: number;
  /** the eyes, the nose and the lips; above 1 they're also drawn wider, and the nose in the eyes' blue */
  features: number;
  /** the lips' patch draws its own few lines of skin (false: a body's skin covers the mouth) */
  lipSkin: boolean;
  /** the head's turn is its body's: the voice's nods and tilts aren't applied */
  mounted: boolean;
  /** the lines fade out going down to height `y`, over `band` (body cm), where a neck takes over */
  fade: { y: number; band: number } | null;
  /** parts drawn otherwise than `inner` has them (a body that draws its own): the brain, the
   *  skull's section, the cervical spine; and the ears (1 unless set); `pop`: the eyes, nose and
   *  lips drawn this much wider (unset: wider with `features` over 1, up to 1.35), and the
   *  nose's ridge with them, to stand out from what's behind them */
  parts?: { brain?: number; skull?: number; spine?: number; ears?: number; pop?: number };
}
export const APP_DRAWING: Readonly<HeadDrawing> = { inner: 1, bone: 1, outline: 1, shell: 1, features: 1, lipSkin: true, mounted: false, fade: null };

export class Anatomy3D {
  readonly scene = new THREE.Scene();
  readonly camera = new THREE.PerspectiveCamera(24, 1, 5, 2000);
  private readonly beams = new Beams();
  private rest: Rest | null = null;
  /** the head form the rest was built with (headForm.ts): a new one rebuilds it */
  private restRev = -1;
  private w = 1;
  private h = 1;
  /** a narrow screen: readouts above and below the head (as the 2D view) */
  compact = false;
  /** no readouts beside the head: keep it in the middle of a wide screen too */
  centred = false;
  /** how it's drawn (see HeadDrawing): the app's head unless a body wears it */
  drawing: HeadDrawing = { ...APP_DRAWING };
  /** which way the turned home view shows the face: 1 to the right, −1 to the left (a duet's
   *  second head, so the two sing towards each other) */
  facing: 1 | -1 = 1;
  /** the eyes look into the camera (as far as eyes turn) instead of wandering: a body's
   *  speaker addressing the viewer. The app's head leaves it off. */
  gazeAtCamera = false;
  private clock = 0;
  private readonly gaze = new Gaze();
  /** brows, lids, cheeks and the head's nods, from the voice (the view updates it) */
  face = new Expression();
  /** the camera in the head's own frame (the head nods and sways under it) */
  private readonly eye = new THREE.Vector3();
  private readonly turn = new THREE.Quaternion();
  private readonly euler = new THREE.Euler();
  private strobe = 0;
  private readonly tmp = new Poly();
  private readonly particles: Particle[] = [];
  private echoes: Echo[] = [];
  private lastEcho = -1;
  private sparkSeed = 7;
  /** the body's scale this frame */
  private k = 1;
  /** the airway's cross-sections this frame: centre, the grid line's direction, half-gap, half-width */
  private ring = { n: 0, s: new Float64Array(80), cx: new Float64Array(80), cy: new Float64Array(80), ux: new Float64Array(80), uy: new Float64Array(80), a: new Float64Array(80), b: new Float64Array(80) };
  private readonly v3 = new THREE.Vector3();
  private readonly right = new THREE.Vector3();
  private readonly toHead = new THREE.Matrix4();
  /** The parts as shaded surfaces, cut open down the middle or whole, each part shown or not
   *  (null: the wireframe alone). The app's own head sets it each frame. */
  surfaces: { cut: boolean; parts: { skin: boolean; face: boolean; jaw: boolean; skull: boolean; brain: boolean; spine: boolean; inside: boolean; ears?: boolean } } | null = null;
  private readonly surf = new THREE.Group();
  private readonly jawSurf = new THREE.Group();
  private built: { rest: Rest; cut: boolean; meshes: [SurfacePart, THREE.Mesh][]; skin: THREE.Mesh; set: SurfaceSet } | null = null;
  private readonly materials = new Map<SurfacePart, THREE.MeshLambertMaterial>();
  /** the narrowest constriction this frame (for the measurement label), body cm */
  caliper: { x: number; y: number; z: number; area: number } | null = null;

  constructor() {
    this.scene.add(this.beams.group);
    this.scene.add(surfaceLights());
    this.beams.group.add(this.surf);
    this.surf.add(this.jawSurf);
    this.jawSurf.matrixAutoUpdate = false;
    this.scene.fog = new THREE.Fog(0x000000, 50, 100);
    for (let i = 0; i < 200; i++) this.particles.push({ s: Math.random() * 17, u: Math.random() * 2 - 1, v: Math.random() * 2 - 1, life: Math.random(), px: NaN, py: NaN, pz: NaN });
  }

  /** Ink on paper (an old anatomy plate) or beams: the lines, and the fog that fades them with
   *  depth toward the ground they're drawn on. */
  setPlate(on: boolean): void {
    this.beams.setPlate(on);
    (this.scene.fog as THREE.Fog).color.set(on ? 0xffffff : 0x000000);
  }

  /** the group the head's lines are drawn in (its own nods and tilts turn it, unless `drawing.mounted`) */
  get headGroup(): THREE.Group {
    return this.beams.group;
  }

  // ---- the head's skin as a surface, for a renderer that draws it as a mesh (src/rig/head.ts)
  /** the head's lowest and highest points, and its cross-section at a height (front, back and
   *  half-width), body cm */
  headShape(model: VoiceModel): { y0: number; y1: number; at: (y: number) => { F: number; Bk: number; W: number } | null } {
    const h = this.restFor(model).head;
    return { y0: h.y0, y1: h.y1, at: (y) => h.at(y) };
  }

  /** The point of the head's skin at height y, `turn` radians round its cross-section from the
   *  front (0) to the back (±π; negative on the −z side); rest pose, body cm; null above or below
   *  the head. The cross-sections are level slices, which leave the lower face a box with a ledge
   *  all round under it; here the skin under the jaw's lower border (which rises from the chin to
   *  the ear) is drawn in to the neck, so the jaw has an edge and the neck runs up behind it.
   *  `face` is how much the point is the face's (1) rather than the neck's under the jaw (0), and 0
   *  round the back, where there is no jaw. */
  skinAt(model: VoiceModel, y: number, turn: number): { x: number; z: number; face: number } | null {
    const r = this.restFor(model), s = r.head.at(y);
    if (!s) return null;
    const k = model.tract.scale, ph = model.bodyParams.pharynx;
    const ring = (q: Section) => {
      const t = Math.min(Math.PI, Math.abs(turn)), sg = turn < 0 ? -1 : 1;
      if (q.ring) {
        const [x, z] = ringAt(q.ring, Math.PI - t);
        return { x, z: sg * z };
      }
      if (t <= Math.PI / 2) {
        const z = q.W * Math.pow(Math.sin(t), 2 / q.pf);
        return { x: frontX(q, z), z: sg * z };
      }
      return { x: q.xw - (q.xw - q.Bk) * Math.pow(Math.abs(Math.cos(t)), 2 / q.pb), z: sg * q.W * Math.pow(Math.sin(t), 2 / q.pb) };
    };
    const p = ring(s);
    // template coordinates: the jaw's border is drawn there
    const Y = y / k >= 7 ? y / k : 7 - (7 - y / k) / ph, X = p.x / k;
    const jawed = smooth(-3.6, -2.2, X);
    if (jawed <= 0 || Y > 11) return { ...p, face: 0 };
    // The jaw's border is drawn in the side view (x → y). From the front the jaw is a U: the chin
    // lowest, the border rising out to the angles. A point out to the side of the face stands for
    // a point of the jaw further back, along the jaw's arch in plan (7.5 at the chin back to −0.6
    // at the angles, 5 cm out), so the face's lower edge rises to the sides instead of running level.
    const Xj = Math.min(X, 7.5 - 8.1 * Math.pow(Math.min(1, Math.abs(p.z) / k / 5), 1.6));
    // the band over which the skin leaves the neck for the face: tight under the chin, wider back along the jaw
    const border = interp(JAW_BORDER, Math.min(8.6, Xj)), band = 1.6 - 1.25 * smooth(1, 6, Xj);
    const face = smooth(border - 0.25, border - 0.25 + band, Y);
    if (face >= 1) return { ...p, face: jawed };
    // the neck's ring, held from just under the chin upwards
    const NECK = 2.3, yn = (Y > NECK ? (NECK >= 7 ? NECK : 7 - (7 - NECK) * ph) : Y) * k;
    // a measured skin has its jaw's edge and the neck under it already: only the weight is wanted
    if (s.ring) return { ...p, face: jawed * face };
    const n = ring(r.head.at(Y > NECK ? yn : y) ?? s);
    const w = 1 - jawed * (1 - face);
    return { x: n.x + (p.x - n.x) * w, z: n.z + (p.z - n.z) * w, face: jawed * face };
  }

  /** the turn (as `skinAt`'s) of the skin's point nearest (x, z) at height y */
  skinTurn(model: VoiceModel, y: number, x: number, z: number): number {
    const s = this.restFor(model).head.at(y);
    if (!s) return Math.atan2(z, x);
    const sg = z < 0 ? -1 : 1;
    if (s.ring) return sg * (Math.PI - Math.atan2(Math.abs(z), (s.cx ?? 0) - x));
    const u = Math.min(1, Math.abs(z) / s.W);
    return sg * (x >= s.xw ? Math.asin(Math.pow(u, s.pf / 2)) : Math.PI - Math.asin(Math.pow(u, s.pb / 2)));
  }

  /** how much of the jaw's turn and the cheeks' puff a point of the skin takes (rest pose) */
  skinWeights(model: VoiceModel, x: number, y: number): { jaw: number; cheek: number } {
    const k = model.tract.scale, ph = model.bodyParams.pharynx;
    return { jaw: jawWeight(k, ph, x, y), cheek: cheekWeight(k, ph, x, y) };
  }

  /** where rest points of the skin are now (flat xyz in, flat xyz out): carried by the jaw and
   *  the cheeks by their weights; before the head's own turn (`headGroup`) */
  skinNow(model: VoiceModel, a: HumanArtic, rest: ArrayLike<number>, jaw: ArrayLike<number>, cheek: ArrayLike<number>, out: Float32Array): void {
    const r = this.restFor(model), k = model.tract.scale, phi = jawAngle(model, a.jaw), C = r.condyle;
    for (let i = 0; i < jaw.length; i++) {
      const z = rest[3 * i + 2];
      const [dx, dz] = puffAt(k, cheek[i], z, this.face.puff);
      const [x, y] = jaw[i] ? rotXY(rest[3 * i] + dx, rest[3 * i + 1], C, phi * jaw[i]) : [rest[3 * i] + dx, rest[3 * i + 1]];
      out[3 * i] = x;
      out[3 * i + 1] = y;
      out[3 * i + 2] = z + dz;
    }
  }

  /** The shaded skin as drawn for an articulation (body cm, before the head's own turn): its rest
   *  points carried by the jaw, the cheeks and, round a skin mesh's lips, the lips (`lips`, those points);
   *  and its triangles. */
  skinPosed(model: VoiceModel, a: HumanArtic): { pos: Float32Array; rest: Float32Array; idx: number[]; lips: Int32Array } {
    const rest = this.restFor(model), sk = rest.surfaces(false).skin, out = new Float32Array(sk.rest.length);
    this.skinNow(model, a, sk.rest, sk.w, sk.c, out);
    if (sk.follow) {
      const phi = jawAngle(model, a.jaw), lp = lipPatchOf(rest, model, model.frame(a), a, phi, this.face.puff);
      mouthRingNow(sk.follow, lp, model.tract.scale, rest.condyle, phi, this.face.puff, sk.rest, sk.w, sk.c, out, new Float32Array(sk.follow.disp.length), RING_SOLVE);
    }
    const lips = sk.follow ? Int32Array.from([...sk.follow.loop, ...sk.follow.free]) : new Int32Array(0);
    return { pos: out, rest: sk.rest, idx: sk.data.idx, lips };
  }

  /** the lips' patch (rest pose): between two heights, this far to each side, on the front */
  lipBox(model: VoiceModel): { bottom: number; top: number; half: number } {
    const r = this.restFor(model);
    return { bottom: r.lipBottom, top: r.lipTop, half: r.lipHalf };
  }

  /** The lips' line for an articulation (body cm, before the head's own turn), as the lips are
   *  drawn: the upper lip's edge and the lower's, each n + 1 points evenly across from the −z
   *  corner of the mouth to the +z, sharing their corners; one line when the lips are together. */
  lipEdges(model: VoiceModel, a: HumanArtic = REST_ARTIC, n = 24): { upper: Float32Array; lower: Float32Array } {
    const rest = this.restFor(model);
    const { pt, Wm, open } = this.lipPatch(rest, model, model.frame(a), a, jawAngle(model, a.jaw));
    const upper = new Float32Array(3 * (n + 1)), lower = new Float32Array(3 * (n + 1));
    for (let i = 0; i <= n; i++) {
      const z = -Wm + (2 * Wm * i) / n;
      upper.set(pt(true, 0, z), 3 * i);
      lower.set(open && i > 0 && i < n ? pt(false, 0, z) : upper.subarray(3 * i, 3 * i + 3), 3 * i);
    }
    return { upper, lower };
  }

  /** the point the head turns about (its nods and tilts; a body's neck), body cm */
  pivot(model: VoiceModel): THREE.Vector3 {
    return this.pivotOf(this.restFor(model), model.tract.scale, new THREE.Vector3());
  }

  private pivotOf(rest: Rest, k: number, out: THREE.Vector3): THREE.Vector3 {
    return out.set(-2.4 * k, rest.head.y0 + 0.42 * (rest.condyle.y - rest.head.y0), 0);
  }

  dispose(): void {
    this.beams.dispose();
    this.unbuild();
    this.tongueMesh?.geometry.dispose();
    this.tongueCut?.geometry.dispose();
    this.lipMesh?.geometry.dispose();
    if (this.iris) {
      this.iris[0].m.geometry.dispose();
      this.iris[0].g.geometry.dispose();
      (this.iris[0].g.material as THREE.Material).dispose();
    }
    for (const m of this.materials.values()) m.dispose();
  }

  private material(part: SurfacePart): THREE.MeshLambertMaterial {
    let m = this.materials.get(part);
    if (!m) {
      this.materials.set(part, (m = surfaceMaterial(part)));
      m.clippingPlanes = this.clip;
    }
    return m;
  }

  private unbuild(): void {
    if (!this.built) return;
    for (const [, m] of this.built.meshes) {
      m.removeFromParent();
      m.geometry.dispose();
    }
    this.built = null;
  }

  /** the surfaces in this frame's pose: the jaw's turn, the cheeks' puff; which parts show */
  private poseSurfaces(rest: Rest, k: number, phi: number, puff: number): void {
    const want = this.surfaces;
    this.surf.visible = !!want;
    this.beams.setDepth(!!want);
    // cut open: everything on the near side of the midline goes, lines and surfaces alike
    const clip = want?.cut ? this.clipPlanes : null;
    if (clip) clip[0].set(this.v3.set(0, 0, -1), 0.02 * k).applyMatrix4(this.beams.group.matrixWorld);
    this.clip = clip;
    this.beams.setClip(clip);
    for (const m of this.materials.values()) {
      if ((m.clippingPlanes === null) !== (clip === null)) {
        m.clippingPlanes = clip;
        m.needsUpdate = true;
      }
    }
    if (!want) return;
    if (!this.built || this.built.rest !== rest || this.built.cut !== want.cut) {
      this.unbuild();
      const set = rest.surfaces(want.cut);
      const meshes: [SurfacePart, THREE.Mesh][] = [];
      for (const [part, data] of set.fixed) {
        const m = new THREE.Mesh(data.geometry(), this.material(part));
        this.surf.add(m);
        meshes.push([part, m]);
      }
      for (const [part, data] of set.jaw) {
        const m = new THREE.Mesh(data.geometry(), this.material(part));
        this.jawSurf.add(m);
        meshes.push([part, m]);
      }
      const skin = new THREE.Mesh(set.skin.data.geometry(), this.material("skin"));
      this.surf.add(skin);
      meshes.push(["skin", skin]);
      this.built = { rest, cut: want.cut, meshes, skin, set };
    }
    const p = want.parts;
    const shown: Record<SurfacePart, boolean> = { skin: p.skin, ears: p.ears ?? true, skull: p.skull, brain: p.brain, spine: p.spine, jaw: p.jaw, teeth: p.jaw, eyes: p.face, iris: p.face, tongue: p.inside, tongueCut: p.inside, lips: p.skin };
    for (const [part, m] of this.built.meshes) m.visible = shown[part];
    // the jaw turns about the condyles
    const C = rest.condyle;
    this.jawSurf.matrix.makeTranslation(C.x, C.y, 0).multiply(this.m4.makeRotationZ(phi)).multiply(this.m4b.makeTranslation(-C.x, -C.y, 0));
    this.jawSurf.matrixWorldNeedsUpdate = true;
    // the skin follows the jaw and the cheeks as far as each point is weighted to (when they move)
    // (the tongue shows again when it is drawn this frame)
    if (this.tongueMesh) this.tongueMesh.visible = this.tongueCut!.visible = false;
    if (this.lipMesh) this.lipMesh.visible = false;
    if (!p.skin) this.skinPose.built = null;
    const fresh = this.skinPose.built !== this.built;
    if (p.skin && (fresh || this.skinPose.phi !== phi || this.skinPose.puff !== puff)) {
      this.skinPose = { built: this.built, phi, puff };
      const { rest: r0, w, c } = this.built.set.skin;
      const pos = this.built.skin.geometry.getAttribute("position") as THREE.BufferAttribute;
      const a = pos.array as Float32Array;
      for (let i = 0; i < w.length; i++) {
        const z = r0[3 * i + 2];
        const [dx, dz] = puffAt(k, c[i], z, puff);
        const ang = phi * w[i];
        const [x, y] = ang === 0 ? [r0[3 * i] + dx, r0[3 * i + 1]] : rotXY(r0[3 * i] + dx, r0[3 * i + 1], C, ang);
        a[3 * i] = x;
        a[3 * i + 1] = y;
        a[3 * i + 2] = z + dz;
      }
      pos.needsUpdate = true;
      this.built.skin.geometry.computeVertexNormals();
      this.built.skin.geometry.computeBoundingSphere();
    }
  }
  private skinPose: { built: unknown; phi: number; puff: number } = { built: null, phi: NaN, puff: NaN };
  private readonly clipPlanes = [new THREE.Plane()];
  /** the planes surfaces are cut at this frame (new materials take them too) */
  private clip: THREE.Plane[] | null = null;
  private readonly m4 = new THREE.Matrix4();
  private readonly m4b = new THREE.Matrix4();

  /** forget the motion so far (a replay jumped): the face's springs and held-note time, the
   *  outline echoes, the airflow's particle trails and the vocal folds' strobe phase */
  resetMotion(): void {
    this.face = new Expression();
    this.echoes = [];
    this.lastEcho = -1;
    this.strobe = 0;
    for (const p of this.particles) p.px = NaN;
  }

  resize(w: number, h: number): void {
    this.w = w;
    this.h = h;
    this.compact = w < 560;
    this.camera.aspect = w / h;
    // on a wide screen the head sits left of centre, leaving the right for the readouts
    if (this.compact || this.centred) this.camera.clearViewOffset();
    else this.camera.setViewOffset(w, h, 0.1 * w, 0, w, h);
    this.camera.updateProjectionMatrix();
    this.beams.setResolution(w, h);
    for (const p of this.particles) p.px = NaN;
  }

  /** the head's centre and camera positions for this body: the turned "home" view and the 2D view's side */
  poses(model: VoiceModel): { target: THREE.Vector3; home: THREE.Vector3; side: THREE.Vector3 } {
    const r = this.restFor(model);
    const half = Math.tan((this.camera.fov * Math.PI) / 360);
    // fit the head's height (and its width in a narrow screen) at a male's size, so bodies compare
    // (a head form taller than that: its own height)
    const tall = Math.max(15.2, (r.head.y1 - r.head.y0) / 2 + 0.6);
    const d = 1.1 * Math.max(tall / half, 11 / (half * Math.max(0.3, this.camera.aspect)));
    const target = r.center.clone();
    // facing left: the same three-quarter view from the head's other side
    const az = this.facing > 0 ? 0.62 : Math.PI - 0.62, el = 0.2;
    return {
      target,
      home: target.clone().add(new THREE.Vector3(Math.sin(az) * Math.cos(el), Math.sin(el), Math.cos(az) * Math.cos(el)).multiplyScalar(d)),
      side: target.clone().add(new THREE.Vector3(0, 0, this.facing * d)),
    };
  }

  private restFor(model: VoiceModel): Rest {
    if (!this.rest || this.rest.model !== model || this.restRev !== headFormRev()) {
      try {
        this.rest = buildRest(model);
      } catch (e) {
        // a measured head that passed the checks but can't be built: the template's instead
        if (!headFormFor(model)) throw e;
        // (the worn form is only on the adult male: on any other body it was a default head that failed)
        if (headFormWorn() && presetOf(model.body) === "male") refuseWornForm("This head form can't be built");
        else dropDefaultHeads();
        this.rest = buildRest(model);
      }
      this.restRev = headFormRev();
    }
    return this.rest;
  }

  /** body point → CSS px on the canvas */
  project(x: number, y: number, z: number, camera: THREE.Camera = this.camera): [number, number] {
    const v = this.v3.set(x, y, z).applyMatrix4(this.beams.group.matrixWorld).project(camera);
    return [((v.x + 1) / 2) * this.w, ((1 - v.y) / 2) * this.h];
  }

  /** CSS px per cm at a body point, across the screen */
  pxPerCmAt(x: number, y: number, z: number, camera: THREE.Camera = this.camera): number {
    // the camera's right brought into the head's frame (worn on a body, the head is turned with
    // it: the world's right added as is could point at the camera and measure next to nothing)
    const r = this.right.setFromMatrixColumn(camera.matrixWorld, 0).transformDirection(this.toHead.copy(this.beams.group.matrixWorld).invert());
    const [x0, y0] = this.project(x, y, z, camera);
    const [x1, y1] = this.project(x + r.x, y + r.y, z + r.z, camera);
    return Math.hypot(x1 - x0, y1 - y0);
  }

  /** the top of the head on screen (CSS px) and the head's scale there (px per body cm) */
  crown(model: VoiceModel): { x: number; y: number; cmPx: number } {
    const rest = this.restFor(model);
    const k = model.tract.scale;
    const s = rest.head.at(rest.head.y1 - 1.2 * k);
    const cx = s ? (s.F + s.Bk) / 2 : rest.center.x;
    const [x, y] = this.project(cx, rest.head.y1, 0);
    return { x, y, cmPx: this.pxPerCmAt(cx, rest.head.y1, 0) };
  }

  /** what the words at the mouth (and other overlays) need of this view */
  faceView(model: VoiceModel, f: HumanFrame, a: HumanArtic, camera: THREE.Camera = this.camera): FaceView {
    const lips = faceHandles(model, f, a).find((h) => h.id === "lips")!.pos;
    return {
      handles: faceHandles,
      X: (p) => this.project(p.x, p.y, 0, camera)[0],
      Y: (p) => this.project(p.x, p.y, 0, camera)[1],
      pxPerCm: this.pxPerCmAt(lips.x, lips.y, 0, camera),
    };
  }

  // ------------------------------------------------------------------ one frame
  update(model: VoiceModel, f: HumanFrame, a: HumanArtic, tele: TelemetryMessage | null, view: ViewFlags, dt: number): void {
    this.clock += dt;
    const rest = this.restFor(model);
    const k = model.tract.scale;
    const face = this.face;
    this.headPose(rest, k);
    const phi = jawAngle(model, a.jaw);
    const C = rest.condyle;
    this.poseSurfaces(rest, k, phi, face.puff);
    const solid = this.surfaces?.parts;
    const B = this.beams;
    // dim with depth: full brightness up to just in front of the head's middle
    const dist = this.camera.position.distanceTo(rest.center);
    const fog = this.scene.fog as THREE.Fog;
    fog.near = dist - 3 * k;
    fog.far = dist + 30 * k;

    B.begin();
    const flat = (pts: Vec[], z = 0): Float32Array => {
      const o = new Float32Array(pts.length * 3);
      pts.forEach((p, i) => {
        o[3 * i] = p.x;
        o[3 * i + 1] = p.y;
        o[3 * i + 2] = z;
      });
      return o;
    };
    // The midsagittal section is the 2D view's drawing: full on from the side, but seen edge-on (from
    // the front, back or above) its lines pile into one bright bar down the middle, so it fades as
    // the head turns and the 3D shapes take over; the articulators' outlines fade less.
    const toCam = this.v3.copy(this.eye).sub(rest.center).normalize();
    const side = smooth(0.25, 0.8, Math.abs(toCam.z));
    const cut = 0.22 + 0.78 * side, artCut = 0.45 + 0.55 * side;
    const line = (pts: Vec[], color: string, w: number, o: { alpha?: number; hot?: boolean; close?: boolean } = {}, fade = cut) => B.line(flat(pts), pts.length, color, w, { ...o, alpha: (o.alpha ?? 1) * fade });
    const rot = (x: number, y: number, ang: number): [number, number] => (ang === 0 ? [x, y] : rotXY(x, y, C, ang));
    this.k = k;

    // ---- the fixed and jaw-carried structures, each as bright as `drawing` has it
    // (with `pop` the features' width is set apart from their brightness: bright enough to widen them would wash their colours to white)
    const d = this.drawing, pop = d.parts?.pop, widen = pop ?? Math.min(1.35, 1 + 0.45 * Math.max(0, d.features - 1));
    B.fade = d.fade;
    for (const g of rest.fixed) {
      const feature = g.kind === "feature";
      B.gain = feature ? d.features : g.kind === "bone" ? d.bone : g.kind === "outer" ? (d.parts?.ears ?? 1) : g.kind === "brain" ? (d.parts?.brain ?? d.inner) : g.kind === "spine" ? (d.parts?.spine ?? d.inner) : d.inner;
      // a part drawn as a surface keeps only its outlines on the midline
      if (solid && ((g.kind === "brain" && solid.brain) || (g.kind === "spine" && solid.spine) || (g.kind === "bone" && solid.jaw))) continue;
      const color = feature && d.features > 1 ? V.blue : g.color;
      for (const l of g.lines) B.line(l, l.length / 3, color, feature ? g.width * widen : g.width, { alpha: g.alpha, hot: g.hot });
    }
    B.gain = d.bone;
    for (const g of rest.jaw) {
      for (const l of g.lines) {
        const P = this.tmp.reset();
        for (let i = 0; i < l.length; i += 3) {
          const [x, y] = rot(l[i], l[i + 1], phi);
          P.p(x, y, l[i + 2]);
        }
        B.poly(P, g.color, g.width, { alpha: g.alpha, hot: g.hot });
      }
    }
    B.gain = d.shell;
    for (const sk of d.shell > 0 && !solid?.skin ? rest.shell : []) {
      const P = this.tmp.reset();
      for (let i = 0; i < sk.w.length; i++) {
        const z = sk.a[3 * i + 2];
        const [dx, dz] = puffAt(k, sk.c[i], z, face.puff);
        const [x, y] = rot(sk.a[3 * i] + dx, sk.a[3 * i + 1], phi * sk.w[i]);
        P.p(x, y, z + dz);
      }
      B.poly(P, V.blueDim, 0.85, { alpha: 0.42 });
    }

    // ---- the midsagittal section, as the 2D view draws it
    const G = buildProfile(model, f, a);
    B.gain = d.parts?.skull ?? d.inner;
    line(G.inset, V.blueDim, 0.9, { alpha: 0.5 });
    line(G.skull, V.blueDim, 0.9, { close: true, alpha: 0.6 });
    B.gain = d.parts?.brain ?? d.inner;
    line(G.brain, V.blueMid, 1.0, { close: true, alpha: 0.75 });
    line(G.sulcus, V.blueDim, 0.9);
    B.gain = d.inner;
    line(G.nasal, V.blueMid, 1, { close: true });
    line(G.palOral, V.blueMid, 1.1);
    line(G.palNasal, V.blueMid, 1.1);
    B.gain = d.outline;
    line(G.skinLower, V.blue, 1.5);
    line(G.skinUpper, V.blue, 1.5);
    B.gain = d.inner;
    line(G.outerWall, V.blue, 1.4, { hot: true });
    line(f.inner, V.blue, 1.3, { alpha: 0.9 });
    line(G.glottisWall, V.blue, 1.2, { alpha: 0.8 });

    B.gain = d.features;
    this.eyes(rest, dt, widen);
    if (pop) {
      // the nose's ridge, from the bridge down to under its tip (the midline profile's own piece of it)
      const By = (Y: number) => bodyPoint(model)(0, Y).y, lo = By(10.9), hi = By(15.0);
      const ridge: Vec[] = [];
      for (const q of G.skinUpper) {
        if (q.y >= lo && q.y <= hi) ridge.push(q);
        else if (ridge.length) break;
      }
      if (ridge.length > 1) B.line(flat(ridge), ridge.length, V.blue, 1.4 * widen);
    }
    B.gain = d.inner;
    this.airway(model, f, tele, view, k);
    this.velum(f, k);
    this.epiglottis(f, k, artCut);
    this.larynx(model, f, a, tele, k, dt, rest.head.y0, cut);

    const tongueOutline = flat(f.tongue);
    const soft = (v: Vec[], it: number) => flat(chaikin(v.map((p) => [p.x, p.y] as Pt), it).map(([x, y]) => ({ x, y })));
    const upperLip = soft(f.upperLip, 2), lowerLip = soft(f.lowerLip, 2);
    B.gain = d.features;
    const mouth = this.lips(rest, model, f, a, phi, widen);
    const chin = rest.chin;
    const chinNow = new Float32Array(chin.length);
    for (let i = 0; i < chin.length; i += 3) {
      const [x, y] = rot(chin[i], chin[i + 1], phi);
      chinNow[i] = x;
      chinNow[i + 1] = y;
    }

    // afterglow: where the tongue, jaw and lips were a moment ago
    if (tele && this.clock - this.lastEcho >= 0.028) {
      this.lastEcho = this.clock;
      const lines = [{ a: tongueOutline, color: V.green }, { a: chinNow, color: V.red }, { a: upperLip, color: V.pink }, { a: lowerLip, color: V.pink }];
      if (mouth) lines.push({ a: mouth, color: V.pink });
      this.echoes.push({ t: this.clock, lines });
      while (this.echoes.length && this.clock - this.echoes[0].t > 0.12) this.echoes.shift();
    }
    B.gain = d.inner;
    if (tele) {
      ECHO_AGES.forEach((age, i) => {
        const e = this.nearestEcho(this.clock - age);
        if (!e) return;
        for (const l of e.lines) {
          // each afterglow with its part: the tongue inside, the chin with the jaw, the lips with the face
          B.gain = l.color === V.green ? d.inner : l.color === V.red ? d.bone : d.features;
          B.line(l.a, l.a.length / 3, l.color, 1, { alpha: (0.1 + 0.07 * i) * artCut });
        }
      });
    }

    B.gain = d.inner;
    this.tongue(f, a, k, G);
    B.line(tongueOutline, f.tongue.length, V.green, 1.6, { hot: true, alpha: artCut });
    B.gain = d.bone;
    B.line(chinNow, chinNow.length / 3, V.red, 1.5, { hot: true, alpha: artCut });
    B.gain = d.features;
    B.line(upperLip, upperLip.length / 3, V.pink, 1.5, { hot: true, alpha: artCut });
    B.line(lowerLip, lowerLip.length / 3, V.pink, 1.5, { hot: true, alpha: artCut });
    B.gain = d.inner;
    line(chaikin(f.velum.map((p) => [p.x, p.y] as Pt), 3).map(([x, y]) => ({ x, y })), V.white, 1.25, { alpha: 0.92 }, artCut);

    if (view.particles && tele) this.drawParticles(model, f, tele, dt);
    if (tele) this.drawTurbulence(model, f, tele);
    this.caliper = null;
    B.gain = 1;
    if (view.calipers) this.drawCaliper(f);
    B.end();
  }

  private nearestEcho(t: number): Echo | null {
    let best: Echo | null = null, bd = 0.016;
    for (const e of this.echoes) {
      const d = Math.abs(e.t - t);
      if (d < bd) {
        bd = d;
        best = e;
      }
    }
    return best;
  }

  /**
   * The head nods (chin up on high notes, down on the beat) and sways (on a long note, and with
   * the vibrato) about the top of the neck. Everything is drawn in the head's frame, so this
   * turns the beams' group; the camera's position in that frame is kept for what faces it.
   */
  private headPose(rest: Rest, k: number): void {
    const g = this.beams.group;
    const pivot = this.pivotOf(rest, k, this.v3);
    if (this.drawing.mounted) this.turn.identity();
    else this.turn.setFromEuler(this.euler.set(this.face.tilt, 0, this.face.nod));
    g.quaternion.copy(this.turn);
    g.position.copy(pivot).sub(pivot.applyQuaternion(this.turn));
    g.updateMatrixWorld(true);
    this.eye.copy(this.camera.position);
    g.worldToLocal(this.eye);
  }

  // ------------------------------------------------------------------ eyes
  private eyes(rest: Rest, dt: number, widen = 1): void {
    const g = this.gaze, e = this.face;
    const cam = this.eye;
    let at: { pitch: number; yaw: number } | undefined;
    if (this.gazeAtCamera) {
      // from between the eyes to the camera, held within how far eyes turn
      const [a, b] = rest.eyes;
      const x = cam.x - (a[0] + b[0]) / 2, y = cam.y - (a[1] + b[1]) / 2, z = cam.z - (a[2] + b[2]) / 2;
      const clamp = (v: number, m: number) => Math.max(-m, Math.min(m, v));
      at = { pitch: clamp(Math.atan2(y, Math.hypot(x, z)), 0.55), yaw: clamp(Math.atan2(z, x), 0.9) };
    }
    g.update(this.clock, dt, at);
    const r = rest.eyeR;
    // where they look: forward, turned by the gaze (yaw towards +z, pitch up); into the camera, not lifted on a high note
    const pitch = g.pitch + (at ? 0 : 1.3 * e.lookUp);
    const d: V3 = [Math.cos(pitch) * Math.cos(g.yaw), Math.sin(pitch), Math.cos(pitch) * Math.sin(g.yaw)];
    const basis = (n: V3): [V3, V3] => {
      const up: V3 = Math.abs(n[1]) > 0.9 ? [1, 0, 0] : [0, 1, 0];
      const u = norm3(cross(up, n));
      return [u, cross(n, u)];
    };
    // the iris shows less as the lids close
    const seen = 1 - smooth(0.4, 0.9, e.lid);
    const wide = Math.max(0, e.brow);
    for (const c of rest.eyes) {
      // a sphere's outline is the circle facing the camera
      const toCam = norm3([cam.x - c[0], cam.y - c[1], cam.z - c[2]]);
      const [u, v] = basis(toCam);
      const L = new Lines();
      L.ellipse(c, scale3(u, r), scale3(v, r), 36);
      const [iu, iv] = basis(d);
      const ic: V3 = [c[0] + d[0] * r * 0.86, c[1] + d[1] * r * 0.86, c[2] + d[2] * r * 0.86];
      L.ellipse(ic, scale3(iu, r * 0.5), scale3(iv, r * 0.5), 24);
      const pc: V3 = [c[0] + d[0] * r * 0.97, c[1] + d[1] * r * 0.97, c[2] + d[2] * r * 0.97];
      L.ellipse(pc, scale3(iu, r * 0.2), scale3(iv, r * 0.2), 14);
      // the lids: an almond over the front of the eyeball, inner corner towards the nose; the
      // upper one opens wide on a high note and comes down onto the lower one to shut
      const out = Math.sign(c[2]);
      const lidAt = (open: number, sv: number, sgn: number) => open * (1 - sv * sv) + 0.06 * sv * out * sgn;
      const lid = (upper: boolean) => {
        for (let i = 0; i <= 16; i++) {
          const sv = -1 + i / 8, al = out * sv * 0.95;
          const lo = lidAt(-0.36, sv, -1);
          const be = upper ? lidAt(0.5 + 0.2 * wide, sv, 1) * (1 - e.lid) + (lo + 0.03) * e.lid : lo;
          L.p(c[0] + 1.04 * r * Math.cos(be) * Math.cos(al), c[1] + 1.04 * r * Math.sin(be), c[2] + 1.04 * r * Math.cos(be) * Math.sin(al));
        }
        L.end();
      };
      lid(true);
      lid(false);
      // the brow above it: up with the pitch, knit (inner end down) on a low note, and on a long
      // high note with the eyes shut, the inner end up (the singer feeling it)
      const lift = 0.3 * e.brow, knit = 0.28 * Math.max(0, -e.brow), feel = 0.22 * e.lid * wide;
      for (let i = 0; i <= 12; i++) {
        const sv = -1 + i / 6, al = out * (0.15 + sv * 0.62), inner = (1 - sv) / 2;
        const be = 0.82 + 0.12 * (1 - sv * sv) - 0.06 * sv + lift + (feel - knit) * inner;
        L.p(c[0] + 1.32 * r * Math.cos(be) * Math.cos(al), c[1] + 1.32 * r * Math.sin(be), c[2] + 1.32 * r * Math.cos(be) * Math.sin(al));
      }
      L.end();
      const style = [[V.blueMid, 1.0, 0.35], [V.blue, 1.0, 0.9 * seen], [V.blue, 1.0, 0.7 * seen], [V.blue, 1.25, 0.95], [V.blue, 1.05, 0.75], [V.blueMid, 1.3, 0.8]] as const;
      L.lines.forEach((l, i) => this.beams.line(l, l.length / 3, style[i][0], style[i][1] * widen, { alpha: style[i][2] }));
    }
    this.irises(rest, d);
  }

  /** The eyeballs' irises and pupils as surfaces, turned to where the eyes look (d), and a glint on
   *  each cornea between the key light and the camera. */
  private irises(rest: Rest, d: V3): void {
    const want = this.surfaces, show = !!want && want.parts.face;
    if (!show && !this.iris) return;
    if (!this.iris) {
      const geo = irisGeometry(), mat = this.material("iris");
      const glint = new THREE.MeshBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0.85, fog: true });
      const dot = new THREE.CircleGeometry(1, 12);
      this.iris = rest.eyes.map(() => {
        const m = new THREE.Mesh(geo, mat), g = new THREE.Mesh(dot, glint);
        this.surf.add(m);
        this.surf.add(g);
        return { m, g };
      });
    }
    const cam = this.eye, r = rest.eyeR, q = this.q4;
    const key = norm3([60, 80, 90]);
    rest.eyes.forEach((c, n) => {
      const { m, g } = this.iris![n];
      // (cut open: the near eye goes)
      const on = show && !(want!.cut && c[2] > 0);
      m.visible = g.visible = on;
      if (!on) return;
      m.position.set(c[0], c[1], c[2]);
      m.scale.setScalar(r);
      m.quaternion.copy(q.setFromUnitVectors(this.v3.set(1, 0, 0), this.v3b.set(d[0], d[1], d[2])));
      const toCam = norm3([cam.x - c[0], cam.y - c[1], cam.z - c[2]]), h = norm3([key[0] + toCam[0], key[1] + toCam[1], key[2] + toCam[2]]);
      g.position.set(c[0] + h[0] * r * 1.03, c[1] + h[1] * r * 1.03, c[2] + h[2] * r * 1.03);
      g.scale.setScalar(0.07 * r);
      g.quaternion.copy(q.setFromUnitVectors(this.v3.set(0, 0, 1), this.v3b.set(toCam[0], toCam[1], toCam[2])));
      (g.material as THREE.Material).clippingPlanes = this.clip;
    });
  }
  private iris: { m: THREE.Mesh; g: THREE.Mesh }[] | null = null;
  private readonly q4 = new THREE.Quaternion();
  private readonly v3b = new THREE.Vector3();

  // ------------------------------------------------------------------ the lips
  /**
   * The lips as a patch over the mouth: the engine's midline outlines swept sideways. The opening's
   * width is the engine's lip width (rounded to spread) and its height the midline gap, closing to
   * the corners. The upper lip stays with the skull and the lower with the jaw; the corners go half
   * way, and towards the patch's edges each point follows the face's skin. Returns the opening's
   * outline (for the afterglow) when the lips are apart.
   */
  private lips(rest: Rest, model: VoiceModel, f: HumanFrame, a: HumanArtic, phi: number, widen = 1): Float32Array | null {
    const k = model.tract.scale, B = this.beams, P = this.tmp;
    const lp = this.lipPatch(rest, model, f, a, phi), { pt, Wm, Wl, open } = lp;
    // a skin mesh round the lips goes with them
    const fo = rest.meshSkin && this.surfaces?.parts.skin ? this.followLips(rest, lp, k, phi) : undefined;
    const row = (upper: boolean, t: (z: number) => number, z0: number, z1: number, n: number): Poly => {
      P.reset();
      for (let i = 0; i <= n; i++) {
        const z = z0 + ((z1 - z0) * i) / n;
        P.p(...pt(upper, t(z), z));
      }
      return P;
    };
    const skinRows = [0.66, 0.88];
    for (const upper of [true, false]) {
      // the patch's own lines of skin, unless a body's skin covers the mouth
      for (const t of this.drawing.lipSkin ? skinRows : []) B.poly(row(upper, () => t, -Wl, Wl, 24), V.blueDim, 0.85, { alpha: 0.42 });
      for (const z of this.drawing.lipSkin ? [-0.8, -0.5, 0.5, 0.8].map((v) => v * Wl) : []) {
        P.reset();
        for (let i = 0; i <= 8; i++) P.p(...pt(upper, 0.45 + (0.55 * i) / 8, z));
        B.poly(P, V.blueDim, 0.85, { alpha: 0.42 });
      }
      // the vermilion border, closing to the corners; the upper one with a Cupid's bow
      const border = (z: number) => vermilion(upper, z, Wm, Wl, k);
      const Wv = Math.min(Wl, Wm + 0.3 * k);
      B.poly(row(upper, border, -Wv, Wv, 28), V.pink, 1.3 * widen, { alpha: 0.95 });
      B.poly(row(upper, (z) => 0.45 * border(z), -Wv, Wv, 28), V.pink, 1.0 * widen, { alpha: 0.45 });
    }
    // where the lips meet beyond the corners
    for (const s of [1, -1]) B.poly(row(true, () => 0, s * Wm, s * Wl, 6), V.pink, 1.0 * widen, { alpha: 0.6 });
    // the opening
    const n = 24;
    P.reset();
    for (let i = 0; i <= n; i++) P.p(...pt(true, 0, -Wm + (2 * Wm * i) / n));
    if (open) for (let i = n - 1; i > 0; i--) P.p(...pt(false, 0, -Wm + (2 * Wm * i) / n));
    B.poly(P, V.pink, this.drawing.parts?.pop ? 2.1 * widen : 2.1, { hot: true, close: open });
    const mouth = open ? P.a.slice(0, P.n * 3) : null;
    this.lipSurface(pt, Wm, Wl, k, open, !!fo);
    return mouth;
  }

  /** a skin mesh's edge round the lips laid on their outline and the skin round it carried
   *  (mouthRingNow), and its normals; the ring, for the patch to know a mesh meets it */
  private followLips(rest: Rest, lp: LipPatch, k: number, phi: number): MouthRing | undefined {
    const skin = this.built?.set.skin, fo = skin?.follow;
    if (!skin || !fo || !this.built) return undefined;
    const pos = this.built.skin.geometry.getAttribute("position") as THREE.BufferAttribute;
    // (from the last frame's solve: a few sweeps follow the lips' move; the first solves it through)
    mouthRingNow(fo, lp, k, rest.condyle, phi, this.face.puff, skin.rest, skin.w, skin.c, pos.array as Float32Array, fo.disp, fo.primed ? RING_STEP : RING_SOLVE);
    fo.primed = true;
    pos.needsUpdate = true;
    this.built.skin.geometry.computeVertexNormals();
    return fo;
  }

  /** The lips' patch as a surface, filling the skin's hole round the mouth: each lip from its edge
   *  out to the patch's far edge, vermilion inside its border and skin beyond (vermilion only with
   *  the face shown). Its grid is fixed and moved in place each frame. */
  private lipSurface(pt: (upper: boolean, t: number, z: number, seam?: boolean) => V3, Wm: number, Wl: number, k: number, open: boolean, mesh: boolean): void {
    const want = this.surfaces;
    if (!want || !want.parts.skin) return;
    // columns: the sides past the hole's edge (on the bare skin), the corners exactly at ±Wm
    // and at ±Wv, where the vermilion ends
    const NS = 4, NV = 3, NM = 18, NT = 12, NZ = 2 * (NS + NV) + NM;
    // (over a skin mesh, the vermilion only, and past its ends a strip along the lips' line: the
    // mesh has the skin, its edge laid on the vermilion's border and that line, mouthRingNow)
    const Wv = Math.min(Wl, Wm + 0.3 * k);
    const reach = mesh ? Wl + 0.05 * k : Wl + 0.4 * k;
    const knots = [-reach, -Wv, -Wm, Wm, Wv, reach], counts = [NS, NV, NM, NV, NS];
    /** how far out (t) the patch reaches at z: all the way, or over a mesh a hair past the vermilion's border */
    const tMax = (upper: boolean, z: number): number => (mesh ? vermilion(upper, z, Wm, Wl, k) + 0.03 : 1);
    const zAt = (j: number): number => {
      for (let seg = 0; seg < counts.length; seg++) {
        if (j <= counts[seg] || seg === counts.length - 1) return knots[seg] + ((knots[seg + 1] - knots[seg]) * j) / counts[seg];
        j -= counts[seg];
      }
      return reach;
    };
    if (!this.lipMesh) {
      const M = new MeshData();
      for (let l = 0; l < 2; l++) {
        const rows: number[][] = [];
        for (let i = 0; i <= NT; i++) rows.push(new Array(3 * (NZ + 1)).fill(0));
        M.grid(rows, false);
      }
      const g = M.geometry();
      (g.getAttribute("position") as THREE.BufferAttribute).setUsage(THREE.DynamicDrawUsage);
      g.setAttribute("color", new THREE.Float32BufferAttribute(new Float32Array(M.pos.length), 3).setUsage(THREE.DynamicDrawUsage));
      this.lipMesh = new THREE.Mesh(g, this.material("lips"));
      this.surf.add(this.lipMesh);
    }
    const geo = this.lipMesh.geometry;
    const pos = geo.getAttribute("position") as THREE.BufferAttribute, col = geo.getAttribute("color") as THREE.BufferAttribute;
    const a = pos.array as Float32Array, c = col.array as Float32Array;
    const lip = this.c3.setStyle(LIP_COLORS.lip, THREE.LinearSRGBColorSpace), skin = this.c3b.setStyle(LIP_COLORS.skin, THREE.LinearSRGBColorSpace);
    const face = want.parts.face;
    let o = 0;
    for (const upper of [true, false]) {
      for (let i = 0; i <= NT; i++) {
        for (let j = 0; j <= NZ; j++) {
          const z = zAt(j), t = (tMax(upper, z) * i) / NT;
          const q = pt(upper, t, z, true);
          // vermilion to the border, softening inside it; none beyond the corners
          const b = vermilion(upper, z, Wm, Wl, k), m = face && b > 0 ? 1 - smooth(b - 0.08, b, t) : 0;
          a[o] = q[0];
          a[o + 1] = q[1];
          a[o + 2] = q[2];
          c[o] = skin.r + (lip.r - skin.r) * m;
          c[o + 1] = skin.g + (lip.g - skin.g) * m;
          c[o + 2] = skin.b + (lip.b - skin.b) * m;
          o += 3;
        }
      }
    }
    // lips together: both inner edges on one line
    if (!open) {
      const lo = (NT + 1) * (NZ + 1) * 3;
      for (let j = 0; j <= NZ; j++) {
        for (let d = 0; d < 3; d++) {
          const u = 3 * j + d, l = lo + 3 * j + d, mid = (a[u] + a[l]) / 2;
          a[u] = a[l] = mid;
        }
      }
    }
    pos.needsUpdate = true;
    col.needsUpdate = true;
    geo.computeVertexNormals();
    this.lipEdgeNormals(a, NT, NZ, zAt, Wl, reach, Wv, mesh);
    geo.computeBoundingSphere();
    this.lipMesh.visible = true;
  }
  private lipMesh: THREE.Mesh | null = null;
  /** the skin's points nearest the patch's, for the skin it was found on */
  private lipNear: { skin: THREE.BufferGeometry; near: Int32Array } | null = null;

  /** Toward its far edge and its sides the patch takes the skin's own normals (it ends on the skin's
   *  surface, but its grid is not the skin's, so each lit on its own showed the patch's rectangle). */
  private lipEdgeNormals(a: Float32Array, NT: number, NZ: number, zAt: (j: number) => number, Wl: number, reach: number, Wv: number, mesh: boolean): void {
    const skin = this.built?.skin.geometry, nrm = this.lipMesh!.geometry.getAttribute("normal") as THREE.BufferAttribute;
    if (!skin) return;
    const sp = skin.getAttribute("position") as THREE.BufferAttribute, sn = skin.getAttribute("normal") as THREE.BufferAttribute;
    const n = a.length / 3, wt = new Float32Array(n);
    for (let l = 0, o = 0; l < 2; l++)
      for (let i = 0; i <= NT; i++)
        // (over a skin mesh, the vermilion's border rows: the mesh's edge lies on it)
        for (let j = 0; j <= NZ; j++, o++) wt[o] = mesh ? smooth(0.6, 1, i / NT) : Math.max(smooth(0.55, 1, i / NT), smooth(Wl - 0.2 * (reach - Wl), reach, Math.abs(zAt(j))));
    if (this.lipNear?.skin !== skin) {
      // (found once, at the pose the patch was first drawn in: both move alike from there)
      const near = new Int32Array(n).fill(-1), P = sp.array as Float32Array;
      for (let v = 0; v < n; v++) {
        if (wt[v] <= 0) continue;
        let best = Infinity;
        for (let q = 0; q < sp.count; q++) {
          const dx = P[3 * q] - a[3 * v], dy = P[3 * q + 1] - a[3 * v + 1], dz = P[3 * q + 2] - a[3 * v + 2], d = dx * dx + dy * dy + dz * dz;
          if (d < best) {
            best = d;
            near[v] = q;
          }
        }
      }
      this.lipNear = { skin, near };
    }
    const N = nrm.array as Float32Array, S = sn.array as Float32Array, near = this.lipNear.near;
    for (let v = 0; v < n; v++) {
      const q = near[v], w = wt[v];
      if (q < 0 || w <= 0) continue;
      let x = N[3 * v] + (S[3 * q] - N[3 * v]) * w, y = N[3 * v + 1] + (S[3 * q + 1] - N[3 * v + 1]) * w, z = N[3 * v + 2] + (S[3 * q + 2] - N[3 * v + 2]) * w;
      // (the patch's normals face out as the skin's do: flip a skin normal that points the other way)
      if (S[3 * q] * N[3 * v] + S[3 * q + 1] * N[3 * v + 1] + S[3 * q + 2] * N[3 * v + 2] < 0) {
        x = N[3 * v] - (S[3 * q] + N[3 * v]) * w;
        y = N[3 * v + 1] - (S[3 * q + 1] + N[3 * v + 1]) * w;
        z = N[3 * v + 2] - (S[3 * q + 2] + N[3 * v + 2]) * w;
      }
      const L = Math.hypot(x, y, z) || 1;
      N[3 * v] = x / L;
      N[3 * v + 1] = y / L;
      N[3 * v + 2] = z / L;
    }
    nrm.needsUpdate = true;
  }
  private readonly c3 = new THREE.Color();
  private readonly c3b = new THREE.Color();

  /** the lips' patch for a frame (lipPatchOf), with the cheeks' puff as the face has it now */
  private lipPatch(rest: Rest, model: VoiceModel, f: HumanFrame, a: HumanArtic, phi: number): LipPatch {
    return lipPatchOf(rest, model, f, a, phi, this.face.puff);
  }

  // ------------------------------------------------------------------ the tongue
  private tongue(f: HumanFrame, a: HumanArtic, k: number, G: { floor: Vec[]; jawLower: Vec[] }): void {
    const T = f.tongue;
    let iTip = 0, bd = Infinity;
    T.forEach((p, i) => {
      const d = (p.x - f.tip.x) ** 2 + (p.y - f.tip.y) ** 2;
      if (d < bd) {
        bd = d;
        iTip = i;
      }
    });
    // the upper surface from the root over the dorsum to the tip, in even stations
    const N = 22;
    const st = resample(T.slice(0, iTip + 1), N);
    const lateral = clamp01(a.lateral);
    const section = tongueSection(T, iTip, G, k);
    const lower = [...section.slice(iTip), T[0]];
    const frames = st.map((p, i) => {
      const q0 = st[Math.max(0, i - 1)], q1 = st[Math.min(N - 1, i + 1)];
      let tx = q1.x - q0.x, ty = q1.y - q0.y;
      const tl = Math.hypot(tx, ty) || 1;
      tx /= tl;
      ty /= tl;
      const sg = i / (N - 1);
      // outward: the surface runs root → tip with the tongue below it, so its left normal
      const nx = -ty, ny = tx, h = (interp(TONGUE_H, sg) + 0.8 * lateral * smooth(0.45, 0.8, sg)) * k;
      // how deep the body is under this point of the back, down to its lower border in the midline
      // (the underside, the floor of the mouth, the genioglossus' fan, the hyoid): the sides run down to it
      const D = Math.max(h, rayDepth(p, -nx, -ny, lower) ?? h);
      return { p, nx, ny, W: interp(TONGUE_W, sg) * k, h, D };
    });
    /** a point round a station: from the back's midline (0) out over the side (±π/2, at depth h) and
     *  under it in to the lower border's midline (±π, at depth D) */
    const at = (fr: (typeof frames)[number], ph: number): V3 => {
      const u = Math.abs(ph), sg = Math.sign(ph);
      const drop = u <= Math.PI / 2 ? fr.h * (1 - Math.cos(u)) : fr.h + (fr.D - fr.h) * Math.sin(u - Math.PI / 2);
      const z = u <= Math.PI / 2 ? fr.W * Math.sin(u) : fr.W * Math.cos(u - Math.PI / 2) ** 0.6;
      return [fr.p.x - fr.nx * drop, fr.p.y - fr.ny * drop, sg * z];
    };
    const P = this.tmp;
    for (let i = 1; i < N - 1; i += 2) {
      P.reset();
      for (let j = 0; j <= 12; j++) P.p(...at(frames[i], -Math.PI / 2 + (Math.PI * j) / 12));
      this.beams.poly(P, V.green, 1.0, { alpha: 0.5 });
    }
    for (const ph of [-Math.PI / 2, -Math.PI / 4, Math.PI / 4, Math.PI / 2]) {
      P.reset();
      for (const fr of frames) P.p(...at(fr, ph));
      this.beams.poly(P, V.green, Math.abs(ph) > 1 ? 1.25 : 1.0, { alpha: Math.abs(ph) > 1 ? 0.8 : 0.45 });
    }
    this.tongueSurface(frames.length, (i, ph) => at(frames[i], ph), section);
  }

  /** The tongue as a surface: its back from side to side (only the far side when cut open, its
   *  section on the midline then filled with muscle). Rebuilt each frame; it is small. */
  private tongueSurface(n: number, at: (i: number, ph: number) => V3, outline: Vec[]): void {
    const want = this.surfaces;
    const show = !!want && want.parts.inside;
    if (!show) return;
    const m = 24, cut = want.cut;
    if (!this.tongueMesh || this.tongueShape !== `${n}/${cut}`) {
      // the surface's grid is fixed: n stations by m + 1 points round, moved in place each frame
      const M = new MeshData(), rows: number[][] = [];
      for (let i = 0; i < n; i++) rows.push(new Array(3 * (m + 1)).fill(0));
      M.grid(rows, false);
      const g = M.geometry();
      (g.getAttribute("position") as THREE.BufferAttribute).setUsage(THREE.DynamicDrawUsage);
      if (!this.tongueMesh) {
        this.tongueMesh = new THREE.Mesh(g, this.material("tongue"));
        this.tongueCut = new THREE.Mesh(new THREE.BufferGeometry(), this.material("tongueCut"));
        this.surf.add(this.tongueMesh, this.tongueCut);
      } else {
        this.tongueMesh.geometry.dispose();
        this.tongueMesh.geometry = g;
      }
      this.tongueShape = `${n}/${cut}`;
      this.tongueLast = [];
    }
    const lo = -Math.PI, hi = cut ? 0 : Math.PI;
    const geo = this.tongueMesh.geometry, pos = geo.getAttribute("position") as THREE.BufferAttribute, arr = pos.array as Float32Array;
    let o = 0;
    for (let i = 0; i < n; i++) {
      for (let j = 0; j <= m; j++) {
        const q = at(i, lo + ((hi - lo) * j) / m);
        arr[o++] = q[0];
        arr[o++] = q[1];
        arr[o++] = q[2];
      }
    }
    pos.needsUpdate = true;
    geo.computeVertexNormals();
    geo.computeBoundingSphere();
    this.tongueMesh.visible = true;
    if (!cut || outline.length <= 3) return;
    // its section on the midline, triangulated again only when the outline moved
    const last = this.tongueLast;
    let same = last.length === 2 * outline.length;
    for (let i = 0; same && i < outline.length; i++) same = last[2 * i] === outline[i].x && last[2 * i + 1] === outline[i].y;
    if (!same) {
      this.tongueLast = outline.flatMap((p) => [p.x, p.y]);
      const C = new MeshData();
      const tri = THREE.ShapeUtils.triangulateShape(outline.map((p) => new THREE.Vector2(p.x, p.y)), []);
      for (const p of outline) C.v(p.x, p.y, 0);
      for (const [a, b, c] of tri) C.idx.push(a, b, c);
      this.tongueCut!.geometry.dispose();
      this.tongueCut!.geometry = C.geometry();
    }
    this.tongueCut!.visible = true;
  }
  private tongueMesh: THREE.Mesh | null = null;
  private tongueCut: THREE.Mesh | null = null;
  private tongueShape = "";
  /** the section's outline as last triangulated (x, y pairs) */
  private tongueLast: number[] = [];

  // ------------------------------------------------------------------ the airway
  private airway(model: VoiceModel, f: HumanFrame, tele: TelemetryMessage | null, view: ViewFlags, k: number): void {
    const g = f.grid;
    const R = this.ring;
    R.n = 0;
    if (g.length < 2) return;
    const nodeS = tele ? model.nodeS(tele.t.phLen, tele.t.orLen) : null;
    const pressure = view.pressure && tele && nodeS && nodeS.length === tele.t.pressureRms.length;
    let ux = -1, uy = 0;
    for (let i = 0; i < g.length && R.n < R.s.length; i++) {
      const s = g[i];
      const dx = s.outer.x - s.inner.x, dy = s.outer.y - s.inner.y, d = Math.hypot(dx, dy);
      if (d > 1e-4) {
        ux = dx / d;
        uy = dy / d;
      }
      // the acoustic gap hangs from the outer wall (contact models can shorten the ray's gap)
      const half = s.d / 2;
      const j = R.n++;
      R.s[j] = s.s;
      R.cx[j] = s.outer.x - ux * half;
      R.cy[j] = s.outer.y - uy * half;
      R.ux[j] = ux;
      R.uy[j] = uy;
      R.a[j] = half;
      // an ellipse with this midsagittal gap and the section's area
      R.b[j] = s.d > 0.01 ? Math.min(3.5 * k, (2 * s.area) / (Math.PI * s.d)) : 0;
    }
    const P = this.tmp;
    const cam = this.eye;
    for (let j = 0; j < R.n; j += 2) {
      P.reset();
      for (let i = 0; i <= 24; i++) {
        const an = (i / 24) * Math.PI * 2, c = Math.cos(an) * R.a[j], sn = Math.sin(an) * R.b[j];
        P.p(R.cx[j] + R.ux[j] * c, R.cy[j] + R.uy[j] * c, sn);
      }
      // the ring's plane faces along the tract (its normal is across the grid line)
      const vx = cam.x - R.cx[j], vy = cam.y - R.cy[j], vz = cam.z;
      const facing = Math.abs(R.uy[j] * vx - R.ux[j] * vy) / (Math.hypot(vx, vy, vz) || 1);
      const fade = 1 - 0.65 * facing * facing;
      if (pressure) {
        const lvl = Math.pow(pressureLevel(nodeValueAtS(tele!.t.pressureRms, nodeS!, R.s[j])), 0.85);
        this.beams.poly(P, heat(lvl), 0.85, { alpha: (0.25 + 0.65 * lvl) * fade });
      } else this.beams.poly(P, V.blueDim, 0.85, { alpha: (view.grid ? 0.8 : 0.45) * fade });
    }
    // the tube's side walls
    for (const side of [1, -1]) {
      P.reset();
      for (let j = 0; j < R.n; j++) P.p(R.cx[j], R.cy[j], side * R.b[j]);
      this.beams.poly(P, V.blue, 1.0, { alpha: 0.55 });
    }
    // the epilarynx: a short round tube up from the folds
    const gl = f.glottis;
    for (const u of [0.3, 0.65]) {
      const cx = gl.x + (R.cx[0] - gl.x) * u, cy = gl.y + (R.cy[0] - gl.y) * u, r = (0.55 + 0.25 * u) * k;
      P.reset();
      for (let i = 0; i <= 20; i++) P.p(cx + r * Math.cos((i / 20) * Math.PI * 2), cy, r * Math.sin((i / 20) * Math.PI * 2));
      this.beams.poly(P, V.blueDim, 0.9, { alpha: 0.6 });
    }
  }

  /** a point in the airway at s (cm from the glottis), across (u) and sideways (v), each −1..1 */
  private airPoint(f: HumanFrame, s: number, u: number, v: number): V3 | null {
    const R = this.ring;
    if (R.n < 2) return null;
    if (s <= R.s[0]) {
      const t = Math.max(0, s / Math.max(0.01, R.s[0]));
      const g = f.glottis;
      return [g.x + (R.cx[0] - g.x) * t + u * 0.3 * this.k, g.y + (R.cy[0] - g.y) * t, v * 0.45 * this.k];
    }
    let lo = 0, hi = R.n - 1;
    if (s >= R.s[hi]) return null;
    while (hi - lo > 1) {
      const m = (lo + hi) >> 1;
      if (R.s[m] <= s) lo = m;
      else hi = m;
    }
    const t = (s - R.s[lo]) / Math.max(1e-6, R.s[hi] - R.s[lo]);
    const l = (q: Float64Array) => q[lo] + (q[hi] - q[lo]) * t;
    const a = l(R.a) * u * 0.82, b = l(R.b) * v * 0.82;
    return [l(R.cx) + l(R.ux) * a, l(R.cy) + l(R.uy) * a, b];
  }

  private drawParticles(model: VoiceModel, f: HumanFrame, tele: TelemetryMessage, dt: number): void {
    const t = tele.t;
    const nodeS = model.nodeS(t.phLen, t.orLen);
    const areas = new Float32Array(t.phAreas.length + t.orAreas.length);
    areas.set(t.phAreas, 0);
    areas.set(t.orAreas, t.phAreas.length);
    const L = f.lipS;
    for (const p of this.particles) {
      const U = nodeValueAtS(t.flow, nodeS, p.s);
      const A = Math.max(0.05, nodeValueAtS(areas, nodeS, p.s));
      const u = U / A; // particle velocity cm/s
      const vis = Math.sign(u) * 2.2 * Math.log1p(Math.abs(u) / 30); // perceptual speed (cm/s on screen)
      p.s += vis * dt;
      p.life -= dt * 0.25;
      if (p.s > L || p.s < 0 || p.life <= 0 || Math.abs(u) < 3) {
        if (!(Math.abs(u) < 3 && p.life > 0)) {
          p.s = Math.random() * 0.8;
          p.u = Math.random() * 2 - 1;
          p.v = Math.random() * 2 - 1;
          p.life = 0.6 + Math.random() * 0.8;
          p.px = NaN;
          continue;
        }
      }
      const pos = this.airPoint(f, p.s, p.u, p.v);
      if (!pos) continue;
      if (Number.isFinite(p.px)) {
        const band = Math.min(2, Math.floor(Math.min(1, Math.abs(vis) / 6) * Math.min(1, p.life) * 3));
        this.beams.seg(p.px, p.py, p.pz, pos[0], pos[1], pos[2], "#ffe2a8", 1.05, 0.16 + 0.2 * band);
      }
      [p.px, p.py, p.pz] = pos;
    }
  }

  private drawTurbulence(model: VoiceModel, f: HumanFrame, tele: TelemetryMessage): void {
    const t = tele.t;
    if (!(t.noiseLevel > 1) || t.noiseNode < 0) return;
    const s = model.branchS(t.noiseNode, t.phLen, t.orLen);
    if (s < 0) return;
    const intensity = Math.min(1, Math.log10(t.noiseLevel) / 3.2);
    if (intensity <= 0.05) return;
    let seed = (this.sparkSeed = (this.sparkSeed * 16807) % 2147483647);
    const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
    for (let i = 0; i < 40; i++) {
      const pos = this.airPoint(f, s + 0.2 + rnd() * 1.2, rnd() * 2 - 1, rnd() * 2 - 1);
      if (!pos) continue;
      const r = 0.02 + rnd() * 0.05;
      this.beams.seg(pos[0] - r, pos[1], pos[2], pos[0] + r, pos[1], pos[2], "#f4fbff", 1.6, 0.15 + 0.7 * intensity * rnd());
    }
  }

  private drawCaliper(f: HumanFrame): void {
    const R = this.ring;
    let mi = -1, ma = Infinity;
    for (let i = 2; i < f.grid.length - 1; i++) if (f.grid[i].area < ma) {
      ma = f.grid[i].area;
      mi = i;
    }
    if (mi < 0 || ma >= 1.2 || mi >= R.n) return;
    const P = this.tmp.reset();
    for (let i = 0; i <= 24; i++) {
      const an = (i / 24) * Math.PI * 2, c = Math.cos(an) * R.a[mi], sn = Math.sin(an) * R.b[mi];
      P.p(R.cx[mi] + R.ux[mi] * c, R.cy[mi] + R.uy[mi] * c, sn);
    }
    this.beams.poly(P, V.white, 1.3, { hot: true });
    const g = f.grid[mi];
    this.caliper = { x: g.outer.x, y: g.outer.y, z: 0, area: ma };
  }

  // ------------------------------------------------------------------ soft palate, epiglottis, larynx
  private velum(f: HumanFrame, k: number): void {
    const v = f.velum;
    const n = Math.floor(v.length / 2) - 1; // 0..n along the nasal side
    const fr: { x: number; y: number; nx: number; ny: number; W: number; droop: number }[] = [];
    for (let i = 0; i <= n; i++) {
      const a = v[i], b = v[v.length - 1 - i];
      let nx = a.x - b.x, ny = a.y - b.y;
      const l = Math.hypot(nx, ny) || 1;
      nx /= l;
      ny /= l;
      const u = i / n;
      fr.push({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, nx, ny, W: (1.95 - 1.5 * Math.pow(u, 1.5)) * k, droop: 0.45 * k * u });
    }
    const at = (q: (typeof fr)[number], u: number): V3 => {
      const off = 0.12 * k * (1 - u * u) - q.droop * u * u;
      return [q.x + q.nx * off, q.y + q.ny * off, q.W * u];
    };
    const P = this.tmp;
    for (const i of [1, 3, 5, 7, 9].filter((i) => i <= n)) {
      P.reset();
      for (let j = 0; j <= 12; j++) P.p(...at(fr[i], -1 + j / 6));
      this.beams.poly(P, V.white, 1.0, { alpha: 0.5 });
    }
    for (const u of [-1, 1]) {
      P.reset();
      for (const q of fr) P.p(...at(q, u));
      this.beams.poly(P, V.white, 1.0, { alpha: 0.65 });
    }
  }

  private epiglottis(f: HumanFrame, k: number, cut: number): void {
    const [base, tip] = f.epiglottis;
    let dx = tip.x - base.x, dy = tip.y - base.y;
    const l = Math.hypot(dx, dy) || 1;
    dx /= l;
    dy /= l;
    // it is a leaf, curling back towards the larynx at its edges
    const back = { x: -dy, y: dx }; // the side away from the tongue
    const halfW = (u: number) => (0.22 + 0.9 * Math.pow(Math.sin((u * Math.PI) / 2), 1.3)) * k;
    const P = this.tmp.reset();
    const N = 10;
    for (let i = 0; i <= N; i++) {
      const u = i / N, w = halfW(u), curl = 0.28 * k * (w / (1.12 * k));
      P.p(base.x + dx * l * u + back.x * curl, base.y + dy * l * u + back.y * curl, w);
    }
    for (let i = 1; i < 12; i++) {
      const z = halfW(1) * (1 - (2 * i) / 12);
      const curl = 0.28 * k * (Math.abs(z) / (1.12 * k)) ** 2;
      P.p(tip.x + back.x * curl + dx * 0.08 * k * (1 - (z / halfW(1)) ** 2), tip.y + back.y * curl + dy * 0.08 * k * (1 - (z / halfW(1)) ** 2), z);
    }
    for (let i = N; i >= 0; i--) {
      const u = i / N, w = halfW(u), curl = 0.28 * k * (w / (1.12 * k));
      P.p(base.x + dx * l * u + back.x * curl, base.y + dy * l * u + back.y * curl, -w);
    }
    this.beams.poly(P, V.blue, 1.1, { alpha: 0.75 });
    this.beams.line(new Float32Array([base.x, base.y, 0, tip.x, tip.y, 0]), 2, V.blue, 2.1, { alpha: 0.85 * cut });
  }

  /** the larynx's cartilages and folds round the glottis, the trachea down to the neck's end (bottom) */
  private larynx(model: VoiceModel, f: HumanFrame, a: HumanArtic, tele: TelemetryMessage | null, k: number, dt: number, bottom: number, cut: number): void {
    const g = f.glottis, B = this.beams;
    const L = new Lines();
    const at = (x: number, y: number, z: number): V3 => [g.x + x * k, g.y + y * k, z * k];
    const pl = (pts: [number, number, number][], close = false) => {
      for (const [x, y, z] of pts) L.p(...at(x, y, z));
      L.end(close);
    };
    // thyroid cartilage: two plates meeting at the front (the Adam's apple)
    for (const s of [1, -1]) {
      pl([[1.45, 1.75, 0], [0.75, 2.0, s * 1.2], [-0.5, 1.95, s * 1.9], [-0.6, -0.6, s * 1.85], [0.25, -0.85, s * 1.5], [1.05, -0.8, s * 0.55], [1.2, -0.75, 0], [1.6, 0.05, 0], [1.9, 1.15, 0], [1.45, 1.75, 0]]);
      pl([[-0.5, 1.95, s * 1.9], [-0.7, 2.85, s * 1.85]]);
      pl([[-0.6, -0.6, s * 1.85], [-0.45, -1.25, s * 1.7]]);
    }
    // cricoid: a signet ring, low in front and tall behind
    for (const [y0, rise] of [[-1.75, 0.15], [-1.4, 1.1]] as const) {
      for (let i = 0; i <= 28; i++) {
        const an = (i / 28) * Math.PI * 2;
        L.p(...at(0.1 + 1.0 * Math.cos(an), y0 + (rise * (1 - Math.cos(an))) / 2, 1.1 * Math.sin(an)));
      }
      L.end();
    }
    for (const l of L.lines) B.line(l, l.length / 3, V.blueMid, 1.0, { alpha: 0.85 });
    // trachea: C-shaped rings, open at the back
    const T = new Lines();
    const top = g.y - 2.1 * k, cx = g.x + 0.08 * k;
    for (let y = top; y > bottom; y -= 0.5 * k) T.ellipse([cx, y, 0], [0.82 * k, 0, 0], [0, 0, 0.95 * k], 20, -0.8 * Math.PI, 0.8 * Math.PI);
    for (const s of [1, -1]) T.p(cx, top, s * 0.95 * k).p(cx, bottom, s * 0.95 * k).end();
    for (const l of T.lines) B.line(l, l.length / 3, V.blueDim, 0.9, { alpha: 0.85 });
    // its front and back walls on the midline, as the 2D view draws them
    for (const s of [1, -1]) B.line(new Float32Array([cx + s * 0.82 * k, g.y, 0, cx + s * 0.82 * k, bottom, 0]), 2, V.blueMid, 1, { alpha: cut });
    // hyoid: a U open at the back, riding above the larynx
    const H = new Lines();
    const hy = { x: model.tract.P(1.6, 0).x, y: model.tract.P(0, 2.9).y + 0.6 * a.larynx * k };
    for (const dy of [-0.16, 0.16]) {
      for (let i = 0; i <= 20; i++) {
        const u = -1 + i / 10;
        H.p(hy.x + (0.35 - 0.65 * u * u) * k, hy.y + dy * k, 1.15 * u * k);
      }
      H.end();
      for (const s of [1, -1]) H.p(hy.x - 0.3 * k, hy.y + dy * k, s * 1.15 * k).p(hy.x - 2.8 * k, hy.y + (0.7 + dy) * k, s * 2.05 * k).end();
    }
    for (const l of H.lines) B.line(l, l.length / 3, V.blueMid, 1.0, { alpha: 0.85 });

    // the vocal folds, opening as the glottal area does (replayed slowly, as the stroboscope shows it)
    const area = tele?.t.glottalArea;
    let open = 0;
    if (area && area.length) {
      this.strobe = (this.strobe + dt / 1.8) % 1;
      let maxA = 0.02;
      for (let i = 0; i < area.length; i++) maxA = Math.max(maxA, area[i]);
      open = Math.min(0.45 * k, (area[Math.floor(this.strobe * area.length) % area.length] / (1.3 * k)) * 2.2);
      // the scope's samples can be missing for a moment (lips held shut, the voice stopped)
      if (!Number.isFinite(open)) open = 0;
    }
    const F = new Lines();
    for (const s of [1, -1]) {
      F.p(...at(0.72, 0.1, 0)).p(...at(-0.55, 0.1, s * (0.06 + open / k))).end();
      F.p(...at(0.72, 0.0, 0)).p(...at(-0.6, 0.0, s * 0.62)).end();
      F.p(...at(0.65, 0.45, 0)).p(...at(-0.5, 0.45, s * 0.45)).end();
      F.ellipse(at(-0.72, 0.15, s * (0.3 + open / k)), [0.18 * k, 0, 0], [0, 0.12 * k, 0.12 * k], 10);
    }
    F.lines.forEach((l, i) => B.line(l, l.length / 3, i % 4 === 0 ? V.white : V.blueMid, i % 4 === 0 ? 1.3 : 1.0, { alpha: i % 4 === 2 ? 0.6 : 0.9, hot: i % 4 === 0 }));
  }
}

/** how far up (or down) a lip its vermilion reaches at z, as the patch's t: closing to the
 *  corners, the upper lip with a Cupid's bow */
function vermilion(upper: boolean, z: number, Wm: number, Wl: number, k: number): number {
  const Wv = Math.min(Wl, Wm + 0.3 * k);
  const s = Math.sqrt(Math.max(0, 1 - (z / Wv) ** 2));
  const bow = upper ? -0.07 * Math.exp(-((z / (0.32 * k)) ** 2)) + 0.05 * Math.exp(-(((Math.abs(z) - 0.55 * k) / (0.3 * k)) ** 2)) : 0;
  return Math.max(0, (upper ? 0.42 : 0.45) * s + bow * s);
}

function rotXY(x: number, y: number, c: Vec, ang: number): [number, number] {
  const dx = x - c.x, dy = y - c.y, cs = Math.cos(ang), sn = Math.sin(ang);
  return [c.x + dx * cs - dy * sn, c.y + dx * sn + dy * cs];
}
const cross = (a: V3, b: V3): V3 => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const norm3 = (a: V3): V3 => {
  const l = Math.hypot(a[0], a[1], a[2]) || 1;
  return [a[0] / l, a[1] / l, a[2] / l];
};
const scale3 = (a: V3, s: number): V3 => [a[0] * s, a[1] * s, a[2] * s];

function nodeValueAtS(values: ArrayLike<number>, nodeS: Float64Array, s: number): number {
  let best = 0, bd = Infinity;
  for (let i = 0; i < nodeS.length; i++) {
    const d = Math.abs(nodeS[i] - s);
    if (d < bd) {
      bd = d;
      best = i;
    }
  }
  return values[best] ?? 0;
}

/**
 * The tongue's midsagittal section: its outline from the engine (root, back, tip, underside to the
 * floor behind the lower teeth) closed the way the tongue sits, not by a chord across the mouth: down
 * the floor of the mouth to the mandible's genial tubercles (the genioglossus' origin, its fan's
 * apex), back along the geniohyoid's upper edge to the hyoid, and up the root in front of the
 * epiglottis to where the outline starts. `G` is the frame's profile (profile.ts: the floor of the
 * mouth from the genial tubercles to the hyoid, the symphysis), so the jaw and the larynx carry it.
 */
export function tongueSection(T: Vec[], iTip: number, G: { floor: Vec[]; jawLower: Vec[] }, k: number): Vec[] {
  if (T.length < 4 || G.floor.length < 4) return T;
  const genial = G.floor[0], hyoid = G.floor[3], end = T[T.length - 1], root = T[0];
  // the floor of the mouth under the tongue's free part: from the outline's end down the
  // symphysis's back (a little off the bone) to the genial tubercles
  const sym = G.jawLower.filter((p) => p.y < end.y - 0.1 * k && p.y > genial.y && p.x < end.x + 0.6 * k);
  const back = sym.length ? sym.reduce((a, p) => (p.x < a.x ? p : a), sym[0]) : null;
  const tail: Vec[] = [];
  if (back) tail.push({ x: (back.x + end.x) / 2 - 0.15 * k, y: (back.y + end.y) / 2 });
  tail.push({ x: genial.x - 0.1 * k, y: genial.y + 0.15 * k });
  // the genioglossus' lower border, a little sagging, then the hyoid's upper edge
  const mid = { x: (genial.x + hyoid.x) / 2, y: (genial.y + hyoid.y) / 2 - 0.15 * k };
  tail.push(mid, { x: hyoid.x, y: hyoid.y + 0.1 * k });
  // up the root to the outline's start (the vallecula, in front of the epiglottis)
  tail.push({ x: (hyoid.x + root.x) / 2, y: (hyoid.y + root.y) / 2 + 0.05 * k });
  const out = [...T, ...tail];
  // (an articulation that would make the outline cross itself keeps the engine's own outline)
  return selfCrosses(out) ? T : out;
}

/** how far from p along (dx, dy) the polyline is first met (null: never) */
function rayDepth(p: Vec, dx: number, dy: number, line: Vec[]): number | null {
  let best: number | null = null;
  for (let i = 0; i + 1 < line.length; i++) {
    const a = line[i], b = line[i + 1], ex = b.x - a.x, ey = b.y - a.y;
    const det = dx * -ey - dy * -ex;
    if (Math.abs(det) < 1e-12) continue;
    const ax = a.x - p.x, ay = a.y - p.y;
    const t = (ax * -ey - ay * -ex) / det, u = (dx * ay - dy * ax) / det;
    if (t > 1e-3 && u >= 0 && u <= 1 && (best === null || t < best)) best = t;
  }
  return best;
}

/** whether a closed polygon's edges cross (not counting neighbours) */
function selfCrosses(P: Vec[]): boolean {
  const n = P.length;
  const cross = (a: Vec, b: Vec, c: Vec) => (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
  for (let i = 0; i < n; i++) {
    const a = P[i], b = P[(i + 1) % n];
    for (let j = i + 2; j < n; j++) {
      if (i === 0 && j === n - 1) continue;
      const c = P[j], d = P[(j + 1) % n];
      if (cross(a, b, c) * cross(a, b, d) < 0 && cross(c, d, a) * cross(c, d, b) < 0) return true;
    }
  }
  return false;
}

/** a mesh's weights eased where they change: each point there (and `rings` of neighbours round it) the
 *  mean of its neighbours, `passes` times; the points where nothing changes hold theirs */
function smoothOver(idx: number[], n: number, w: Float32Array, rings: number, passes: number): void {
  const nb: number[][] = Array.from({ length: n }, () => []);
  for (let t = 0; t < idx.length; t += 3)
    for (let e = 0; e < 3; e++) {
      const a = idx[t + e], b = idx[t + ((e + 1) % 3)];
      nb[a].push(b);
      nb[b].push(a);
    }
  let free = new Uint8Array(n);
  for (let i = 0; i < n; i++) if (nb[i].some((j) => Math.abs(w[j] - w[i]) > 1e-4)) free[i] = 1;
  for (let r = 0; r < rings; r++) {
    const grown = free.slice();
    for (let i = 0; i < n; i++) if (free[i]) for (const j of nb[i]) grown[j] = 1;
    free = grown;
  }
  const tmp = new Float32Array(n);
  for (let p = 0; p < passes; p++) {
    tmp.set(w);
    for (let i = 0; i < n; i++) {
      if (!free[i] || !nb[i].length) continue;
      let s = 0;
      for (const j of nb[i]) s += tmp[j];
      w[i] = s / nb[i].length;
    }
  }
}

/** w filled in harmonically over a mesh (each free point the mean of its neighbours, the nearer
 *  weighing more: a mesh's points lie unevenly), the points marked in `fixed` holding theirs
 *  (Gauss-Seidel from w as it is) */
function harmonic(tris: ArrayLike<number>, pos: ArrayLike<number>, n: number, w: Float32Array, fixed: Uint8Array): void {
  const deg = new Uint32Array(n + 1);
  for (let t = 0; t < tris.length; t++) deg[tris[t] + 1] += 2;
  for (let i = 0; i < n; i++) deg[i + 1] += deg[i];
  const nb = new Uint32Array(deg[n]), ew = new Float32Array(deg[n]), fill = deg.slice(0, n);
  for (let t = 0; t < tris.length; t += 3)
    for (let e = 0; e < 3; e++) {
      const a = tris[t + e], b = tris[t + ((e + 1) % 3)];
      const g = 1 / (Math.hypot(pos[3 * a] - pos[3 * b], pos[3 * a + 1] - pos[3 * b + 1], pos[3 * a + 2] - pos[3 * b + 2]) + 0.02);
      ew[fill[a]] = g;
      nb[fill[a]++] = b;
      ew[fill[b]] = g;
      nb[fill[b]++] = a;
    }
  const free: number[] = [];
  for (let i = 0; i < n; i++) if (!fixed[i] && deg[i + 1] > deg[i]) free.push(i);
  for (let it = 0; it < 4000; it++) {
    let moved = 0;
    for (const i of free) {
      let s = 0, g = 0;
      for (let j = deg[i]; j < deg[i + 1]; j++) {
        s += ew[j] * w[nb[j]];
        g += ew[j];
      }
      const v = s / g;
      // (over-relaxed: the fill reaches across a band of a few hundred points)
      const nv = w[i] + 1.8 * (v - w[i]);
      moved = Math.max(moved, Math.abs(nv - w[i]));
      w[i] = Math.min(1, Math.max(0, nv));
    }
    if (moved < 1e-5) break;
  }
}

/** a skin mesh's points that the app's lips stand for, into `hole`: the mouth's inside, the rest
 *  vermilion, and the mesh's own lips round it out to their corners (found on the rest patch) */
function lipHoleOf(rest: Pick<Rest, "head" | "condyle" | "lipHalf">, model: VoiceModel, f: HumanFrame, a: HumanArtic, pos: number[], hole: Set<number>): void {
  const k = model.tract.scale, lp = lipPatchOf(rest, model, f, a, 0, 0), Wl = lp.Wl;
  const yTop = lp.pt(true, 1, 0)[1], yBot = lp.pt(false, 1, 0)[1];
  const near = (i: number): boolean => {
    const x = pos[3 * i], y = pos[3 * i + 1], z = pos[3 * i + 2], sec = rest.head.at(y);
    return y >= yBot - 0.05 * k && y <= yTop + 0.05 * k && Math.abs(z) <= Wl + 0.4 * k && !!sec && x >= sec.xw;
  };
  // the face's front over the box, binned (0.1 cm): what lies well behind it is the mouth's inside
  // (the mesh's lips part over a pocket)
  const B = 0.1 * k, front = new Map<number, number>(), key = (y: number, z: number) => Math.round(y / B) * 4096 + Math.round(z / B);
  for (let i = 0; i < pos.length / 3; i++) {
    if (!near(i)) continue;
    const kk = key(pos[3 * i + 1], pos[3 * i + 2]);
    front.set(kk, Math.max(front.get(kk) ?? -Infinity, pos[3 * i]));
  }
  const frontAt = (y: number, z: number): number => {
    let m = -Infinity;
    for (let dy = -2; dy <= 2; dy++) for (let dz = -2; dz <= 2; dz++) m = Math.max(m, front.get(key(y + dy * B, z + dz * B)) ?? -Infinity);
    return m;
  };
  // each front point's place on the patch
  type Q = { i: number; upper: boolean; t: number; z: number; d: V3 };
  const qs: Q[] = [];
  let Zc = 0;
  const yc = lp.pt(true, 0, 0)[1];
  for (let i = 0; i < pos.length / 3; i++) {
    if (!near(i)) continue;
    const x = pos[3 * i], y = pos[3 * i + 1], z = pos[3 * i + 2];
    if (x < frontAt(y, z) - 0.3 * k) {
      hole.add(i);
      if (Math.abs(y - yc) < 0.6 * k) Zc = Math.max(Zc, Math.abs(z));
      continue;
    }
    const upper = y >= lp.pt(true, 0, z)[1];
    // t where the patch is at this height (its rows run monotonically from the lips' edge out)
    let lo = 0, hi = 1;
    const sgn = upper ? 1 : -1;
    if (sgn * (y - lp.pt(upper, 1, z, true)[1]) >= 0) lo = hi = 1;
    for (let it = 0; it < 30 && hi - lo > 1e-5; it++) {
      const m = (lo + hi) / 2;
      if (sgn * (lp.pt(upper, m, z, true)[1] - y) < 0) lo = m;
      else hi = m;
    }
    const t = (lo + hi) / 2, q = lp.pt(upper, t, z, true);
    qs.push({ i, upper, t, z, d: [x - q[0], y - q[1], z - q[2]] });
  }
  Zc = Math.min(Wl, Zc + 0.15 * k);
  // the border (t) by z, upper and lower: the rest vermilion's, a band along the lips' line out to
  // the mesh's lips' parting, and the mesh's own lips standing proud of the patch's skin round them
  // (cut too: left, they stood off it in a rim the patch's lips met in a fold)
  const NB = Math.ceil(Zc / (0.1 * k)), bin = (z: number) => Math.min(NB, Math.round((Math.abs(z) / Zc) * NB));
  const table = [new Float32Array(NB + 1), new Float32Array(NB + 1)];
  for (let j = 0; j <= NB; j++) for (const u of [0, 1]) table[u][j] = lipBorder(u === 1, (j / NB) * Zc, lp.Wm, Wl, Zc, k);
  for (const q of qs) if (Math.abs(q.z) < Zc && q.t < 0.45 && q.d[0] > 0.1 * k) {
    const u = q.upper ? 1 : 0, j = bin(q.z);
    table[u][j] = Math.max(table[u][j], q.t + 0.02);
  }
  for (const T of table) {
    // (a border without notches: the most over three bins, then eased, and never inside the patch's)
    const m = T.map((_, j) => Math.max(T[Math.max(0, j - 1)], T[j], T[Math.min(NB, j + 1)]));
    for (let j = 0; j <= NB; j++) T[j] = Math.max(T[j], (m[Math.max(0, j - 1)] + 2 * m[j] + m[Math.min(NB, j + 1)]) / 4);
  }
  for (const q of qs) {
    const T = table[q.upper ? 1 : 0], u = (Math.abs(q.z) / Zc) * NB;
    if (u >= NB) continue;
    const j = Math.floor(u), fr = u - j;
    if (q.t < T[j] * (1 - fr) + T[Math.min(NB, j + 1)] * fr) hole.add(q.i);
  }
}

/** A surface's front (the most forward of its points, binned by height and side, B): what moves
 *  points (pos) back to at least `gap` behind it, where it has points. */
function frontUnder(surf: number[], B: number): (pos: number[], gap: number) => void {
  const front = new Map<number, number>(), key = (y: number, z: number) => Math.round(y / B) * 4096 + Math.round(z / B);
  for (let i = 0; i < surf.length; i += 3) {
    const kk = key(surf[i + 1], surf[i + 2]);
    front.set(kk, Math.max(front.get(kk) ?? -Infinity, surf[i]));
  }
  return (pos, gap) => {
    for (let i = 0; i < pos.length; i += 3) {
      const f = front.get(key(pos[i + 1], pos[i + 2]));
      if (f !== undefined && pos[i] > f - gap) pos[i] = f - gap;
    }
  };
}

/** the least the mesh is cut at z: the rest vermilion's border, and out to the mesh's own lips'
 *  ends (Zc) a band along the lips' line, over their parting */
function lipBorder(upper: boolean, z: number, Wm0: number, Wl: number, Zc: number, k: number): number {
  const Wv0 = Math.min(Wl, Wm0 + 0.3 * k), az = Math.abs(z);
  return Math.max(az < Wv0 ? vermilion(upper, z, Wm0, Wl, k) : 0, az < Zc ? LIP_BAND * Math.sqrt(1 - (az / Zc) ** 4) : 0);
}

/** the band along the lips' line past the vermilion's ends (t), over a skin mesh's lips' parting */
const LIP_BAND = 0.07;

/** sweeps of the ring's skin solve: through from nothing, and a frame's from the last frame's */
const RING_SOLVE = 800;
const RING_STEP = 40;

/** A skin mesh's edge round the lips' hole, and the skin that moves with it. The hole (from
 *  lipHoleOf) is first made clean: notches closed, single-point spurs and islands gone, no point
 *  where it pinches; its edge walked in order round it; each edge point placed along its lip (u)
 *  by the edge's length, smoothed, from corner to corner; and the skin within RING_REACH of the edge
 *  (along the surface) taken to move with it, less towards that reach. */
function mouthRingOf(pos: number[], tris: number[], hole: Set<number>, k: number): MouthRing | undefined {
  const nv = pos.length / 3, adj: number[][] = Array.from({ length: nv }, () => []);
  for (let t = 0; t < tris.length; t += 3)
    for (let e = 0; e < 3; e++) {
      const a = tris[t + e], b = tris[t + ((e + 1) % 3)];
      if (!adj[a].includes(b)) adj[a].push(b);
      if (!adj[b].includes(a)) adj[b].push(a);
    }
  const inHole = (i: number) => hole.has(i);
  for (let pass = 0; pass < 4; pass++) {
    let changed = 0;
    // (a skin point mostly among the hole's joins it; a hole point with one of the hole's next to it leaves)
    for (const i of [...hole]) for (const j of adj[i]) {
      if (hole.has(j)) continue;
      const n = adj[j].filter(inHole).length;
      if (n * 2 > adj[j].length) {
        hole.add(j);
        changed++;
      }
    }
    for (const i of [...hole]) if (adj[i].filter(inHole).length <= 1) {
      hole.delete(i);
      changed++;
    }
    if (!changed) break;
  }
  const fill = (start: number, ok: (i: number) => boolean): Set<number> => {
    const seen = new Set([start]), stack = [start];
    while (stack.length) for (const j of adj[stack.pop()!]) if (!seen.has(j) && ok(j)) (seen.add(j), stack.push(j));
    return seen;
  };
  // (the hole one piece, the skin round it one piece: from the neck's foot)
  for (let round = 0; round < 16; round++) {
    let parts: Set<number>[] = [];
    const seen = new Set<number>();
    for (const i of hole) if (!seen.has(i)) {
      const p = fill(i, inHole);
      p.forEach((j) => seen.add(j));
      parts.push(p);
    }
    parts = parts.sort((a, b) => b.size - a.size);
    for (const p of parts.slice(1)) p.forEach((j) => hole.delete(j));
    let foot = 0;
    for (let i = 1; i < nv; i++) if (pos[3 * i + 1] < pos[3 * foot + 1]) foot = i;
    const skin = fill(foot, (i) => !hole.has(i));
    for (let i = 0; i < nv; i++) if (!skin.has(i) && adj[i].length) hole.add(i);
    // the edge: kept triangles' edges with no kept triangle the other way, next to the hole
    const dir = new Map<number, number[]>(), has = new Set<number>();
    for (let t = 0; t < tris.length; t += 3) {
      if (hole.has(tris[t]) || hole.has(tris[t + 1]) || hole.has(tris[t + 2])) continue;
      for (let e = 0; e < 3; e++) has.add(tris[t + e] * nv + tris[t + ((e + 1) % 3)]);
    }
    for (const key of has) {
      const a = Math.floor(key / nv), b = key % nv;
      if (has.has(b * nv + a) || !(adj[a].some(inHole) && adj[b].some(inHole))) continue;
      if (!dir.has(a)) dir.set(a, []);
      dir.get(a)!.push(b);
    }
    // (a point the hole touches twice goes into it, and round again)
    const pinch = [...dir].filter(([, b]) => b.length > 1).map(([a]) => a);
    if (pinch.length) {
      pinch.forEach((i) => hole.add(i));
      continue;
    }
    // walk it: the longest loop
    let loop: number[] = [];
    const used = new Set<number>();
    for (const s0 of dir.keys()) {
      if (used.has(s0)) continue;
      const l = [s0];
      used.add(s0);
      for (let v = dir.get(s0)![0]; v !== s0 && dir.has(v) && !used.has(v); v = dir.get(v)![0]) (l.push(v), used.add(v));
      if (l.length > loop.length) loop = l;
    }
    if (loop.length < 8) return undefined;
    // (a kept triangle all on the edge is a sliver along it: its middle point goes into the hole)
    const on = new Map(loop.map((v, i) => [v, i]));
    let sliver = false;
    for (let t = 0; t < tris.length; t += 3) {
      const ids = [tris[t], tris[t + 1], tris[t + 2]];
      if (ids.some((v) => hole.has(v)) || !ids.every((v) => on.has(v))) continue;
      for (const v of ids) {
        const i = on.get(v)!, a = loop[(i + loop.length - 1) % loop.length], b = loop[(i + 1) % loop.length];
        if (ids.includes(a) && ids.includes(b)) (hole.add(v), (sliver = true));
      }
    }
    if (sliver) continue;
    return ringOf(pos, tris, hole, loop, k);
  }
  return undefined;
}

/** how far along the surface the skin round the lips' hole moves with its edge (body cm / k) */
const RING_REACH = 2.5;
/** how far from the edge its skin is evened out (body cm / k) */
const RING_SOFT = 0.4;

function ringOf(pos: number[], tris: number[], hole: Set<number>, loop: number[], k: number): MouthRing {
  const nv = pos.length / 3, n = loop.length;
  // the edge smoothed (its zigzag out), its corners (furthest to each side), and its upper half
  let Q = loop.map((i) => [pos[3 * i], pos[3 * i + 1], pos[3 * i + 2]]);
  for (let it = 0; it < 12; it++) Q = Q.map((q, i) => q.map((v, d) => (Q[(i + n - 1) % n][d] + 2 * v + Q[(i + 1) % n][d]) / 4));
  let R = 0, L = 0;
  Q.forEach((q, i) => {
    if (q[2] > Q[R][2]) R = i;
    if (q[2] < Q[L][2]) L = i;
  });
  const arc = (from: number, to: number, step: number): number[] => {
    const out = [from];
    for (let i = from; i !== to; ) (i = (i + step + n) % n, out.push(i));
    return out;
  };
  const a1 = arc(R, L, 1), a2 = arc(R, L, -1);
  const meanY = (a: number[]) => a.reduce((s, i) => s + Q[i][1], 0) / a.length;
  const [up, lo] = meanY(a1) > meanY(a2) ? [a1, a2] : [a2, a1];
  const upper = new Uint8Array(n), u = new Float32Array(n);
  for (const [half, isUp] of [[lo, 0], [up, 1]] as const) {
    const s = [0];
    for (let j = 1; j < half.length; j++) s.push(s[j - 1] + Math.hypot(...[0, 1, 2].map((d) => Q[half[j]][d] - Q[half[j - 1]][d]) as [number, number, number]));
    half.forEach((i, j) => {
      upper[i] = isUp;
      u[i] = s[j] / s[s.length - 1];
    });
  }
  // the skin round it: along the kept triangles' edges, out to the reach
  const kept: number[][] = Array.from({ length: nv }, () => []), len = (a: number, b: number) => Math.hypot(pos[3 * a] - pos[3 * b], pos[3 * a + 1] - pos[3 * b + 1], pos[3 * a + 2] - pos[3 * b + 2]);
  for (let t = 0; t < tris.length; t += 3) {
    if (hole.has(tris[t]) || hole.has(tris[t + 1]) || hole.has(tris[t + 2])) continue;
    for (let e = 0; e < 3; e++) {
      const a = tris[t + e], b = tris[t + ((e + 1) % 3)];
      if (!kept[a].includes(b)) kept[a].push(b);
      if (!kept[b].includes(a)) kept[b].push(a);
    }
  }
  const reach = RING_REACH * k, g = new Float64Array(nv).fill(Infinity), onLoop = new Set(loop);
  const q: number[] = [...loop];
  for (const i of loop) g[i] = 0;
  // (a plain relaxation: the band is a few hundred points)
  while (q.length) {
    const i = q.shift()!;
    for (const j of kept[i]) {
      const d = g[i] + len(i, j);
      if (d < g[j] && d < reach) (g[j] = d, q.push(j));
    }
  }
  const free: number[] = [];
  for (let i = 0; i < nv; i++) if (g[i] > 0 && g[i] < reach && !onLoop.has(i)) free.push(i);
  const off = new Int32Array(free.length + 1), nb: number[] = [], nw: number[] = [];
  free.forEach((i, f) => {
    for (const j of kept[i]) (nb.push(j), nw.push(1 / (len(i, j) + 0.02)));
    off[f + 1] = nb.length;
  });
  const fall = Float32Array.from(free, (i) => 1 - smooth(0.35 * reach, reach, g[i]));
  const soft = Float32Array.from(free, (i) => 0.6 * (1 - smooth(0, RING_SOFT * k, g[i])));
  return { loop: Int32Array.from(loop), upper, u, free: Int32Array.from(free), off, nb: Int32Array.from(nb), nw: Float32Array.from(nw), fall, soft, disp: new Float32Array(3 * nv), primed: false };
}

type Outline = { P: V3[]; s: number[] }[];

/** the lips' outline, corner (+z) to corner, upper and lower, each by its length (s, 0..1): past the
 *  corners the lips' line out to the patch's sides, between them the vermilion's border */
function lipOutline(lp: LipPatch, k: number): Outline {
  const Wv = Math.min(lp.Wl, lp.Wm + 0.3 * k), Wl = lp.Wl, NV = 40, NE = 8;
  return [true, false].map((up) => {
    const P: V3[] = [];
    for (let i = 0; i < NE; i++) P.push(lp.pt(up, 0, Wl - ((Wl - Wv) * i) / NE, true));
    for (let i = 0; i <= NV; i++) {
      const z = Wv - (2 * Wv * i) / NV;
      P.push(lp.pt(up, vermilion(up, z, lp.Wm, lp.Wl, k), z, true));
    }
    for (let i = 1; i <= NE; i++) P.push(lp.pt(up, 0, -Wv - ((Wl - Wv) * i) / NE, true));
    const s = [0];
    for (let j = 1; j < P.length; j++) s.push(s[j - 1] + Math.hypot(P[j][0] - P[j - 1][0], P[j][1] - P[j - 1][1], P[j][2] - P[j - 1][2]));
    return { P, s: s.map((v) => v / s[s.length - 1]) };
  });
}

/** the outline's point at u, upper or lower */
function outlineAt(o: Outline, upper: boolean, u: number): V3 {
  const { P, s } = o[upper ? 0 : 1];
  let j = 1;
  while (j < s.length - 1 && s[j] < u) j++;
  const f = s[j] > s[j - 1] ? (u - s[j - 1]) / (s[j] - s[j - 1]) : 0;
  return [0, 1, 2].map((d) => P[j - 1][d] + (P[j][d] - P[j - 1][d]) * f) as V3;
}

/** The ring now: its edge on the lips' outline (the vermilion's border, and past its ends the lips'
 *  line out to the patch's sides: each edge point where it lies along its lip, by length); the skin
 *  round it moved the smoothest way (harmonic, from `disp`, `sweeps` over-relaxed sweeps) from its
 *  own pose (the jaw's and cheeks' move) to meet it, less towards its reach. */
function mouthRingNow(ring: MouthRing, lp: LipPatch, k: number, C: Vec, phi: number, puff: number, r0: ArrayLike<number>, w: ArrayLike<number>, c: ArrayLike<number>, out: Float32Array, disp: Float32Array, sweeps: number): void {
  const base = (i: number): V3 => {
    const z0 = r0[3 * i + 2], [px, pz] = puffAt(k, c[i], z0, puff), ang = phi * w[i];
    const [bx, by] = ang ? rotXY(r0[3 * i] + px, r0[3 * i + 1], C, ang) : [r0[3 * i] + px, r0[3 * i + 1]];
    return [bx, by, z0 + pz];
  };
  const outline = lipOutline(lp, k);
  ring.loop.forEach((i, m) => {
    const p = outlineAt(outline, ring.upper[m] === 1, ring.u[m]), b = base(i);
    for (let d = 0; d < 3; d++) {
      disp[3 * i + d] = p[d] - b[d];
      out[3 * i + d] = p[d];
    }
  });
  const { free, off, nb, nw } = ring;
  for (let it = 0; it < sweeps; it++) {
    let moved = 0;
    for (let f = 0; f < free.length; f++) {
      const i = free[f];
      let sx = 0, sy = 0, sz = 0, g = 0;
      for (let e = off[f]; e < off[f + 1]; e++) {
        const j = 3 * nb[e], ww = nw[e];
        sx += ww * disp[j];
        sy += ww * disp[j + 1];
        sz += ww * disp[j + 2];
        g += ww;
      }
      const dx = sx / g - disp[3 * i], dy = sy / g - disp[3 * i + 1], dz = sz / g - disp[3 * i + 2];
      disp[3 * i] += 1.8 * dx;
      disp[3 * i + 1] += 1.8 * dy;
      disp[3 * i + 2] += 1.8 * dz;
      moved = Math.max(moved, Math.abs(dx), Math.abs(dy), Math.abs(dz));
    }
    if (moved < 1e-4 * k) break;
  }
  for (let f = 0; f < free.length; f++) {
    const i = free[f], b = base(i), fl = ring.fall[f];
    for (let d = 0; d < 3; d++) out[3 * i + d] = b[d] + disp[3 * i + d] * fl;
  }
  // next to the edge, evened out: the mesh's lips curled under at their border, and laid on the
  // outline the edge left that fold standing over it
  for (let it = 0; it < 4; it++)
    for (let f = 0; f < free.length; f++) {
      const lam = ring.soft[f];
      if (!lam) continue;
      const i = free[f];
      let sx = 0, sy = 0, sz = 0, g = 0;
      for (let e = off[f]; e < off[f + 1]; e++) {
        const j = 3 * nb[e], ww = nw[e];
        sx += ww * out[j];
        sy += ww * out[j + 1];
        sz += ww * out[j + 2];
        g += ww;
      }
      out[3 * i] += lam * (sx / g - out[3 * i]);
      out[3 * i + 1] += lam * (sy / g - out[3 * i + 1]);
      out[3 * i + 2] += lam * (sz / g - out[3 * i + 2]);
    }
}

/** an iris and pupil on a unit eyeball looking along +x: a cap out to 30 degrees (the iris's ~12 mm on
 *  a ~24 mm eye), standing a hair proud of the ball, the pupil's 11.5 (~4.8 mm) dark, a darker rim */
function irisGeometry(): THREE.BufferGeometry {
  const P = Math.asin(0.2), I = Math.asin(0.5), NS = 32;
  const rings = [0, P * 0.5, P - 0.004, P + 0.004, P + (I - P) * 0.45, I - 0.06, I];
  const col = (th: number): THREE.Color => {
    const c = new THREE.Color();
    if (th < P) return c.setStyle(IRIS_COLORS.pupil, THREE.LinearSRGBColorSpace);
    const a = new THREE.Color().setStyle(IRIS_COLORS.inner, THREE.LinearSRGBColorSpace), b = new THREE.Color().setStyle(IRIS_COLORS.outer, THREE.LinearSRGBColorSpace);
    const l = new THREE.Color().setStyle(IRIS_COLORS.limbus, THREE.LinearSRGBColorSpace);
    return th < I - 0.06 ? a.lerp(b, (th - P) / (I - 0.06 - P)) : b.lerp(l, (th - (I - 0.06)) / 0.06);
  };
  const pos: number[] = [], cs: number[] = [], idx: number[] = [];
  rings.forEach((th, i) => {
    // (a little proud of the ball, the cornea's bulge over the pupil a little more)
    const R = 1.006 + 0.012 * Math.cos((th / I) * Math.PI / 2);
    const c = col(th);
    for (let j = 0; j < NS; j++) {
      const al = (2 * Math.PI * j) / NS;
      pos.push(R * Math.cos(th), R * Math.sin(th) * Math.cos(al), R * Math.sin(th) * Math.sin(al));
      cs.push(c.r, c.g, c.b);
      if (i > 0) {
        const a0 = (i - 1) * NS + j, a1 = (i - 1) * NS + ((j + 1) % NS), b0 = i * NS + j, b1 = i * NS + ((j + 1) % NS);
        idx.push(a0, b0, b1, a0, b1, a1);
      }
    }
  });
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.Float32BufferAttribute(pos, 3));
  g.setAttribute("color", new THREE.Float32BufferAttribute(cs, 3));
  g.setIndex(idx);
  g.computeVertexNormals();
  return g;
}
