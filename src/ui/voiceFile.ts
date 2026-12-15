/**
 * A voice file (`<name>.voice.json`): the body blend and traits, and the source settings the app
 * has dials for, as `chimera match` writes them (crates/chimera-cli/src/voicematch/mod.rs,
 * `preset_json`; docs/matching.md). The workshop's LOAD VOICE reads one, SAVE VOICE writes one.
 * No engine here: the parsing is tested on its own (tests/voice-file.test.ts).
 */
import { clampTrait, PRESETS, traitOf, TRAITS, type BodyMix } from "./body.ts";

export const VOICE_KIND = "chimera-voice";
export const VOICE_VERSION = 1;

/** The source settings a voice file sets: the pitch, and with `chimera match --source` the rest. */
export interface VoiceFileSource {
  f0?: number;
  breathiness?: number;
  tension?: number;
  roughness?: number;
}

export interface VoiceFile {
  name: string;
  body: BodyMix;
  source: VoiceFileSource;
  /** values that lay outside what the dials reach, set to the nearest they do ("size 40 → 30") */
  clamped: string[];
}

export type Parsed = { ok: true; voice: VoiceFile } | { ok: false; error: string };

/** The source's dials: their range (as `VoiceControls`), and their host parameter in the plugin. */
const SOURCE_SPECS: { id: keyof VoiceFileSource; range: [number, number]; plugin?: string }[] = [
  { id: "f0", range: [40, 1100] },
  { id: "breathiness", range: [0, 1], plugin: "breathy" },
  { id: "tension", range: [0, 1], plugin: "pressed" },
  { id: "roughness", range: [0, 1], plugin: "rough" },
];

const isObject = (x: unknown): x is Record<string, unknown> => typeof x === "object" && x !== null && !Array.isArray(x);

/** Read a voice file's text: refused with a readable reason, or the voice with every value in range. */
export function parseVoiceFile(text: string, fileName = ""): Parsed {
  let json: unknown;
  try {
    json = JSON.parse(text);
  } catch {
    return { ok: false, error: "Not a voice file: it isn't JSON" };
  }
  if (!isObject(json)) return { ok: false, error: "Not a voice file" };
  if (json.kind !== undefined && json.kind !== VOICE_KIND) return { ok: false, error: `Not a voice file (it is "${String(json.kind)}")` };
  if (json.version !== undefined) {
    if (typeof json.version !== "number" || !Number.isInteger(json.version) || json.version < 1) return { ok: false, error: "Not a voice file: its version is unreadable" };
    if (json.version > VOICE_VERSION) return { ok: false, error: `A newer voice file (version ${json.version}): update CHIMERA` };
  }
  const clamped: string[] = [];
  const num = (where: string, x: unknown, lo: number, hi: number): number | string => {
    if (typeof x !== "number" || !Number.isFinite(x)) return `${where} isn't a number`;
    const r = Math.min(hi, Math.max(lo, x));
    if (r !== x) clamped.push(`${where} ${x} → ${r}`);
    return r;
  };

  // the body: a preset's name, or the blend and its traits (a trait left out is the body's own)
  let body: BodyMix;
  const b = json.body;
  if (typeof b === "string") {
    if (!(b in PRESETS)) return { ok: false, error: `Unknown body "${b}"` };
    body = { ...PRESETS[b as keyof typeof PRESETS], throat: 0 };
  } else if (isObject(b)) {
    const female = num("female", b.female ?? 0, 0, 1);
    const child = num("child", b.child ?? 0, 0, 1);
    if (typeof female === "string") return { ok: false, error: female };
    if (typeof child === "string") return { ok: false, error: child };
    body = { female, child };
    for (const t of TRAITS) {
      const v = num(t.id, b[t.id] ?? 0, t.range[0], t.range[1]);
      if (typeof v === "string") return { ok: false, error: v };
      const r = clampTrait(t.id, v);
      if (t.id === "throat" || r !== 0) body[t.id] = r;
    }
  } else return { ok: false, error: "Not a voice file: it has no body" };

  const source: VoiceFileSource = {};
  if (json.source !== undefined && !isObject(json.source)) return { ok: false, error: "Not a voice file: its source is unreadable" };
  const src = json.source ?? {};
  for (const s of SOURCE_SPECS) {
    if (src[s.id] === undefined || src[s.id] === null) continue;
    const v = num(s.id, src[s.id], s.range[0], s.range[1]);
    if (typeof v === "string") return { ok: false, error: v };
    source[s.id] = v;
  }
  const name = typeof json.name === "string" && json.name.trim() ? json.name.trim() : fileName.replace(/\.voice\.json$|\.json$/i, "") || "voice";
  return { ok: true, voice: { name, body, source, clamped } };
}

/** The file for this voice, in `chimera match`'s format (without what a fit found). */
export function voiceFileJson(name: string, body: BodyMix, source: VoiceFileSource): string {
  const b: Record<string, number> = { female: body.female, child: body.child };
  for (const t of TRAITS) {
    const v = clampTrait(t.id, traitOf(body, t.id));
    if (t.id === "throat" || v !== 0) b[t.id] = v;
  }
  const src: Record<string, number> = {};
  const plugin: Record<string, number> = {};
  for (const t of TRAITS) plugin[t.id] = clampTrait(t.id, traitOf(body, t.id));
  for (const s of SOURCE_SPECS) {
    const v = source[s.id];
    if (v === undefined || !Number.isFinite(v)) continue;
    // as the CLI writes them: the pitch to 0.1 Hz, the dials to 0.01
    const r = s.id === "f0" ? Math.round(v * 10) / 10 : Math.round(v * 100) / 100;
    src[s.id] = r;
    if (s.plugin) plugin[s.plugin] = r;
  }
  return `${JSON.stringify({ kind: VOICE_KIND, version: VOICE_VERSION, name, body: b, source: src, plugin }, null, 2)}\n`;
}

/** A file name for this voice: `me.voice.json`, from a name with anything odd taken out. */
export const voiceFileName = (name: string) => `${name.replace(/[^\p{L}\p{N}._ -]+/gu, "").trim() || "voice"}.voice.json`;
