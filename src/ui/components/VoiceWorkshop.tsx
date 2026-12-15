import { useEffect, useRef, useState } from "react";
import { engine } from "../../audio/AudioEngine.ts";
import { inPlugin } from "../../audio/pluginBridge.ts";
import { clampTrait, hasTraits, traitExperimental, traitOf, TRAITS, type TraitId, type TraitSpec } from "../body.ts";
import { useStore } from "../store.ts";
import { parseVoiceFile, voiceFileJson, voiceFileName } from "../voiceFile.ts";
import { Encoder } from "./Encoder.tsx";

/** "+1.2", "−5", "±0": signed, at the trait's step */
function signed(v: number, digits: number): string {
  const r = Number(v.toFixed(digits));
  return `${r > 0 ? "+" : r < 0 ? "−" : "±"}${Math.abs(r).toFixed(digits)}`;
}

const digitsOf = (t: TraitSpec) => Math.max(0, -Math.floor(Math.log10(t.step) + 1e-9));

/** A trait's readout: the nasal leak as an area (it has no sign), the rest signed from the body's own. */
export function traitText(t: TraitSpec, v: number): string {
  return t.id === "nasal" ? v.toFixed(digitsOf(t)) : signed(v, digitsOf(t));
}

/** The dials' labels (the Encoder's, and the slider's accessible name). */
const LABEL: Record<TraitId, string> = { throat: "Throat length", size: "Tract size", folds: "Fold length", open: "Open phase", nasal: "Nasal leak" };

function TraitDial({ spec }: { spec: TraitSpec }) {
  const v = useStore((s) => traitOf(s.body, spec.id));
  const setTrait = useStore((s) => s.setTrait);
  const set = (x: number) => {
    const r = clampTrait(spec.id, x);
    if (Math.abs(r - v) > 1e-9) setTrait(spec.id, r);
  };
  const [lo, hi] = spec.range, [rlo, rhi] = spec.realistic;
  const zones = [lo < rlo ? { from: lo, to: rlo } : null, rhi < hi ? { from: rhi, to: hi } : null].filter((z) => !!z);
  return (
    <div className={`trait-control trait-${spec.id}`} title={`${spec.about} Red on the scale: past any person's (experimental). Double-click: back to the body's own.`} onDoubleClick={() => set(0)}>
      <Encoder className={`trait-dial ${spec.id}-dial`} slot={0} color="var(--blue)" label={LABEL[spec.id]} value={v} min={lo} max={hi} step={spec.step} origin={0} onChange={set} format={(x) => ({ value: traitText(spec, x), unit: spec.unit })} zones={zones} warning={{ text: "Experimental", on: traitExperimental(spec.id, v) }} />
    </div>
  );
}

/** The vocal tract's length now (glottis to lips, cm), from the voice's telemetry: it moves with
 *  the larynx and the lips, and with the throat and size dials. */
function useTractLength(): number | null {
  const [len, setLen] = useState<number | null>(null);
  useEffect(() => {
    const id = setInterval(() => {
      const t = engine.latest?.t;
      setLen(t && Number.isFinite(t.phLen + t.orLen) ? Math.round((t.phLen + t.orLen) * 10) / 10 : null);
    }, 250);
    return () => clearInterval(id);
  }, []);
  return len;
}

/**
 * The voice workshop: the traits that make one person's voice theirs, on top of the body blend
 * (the engine's `VoiceTrait`): the throat's length, the whole tract's size, the vocal folds'
 * length and open phase, and the soft palate's leak into the nose. Each is a physical measure, 0
 * on the body's own; past what people have its scale is red and the readout says EXPERIMENTAL.
 * They turn the playing voice at once, also while a note sounds (the voice is rebuilt, unheard,
 * once the dials have rested and it is quiet, if the throat's sections or the size need it).
 * A toggle beside the body pad opens it (marked * while a trait is set); closed, the header keeps
 * its height, so the head has the room it had.
 */
export function VoiceWorkshop() {
  const changed = useStore((s) => hasTraits(s.body));
  const open = useStore((s) => !!s.view.workshop);
  const setView = useStore((s) => s.setView);
  return (
    <>
      <button type="button" className={`workshop-toggle${open ? " on" : ""}${changed ? " changed" : ""}`} aria-expanded={open} aria-controls="voice-workshop" onClick={() => setView({ workshop: !open })} title="The voice's traits: throat, tract size, vocal folds, open phase, nasal leak">
        {changed ? "Voice *" : "Voice"}
      </button>
      {open && <WorkshopPanel />}
    </>
  );
}

/** The open workshop: a row of its own under the presets and the pad. */
function WorkshopPanel() {
  const changed = useStore((s) => hasTraits(s.body));
  const resetTraits = useStore((s) => s.resetTraits);
  const tract = useTractLength();
  return (
    <div className="voice-workshop" id="voice-workshop" role="group" aria-label="Voice traits">
      <div className="workshop-head">
        <span className="workshop-readout" aria-live="off">
          {tract === null ? "Tract — cm" : `Tract ${tract.toFixed(1)} cm`}
        </span>
        <button type="button" className="workshop-action workshop-reset" disabled={!changed} onClick={resetTraits} title="Every trait back to the body's own">
          Reset to body
        </button>
        <VoiceFileButtons />
      </div>
      <div className="workshop-dials">
        {TRAITS.map((t) => (
          <TraitDial key={t.id} spec={t} />
        ))}
      </div>
    </div>
  );
}

/** The last voice loaded or saved: a saved voice keeps its name. */
let voiceName = "voice";

/**
 * LOAD VOICE and SAVE VOICE: a `<name>.voice.json` as `chimera match` writes it (docs/matching.md).
 * Loading sets the body blend, the traits and the source settings the file has at once (in the
 * plugin the traits and the source dials move as host parameters, each as a gesture). Both are the
 * page's own file input and download, which the plugin's webview shows as the system's open panel
 * and saves in the Downloads folder (docs/plugin.md).
 */
function VoiceFileButtons() {
  const input = useRef<HTMLInputElement>(null);
  const [status, setStatus] = useState<{ text: string; error: boolean } | null>(null);
  const loadVoice = useStore((s) => s.loadVoice);
  const load = async (file: File) => {
    // a voice file is a few hundred bytes: anything large isn't one
    if (file.size > 256 * 1024) return setStatus({ text: `${file.name}: too large for a voice file`, error: true });
    const parsed = parseVoiceFile(await file.text(), file.name);
    if (!parsed.ok) return setStatus({ text: `${file.name}: ${parsed.error}`, error: true });
    const { voice } = parsed;
    loadVoice(voice.body, voice.source);
    voiceName = voice.name;
    const n = voice.clamped.length;
    setStatus({ text: `Loaded: ${file.name}${n ? ` (${n} ${n === 1 ? "value" : "values"} clamped)` : ""}`, error: false });
  };
  const save = () => {
    const { body, source } = useStore.getState();
    const name = voiceFileName(voiceName);
    const url = URL.createObjectURL(new Blob([voiceFileJson(voiceName, body, source)], { type: "application/json" }));
    const a = document.createElement("a");
    a.href = url;
    a.download = name;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 10000);
    setStatus({ text: inPlugin && !document.documentElement.classList.contains("in-browser") ? `Saved to Downloads: ${name}` : `Saved: ${name}`, error: false });
  };
  return (
    <>
      <button type="button" className="workshop-action workshop-load" onClick={() => input.current?.click()} title="Set the body and voice from a .voice.json file (chimera match makes one from a recording)">
        Load voice
      </button>
      <button type="button" className="workshop-action workshop-save" onClick={save} title="The body, traits, pitch and voice quality as a .voice.json file">
        Save voice
      </button>
      <input
        ref={input}
        type="file"
        accept=".json,application/json"
        hidden
        className="workshop-file"
        aria-label="Voice file"
        onChange={(e) => {
          const f = e.currentTarget.files?.[0];
          e.currentTarget.value = "";
          if (f) void load(f).catch(() => setStatus({ text: `${f.name}: couldn't be read`, error: true }));
        }}
      />
      {status && (
        <span className={`workshop-status${status.error ? " error" : ""}`} role="status">
          {status.text}
        </span>
      )}
    </>
  );
}
