/**
 * German through the page's path: the spelling rules until the lexicon loads, then the lexicon
 * (upstream PR #240), sent to the engine in pieces of whole lines.
 */
import { describe, expect, test } from "bun:test";
import { initEngine } from "./harness.ts";

await initEngine();
const { GermanLexicon, germanPhrases, lyricsToSyllables } = await import("../src/wasm/engine.ts");

const stresses = (text: string) => germanPhrases(text).flatMap((p) => p.segments.map((s) => s.stress ?? 0));
const texts = (text: string) => lyricsToSyllables(text, "de").map((s) => s.text);

describe("German", () => {
  test("the rules read every word until the lexicon loads, then the lexicon", async () => {
    // the rules give a compound one stress; the lexicon a secondary one on its head
    expect(stresses("Straßenbahn")).not.toContain(2);
    const t0 = performance.now();
    await new GermanLexicon().load(new URL("../public/data/german.txt.gz", import.meta.url).href);
    const ms = performance.now() - t0;
    expect(stresses("Straßenbahn")).toContain(2);
    expect(texts("Familie")).toEqual(["Fa", "mi", "lie"]);
    // its stress gives way where the rules chose theirs: zurück on the second syllable
    const z = germanPhrases("zurück")[0].segments;
    expect(z.find((s) => s.stress === 1)?.ipa).toBe("ø");
    console.log(`German lexicon fetched and loaded in ${ms.toFixed(0)} ms`);
  });
});
