import { useEffect, useRef, useState } from "react";

/** typing with pauses shorter than this is one step back */
export const GROUP_MS = 1000;
/** steps kept */
export const KEEP = 200;

/**
 * Undo and redo for a text box. Its own, because in the plugin the browser's never works: the host
 * owns the window and its Cmd-Z. Every change is recorded, typed or not (a tune's words, a project
 * restored); typing in one go is one step, a change of more than one letter always a step of its own.
 */
export class TextHistory {
  private past: string[] = [];
  private future: string[] = [];
  private lastAt = -Infinity;
  private lastSize = 0;

  constructor(private now: string) {}

  /** the text changed to `text` at time `at` (ms) */
  seen(text: string, at: number): void {
    if (text === this.now) return;
    const size = Math.abs(text.length - this.now.length) + (text.length === this.now.length ? 1 : 0);
    const typing = size <= 1 && this.lastSize <= 1;
    if (!typing || at - this.lastAt > GROUP_MS || !this.past.length) {
      this.past.push(this.now);
      if (this.past.length > KEEP) this.past.shift();
    }
    this.lastAt = at;
    this.lastSize = size;
    this.future = [];
    this.now = text;
  }

  canUndo(): boolean {
    return this.past.length > 0;
  }
  canRedo(): boolean {
    return this.future.length > 0;
  }

  /** the text one step back, or null */
  undo(): string | null {
    const t = this.past.pop();
    if (t === undefined) return null;
    this.future.push(this.now);
    return this.jump(t);
  }

  /** the text one step forward again, or null */
  redo(): string | null {
    const t = this.future.pop();
    if (t === undefined) return null;
    this.past.push(this.now);
    return this.jump(t);
  }

  private jump(t: string): string {
    this.now = t;
    this.lastAt = -Infinity;
    this.lastSize = 0;
    return t;
  }
}

/** Cmd/Ctrl-Z undoes, Shift-Cmd/Ctrl-Z and Ctrl-Y redo */
export function undoKey(e: { key: string; metaKey: boolean; ctrlKey: boolean; shiftKey: boolean; altKey: boolean }): "undo" | "redo" | null {
  if (!(e.metaKey || e.ctrlKey) || e.altKey) return null;
  const k = e.key.toLowerCase();
  if (k === "z") return e.shiftKey ? "redo" : "undo";
  if (k === "y" && !e.shiftKey) return "redo";
  return null;
}

/** A text box's history: `apply` puts a text back the way the box's own edits do. */
export function useTextHistory(value: string, apply: (text: string) => void) {
  const h = useRef<TextHistory | null>(null);
  h.current ??= new TextHistory(value);
  const [, redraw] = useState(0);
  useEffect(() => {
    h.current!.seen(value, performance.now());
    redraw((n) => n + 1);
  }, [value]);
  const step = (dir: "undo" | "redo") => {
    const t = dir === "undo" ? h.current!.undo() : h.current!.redo();
    if (t === null) return;
    apply(t);
    redraw((n) => n + 1);
  };
  return {
    canUndo: h.current.canUndo(),
    canRedo: h.current.canRedo(),
    undo: () => step("undo"),
    redo: () => step("redo"),
    /** for the box's onKeyDown: true when the key was an undo or redo (and was taken) */
    onKey: (e: { key: string; metaKey: boolean; ctrlKey: boolean; shiftKey: boolean; altKey: boolean; preventDefault: () => void }) => {
      const dir = undoKey(e);
      if (!dir) return false;
      e.preventDefault();
      step(dir);
      return true;
    },
  };
}
