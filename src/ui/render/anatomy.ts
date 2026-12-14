/**
 * Vector-display midsagittal renderer for the human model (see docs/mockups/play.html).
 * The anatomy is drawn as glowing outlines: blue for the body, the four handled articulators in
 * their slot colours (tongue green, jaw red, lips pink, soft palate white). Physics overlays:
 * acoustic pressure RMS lights each cross-section line of the airway (amber heat), airflow
 * streaks move at the local particle velocity u = U/A, turbulence shows as white dots at the
 * active noise source, and the tongue, jaw and lips leave a fading afterglow.
 *
 * Everything is in CSS pixels; the caller pre-scales the context by devicePixelRatio and adds
 * the glow pass afterwards.
 */
import type { HumanArtic, HumanFrame } from "../../wasm/types.ts";
import type { Vec } from "./geom.ts";
import type { TelemetryMessage } from "../../worklet/protocol.ts";
import type { VoiceModel } from "../analysis.ts";
import { V, heat, pressureLevel } from "../colors.ts";
import { beam, beamPts, chaikin, dot, handle, ink, label, labelWidth, ring, seg, type Pt } from "./vector.ts";
import { bounds, hatch, shape, spongy, stipple, TISSUE, wash } from "./plate.ts";
import { buildProfile, Gaze, jawFn, VIEW, wallX, type Profile } from "./profile.ts";
import { headFormBox, headFormFor, headFormRev } from "./headForm.ts";

/** a plate's lettering (label() inks it) */
const TEXT_INK = V.blue;
import { drawReadouts, readoutCorner, type ReadoutLayout, type Slot } from "./readouts.ts";
import { Expression } from "./expression.ts";

export type { Slot } from "./readouts.ts";

export type HandleId = "tongue" | "tip" | "jaw" | "lips" | "velum" | "larynx";

export interface Handle {
  id: HandleId;
  pos: Vec; // body coordinates (cm)
  label: string;
}

/** where the articulators' handles sit (body cm) */
export function faceHandles(model: VoiceModel, f: HumanFrame, a: HumanArtic): Handle[] {
  const t = model.tract;
  const J = jawFn(model, a);
  const lips = { x: (f.upperLip[6].x + f.lowerLip[6].x) / 2 + 0.15, y: (f.upperLip[6].y + f.lowerLip[6].y) / 2 };
  return [
    { id: "tongue", pos: f.tongueCenter, label: "Tongue body" },
    { id: "tip", pos: f.tip, label: "Tongue tip" },
    { id: "jaw", pos: J(7.5, 4.9), label: "Jaw" },
    { id: "lips", pos: lips, label: "Lips" },
    { id: "velum", pos: f.velum[Math.floor(f.velum.length / 2)], label: "Soft palate" },
    { id: "larynx", pos: { x: f.glottis.x + 1.2 * t.scale, y: f.glottis.y }, label: "Larynx" },
  ];
}

/** What an overlay needs of a face view: where a body point lands on screen, and the scale there. */
export interface FaceView {
  handles(model: VoiceModel, f: HumanFrame, a: HumanArtic): Handle[];
  X(p: Vec): number;
  Y(p: Vec): number;
  readonly pxPerCm: number;
  /** the word being written in front of the mouth, as a box in CSS px, for the plate's names to keep
   *  clear of (an overlay calls this each frame it shows one; the next frame's names make room) */
  keepClear?(box: Box): void;
  /** the lowest baseline for a word written under the chin (CSS px): above a phone's row of slots */
  readonly wordFloor?: number;
}

export interface Box {
  x0: number;
  x1: number;
  y0: number;
  y1: number;
}

export interface ViewFlags {
  pressure: boolean;
  particles: boolean;
  grid: boolean;
  calipers: boolean;
}

interface Particle {
  s: number;
  u: number; // lateral position −1..1
  life: number;
  px: number;
  py: number;
}

/** what the tongue, jaw and lips looked like a moment ago */
interface Echo {
  t: number;
  tongue: Vec[];
  jaw: Vec[];
  upperLip: Pt[];
  lowerLip: Pt[];
}

const ECHO_AGES = [0.09, 0.06, 0.03];

/**
 * The whole head in body cm, drawn on every screen: the head is the instrument's face, so the
 * crown and the back of the skull are never cut off. profile.ts's skin outline peaks at 22.9 cm
 * and reaches back to -8.7 cm; each bound has a little air. (VIEW, profile.ts's tighter crop
 * around the airway, is the duet page's.)
 */
const HEAD = { x0: -11.3, x1: VIEW.x1, y0: VIEW.y0, y1: 23.5 };
type HeadBox = typeof HEAD;

const smoothstep = (a: number, b: number, x: number): number => {
  const t = Math.max(0, Math.min(1, (x - a) / (b - a)));
  return t * t * (3 - 2 * t);
};

/**
 * The side view's brow and eyelids (body cm): the brow rides up with the pitch and knits on low
 * notes; the lids, two arcs over the front of the eyeball, meet when the eye blinks or closes on a
 * long note, and open wide on a high one.
 */
export function eyeFeatures(c: Vec, k: number, e: Expression): { pts: Vec[]; w: number; alpha: number }[] {
  const rx = 1.22 * k, ry = 1.08 * k;
  const arc = (a0: number, a1: number): Vec[] => {
    const o: Vec[] = [];
    for (let i = 0; i <= 14; i++) {
      const an = a0 + ((a1 - a0) * i) / 14;
      o.push({ x: c.x + rx * Math.cos(an), y: c.y + ry * Math.sin(an) });
    }
    return o;
  };
  const deg = Math.PI / 180;
  const wide = Math.max(0, e.brow);
  // the upper lid comes down to meet the lower
  const upEnd = 30 * deg + 14 * deg * wide, lo = -32 * deg;
  const up = upEnd + (lo - upEnd) * e.lid;
  const brow: Vec[] = [];
  const raise = 0.42 * k * e.brow, knit = 0.3 * k * Math.max(0, -e.brow);
  for (let i = 0; i <= 12; i++) {
    const u = -1 + i / 6; // −1 back, +1 front
    const front = (1 + u) / 2;
    brow.push({ x: c.x + 0.1 * k + 0.9 * k * u, y: c.y + 1.4 * k + 0.2 * k * (1 - u * u) + raise - knit * front });
  }
  return [
    { pts: arc(100 * deg, up), w: 1.15, alpha: 0.9 },
    { pts: arc(-78 * deg, lo), w: 1.0, alpha: 0.75 },
    { pts: brow, w: 1.4, alpha: 0.85 },
  ];
}

/**
 * Puffed cheeks in the side view: the face's outline above and below the lips swells forward (the
 * air held in the mouth pushes the skin round the lips out). The lips' meeting edge, where their
 * handle sits, stays put. Returns the map for body points, or null at rest.
 */
export function puffProfile(f: HumanFrame, k: number, puff: number): ((p: Vec) => Vec) | null {
  if (Math.abs(puff) < 0.01) return null;
  const L = { x: (f.upperLip[6].x + f.lowerLip[6].x) / 2, y: (f.upperLip[6].y + f.lowerLip[6].y) / 2 };
  const out = 0.6 * k * puff;
  return (p) => {
    const dy = Math.abs(p.y - L.y) / (2.6 * k);
    if (dy >= 1) return p;
    const w = (1 - dy * dy) ** 2 * smoothstep(0.03, 0.45, dy) * smoothstep(L.x - 1.2 * k, L.x - 0.5 * k, p.x);
    return w ? { x: p.x + out * w, y: p.y } : p;
  };
}

export class AnatomyRenderer {
  private particles: Particle[] = [];
  private scale = 20;
  /** the box fitted to the screen: HEAD, or around a measured head (headForm.ts) that's bigger */
  private box: HeadBox = HEAD;
  private geoRev = -1;
  private ox = 0;
  private oy = 0;
  private w = 0;
  private h = 0;
  /** a narrow screen (a phone): readouts in a row above the head, slots in a row below it */
  private compact = false;
  /** the word an overlay wrote last frame (see FaceView.keepClear) */
  private word: Box | null = null;
  private sparkSeed = 1;
  private geo: Profile | null = null;
  private echoes: Echo[] = [];
  private clock = 0;
  private lastEcho = -1;
  /** where the eye looks */
  private gaze = new Gaze();
  /** brows, lids and cheeks, from the voice (the view updates it) */
  readonly face = new Expression();

  constructor() {
    for (let i = 0; i < 170; i++) this.particles.push({ s: Math.random() * 17, u: Math.random() * 2 - 1, life: Math.random(), px: NaN, py: NaN });
  }

  /** size in CSS px */
  resize(w: number, h: number): void {
    this.w = w;
    this.h = h;
    // the readouts need room beside the head; a narrow screen (a phone) moves them above and below it.
    // A tall desktop screen keeps them beside it: the head is then fitted to the width and centred,
    // leaving room above and below, where the compact rows ran over the skull.
    this.compact = w < 560;
    const padX = 12, padT = this.compact ? 62 : 10, padB = this.compact ? 92 : 8;
    const HEAD = this.box;
    this.scale = Math.max(1, Math.min((w - 2 * padX) / (HEAD.x1 - HEAD.x0), (h - padT - padB) / (HEAD.y1 - HEAD.y0)));
    // left-aligned when there is room to spare, so the readouts get the space in front of the face
    const spare = w - 2 * padX - (HEAD.x1 - HEAD.x0) * this.scale;
    this.ox = padX + (this.compact ? spare / 2 : Math.min(spare / 2, Math.max(0, spare - 220))) - HEAD.x0 * this.scale;
    this.oy = padT + Math.max(0, (h - padT - padB - (HEAD.y1 - HEAD.y0) * this.scale) / 2) + HEAD.y1 * this.scale;
    for (const p of this.particles) p.px = NaN;
  }

  /** body cm → CSS px */
  X(p: Vec): number {
    return this.ox + p.x * this.scale;
  }
  Y(p: Vec): number {
    return this.oy - p.y * this.scale;
  }
  private P(p: Vec): Pt {
    return [this.ox + p.x * this.scale, this.oy - p.y * this.scale];
  }
  /** CSS px (relative to the canvas) → body cm */
  toBody(cx: number, cy: number): Vec {
    return { x: (cx - this.ox) / this.scale, y: (this.oy - cy) / this.scale };
  }
  get pxPerCm(): number {
    return this.scale;
  }

  handles(model: VoiceModel, f: HumanFrame, a: HumanArtic): Handle[] {
    return faceHandles(model, f, a);
  }

  // ------------------------------------------------------------------ geometry
  private geometry(model: VoiceModel, f: HumanFrame, a: HumanArtic): Profile {
    if (this.geo && this.geo.f === f && this.geo.model === model && this.geoRev === headFormRev()) return this.geo;
    this.geoRev = headFormRev();
    return (this.geo = buildProfile(model, f, a));
  }

  /**
   * The lens, moved by the eye's gaze: it holds still for a few seconds, then darts somewhere
   * new (a saccade), and every so often back to straight ahead. Pitch swings it round the front
   * of the eyeball; yaw (looking towards or away from the viewer) foreshortens its offset and
   * opens the edge-on disc out.
   */
  private lens(c: Vec, k: number, dt: number): Vec[] {
    const g = this.gaze;
    g.update(this.clock, dt);
    const off = 0.85 * k * Math.cos(g.yaw);
    const pitch = g.pitch + this.face.lookUp;
    const cp = Math.cos(pitch), sp = Math.sin(pitch);
    const lc = { x: c.x + off * cp, y: c.y + off * sp };
    const rx = (0.18 + 0.2 * Math.abs(Math.sin(g.yaw))) * k, ry = 0.42 * k;
    const o: Vec[] = [];
    for (let i = 0; i <= 20; i++) {
      const an = (i / 20) * Math.PI * 2;
      const x = Math.cos(an) * rx, y = Math.sin(an) * ry;
      o.push({ x: lc.x + x * cp - y * sp, y: lc.y + x * sp + y * cp });
    }
    return o;
  }

  // ------------------------------------------------------------------ the plate (ink.on)
  /**
   * The cut surfaces coloured as an anatomy atlas colours a median section: the soft tissue of head
   * and neck flesh-toned, air (the airway, the nose, the trachea, the sinus) left light; bone with
   * its cortex and the cancellous bone inside, the skull's vault two tables with the diploe
   * between; muscle carmine, cartilage blue-grey, mucosa rose, the teeth ivory; the brain's grey
   * cortex round paler white matter, the corpus callosum and the cerebellum's arbor vitae.
   */
  private shade(ctx: CanvasRenderingContext2D, model: VoiceModel, G: Profile, f: HumanFrame): void {
    const pts = (v: Vec[]) => v.map((p) => this.P(p));
    const s = Math.max(0.6, this.scale / 22);
    const bone = (parts: Pt[][], rule: CanvasFillRule = "nonzero") => {
      const p = shape(...parts), b = bounds(...parts);
      wash(ctx, p, TISSUE.bone, 0.92, rule);
      spongy(ctx, p, b, 3.6 * s, 0.5, undefined, rule);
    };
    const air = (q: Pt[]) => wash(ctx, shape(q), TISSUE.air, 0.95);
    // the soft tissue of head and neck, then the air in it
    const skin = [...pts(G.skinLower), ...pts(G.skinUpper)];
    wash(ctx, shape(skin), TISSUE.flesh, 0.42);
    stipple(ctx, shape(skin), bounds(skin), 4.2 * s, 0.45, 0.12, "#7a3b25");
    // the airway above the glottis (below it the trachea's own lumen)
    const above = (v: Vec[]) => v.filter((p) => p.y >= f.glottis.y);
    air([...pts(above(f.outer)), ...pts(above(f.inner)).reverse()]);
    air(pts(G.nasal));
    const vel = f.velum[0];
    air([...pts(G.nasopharynx), this.P(vel), this.P(G.palNasal[0]), this.P(G.nasal[0])]);
    air([...pts(G.trachea[0]), ...pts(G.trachea[1]).reverse()]);
    // the brain: grey cortex over the white matter, the corpus callosum white
    const brain = pts(G.brain), skull = pts(G.skull);
    wash(ctx, shape(brain), TISSUE.white, 1);
    wash(ctx, shape(brain), TISSUE.grey, 0.28);
    stipple(ctx, shape(brain), bounds(brain), 5.5 * s, 0.5, 0.22);
    wash(ctx, shape(pts(G.callosum)), TISSUE.white, 0.95);
    hatch(ctx, shape(pts(G.callosum)), bounds(pts(G.callosum)), 0.15, 2.2 * s, 0.4, 0.3);
    wash(ctx, shape(pts(G.cerebellum)), TISSUE.grey, 0.35);
    wash(ctx, shape(pts(G.pituitary)), TISSUE.mucosa, 0.7);
    // the skull: its tables and diploe, the clivus and the base
    bone([skull, brain], "evenodd");
    air(pts(G.sphenoid));
    // the cervical vertebrae and the atlas's arches; the discs fibrocartilage; the cord in its canal
    bone([...G.vertebrae, ...G.arches].map(pts));
    for (const d of G.discs) wash(ctx, shape(pts(d)), TISSUE.cartilage, 0.6);
    wash(ctx, shape(pts(G.cords[0])), TISSUE.white, 0.95);
    wash(ctx, shape(pts(G.cords[0])), TISSUE.grey, 0.3);
    // the hard palate, the mandible's symphysis, the hyoid
    bone([[...pts(G.palOral), ...pts(G.palNasal).reverse()]]);
    if (G.jawLower.length > 2) bone([[...pts(G.jawLower), ...pts(G.jawUpper).reverse()]]);
    bone([pts(G.hyoid)]);
    // the geniohyoid and the oesophagus's wall: muscle
    wash(ctx, shape(pts(G.floor)), TISSUE.muscle, 0.4);
    wash(ctx, shape(pts(G.oesophagus)), TISSUE.muscle, 0.3);
    // the turbinates: bone under mucosa
    for (const tb of G.turbinates) wash(ctx, shape(pts(tb)), TISSUE.mucosa, 0.6);
    // cartilage: the thyroid and the tracheal rings
    for (const c of [G.thyroid, ...G.rings]) {
      const q = pts(c);
      wash(ctx, shape(q), TISSUE.cartilage, 0.65);
      stipple(ctx, shape(q), bounds(q), 3.4 * s, 0.45, 0.35);
    }
    // the teeth, ivory
    wash(ctx, shape(pts(f.upperTeeth)), TISSUE.tooth, 1);
    wash(ctx, shape(pts(G.lowerTeeth)), TISSUE.tooth, 1);
    // muscle: the tongue (its fibres are drawn over it); the soft palate's and the lips' mucosa and muscle
    const tongue = pts(f.tongue);
    wash(ctx, shape(tongue), TISSUE.muscle, 0.45);
    hatch(ctx, shape(tongue), bounds(tongue), -0.35, 2.6 * s, 0.4, 0.22);
    const velum = chaikin(pts(f.velum), 3);
    wash(ctx, shape(velum), TISSUE.mucosa, 0.75);
    for (const lip of [f.upperLip, f.lowerLip]) wash(ctx, shape(chaikin(pts(lip), 2)), TISSUE.lip, 0.65);
    void model;
  }

  /** the brain's medial face drawn over its shading (plate only) */
  private brainLines(ctx: CanvasRenderingContext2D, G: Profile): void {
    const pts = (v: Vec[]) => v.map((p) => this.P(p));
    beamPts(ctx, pts(G.callosum), V.blueMid, 1, { close: true });
    beamPts(ctx, pts(G.cerebellum), V.blueMid, 1, { close: true });
    beamPts(ctx, pts(G.pons), V.blueDim, 0.9);
    beamPts(ctx, pts(G.tentorium), V.blueDim, 1);
    for (const l of G.sulci) beamPts(ctx, pts(l), V.blueDim, 0.9);
    for (const l of G.arbor) beamPts(ctx, pts(l), V.blueDim, 0.8);
    beamPts(ctx, pts(G.sphenoid), V.blueDim, 0.9, { close: true });
    beamPts(ctx, pts(G.pituitary), V.blueDim, 0.9, { close: true });
  }

  /**
   * The parts named as a plate names them, in Latin (Terminologia Anatomica), each on a hairline
   * from its name to the part. Only what the section shows is named.
   */
  get wordFloor(): number {
    // the compact slots start 82 px from the bottom, a long name a line above that; the wide
    // layout's 2 x 2 slots fill the corner under the chin from slotY down (readouts.ts)
    return this.compact ? this.h - 82 - 13 - 12 : Math.min(this.h - 14, this.layout().slotY - 6);
  }

  keepClear(box: Box): void {
    this.word = box;
  }

  private nameParts(ctx: CanvasRenderingContext2D, model: VoiceModel, G: Profile, f: HumanFrame, a: HumanArtic, corner: { x0: number; y1: number } | null, word: Box | null): void {
    const k = model.tract.scale;
    const mean = (v: Vec[]): Vec => ({ x: v.reduce((s, p) => s + p.x, 0) / v.length, y: v.reduce((s, p) => s + p.y, 0) / v.length });
    const lips = faceHandles(model, f, a).find((h) => h.id === "lips")!.pos;
    const g = f.glottis;
    const size = Math.max(11, Math.min(15, this.scale * 0.55));
    const o = { size, color: TEXT_INK };
    // inside their part, where there is room: no hairline
    const inside: [string, Vec][] = [
      ["Cerebrum", { x: mean(G.brain).x, y: mean(G.brain).y + 3.1 * k }],
      ["Cavitas nasi", { x: mean(G.nasal).x, y: mean(G.nasal).y + 1.15 * k }],
      ["Lingua", { x: f.tongueCenter.x, y: f.tongueCenter.y - 1.1 * k }],
    ];
    for (const [name, p] of inside) label(ctx, name, this.X(p), this.Y(p) + size * 0.35, { ...o, align: "center" });
    // a phone's canvas has no room beside the head for the columns (they ran into the slots and calipers)
    if (this.compact) return;
    // the rest in two columns, behind the neck and in front of the face, each on a hairline to its part
    const behind: [string, Vec][] = [
      ["Palatum molle", f.velum[Math.floor(f.velum.length / 2)]],
      ["Medulla spinalis", mean(G.cords[0])],
      ["Pharynx", { x: wallX(7) * k, y: 7 * k }],
      ["Epiglottis", f.epiglottis[1]],
      ["Plica vocalis", mean(G.folds[0])],
      ["Atlas", mean(G.arches[G.arches.length - 1])],
      ["Axis", mean(G.vertebrae[0].slice(0, 3))],
      ["Vertebrae cervicales", mean(G.vertebrae[Math.min(3, G.vertebrae.length - 1)])],
      ["Discus intervertebralis", mean(G.discs[Math.min(4, G.discs.length - 1)])],
      ["Cartilago thyroidea", mean(G.thyroid)],
      ["Trachea", { x: g.x - 0.2 * k, y: g.y - 3.4 * k }],
      ["Oesophagus", mean(G.oesophagus.slice(0, -1))],
      ["Pars nasalis pharyngis", G.nasopharynx[Math.floor(G.nasopharynx.length / 2)]],
      ["Clivus", G.clivus[0]],
      ["Cerebellum", mean(G.cerebellum)],
      ["Pons", G.pons[Math.floor(G.pons.length / 2)]],
    ];
    const front: [string, Vec][] = [
      ["Corpus callosum", G.callosum[Math.floor(G.callosum.length * 0.28)]],
      ["Hypophysis", mean(G.pituitary)],
      ["Sinus sphenoidalis", mean(G.sphenoid)],
      ["Palatum durum", G.palOral[4]],
      ["Labia oris", lips],
      ["Mandibula", mean(G.jawLower)],
      ["Os hyoideum", mean(G.hyoid)],
      ["M. geniohyoideus", mean(G.floor.slice(0, 4))],
    ];
    const widest = (list: [string, Vec][]) => Math.max(...list.map(([n]) => labelWidth(ctx, n, o)));
    const backX = Math.max(widest(behind) + 6, this.X({ x: Math.min(...G.cords[0].map((p) => p.x)), y: 0 }) - 10);
    const faceX = Math.max(...[...G.skinUpper, ...G.skinLower].map((p) => this.X(p))) + 14;
    const frontX = Math.min(faceX, this.w - 6 - widest(front));
    this.column(ctx, behind, backX, "right", size, o, this.h - size, null, null);
    // the front column stays above the slots under the chin, below the readouts in the corner, and
    // above or below a word written in front of the mouth
    this.column(ctx, front, frontX, "left", size, o, this.Y({ x: 0, y: 2.05 }) - size * 0.8, corner, word);
  }

  /** names in a column at x, each at its part's height (pushed apart where they would touch), on a hairline */
  private column(ctx: CanvasRenderingContext2D, list: [string, Vec][], x: number, align: "left" | "right", size: number, o: { size: number; color: string }, bottom: number, corner: { x0: number; y1: number } | null, word: Box | null): void {
    // each name's room: below the readouts' corner if it would reach into it, and above or below
    // the word if it would cross it (by the side its part is on). y is the baseline.
    const rows = list
      .map(([name, p]) => {
        const x0 = align === "left" ? x : x - labelWidth(ctx, name, o), x1 = align === "left" ? x + labelWidth(ctx, name, o) : x;
        let top = corner && x1 > corner.x0 - 6 ? corner.y1 + size * 1.2 : -Infinity, cap = Infinity;
        const want = this.Y(p);
        if (word && x1 > word.x0 - 6 && x0 < word.x1 + 6) {
          if (want < (word.y0 + word.y1) / 2) cap = word.y0 - size * 0.4;
          else top = Math.max(top, word.y1 + size * 1.1);
        }
        return { name, p, y: Math.min(cap, Math.max(want, top)), top, cap };
      })
      .sort((u, v) => u.y - v.y);
    const want = rows.map((r) => r.y);
    // spread as far as the room allows: closer together where the corner, the word and the bottom squeeze them
    for (let gap = size * 1.45; gap >= size * 1.05; gap -= size * 0.1) {
      rows.forEach((r, i) => (r.y = want[i]));
      for (let i = 1; i < rows.length; i++) rows[i].y = Math.max(rows[i].y, rows[i - 1].y + gap);
      const n = rows.length - 1;
      if (n >= 0) rows[n].y = Math.min(rows[n].y, bottom, rows[n].cap);
      for (let i = n - 1; i >= 0; i--) rows[i].y = Math.min(rows[i].y, rows[i + 1].y - gap, rows[i].cap);
      if (rows.every((r, i) => r.y >= r.top && r.y <= r.cap && (i === 0 || r.y - rows[i - 1].y >= gap - 0.01))) break;
    }
    for (const r of rows) {
      const px = this.X(r.p), py = this.Y(r.p);
      const end = align === "right" ? x + 3 : x - 3;
      seg(ctx, end, r.y - size * 0.3, px, py, V.blueDim, 0.6, { alpha: 0.85 });
      dot(ctx, px, py, 1.3, V.blue, 0.9);
      label(ctx, r.name, x, r.y, { ...o, align });
    }
  }

  // ------------------------------------------------------------------ main draw
  draw(
    ctx: CanvasRenderingContext2D,
    model: VoiceModel,
    f: HumanFrame,
    a: HumanArtic,
    tele: TelemetryMessage | null,
    view: ViewFlags,
    opts: { hover: HandleId | null; drag: HandleId | null; showHandles?: boolean; dt: number; formants: number[]; slots: Slot[]; info: string[] },
  ): void {
    this.clock += opts.dt;
    const form = headFormFor(model);
    const fb = form ? headFormBox(form) : null;
    const box = fb ? { x0: Math.min(HEAD.x0, fb.x0 - 0.6), x1: Math.max(HEAD.x1, fb.x1 + 0.6), y0: Math.min(HEAD.y0, fb.y0 - 0.3), y1: Math.max(HEAD.y1, fb.y1 + 0.6) } : HEAD;
    if (box.x0 !== this.box.x0 || box.x1 !== this.box.x1 || box.y0 !== this.box.y0 || box.y1 !== this.box.y1) {
      this.box = box;
      this.resize(this.w, this.h);
    }
    const G = this.geometry(model, f, a);
    const pts = (v: Vec[]) => v.map((p) => this.P(p));
    const line = (v: Vec[], color: string, w: number, o: { alpha?: number; hot?: boolean; close?: boolean; dash?: number[] } = {}) => beamPts(ctx, pts(v), color, w, o);
    if (ink.on) {
      this.shade(ctx, model, G, f);
      this.brainLines(ctx, G);
    }

    // deep structures, dim blue
    line(G.inset, V.blueDim, 0.9, { alpha: 0.9 });
    line(G.skull, V.blueDim, 0.9, { close: true });
    line(G.brain, V.blueMid, 1.1, { close: true });
    line(G.sulcus, V.blueDim, 0.9);
    // a plate's section passes beside the eye: drawn dashed, as atlases draw what lies outside the plane
    const off = ink.on ? { dash: [2.5, 2.5] } : {};
    line(G.eye, V.blueMid, 1.1, off);
    const k = model.tract.scale;
    const bulge = puffProfile(f, k, this.face.puff);
    const puffed = (v: Vec[]) => (bulge ? v.map(bulge) : v);
    line(this.lens(G.eyeC, k, opts.dt), V.blueDim, 0.9, { alpha: 1 - smoothstep(0.45, 0.9, this.face.lid), ...off });
    for (const l of eyeFeatures(G.eyeC, k, this.face)) line(l.pts, V.blue, l.w, { alpha: l.alpha, ...off });
    for (const v of G.vertebrae) line(v, V.blueDim, 1);
    for (const v of G.arches) line(v, V.blueDim, 0.9);
    for (const v of G.discs) line(v, V.blueDim, 0.7, { alpha: 0.6 });
    line(G.cords[0], V.blueDim, 0.8, { alpha: 0.8 });
    // open at the back: the choanae lead into the nasopharynx
    line(G.nasal, V.blueMid, 1);
    line(G.nasopharynx, V.blueMid, 1);
    line(G.oesophagus, V.blueDim, 0.8, { alpha: 0.7 });
    for (const tb of G.turbinates) line(tb, V.blueDim, 0.9);
    line(G.palOral, V.blueMid, 1.1);
    line(G.palNasal, V.blueMid, 1.1);
    line(G.hyoid, V.blueDim, 1);
    line(G.thyroid, V.blueDim, 1);
    for (const tr of G.trachea) line(tr, V.blueMid, 1);
    for (const r of G.rings) line(r, V.blueDim, 0.9);

    // the airway's cross-section lines: lit by sound pressure, else a dim measurement grid
    if (view.pressure && tele) this.drawPressure(ctx, model, f, tele);
    else if (view.grid) for (const gs of f.grid) seg(ctx, this.X(gs.inner), this.Y(gs.inner), this.X(gs.outer), this.Y(gs.outer), V.blueDim, 0.9, { alpha: 0.7 });
    if (view.particles && tele) this.drawParticles(ctx, model, f, tele, opts.dt);

    // afterglow: where the tongue, jaw and lips were a moment ago
    if (tele && this.clock - this.lastEcho >= 0.028) {
      this.lastEcho = this.clock;
      this.echoes.push({ t: this.clock, tongue: f.tongue.slice(), jaw: G.jawLower, upperLip: chaikin(puffed(f.upperLip).map((p) => [p.x, p.y] as Pt)), lowerLip: chaikin(puffed(f.lowerLip).map((p) => [p.x, p.y] as Pt)) });
      while (this.echoes.length && this.clock - this.echoes[0].t > 0.12) this.echoes.shift();
    }
    if (tele) {
      ECHO_AGES.forEach((age, i) => {
        const e = this.nearestEcho(this.clock - age);
        if (!e) return;
        const o = 0.1 + 0.07 * i;
        line(e.tongue, V.green, 1, { alpha: o });
        line(e.jaw, V.red, 1, { alpha: o * 0.9 });
        const lip = (q: Pt[]) => beamPts(ctx, q.map(([x, y]) => [this.ox + x * this.scale, this.oy - y * this.scale] as Pt), V.pink, 1, { alpha: o * 0.9 });
        lip(e.upperLip);
        lip(e.lowerLip);
      });
    }

    // skin, airway walls, teeth, folds
    line(puffed(G.skinLower), V.blue, 1.7, { hot: true });
    line(puffed(G.skinUpper), V.blue, 1.7, { hot: true });
    line(G.outerWall, V.blue, 1.4, { hot: true });
    line(f.inner, V.blue, 1.3, { alpha: 0.9 });
    line(G.glottisWall, V.blue, 1.2, { alpha: 0.8 });
    line(f.epiglottis.slice(0, 3), V.blue, 2.2, { alpha: 0.85 });
    line(f.upperTeeth, V.blueMid, 1.1, { close: true });
    line(G.lowerTeeth, V.blueMid, 1.1);
    for (const fo of G.folds) line(fo, V.blue, 1);

    // the four handled articulators in their slot colours
    const tongueOutline = pts(f.tongue);
    ctx.save();
    const clip = new Path2D();
    tongueOutline.forEach(([x, y], i) => (i ? clip.lineTo(x, y) : clip.moveTo(x, y)));
    clip.closePath();
    ctx.clip(clip);
    for (const fb of G.fibres) line(fb, V.green, 0.8, { alpha: 0.32 });
    ctx.restore();
    // left open: its closing chord runs along the floor of the mouth
    beamPts(ctx, tongueOutline, V.green, 1.6, { hot: true });
    line(G.jawLower, V.red, 1.5, { hot: true });
    line(G.floor, V.red, 0.9, { alpha: 0.5 });
    const soft = (v: Vec[], it: number) => chaikin(v.map((p) => this.P(p)), it);
    beamPts(ctx, soft(puffed(f.upperLip), 2), V.pink, 1.5, { hot: true });
    beamPts(ctx, soft(puffed(f.lowerLip), 2), V.pink, 1.5, { hot: true });
    beamPts(ctx, soft(f.velum, 3), V.white, 1.25, { alpha: 0.92 });

    if (tele) this.drawTurbulence(ctx, model, f, tele);
    const word = this.word;
    this.word = null;
    if (ink.on && view.calipers) this.nameParts(ctx, model, G, f, a, readoutCorner(ctx, this.layout(), opts.formants, opts.info), word);
    if (view.calipers) this.drawCalipers(ctx, f);
    if (opts.showHandles !== false) this.drawHandles(ctx, model, f, a, opts.hover, opts.drag);
    this.drawReadouts(ctx, opts.formants, opts.info, opts.slots);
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

  private gridPoint(f: HumanFrame, s: number, u: number): Vec | null {
    const g = f.grid;
    if (g.length < 2) return null;
    if (s <= g[0].s) {
      const t = Math.max(0, s / Math.max(0.01, g[0].s));
      const base = f.glottis;
      const mid = { x: (g[0].inner.x + g[0].outer.x) / 2, y: (g[0].inner.y + g[0].outer.y) / 2 };
      const half = 0.35;
      return { x: base.x + (mid.x - base.x) * t + u * half * 0.5, y: base.y + (mid.y - base.y) * t };
    }
    let lo = 0, hi = g.length - 1;
    if (s >= g[hi].s) return null;
    while (hi - lo > 1) {
      const m = (lo + hi) >> 1;
      if (g[m].s <= s) lo = m;
      else hi = m;
    }
    const t = (s - g[lo].s) / Math.max(1e-6, g[hi].s - g[lo].s);
    const ix = g[lo].inner.x + (g[hi].inner.x - g[lo].inner.x) * t;
    const iy = g[lo].inner.y + (g[hi].inner.y - g[lo].inner.y) * t;
    const ox = g[lo].outer.x + (g[hi].outer.x - g[lo].outer.x) * t;
    const oy = g[lo].outer.y + (g[hi].outer.y - g[lo].outer.y) * t;
    const w = 0.5 + 0.5 * u * 0.82;
    return { x: ix + (ox - ix) * w, y: iy + (oy - iy) * w };
  }

  private nodeValueAtS(values: ArrayLike<number>, nodeS: Float64Array, s: number): number {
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

  private drawPressure(ctx: CanvasRenderingContext2D, model: VoiceModel, f: HumanFrame, tele: TelemetryMessage): void {
    const t = tele.t;
    const nodeS = model.nodeS(t.phLen, t.orLen);
    if (nodeS.length !== t.pressureRms.length) return;
    for (const g of f.grid) {
      const lvl = Math.pow(pressureLevel(this.nodeValueAtS(t.pressureRms, nodeS, g.s)), 0.85);
      seg(ctx, this.X(g.inner), this.Y(g.inner), this.X(g.outer), this.Y(g.outer), heat(lvl), 1.15, { alpha: 0.35 + 0.65 * lvl });
    }
  }

  private drawParticles(ctx: CanvasRenderingContext2D, model: VoiceModel, f: HumanFrame, tele: TelemetryMessage, dt: number): void {
    const t = tele.t;
    const nodeS = model.nodeS(t.phLen, t.orLen);
    const areas = new Float32Array(t.phAreas.length + t.orAreas.length);
    areas.set(t.phAreas, 0);
    areas.set(t.orAreas, t.phAreas.length);
    const L = f.lipS;
    const path = [new Path2D(), new Path2D(), new Path2D()];
    for (const p of this.particles) {
      const U = this.nodeValueAtS(t.flow, nodeS, p.s);
      const A = Math.max(0.05, this.nodeValueAtS(areas, nodeS, p.s));
      const u = U / A; // particle velocity cm/s
      const vis = Math.sign(u) * 2.2 * Math.log1p(Math.abs(u) / 30); // perceptual speed (cm/s on screen)
      p.s += vis * dt;
      p.life -= dt * 0.25;
      if (p.s > L || p.s < 0 || p.life <= 0 || Math.abs(u) < 3) {
        if (!(Math.abs(u) < 3 && p.life > 0)) {
          p.s = Math.random() * 0.8;
          p.u = Math.random() * 2 - 1;
          p.life = 0.6 + Math.random() * 0.8;
          p.px = NaN;
          continue;
        }
      }
      const pos = this.gridPoint(f, p.s, p.u);
      if (!pos) continue;
      const x = this.X(pos), y = this.Y(pos);
      if (Number.isFinite(p.px)) {
        // three brightness bands, one stroke each
        const band = Math.min(2, Math.floor(Math.min(1, Math.abs(vis) / 6) * Math.min(1, p.life) * 3));
        path[band].moveTo(p.px, p.py);
        path[band].lineTo(x, y);
      }
      p.px = x;
      p.py = y;
    }
    path.forEach((pa, i) => beam(ctx, pa, "#ffe2a8", 1.1, { alpha: 0.16 + 0.2 * i }));
  }

  private drawTurbulence(ctx: CanvasRenderingContext2D, model: VoiceModel, f: HumanFrame, tele: TelemetryMessage): void {
    const t = tele.t;
    if (!(t.noiseLevel > 1) || t.noiseNode < 0) return;
    const s = model.branchS(t.noiseNode, t.phLen, t.orLen);
    if (s < 0) return;
    const intensity = Math.min(1, Math.log10(t.noiseLevel) / 3.2);
    if (intensity <= 0.05) return;
    let seed = (this.sparkSeed = (this.sparkSeed * 16807) % 2147483647);
    const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
    for (let i = 0; i < 30; i++) {
      const pos = this.gridPoint(f, s + 0.2 + rnd() * 1.2, rnd() * 2 - 1);
      if (!pos) continue;
      dot(ctx, this.X(pos), this.Y(pos), 0.6 + rnd() * 1.4, "#f4fbff", 0.15 + 0.7 * intensity * rnd());
    }
  }

  private drawCalipers(ctx: CanvasRenderingContext2D, f: HumanFrame): void {
    let mi = -1, ma = Infinity;
    for (let i = 2; i < f.grid.length - 1; i++) if (f.grid[i].area < ma) { ma = f.grid[i].area; mi = i; }
    if (mi < 0 || ma >= 1.2) return;
    const g = f.grid[mi];
    const [x0, y0] = this.P(g.inner), [x1, y1] = this.P(g.outer);
    seg(ctx, x0, y0, x1, y1, V.white, 1.4, { hot: true });
    const nx = -(y1 - y0), ny = x1 - x0, nl = Math.hypot(nx, ny) || 1;
    for (const [x, y] of [[x0, y0], [x1, y1]]) seg(ctx, x - (nx / nl) * 4, y - (ny / nl) * 4, x + (nx / nl) * 4, y + (ny / nl) * 4, V.white, 1.2);
    // at the lips, in front of them is where Sing and Speak write the words: the label goes behind
    const end = f.grid[f.grid.length - 1];
    const lipsX = Math.max(this.P(end.inner)[0], this.P(end.outer)[0]);
    const atLips = lipsX - Math.max(x0, x1) < 1.5 * this.pxPerCm;
    const lx = atLips ? Math.min(x0, x1) - 10 : Math.max(x0, x1) + 10, ly = Math.min(y0, y1) - 4;
    label(ctx, ma <= 0.0005 ? "CLOSED" : `${ma.toFixed(2)} CM²`, lx, ly, { size: 11, color: V.white, ls: 0.12, align: atLips ? "right" : "left" });
  }

  private drawHandles(ctx: CanvasRenderingContext2D, model: VoiceModel, f: HumanFrame, a: HumanArtic, hover: HandleId | null, drag: HandleId | null): void {
    const colour: Record<HandleId, string> = { tongue: V.green, jaw: V.red, lips: V.pink, velum: V.white, tip: V.blueMid, larynx: V.blueMid };
    const size: Record<HandleId, number> = { tongue: 8, jaw: 7, lips: 7, velum: 6, tip: 5, larynx: 5 };
    for (const h of this.handles(model, f, a)) {
      const x = this.X(h.pos), y = this.Y(h.pos);
      const active = h.id === drag || h.id === hover;
      handle(ctx, x, y, colour[h.id], size[h.id] + (active ? 2 : 0), active ? 1 : 0.9);
      if (active) {
        ring(ctx, x, y, 28, colour[h.id], 1, { alpha: 0.75 });
        label(ctx, h.label.toUpperCase(), x + 32, y - 18, { size: 12, color: colour[h.id], ls: 0.18 });
      }
    }
  }

  private drawReadouts(ctx: CanvasRenderingContext2D, formants: number[], info: string[], slots: Slot[]): void {
    // the slots sit in the empty space under the chin and in front of the neck
    drawReadouts(ctx, this.layout(), formants, info, slots);
  }

  private layout(): ReadoutLayout {
    return { w: this.w, h: this.h, compact: this.compact, slotX: this.X({ x: 3.35, y: 0 }), slotY: this.Y({ x: 0, y: 2.05 }) };
  }
}
