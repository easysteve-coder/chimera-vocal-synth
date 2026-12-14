/**
 * The continuous body (see `BodyMix` in the engine): the page's twin of its weights, so the UI can
 * blend the few per-body things it keeps itself (default pitch, vowel chart, keyboard range).
 */
import type { BodyMix } from "../wasm/types.ts";
import type { BodyName } from "../worklet/protocol.ts";

export type { BodyMix };

export const PRESETS: Record<BodyName, BodyMix> = {
  male: { female: 0, child: 0 },
  female: { female: 1, child: 0 },
  child: { female: 0, child: 1 },
};

export const PRESET_LABEL: Record<BodyName, string> = { male: "Adult male", female: "Adult female", child: "Child" };

const clamp01 = (x: number) => (Number.isFinite(x) ? Math.min(1, Math.max(0, x)) : 0);

/** Weights of male, female and child (as the engine computes them; they sum to 1). */
export function bodyWeights(b: BodyMix): [BodyName, number][] {
  const f = clamp01(b.female), c = clamp01(b.child);
  return [
    ["male", (1 - c) * (1 - f)],
    ["female", (1 - c) * f],
    ["child", c],
  ];
}

/** The preset this body is exactly, or null. */
export function presetOf(b: BodyMix): BodyName | null {
  return bodyWeights(b).find(([, w]) => w === 1)?.[0] ?? null;
}

/** The preset with the largest weight (for things that stay per preset, like the keyboard's octave). */
export function nearestBody(b: BodyMix): BodyName {
  return bodyWeights(b).reduce((best, x) => (x[1] > best[1] ? x : best))[0];
}

/** A person's voice trait (the engine's `VoiceTrait`, in its order). */
export type TraitId = "throat" | "size" | "folds" | "open" | "nasal";

export interface TraitSpec {
  id: TraitId;
  /** the dial's label (as the plugin's parameter name) */
  name: string;
  unit: string;
  /** what a person has */
  realistic: readonly [number, number];
  /** how far it may be set at all: past `realistic` it is experimental */
  range: readonly [number, number];
  step: number;
  /** what it is, for the dial's tooltip */
  about: string;
}

/** The engine's `VoiceTrait::spec`s (crates/chimera/src/anatomy/human.rs), in its order. */
export const TRAITS: readonly TraitSpec[] = [
  { id: "throat", name: "Throat Length", unit: "cm", realistic: [-1.5, 3], range: [-3, 8], step: 0.1, about: "The pharynx longer (+) or shorter (−) than the body's own, as a lower or higher larynx makes it: every formant falls as it grows, F2 most." },
  { id: "size", name: "Tract Size", unit: "%", realistic: [-10, 10], range: [-25, 30], step: 1, about: "The whole vocal tract larger or smaller than the body's: every formant moves by the inverse, so vowels keep their colour. The folds keep their length." },
  { id: "folds", name: "Fold Length", unit: "%", realistic: [-20, 20], range: [-50, 60], step: 1, about: "The vibrating vocal folds longer or shorter than the body's: a longer fold opens further, so more air flows each cycle (louder, about +2 dB at +20 %). The pitch stays the note's." },
  { id: "open", name: "Open Phase", unit: "pt", realistic: [-8, 10], range: [-20, 20], step: 1, about: "How much more of each cycle the folds spend apart than the body's (points of open quotient): + is a softer, breathier-sounding voice (stronger first harmonic), − a firmer, brighter one." },
  { id: "nasal", name: "Nasal Leak", unit: "cm²", realistic: [0, 0.2], range: [0, 0.6], step: 0.01, about: "A soft palate that doesn't seal: the port to the nose stays this open on every sound, so vowels are nasal and stops lose air into the nose. Under 0.05 cm² is a normal closure, 0.1-0.2 hypernasal." },
];

export const traitSpec = (id: TraitId) => TRAITS.find((t) => t.id === id)!;

/** A trait's value (0, the body's own, if left out). */
export const traitOf = (b: BodyMix, id: TraitId) => b[id] ?? 0;

/** Into the trait's range, on its step (non-finite: 0). */
export function clampTrait(id: TraitId, x: number): number {
  const t = traitSpec(id);
  if (!Number.isFinite(x)) return 0;
  const v = Math.round(Math.min(t.range[1], Math.max(t.range[0], x)) / t.step) * t.step;
  const digits = Math.max(0, -Math.floor(Math.log10(t.step) + 1e-9));
  const r = Number(v.toFixed(digits));
  return Math.abs(r) < 1e-9 ? 0 : r;
}

/** Whether a value lies outside what a person has (as `VoiceTrait::experimental`). */
export function traitExperimental(id: TraitId, x: number): boolean {
  const [lo, hi] = traitSpec(id).realistic;
  return x < lo - 1e-9 || x > hi + 1e-9;
}

/** The same blend with every trait the body's own. */
export const plainBody = (b: BodyMix): BodyMix => ({ female: b.female, child: b.child });

/** Whether any trait differs from the body's own. */
export const hasTraits = (b: BodyMix) => TRAITS.some((t) => traitOf(b, t.id) !== 0);

export function sameBody(a: BodyMix | null | undefined, b: BodyMix | null | undefined): boolean {
  return !!a && !!b && a.female === b.female && a.child === b.child && TRAITS.every((t) => traitOf(a, t.id) === traitOf(b, t.id));
}

export const bodyKey = (b: BodyMix) => [b.female, b.child, ...TRAITS.map((t) => traitOf(b, t.id))].join(",");

/** A per-preset quantity blended by the body's weights (geometrically: pitches, frequencies). */
export function blendLog(b: BodyMix, of: Record<BodyName, number>): number {
  const p = presetOf(b);
  if (p) return of[p];
  return Math.exp(bodyWeights(b).reduce((s, [n, w]) => s + w * Math.log(of[n]), 0));
}

/** Default pitch: the presets' (as the engine's `default_f0`), blended geometrically in between. */
export const defaultF0 = (b: BodyMix) => blendLog(b, { male: 110, female: 205, child: 260 });

/** "Adult female", or the blend's shares: "Male 40 · Female 30 · Child 30 %". */
export function bodyLabel(b: BodyMix): string {
  const p = presetOf(b);
  if (p) return PRESET_LABEL[p];
  const parts = bodyWeights(b)
    .filter(([, w]) => w > 0.005)
    .map(([n, w]) => `${n[0].toUpperCase()}${n.slice(1)} ${Math.round(w * 100)}`);
  return `${parts.join(" · ")} %`;
}
