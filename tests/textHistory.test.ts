import { describe, expect, test } from "bun:test";
import { GROUP_MS, KEEP, TextHistory, undoKey } from "../src/ui/textHistory.ts";

function typed(h: TextHistory, from: string, word: string, at: number, gap = 100): number {
  let t = from;
  for (const c of word) {
    t += c;
    h.seen(t, at);
    at += gap;
  }
  return at;
}

describe("text history", () => {
  test("typing in one go is one step back, and redo brings it again", () => {
    const h = new TextHistory("Der");
    typed(h, "Der", " Mond", 0);
    expect(h.undo()).toBe("Der");
    expect(h.canUndo()).toBe(false);
    expect(h.redo()).toBe("Der Mond");
    expect(h.canRedo()).toBe(false);
  });

  test("a pause in typing starts a new step", () => {
    const h = new TextHistory("");
    const at = typed(h, "", "Der", 0);
    typed(h, "Der", " Mond", at + GROUP_MS + 1);
    expect(h.undo()).toBe("Der");
    expect(h.undo()).toBe("");
  });

  test("words put in whole (a tune, a paste) are a step of their own, even mid-typing", () => {
    const h = new TextHistory("");
    const at = typed(h, "", "ab", 0);
    h.seen("Alle meine Entchen", at);
    expect(h.undo()).toBe("ab");
    expect(h.undo()).toBe("");
  });

  test("an edit after an undo drops the redo", () => {
    const h = new TextHistory("a");
    h.seen("ab", 0);
    expect(h.undo()).toBe("a");
    h.seen("ax", 5000);
    expect(h.canRedo()).toBe(false);
    expect(h.undo()).toBe("a");
  });

  test("the text an undo puts back is not recorded as a new change", () => {
    const h = new TextHistory("a");
    h.seen("a b c", 0);
    const back = h.undo()!;
    h.seen(back, 10);
    expect(h.canUndo()).toBe(false);
    expect(h.redo()).toBe("a b c");
  });

  test("the history keeps its last steps", () => {
    const h = new TextHistory("");
    for (let i = 1; i <= KEEP + 50; i++) h.seen("x".repeat(i * 2), i * 10_000);
    let n = 0;
    while (h.undo() !== null) n++;
    expect(n).toBe(KEEP);
  });

  test("keys: Cmd/Ctrl-Z undoes, with Shift or Ctrl-Y it redoes", () => {
    const k = (key: string, m: Partial<{ metaKey: boolean; ctrlKey: boolean; shiftKey: boolean; altKey: boolean }>) =>
      undoKey({ key, metaKey: false, ctrlKey: false, shiftKey: false, altKey: false, ...m });
    expect(k("z", { metaKey: true })).toBe("undo");
    expect(k("Z", { metaKey: true, shiftKey: true })).toBe("redo");
    expect(k("z", { ctrlKey: true })).toBe("undo");
    expect(k("y", { ctrlKey: true })).toBe("redo");
    expect(k("z", {})).toBe(null);
    expect(k("z", { metaKey: true, altKey: true })).toBe(null);
  });
});
