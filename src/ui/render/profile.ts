/**
 * The head around the vocal tract, in body cm (x forward, y up, glottis at the origin): the
 * midsagittal outlines the anatomy views draw (skin, skull, brain, vertebrae, palate, jaw, larynx)
 * built from the engine's frame, and the eye's wandering gaze. The 2D view draws these outlines;
 * the 3D view uses them as the midline of its shapes.
 */
import type { HumanArtic, HumanFrame } from "../../wasm/types.ts";
import type { Vec } from "./geom.ts";
import { rotateAbout, dist, catmullRom } from "./geom.ts";
import type { VoiceModel } from "../analysis.ts";
import { headFormFor, warpOf } from "./headForm.ts";

/** the visible part of the head, in body cm */
export const VIEW = { x0: -7.5, x1: 10.25, y0: -4.55, y1: 19.9 };

/** Body-space outlines for one frame. */
export interface Profile {
  f: HumanFrame;
  model: VoiceModel;
  skinLower: Vec[];
  skinUpper: Vec[];
  inset: Vec[];
  skull: Vec[];
  brain: Vec[];
  sulcus: Vec[];
  eye: Vec[];
  eyeC: Vec;
  /** the vertebral bodies, C2 with its dens; then the atlas's arches and the spinous processes */
  vertebrae: Vec[][];
  arches: Vec[][];
  /** the intervertebral discs */
  discs: Vec[][];
  /** the spinal cord, rising into the medulla oblongata */
  cords: Vec[][];
  nasal: Vec[];
  turbinates: Vec[][];
  palOral: Vec[];
  palNasal: Vec[];
  /** the mandible where the midline cuts it: the symphysis at the chin (closed) */
  jawLower: Vec[];
  /** (empty: the mandible's body and ramus lie beside the midline) */
  jawUpper: Vec[];
  /** the floor of the mouth: the geniohyoid, from the chin's genial tubercles to the hyoid */
  floor: Vec[];
  /** the nasopharynx's roof and back: from the choanae under the skull base down to the pharynx's back wall */
  nasopharynx: Vec[];
  /** the oesophagus, behind the trachea from the cricoid down (closed) */
  oesophagus: Vec[];
  /** the brain's medial face: the corpus callosum (closed), the cerebellum (closed), the pons's
   *  border, the tentorium, the parieto-occipital and calcarine sulci, the cerebellum's arbor vitae */
  callosum: Vec[];
  cerebellum: Vec[];
  pons: Vec[];
  tentorium: Vec[];
  sulci: Vec[][];
  arbor: Vec[][];
  /** the sphenoid sinus (air in the bone under the sella) and the pituitary in the sella (closed) */
  sphenoid: Vec[];
  pituitary: Vec[];
  /** a point in the clivus (the skull base's slope down to the foramen magnum's front rim; part of `skull`) */
  clivus: Vec[];
  hyoid: Vec[];
  thyroid: Vec[];
  trachea: Vec[][];
  rings: Vec[][];
  outerWall: Vec[];
  glottisWall: Vec[];
  fibres: Vec[][];
  folds: Vec[][];
  lowerTeeth: Vec[];
}

/** the jaw's rotation (radians, about the condyle) for an opening at the incisors */
export function jawAngle(model: VoiceModel, jaw: number): number {
  const t = model.tract;
  return (-Math.max(-0.2, Math.min(3, jaw)) * t.scale) / dist(t.P(-2.5, 10.5), t.P(6.95, 7.75));
}

/** template point → body point carried by the jaw */
export function jawFn(model: VoiceModel, a: HumanArtic): (x: number, y: number) => Vec {
  const t = model.tract;
  const condyle = t.P(-2.5, 10.5);
  const phi = jawAngle(model, a.jaw);
  return (x: number, y: number) => rotateAbout(t.P(x, y), condyle, phi);
}

/** an ellipse; rotation is in screen space (y down), as the MRI renderer had it: negated for body space */
export function ellipse(c: Vec, rx: number, ry: number, rot = 0, n = 40): Vec[] {
  const cr = Math.cos(-rot), sr = Math.sin(-rot);
  const o: Vec[] = [];
  for (let i = 0; i <= n; i++) {
    const an = (i / n) * Math.PI * 2;
    const x = Math.cos(an) * rx, y = Math.sin(an) * ry;
    o.push({ x: c.x + x * cr - y * sr, y: c.y + x * sr + y * cr });
  }
  return o;
}

function roundRect(p0: Vec, p1: Vec, r: number): Vec[] {
  const x0 = Math.min(p0.x, p1.x), x1 = Math.max(p0.x, p1.x), y0 = Math.min(p0.y, p1.y), y1 = Math.max(p0.y, p1.y);
  const rr = Math.min(r, (x1 - x0) / 2, (y1 - y0) / 2);
  const o: Vec[] = [];
  const corner = (cx: number, cy: number, a0: number) => {
    for (let i = 0; i <= 6; i++) {
      const an = a0 + (i / 6) * (Math.PI / 2);
      o.push({ x: cx + Math.cos(an) * rr, y: cy + Math.sin(an) * rr });
    }
  };
  corner(x1 - rr, y1 - rr, 0);
  corner(x0 + rr, y1 - rr, Math.PI / 2);
  corner(x0 + rr, y0 + rr, Math.PI);
  corner(x1 - rr, y0 + rr, (3 * Math.PI) / 2);
  o.push(o[0]);
  return o;
}

/** the posterior pharyngeal wall's x at height y (template cm) */
export const wallX = (y: number) => -1.2 - 0.025 * y;

/**
 * The cervical spine, in template cm (glottis at 0, y up, x forward), shared by the 2D and 3D
 * views. Seven cervical vertebrae and the first thoracic, the atlas's anterior arch a little below
 * the hard palate, the larynx at the level anatomy gives it for the body: a man's vocal folds at
 * C6, a woman's half a level higher (C5/C6), a child's (about eight) at C4/C5, its larynx not yet
 * descended. The pitch follows from that (about 1.6, 1.4 and 1.25 cm a segment once scaled), each
 * body three quarters of it (the rest disc) and BODY_D deep, behind the prevertebral tissue (thin
 * up to C4, thicker below, where the oesophagus lies in front), bowed in the cervical lordosis; the
 * canal behind it holds the cord. The posterior elements are fitted to the neck, the spinous
 * processes shortened alike, C2's stout and C7's the longest (vertebra prominens).
 */
export const BODY_D = 1.6, CANAL = 1.3, CORD = 0.75, DENS_W = 0.8, ATLAS_Y = 7.9;
export interface SpineLevel {
  name: string;
  /** centre of the body */
  y: number;
  /** front of the body */
  front: number;
  /** length of the spinous process, from the back of the canal */
  spine: number;
}
export interface Spine {
  levels: SpineLevel[];
  pitch: number;
  /** a body's height */
  bodyH: number;
  /** the bodies' front at height y */
  front: (y: number) => number;
  /** the middle of the canal (and of the cord) at height y */
  canalMid: (y: number) => number;
  /** the dens's front, and its top */
  densFront: number;
  densTop: number;
}
const prevertebral = (y: number) => (y >= 3 ? 0.4 : y <= 1 ? 1.0 : 1.0 - 0.3 * (y - 1));
/** between two values by the body's scale (1 man, 0.9 woman, 0.74 child) */
export function byBody(scale: number, man: number, woman: number, child: number): number {
  if (scale >= 0.9) return woman + ((man - woman) * (scale - 0.9)) / 0.1;
  return child + ((woman - child) * Math.max(0, scale - 0.74)) / 0.16;
}
export function spineOf(scale: number): Spine {
  // the glottis this many pitches below the atlas's centre: C1 → C2's body 1.25 pitches (the dens
  // rises between), then a pitch a level; man C6 (centre 0.2 pitch under the glottis), woman the
  // C5/C6 disc, child the C4/C5 disc
  const below = byBody(scale, 5.05, 4.75, 3.75);
  const pitch = ATLAS_Y / below;
  const c2 = ATLAS_Y - 1.25 * pitch;
  const apex = c2 - 2.5 * pitch;
  // the cervical lordosis: the column bows forward, most at C4/C5, the ends lying further back
  const lordosis = (y: number) => Math.min(0.6, 0.45 * ((y - apex) / (2.5 * pitch)) ** 2);
  const front = (y: number) => wallX(y) - prevertebral(y) - lordosis(y);
  const spines = [1.65, 1.05, 1.05, 1.2, 1.5, 2.1, 2.1];
  // the levels within the drawing (it ends 4.6 cm under the glottis; a child's neck shows fewer)
  const levels = ["C2", "C3", "C4", "C5", "C6", "C7", "T1"]
    .map((name, i) => {
      const y = c2 - i * pitch;
      return { name, y, front: front(y), spine: spines[i] * (pitch / 1.6) ** 0.5 };
    })
    .filter((lv) => lv.y - 0.375 * pitch > -4.6);
  return {
    levels,
    pitch,
    bodyH: 0.75 * pitch,
    front,
    canalMid: (y) => front(Math.min(y, c2)) - BODY_D - CANAL / 2,
    densFront: levels[0].front - 0.6,
    densTop: ATLAS_Y + 0.6,
  };
}

/** facial profile in true body coordinates (the tract's P() compresses the oral region's x, which would flatten the nose) */
export function bodyPoint(model: VoiceModel): (x: number, y: number) => Vec {
  const k = model.tract.scale;
  const ph = model.bodyParams.pharynx;
  return (x: number, y: number): Vec => ({ x: x * k, y: (y < 7 ? 7 - (7 - y) * ph : y) * k });
}

/**
 * The back of the skull: the head's template has the occiput about 2 cm short (posterior pharyngeal
 * wall to opisthocranion 7.4 cm against an adult's 9.5 to 10), so the cranium behind the ears is drawn
 * that much longer; the face, the tract and the foramen magnum stay where they are.
 */
export const OCCIPUT = 2.1;
const smooth = (a: number, b: number, x: number) => {
  const t = Math.max(0, Math.min(1, (x - a) / (b - a)));
  return t * t * (3 - 2 * t);
};
export const occiputX = (x: number, y: number) => x - OCCIPUT * smooth(-1.5, -6.5, x) * smooth(9.8, 12.8, y);

export function buildProfile(model: VoiceModel, f: HumanFrame, a: HumanArtic): Profile {
  const t = model.tract;
  const P = (x: number, y: number) => t.P(x, y);
  const J = jawFn(model, a);
  const k = t.scale;
  const lar = a.larynx * k;
  const B = bodyPoint(model);
  // the neurocranium by the body: a child's is nearly grown (about 92 % of a man's at eight, where
  // the body is 74 %) and a woman's a little larger than her scale, so the vault, the brain and the
  // forehead grow about the anterior skull base; the face below the brow (and the eye) keeps the scale
  const grow = byBody(k, 0, 0.055, 0.243);
  // a measured head (headForm.ts) grows the vault apart: backwards behind the skull base's front
  // (from the neck up, over the vault by its own amount), upwards as the body's does
  const form = headFormFor(model);
  const cranial = (x: number, y: number): [number, number] => {
    const m = smooth(12.6, 14.5, y) * (1 - smooth(5.5, 8.0, x) * (1 - smooth(15.5, 18.0, y)));
    if (form) {
      const [gx, gy, gv] = form.grow;
      const mx = Math.max(m, smooth(6.0, 9.5, y)) * (1 - smooth(-1.0, 3.0, x));
      const gxe = gx * (1 - smooth(9.5, 13.0, y)) + Math.min(gx, gv) * smooth(9.5, 13.0, y);
      return [3.0 + (x - 3.0) * (1 + gxe * mx), 13.0 + (y - 13.0) * (1 + gy * m)];
    }
    const w = grow * m;
    return [3.0 + (x - 3.0) * (1 + w), 13.0 + (y - 13.0) * (1 + w)];
  };
  // a measured head (version 2) carries the template's cranial contents in by its warp instead
  const warp = form ? warpOf(form) : null;
  const C = warp ? (x: number, y: number): Vec => { const [X, Y] = warp(x, y); return { x: X, y: Y }; } : (x: number, y: number) => B(...cranial(occiputX(x, y), y));
  const ulOut = f.upperLip.slice(7); // edge → nose
  const llOut = f.lowerLip.slice(7); // edge → chin
  // a measured head in place of the template's outline: its points are body points already; the
  // chin's ride on the jaw (rotated about the condyle, as J does the template's)
  const condyleAt = t.P(-2.5, 10.5), phi = jawAngle(model, a.jaw);
  const onJaw = ([x, y]: [number, number]): Vec => (y >= 2.9 ? rotateAbout({ x, y }, condyleAt, phi) : { x, y });
  const neckFront = form
    ? catmullRom(form.neckFront.slice(0, -1).map(onJaw), 4) // (its last point is the lower lip's end: the frame's lip goes on from there)
    : catmullRom([B(2.3, -4.6), B(2.38, -1.5), B(2.52, 0.4), B(3.0, 1.7), J(5.3, 3.0), J(7.25, 3.35), J(7.95, 4.6), J(7.55, 5.7)], 4);
  const face = form
    ? catmullRom([ulOut[ulOut.length - 1], ...form.face.slice(1).map(([x, y]) => ({ x, y }))], 4)
    : catmullRom([ulOut[ulOut.length - 1], B(7.05, 10.6), B(7.75, 10.78), B(8.75, 11.05), B(9.25, 11.65), B(8.95, 12.6), C(8.35, 13.9), C(7.7, 15.0), C(7.95, 16.1), C(7.9, 18.1), C(6.9, 20.5)], 4);
  const cranium = form
    ? catmullRom([face[face.length - 1], ...form.cranium.map(([x, y]) => ({ x, y }))], 4)
    : catmullRom([C(6.9, 20.5), C(3.0, 22.9), C(-2.2, 22.7), C(-6.9, 19.6), C(-8.7, 15.4), C(-8.4, 12.2), C(-8.2, 10.2), C(-8.35, 7.5), C(-8.55, 4.0), C(-8.7, 0), C(-8.9, -4.6)], 4);
  const S = spineOf(k);
  const { vertebrae, arches, discs, cord } = spine(P, k, S);
  const palRaw: [number, number][] = [[1.0, 9.6], [1.8, 9.92], [2.7, 10.18], [3.6, 10.3], [4.4, 10.25], [5.1, 10.05], [5.7, 9.72], [6.15, 9.36], [6.55, 9.15], [7.0, 9.6]];
  const palOral = palRaw.map(([x, y]) => t.P(x, y));
  // the mandible in the midline is only its symphysis: a teardrop of bone from the lower incisors'
  // sockets down to the chin, the genial tubercles on its back (its body and rami lie to the sides)
  const symphysis = catmullRom([J(7.1, 6.0), J(7.4, 5.2), J(7.45, 4.5), J(7.2, 3.9), J(6.75, 3.65), J(6.2, 3.8), J(5.8, 4.3), J(5.75, 4.9), J(6.05, 5.6), J(6.4, 6.05), J(7.1, 6.0)], 3);
  const g = f.glottis;
  const neckEnd = B(0, -4.6).y;
  // the thyroid cartilage's forward angle: a man's laryngeal prominence, a woman's and a child's flatter
  const prominence = byBody(k, 1, 0.8, 0.72);
  const hy = { x: P(1.6, 0).x, y: P(0, 2.9).y + 0.6 * lar };
  /** a point on the hyoid's front-upper edge (dy cm up from its centre) */
  const hyoidTo = (dy: number): Vec => ({ x: hy.x + 0.35 * k, y: hy.y + dy * k });
  const rings: Vec[][] = [];
  for (let i = 0; i < 4; i++) {
    const y = g.y - (0.9 + i * 1.0) * k;
    if (y - 0.5 * k < neckEnd) break;
    rings.push([{ x: g.x + 0.8 * k, y }, { x: g.x + 1.05 * k, y: y - 0.05 }, { x: g.x + 1.05 * k, y: y - 0.5 * k }, { x: g.x + 0.82 * k, y: y - 0.45 * k }, { x: g.x + 0.8 * k, y }]);
  }
  const origin = J(6.0, 5.45);
  const tc = f.tongueCenter;
  const fibres: Vec[][] = [];
  for (let i = 0; i <= 16; i++) {
    const ang = Math.PI * (0.18 + (0.9 * i) / 16);
    const end = { x: tc.x + Math.cos(ang) * f.tongueRadius * 1.25, y: tc.y + Math.sin(ang) * f.tongueRadius * 1.25 };
    const ctrl = { x: tc.x, y: (tc.y + origin.y) / 2 };
    const c: Vec[] = [];
    for (let j = 0; j <= 12; j++) {
      const u = j / 12;
      c.push({ x: (1 - u) * (1 - u) * origin.x + 2 * (1 - u) * u * ctrl.x + u * u * end.x, y: (1 - u) * (1 - u) * origin.y + 2 * (1 - u) * u * ctrl.y + u * u * end.y });
    }
    fibres.push(c);
  }
  const wallAtGlottis = { x: wallX(g.y / k) * k, y: g.y };
  return {
    f,
    model,
    skinLower: [...neckFront, ...llOut.slice().reverse()],
    skinUpper: [...ulOut, ...face.slice(1), ...cranium.slice(1)],
    inset: catmullRom([C(1.85, -4.6), C(1.9, -0.8), C(2.3, 1.6), J(5.2, 3.6), J(6.9, 3.9), J(7.4, 4.9), J(7.2, 5.9), C(6.6, 9.9), C(7.6, 10.9), C(8.55, 11.5), C(8.1, 13.4), C(7.25, 15.2), C(7.45, 18.0), C(3.0, 22.2), C(-2.0, 22.0), C(-6.3, 19.2), C(-7.9, 15.3), C(-7.75, 12.0), C(-7.6, 8.7), C(-7.85, 4.6), C(-8.2, -4.6)], 3),
    // the skull down to the foramen magnum (at about the hard palate's height, between the occipital
    // squama behind and the clivus's lower end, the basion, in front), the clivus rising forward from it
    skull: catmullRom([C(7.0, 16.2), C(7.3, 18.5), C(6.0, 20.7), C(3.0, 22.1), C(-2.0, 22.0), C(-6.3, 19.2), C(-7.9, 15.3), C(-8.0, 13.0), C(-7.2, 11.2), C(-5.8, 9.95), C(-4.7, 9.5), C(-4.45, 9.6), C(-3.35, 9.6), C(-2.8, 9.45), C(-2.1, 11.0), C(-1.2, 12.45), C(-0.5, 12.5), C(0.25, 12.75), C(1.8, 13.62), C(4.1, 14.0), C(6.2, 14.9)], 4),
    // the brain with the cerebellum low in the posterior fossa and the brainstem on the clivus, down to the foramen magnum
    brain: catmullRom([C(6.55, 16.3), C(6.75, 18.4), C(5.5, 20.1), C(2.8, 21.4), C(-1.9, 21.3), C(-5.8, 18.8), C(-7.1, 15.4), C(-7.25, 13.0), C(-6.5, 11.3), C(-5.3, 10.3), C(-4.5, 9.95), C(-4.42, 9.6), C(-3.38, 9.6), C(-3.15, 10.2), C(-2.55, 11.6), C(-1.85, 12.85), C(-0.6, 13.65), C(1.0, 14.3), C(4.0, 14.7), C(5.9, 15.4)], 4),
    sulcus: catmullRom([C(5.4, 19.4), C(2.4, 20.5), C(-1.4, 20.4), C(-4.8, 18.4)], 4),
    eye: ellipse(form ? { x: form.eye[0], y: form.eye[1] } : B(6.5, 15.4), 1.1 * k, 0.95 * k),
    eyeC: form ? { x: form.eye[0], y: form.eye[1] } : B(6.5, 15.4),
    vertebrae,
    arches,
    discs,
    cords: [cord],
    nasal: catmullRom([B(0.3, 11.2), B(1.1, 10.25), B(2.7, 10.75), B(4.6, 10.85), B(6.4, 10.65), B(7.6, 10.85), B(8.45, 11.3), B(8.0, 12.2), B(6.7, 13.4), B(4.4, 13.9), B(1.8, 13.6), B(0.2, 12.6)], 4),
    turbinates: ([[3.0, 11.45, 2.1, 0.32], [3.5, 12.45, 1.9, 0.3], [4.0, 13.3, 1.45, 0.22]] as const).map(([cx, cy, rx, ry]) => ellipse(B(cx, cy), rx * k, ry * k, -0.04)),
    palOral,
    palNasal: palOral.map((p) => ({ x: p.x, y: p.y + 0.55 * k })),
    jawLower: symphysis,
    jawUpper: [],
    floor: [J(5.8, 4.75), J(5.85, 4.15), hyoidTo(-0.2), hyoidTo(0.2), J(5.8, 4.75)],
    // under the clivus (the adenoid's bed and the longus capitis between), down onto the wall over the atlas
    nasopharynx: catmullRom([B(0.2, 12.6), P(-0.6, 12.3), P(-1.35, 11.1), P(wallX(10) + 0.05, 10.0), P(wallX(9.2), 9.2)], 4),
    clivus: [B(-2.25, 11.25)],
    callosum: catmullRom([C(2.6, 15.6), C(3.45, 16.4), C(2.85, 17.35), C(0.5, 17.8), C(-2.0, 17.65), C(-3.6, 16.95), C(-3.95, 16.1), C(-3.15, 16.2), C(-2.0, 17.0), C(0.5, 17.2), C(2.4, 16.85), C(2.8, 16.25), C(2.3, 15.85), C(2.6, 15.6)], 3),
    cerebellum: catmullRom([C(-4.2, 12.75), C(-5.5, 13.35), C(-6.9, 13.05), C(-7.2, 12.1), C(-6.45, 11.05), C(-5.3, 10.5), C(-4.55, 10.75), C(-4.05, 11.7), C(-4.2, 12.75)], 4),
    pons: catmullRom([C(-1.4, 13.45), C(-2.75, 13.0), C(-3.15, 12.0), C(-2.75, 11.35)], 4),
    tentorium: catmullRom([C(-3.2, 13.35), C(-5.2, 13.6), C(-7.35, 13.2)], 4),
    sulci: [catmullRom([C(-3.4, 20.2), C(-4.3, 18.4), C(-4.4, 16.6)], 4), catmullRom([C(-4.4, 16.6), C(-6.0, 16.0), C(-8.0, 15.75)], 4), catmullRom([C(4.4, 15.6), C(4.9, 17.6), C(3.2, 18.9), C(0.0, 19.25), C(-2.6, 18.9)], 4)],
    arbor: [0, 1, 2, 3, 4, 5].map((i) => {
      const an = Math.PI * (0.62 + (i / 5) * 0.95);
      const c = { x: -5.0, y: 11.8 };
      return catmullRom([C(c.x, c.y), C(c.x + Math.cos(an) * 0.9, c.y + Math.sin(an) * 0.6), C(c.x + Math.cos(an + 0.15) * 1.7, c.y + Math.sin(an + 0.15) * 1.05)], 3);
    }),
    sphenoid: ellipse(B(0.15, 13.02), 0.55 * k, 0.25 * k, 0.1, 24),
    pituitary: ellipse(B(-0.25, 13.6), 0.42 * k, 0.27 * k, 0, 20),
    oesophagus: (() => {
      const ys = [-0.9, -1.8, -2.8, -3.8, -4.6];
      const back = ys.map((y) => P(S.front(y) + 0.15, y));
      // its front is the trachea's membranous back wall
      const front = back.map((b) => ({ x: g.x - 0.65 * k - 0.1 * k * ((g.y - b.y) / (g.y - neckEnd)), y: b.y })).reverse();
      return [...back, ...front, back[0]];
    })(),
    hyoid: ellipse(hy, 0.5 * k, 0.28 * k, 0.3, 28),
    thyroid: ([{ x: g.x + 0.75 * k, y: g.y - 1.6 * k }, { x: g.x + 1.75 * k, y: g.y - 0.6 * k }, { x: g.x + 1.95 * k, y: g.y + 1.2 * k }, { x: g.x + 1.45 * k, y: g.y + 1.9 * k }, { x: g.x + 1.15 * k, y: g.y + 1.1 * k }, { x: g.x + 1.3 * k, y: g.y - 0.4 * k }, { x: g.x + 0.75 * k, y: g.y - 1.6 * k }]).map((p) => ({ x: g.x + 0.75 * k + (p.x - g.x - 0.75 * k) * prominence, y: p.y })),
    // down to where the drawing ends (the neck's lower edge, lower for a longer neck)
    trachea: [[{ x: g.x - 0.65 * k, y: g.y }, { x: g.x - 0.75 * k, y: neckEnd }], [{ x: g.x + 0.75 * k, y: g.y }, { x: g.x + 0.95 * k, y: neckEnd }]],
    rings,
    outerWall: f.outer.filter((p) => p.y > g.y || p.x > 0),
    glottisWall: [wallAtGlottis, f.outer.find((p) => p.y > g.y) ?? wallAtGlottis],
    fibres,
    folds: [
      [{ x: g.x - 0.62 * k, y: g.y + 0.05 }, { x: g.x - 0.1, y: g.y + 0.12 * k }, { x: g.x - 0.62 * k, y: g.y + 0.32 * k }, { x: g.x - 0.62 * k, y: g.y + 0.05 }],
      [{ x: g.x + 0.72 * k, y: g.y + 0.05 }, { x: g.x + 0.12, y: g.y + 0.12 * k }, { x: g.x + 0.72 * k, y: g.y + 0.32 * k }, { x: g.x + 0.72 * k, y: g.y + 0.05 }],
    ],
    lowerTeeth: [...f.lowerTeeth, J(6.8, 6.0), J(6.4, 6.2), f.lowerTeeth[0]],
  };
}

/**
 * Where the eye looks: it holds still for a few seconds, then darts somewhere new (a saccade),
 * and every so often back to straight ahead. Pitch is up (+) and down; yaw is out of the
 * midsagittal plane (towards the viewer of the side view).
 */
export class Gaze {
  pitch = 0;
  yaw = 0;
  private toPitch = 0;
  private toYaw = 0;
  private next = 2;

  /** `at`: look there (pitch, yaw) instead of wandering, until it's left out again */
  update(clock: number, dt: number, at?: { pitch: number; yaw: number }): void {
    if (at) {
      this.toPitch = at.pitch;
      this.toYaw = at.yaw;
      this.next = clock + 0.8;
    } else if (clock >= this.next) {
      // (mostly ahead, glancing a little aside: the 3D head's irises show where they look, and a
      // wander out to 50 degrees rolled them into the corners)
      const centre = Math.random() < 0.5;
      this.toPitch = centre ? 0 : (Math.random() * 2 - 1) * 0.25;
      this.toYaw = centre ? 0 : (Math.random() * 2 - 1) * 0.45;
      this.next = clock + 1.2 + Math.random() * 3.5;
    }
    const ease = 1 - Math.exp(-dt * 28);
    this.pitch += (this.toPitch - this.pitch) * ease;
    this.yaw += (this.toYaw - this.yaw) * ease;
  }
}

/** the spine's outlines in body cm (see SPINE) */
function spine(P: (x: number, y: number) => Vec, k: number, S: Spine): { vertebrae: Vec[][]; arches: Vec[][]; discs: Vec[][]; cord: Vec[] } {
  const vertebrae: Vec[][] = [], arches: Vec[][] = [], discs: Vec[][] = [];
  const h = S.bodyH / 2, SPINE = S.levels;
  SPINE.forEach((lv, i) => {
    const f = lv.front, b = f - BODY_D;
    if (i === 0) {
      // the axis: its body, and the dens rising from it behind the atlas's anterior arch
      const d0 = S.densFront, d1 = d0 - DENS_W, top = S.densTop - DENS_W / 2;
      const o: Vec[] = [P(f, lv.y - h), P(b, lv.y - h), P(b, lv.y + h), P(d1, lv.y + h + 0.15), P(d1, top)];
      for (let j = 1; j < 8; j++) {
        const an = Math.PI - (j / 8) * Math.PI;
        o.push(P(d1 + DENS_W / 2 + Math.cos(an) * (DENS_W / 2), top + Math.sin(an) * (DENS_W / 2)));
      }
      o.push(P(d0, top), P(d0, lv.y + h + 0.15), P(f, lv.y + h), P(f, lv.y - h));
      vertebrae.push(o);
    } else vertebrae.push(roundRect(P(b, lv.y + h), P(f, lv.y - h), 0.22 * k));
    // the spinous process, from the arch behind the canal back and down to its tip
    const cb = b - CANAL, L = lv.spine, tipY = lv.y - 0.45 - 0.3 * L;
    arches.push([P(cb + 0.15, lv.y + 0.35), P(cb - L, tipY + 0.14), P(cb - L - 0.12, tipY), P(cb - L, tipY - 0.14), P(cb + 0.15, lv.y - 0.4), P(cb + 0.15, lv.y + 0.35)]);
    // the disc under this body
    const next = SPINE[i + 1];
    if (next) {
      const y0 = next.y + h, y1 = lv.y - h, fd = (f + next.front) / 2;
      discs.push(roundRect(P(fd - BODY_D, y1), P(fd, y0), 0.12 * k));
    }
  });
  // the atlas: no body; its anterior arch in front of the dens, its posterior arch behind the canal
  arches.push(ellipse(P(S.densFront + 0.36, ATLAS_Y), 0.3 * k, 0.5 * k, 0, 24));
  arches.push(ellipse(P(SPINE[0].front - BODY_D - CANAL - 0.45, ATLAS_Y + 0.1), 0.5 * k, 0.33 * k, 0, 24));
  // the cord in its canal, widening towards the medulla oblongata at the foramen magnum
  const ys: number[] = [];
  // up to the foramen magnum, where the brainstem (part of the brain's outline) takes over
  for (let y = -4.6; y <= 9.85; y += 0.35) ys.push(y);
  const half = (y: number) => CORD / 2 + (y > 8.6 ? (y - 8.6) * 0.1 : 0);
  const mid = (y: number) => S.canalMid(y) - (y > 8.5 ? (y - 8.5) * 0.12 : 0);
  const cord = [...ys.map((y) => P(mid(y) + half(y), y)), ...ys.slice().reverse().map((y) => P(mid(y) - half(y), y))];
  cord.push(cord[0]);
  return { vertebrae, arches, discs, cord };
}
