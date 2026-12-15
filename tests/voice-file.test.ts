import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { parseVoiceFile, voiceFileJson, voiceFileName } from "../src/ui/voiceFile.ts";

const fixture = (name: string) => readFileSync(new URL(`fixtures/${name}`, import.meta.url), "utf8");

/** A voice file as `chimera match --source` writes one; `saved.voice.json` is SAVE VOICE's of it. */
const MATCHED = fixture("match.voice.json");
const SAVED = fixture("saved.voice.json");

const parse = (x: unknown, name = "x.voice.json") => parseVoiceFile(typeof x === "string" ? x : JSON.stringify(x), name);
const voiceOf = (x: unknown) => {
  const r = parse(x);
  if (!r.ok) throw new Error(r.error);
  return r.voice;
};

describe("voice file", () => {
  test("chimera match's file reads as its body, traits and source dials", () => {
    const v = voiceOf(MATCHED);
    expect(v.name).toBe("match");
    expect(v.body).toEqual({ female: 0.84, child: 0, throat: 0.4, size: 3, open: -2, nasal: 0.03 });
    expect(v.source).toEqual({ f0: 196.3, breathiness: 0.21, tension: 0.35, roughness: 0.04 });
    expect(v.clamped).toEqual([]);
  });

  test("saving it writes the same format, and that reads back the same", () => {
    const v = voiceOf(MATCHED);
    const saved = voiceFileJson(v.name, v.body, v.source);
    // the committed file is the writer's output, so the Rust side reads exactly that (voicematch tests)
    expect(saved).toBe(SAVED);
    const back = voiceOf(saved);
    expect(back).toEqual(v);
    // the plugin's parameter names carry the same values as the CLI's
    expect(JSON.parse(saved).plugin).toEqual(JSON.parse(MATCHED).plugin);
  });

  test("values past the dials are set to their ends and counted; steps are the dials'", () => {
    const v = voiceOf({ body: { female: 1.4, child: -0.2, throat: 12, size: -40, folds: 7.4, nasal: 0.9 }, source: { f0: 5000, breathiness: -1, tension: 0.5 } });
    expect(v.body).toEqual({ female: 1, child: 0, throat: 8, size: -25, folds: 7, nasal: 0.6 });
    expect(v.source).toEqual({ f0: 1100, breathiness: 0, tension: 0.5 });
    expect(v.clamped).toHaveLength(7);
    expect(v.clamped).toContain("size -40 → -25");
  });

  test("a body by name, or with traits left out, is the body's own", () => {
    expect(voiceOf({ body: "child" }).body).toEqual({ female: 0, child: 1, throat: 0 });
    expect(voiceOf({ body: { female: 0.5 } }).body).toEqual({ female: 0.5, child: 0, throat: 0 });
    // no source: the pitch and the voice's quality stay as they are
    expect(voiceOf({ body: "male" }).source).toEqual({});
  });

  test("the name comes from the file when it has none", () => {
    expect(parse({ body: "male" }, "anna.voice.json")).toMatchObject({ ok: true, voice: { name: "anna" } });
    expect(voiceFileName("a/b: c")).toBe("ab c.voice.json");
    expect(voiceFileName("")).toBe("voice.voice.json");
  });

  test("anything else is refused with a reason", () => {
    const refused = (x: unknown) => {
      const r = parse(x);
      return r.ok ? null : r.error;
    };
    expect(refused("{ not json")).toBe("Not a voice file: it isn't JSON");
    expect(refused([1, 2])).toBe("Not a voice file");
    expect(refused({ kind: "chimera-song", body: "male" })).toBe('Not a voice file (it is "chimera-song")');
    expect(refused({ version: 2, body: "male" })).toBe("A newer voice file (version 2): update CHIMERA");
    expect(refused({ version: "1", body: "male" })).toBe("Not a voice file: its version is unreadable");
    expect(refused({ name: "x" })).toBe("Not a voice file: it has no body");
    expect(refused({ body: "robot" })).toBe('Unknown body "robot"');
    expect(refused({ body: { female: "0.5" } })).toBe("female isn't a number");
    expect(refused({ body: { size: true } })).toBe("size isn't a number");
    expect(refused({ body: "male", source: { f0: "high" } })).toBe("f0 isn't a number");
    expect(refused({ body: "male", source: 3 })).toBe("Not a voice file: its source is unreadable");
  });
});
