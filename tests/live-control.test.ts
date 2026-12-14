/**
 * Ownership and ordering of live control: the worklet applies messages in the order they arrive,
 * to the voice they were meant for (score messages right after a body change play on the new
 * voice; a beat stop cancels a hit sent just before it), and MIDI notes held on several
 * keyboards/channels end only when the last one lets go. (Tagged releases: crates/chimera/tests/live_control.rs.)
 */
import { describe, expect, test } from "bun:test";
import { wasmModule } from "./harness.ts";
import { fromUtf8 } from "../src/wasm/wire.ts";

describe("worklet ordering", () => {
  test("a note scheduled right after a body change plays on the new voice; a stop cancels what came before it", async () => {
    type Proc = { port: { onmessage: ((e: { data: unknown }) => void) | null }; process: (i: unknown, o: Float32Array[][]) => boolean };
    let Ctor: (new (o: unknown) => Proc) | null = null;
    const posted: { type: string; body?: unknown; message?: string }[] = [];
    const g = globalThis as Record<string, unknown>;
    g.sampleRate = 48000;
    g.AudioWorkletProcessor = class {
      port = { onmessage: null as unknown, postMessage: (m: { type: string }) => posted.push(m) };
    };
    g.registerProcessor = (_name: string, ctor: typeof Ctor) => (Ctor = ctor);
    await import("../src/worklet/processor.ts");
    const p = new Ctor!({ processorOptions: { module: wasmModule } });
    const send = (data: unknown) => p.port.onmessage!({ data });
    const block = () => p.process([], [[new Float32Array(128)]]);
    // the processor's engine, for inspection
    const { x, h } = p as unknown as { x: Record<string, (...a: number[]) => number> & { memory: WebAssembly.Memory }; h: number };
    const scoreSize = () => {
      x.engine_score_json(h);
      return JSON.parse(fromUtf8(new Uint8Array(x.memory.buffer, x.chimera_result_ptr(), x.chimera_result_len()))).length;
    };
    const body = () => ({ female: x.engine_body_female(h), child: x.engine_body_child(h), throat: x.engine_body_throat(h) });
    const FEMALE = { female: 1, child: 0, throat: 0 }, MALE = { female: 0, child: 0, throat: 0 }, CHILD = { female: 0, child: 1, throat: 0 };

    const breath = { t0: 0, t1: 1, rampIn: 0.04, rampOut: 0.05, strength: 1, targets: { breath: 1 }, label: "breath" };
    send({ type: "body", body: FEMALE });
    send({ type: "schedule", gestures: [breath], segments: [], end: 1, id: 1, replace: false, lead: 0.006 });
    block();
    expect(body()).toEqual(FEMALE); // the new voice
    expect(posted.filter((m) => m.type === "ready").at(-1)?.body).toEqual(FEMALE);
    expect(scoreSize()).toBe(1); // holding the note

    // a beat stop sent after a hit, around a body change, still cancels that hit
    send({ type: "beat", steps: [{ id: "B" }, null, null, null], bpm: 96, playing: true });
    for (let i = 0; i < 20; i++) block();
    send({ type: "body", body: MALE });
    send({ type: "beatHit", id: "B" });
    send({ type: "beat", playing: false });
    block();
    expect(body()).toEqual(MALE);
    expect(scoreSize()).toBe(0);
    // a longer throat is a new voice too, and the worklet reports it back
    send({ type: "body", body: { ...MALE, throat: 1.2 } });
    block();
    expect(body()).toEqual({ ...MALE, throat: 1.2 });
    expect(posted.filter((m) => m.type === "ready").at(-1)?.body).toEqual({ ...MALE, throat: 1.2 });
    // the throat dial turns the playing voice: no new voice while it sounds, one (with more
    // sections) only once the dial has rested and the voice is quiet
    const readies = () => posted.filter((m) => m.type === "ready").length;
    const nPh = x.engine_n_ph(h), before = readies();
    send({ type: "gate", level: 1 });
    for (let i = 0; i < 40; i++) block();
    send({ type: "trait", id: "throat", value: 6 });
    for (let i = 0; i < 200; i++) block(); // 0.53 s, breathing
    expect(body()).toEqual({ ...MALE, throat: 6 });
    expect(readies()).toBe(before);
    expect(x.engine_n_ph(h)).toBe(nPh);
    expect(x.engine_wants_rebuild(h)).toBe(1);
    send({ type: "gate", level: 0 });
    for (let i = 0; i < 1500 && readies() === before; i++) block();
    expect(readies()).toBe(before + 1);
    expect(x.engine_n_ph(h)).toBeGreaterThan(nPh);
    expect(x.engine_wants_rebuild(h)).toBe(0);
    expect(posted.filter((m) => m.type === "ready").at(-1)?.body).toEqual({ ...MALE, throat: 6 });
    // the other traits: the folds turn live and need no new voice; a new size does, once quiet,
    // and the rebuilt voice (and its "ready") carries every trait
    const trait = (i: number) => x.engine_body_trait(h, i);
    send({ type: "gate", level: 1 });
    send({ type: "trait", id: "folds", value: 25 });
    for (let i = 0; i < 200; i++) block();
    expect(trait(2)).toBe(25);
    expect(x.engine_wants_rebuild(h)).toBe(0);
    send({ type: "trait", id: "size", value: -8 });
    send({ type: "trait", id: "nasal", value: 0.12 });
    for (let i = 0; i < 200; i++) block();
    expect([trait(1), trait(4)]).toEqual([-8, 0.12]);
    expect(x.engine_wants_rebuild(h)).toBe(1);
    const before2 = readies();
    send({ type: "gate", level: 0 });
    for (let i = 0; i < 1500 && readies() === before2; i++) block();
    expect(readies()).toBe(before2 + 1);
    expect(x.engine_wants_rebuild(h)).toBe(0);
    expect(posted.filter((m) => m.type === "ready").at(-1)?.body).toEqual({ ...MALE, throat: 6, size: -8, folds: 25, nasal: 0.12 });
    // a body sent with its traits builds them in; out of range is clamped
    send({ type: "body", body: { ...MALE, open: 99 } });
    expect([trait(0), trait(3)]).toEqual([0, 20]);

    // three full-size schedules, then a stop: the stop comes after all three
    const big = Array.from({ length: 4000 }, (_, i) => ({ ...breath, t0: 1 + i * 1e-3, t1: 1.5 + i * 1e-3, label: `g${i}` }));
    send({ type: "body", body: CHILD });
    for (let k = 0; k < 3; k++) send({ type: "schedule", gestures: big, segments: [], end: 1, id: 10 + k, replace: false });
    expect(scoreSize()).toBe(12000);
    send({ type: "stopSpeech" });
    block();
    expect(scoreSize()).toBe(0);
    expect(posted.filter((m) => m.type === "error")).toEqual([]);
  });
});

describe("MIDI ownership", () => {
  type Listener = ((e: { data: Uint8Array }) => void) | null;
  function fakeMidi() {
    const inputs = new Map<string, { id: string; name: string; state: string; onmidimessage: Listener }>();
    const access = { inputs, onstatechange: null as null | (() => void) };
    let resolve!: (a: typeof access) => void;
    let requests = 0;
    Object.defineProperty(globalThis.navigator, "requestMIDIAccess", {
      configurable: true,
      value: () => {
        requests++;
        return new Promise((r) => (resolve = r));
      },
    });
    const plug = (id: string) => inputs.set(id, { id, name: id, state: "connected", onmidimessage: null });
    const msg = (id: string, ...bytes: number[]) => inputs.get(id)!.onmidimessage?.({ data: Uint8Array.from(bytes) });
    return { access, plug, msg, grant: () => resolve(access), requests: () => requests };
  }

  test("one note per pitch across keyboards and channels; unplugging releases; disconnect cancels a pending request", async () => {
    const midi = await import("../src/ui/midi.ts");
    const f = fakeMidi();
    f.plug("A");
    f.plug("B");
    const log: string[] = [];
    let names: string[] = [];
    const h = { noteOn: (n: number) => log.push(`on ${n}`), noteOff: (n: number) => log.push(`off ${n}`), inputs: (x: string[]) => (names = x) };
    const c = midi.connectMidi(h);
    void midi.connectMidi(h); // a second click while the browser is asking
    expect(f.requests()).toBe(1);
    f.grant();
    await c;
    expect(names).toEqual(["A", "B"]);
    f.msg("A", 0x90, 60, 100); // A holds C4
    f.msg("B", 0x90, 60, 90); // B holds C4 too
    f.msg("A", 0x91, 60, 80); // and A again, on channel 2
    f.msg("A", 0x80, 60, 0);
    f.msg("A", 0x91, 60, 0); // note-on with velocity 0 = note-off
    expect(log).toEqual(["on 60"]); // B still holds it
    f.msg("B", 0x90, 64, 70);
    f.access.inputs.delete("B"); // B unplugged
    f.access.onstatechange!();
    expect(log).toEqual(["on 60", "on 64", "off 60", "off 64"]);
    midi.disconnectMidi();

    // disconnect while the browser is still asking: the late grant must not connect
    const g2 = fakeMidi();
    g2.plug("C");
    let late: string[] | null = null;
    const pending = midi.connectMidi({ ...h, inputs: (x) => (late = x) });
    midi.disconnectMidi();
    g2.grant();
    await pending;
    expect(late).toBeNull();
    expect(g2.access.inputs.get("C")!.onmidimessage).toBeNull();
  });
});
