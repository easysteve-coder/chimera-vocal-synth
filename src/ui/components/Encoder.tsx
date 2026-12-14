import { useId, useRef, useState, type ReactNode } from "react";
import { currentRevision } from "../../audio/pluginBridge.ts";
import { SLOTS } from "../colors.ts";
import { useStore } from "../store.ts";
import { Segments, segWidth } from "./Segments.tsx";

/** the plate's LED digits, px high */
const LED_H = 17;

export interface EncoderSpec {
  label: string;
  value: number;
  min: number;
  max: number;
  /** logarithmic mapping (pitch, glide) */
  log?: boolean;
  /** the grain of a value the caller rounds (a semitone, 5 % of tempo): an arrow key moves one step.
   *  Without it an arrow moves a thousandth of the dial, which rounding put straight back. Linear only. */
  step?: number;
  onChange: (v: number) => void;
  /** big numeral and its unit */
  format: (v: number) => { value: string; unit: string };
  /** where the value's arc starts (a signed control's 0); the range's start if left out */
  origin?: number;
  /** stretches of the range outside what is real (an experimental throat), marked on the scale */
  zones?: { from: number; to: number }[];
  /** a word under the readout, shown while `on` (its room is kept while it's off) */
  warning?: { text: string; on: boolean };
}

const TICKS = 10;
const A0 = (225 * Math.PI) / 180;
const SPAN = (270 * Math.PI) / 180;

/**
 * OP-1 style encoder: a dial and a big numeral in its slot colour, over a native range input
 * that does the work (label, keyboard incl. Home/End and Page keys, aria-valuetext). Dragging the
 * dial is relative: up or right raises the value. On touch, vertical swipes scroll the page
 * (touch-action: pan-y) and only horizontal drags edit.
 */
export function Encoder(props: EncoderSpec & { slot: number; color?: string; className?: string }) {
  const { label, value, min, max, log, step, onChange, format, slot, zones, warning, origin } = props;
  const id = useId();
  const color = props.color ?? SLOTS[slot % 4];
  const toPos = (v: number) => (log ? (Math.log(v) - Math.log(min)) / (Math.log(max) - Math.log(min)) : (v - min) / (max - min));
  const fromPos = (p: number) => {
    const u = Math.min(1, Math.max(0, p));
    return log ? Math.exp(Math.log(min) + u * (Math.log(max) - Math.log(min))) : min + u * (max - min);
  };
  const pos = Math.min(1, Math.max(0, toPos(value)));
  const shown = format(value);
  const room = readoutRoom(format, fromPos);
  // the plate shows the value on a 16-segment LED display (the bestiary has no plate)
  const led = useStore((s) => !!s.view.plate && s.mode !== "bestiary");
  const drag = useRef<{ x: number; y: number; pos: number; id: number; touch: boolean; rev: number } | null>(null);
  const at = (u: number, r: number) => [Math.cos(A0 - u * SPAN) * r, -Math.sin(A0 - u * SPAN) * r];
  const o = origin === undefined ? 0 : Math.min(1, Math.max(0, toPos(origin)));
  const [lo, hi] = pos < o ? [pos, o] : [o, pos];
  const [x0, y0] = at(lo, 30), [x1, y1] = at(hi, 30), [px, py] = at(pos, 23);
  const arc = hi - lo > 0.002 ? `M${x0.toFixed(2)} ${y0.toFixed(2)}A30 30 0 ${(hi - lo) * 270 > 180 ? 1 : 0} 1 ${x1.toFixed(2)} ${y1.toFixed(2)}` : "";
  // the zones as arcs just outside the ticks
  const zoneArcs = (zones ?? []).map(({ from, to }) => {
    const u0 = Math.min(1, Math.max(0, toPos(from))), u1 = Math.min(1, Math.max(0, toPos(to)));
    const [ax, ay] = at(u0, 40.5), [bx, by] = at(u1, 40.5);
    return `M${ax.toFixed(2)} ${ay.toFixed(2)}A40.5 40.5 0 ${(u1 - u0) * 270 > 180 ? 1 : 0} 1 ${bx.toFixed(2)} ${by.toFixed(2)}`;
  });
  const warned = !!warning?.on;
  return (
    <div className={`encoder${props.className ? ` ${props.className}` : ""}${warned ? " warned" : ""}`} style={{ "--slot": color } as React.CSSProperties}>
      <label className="enc-label" htmlFor={id}>
        {label}
      </label>
      <div
        className="enc-dial"
        onPointerDown={(e) => {
          if (e.button !== 0) return;
          (e.currentTarget as Element).setPointerCapture(e.pointerId);
          drag.current = { x: e.clientX, y: e.clientY, pos, id: e.pointerId, touch: e.pointerType === "touch", rev: currentRevision() };
          document.getElementById(id)?.focus({ preventScroll: true });
        }}
        onPointerMove={(e) => {
          const d = drag.current;
          if (!d || d.id !== e.pointerId) return;
          if (d.rev !== currentRevision()) {
            drag.current = null;
            return;
          }
          const dx = e.clientX - d.x, dy = e.clientY - d.y;
          // a vertical touch swipe is the page scrolling (pan-y), not an edit: touch uses dx only,
          // past a small dead zone; mouse and pen also take vertical movement
          if (d.touch && Math.abs(dx) < 6) return;
          const delta = (d.touch ? dx : dx - dy) / (e.shiftKey ? 600 : 160);
          onChange(fromPos(d.pos + delta));
        }}
        onPointerUp={() => (drag.current = null)}
        onPointerCancel={() => (drag.current = null)}
        onLostPointerCapture={() => (drag.current = null)}
      >
        <svg viewBox="-42 -42 84 84" aria-hidden="true">
          {Array.from({ length: TICKS + 1 }, (_, i) => {
            const [ax, ay] = at(i / TICKS, 35), [bx, by] = at(i / TICKS, 39);
            return <line key={i} x1={ax} y1={ay} x2={bx} y2={by} className="enc-tick" />;
          })}
          {zoneArcs.map((d) => (
            <path key={d} d={d} className="enc-zone" />
          ))}
          <circle r="30" className="enc-ring" />
          {arc && <path d={arc} className="enc-arc" />}
          <line x1="0" y1="0" x2={px} y2={py} className="enc-pointer" />
          <circle r="2.5" className="enc-hub" />
        </svg>
        <input
          id={id}
          className="enc-input"
          type="range"
          {...(step && !log
            ? { min, max, step, value, onChange: (e: React.ChangeEvent<HTMLInputElement>) => onChange(Number(e.target.value)) }
            : { min: 0, max: 1000, step: 1, value: Math.round(pos * 1000), onChange: (e: React.ChangeEvent<HTMLInputElement>) => onChange(fromPos(Number(e.target.value) / 1000)) })}
          aria-valuetext={`${shown.value} ${shown.unit}${warned ? `, ${warning.text}` : ""}`.trim()}
        />
      </div>
      <div className="enc-readout">
        <span className="enc-value-box">
          {led ? (
            <span className="enc-value enc-sizer" aria-hidden="true" style={{ width: Math.max(...room.values.map((w) => segWidth(w, LED_H))), height: LED_H }} />
          ) : (
            room.values.map((w) => (
              <span key={w} className="enc-value enc-sizer" aria-hidden="true">
                {w}
              </span>
            ))
          )}
          <output className={`enc-value${led ? " enc-led" : ""}`} htmlFor={id}>
            {led ? <Segments text={shown.value} height={LED_H} /> : shown.value}
          </output>
        </span>
        {room.units.length > 0 && (
          <span className="enc-unit-box">
            {room.units.map((w) => (
              <span key={w} className="enc-unit enc-sizer" aria-hidden="true">
                {w}
              </span>
            ))}
            <span className="enc-unit">{shown.unit}</span>
          </span>
        )}
      </div>
      {warning && (
        // always there (hidden when not warned), so the screen under it doesn't jump
        <span className="enc-warning" aria-hidden={!warned} style={warned ? undefined : { visibility: "hidden" }}>
          {warning.text}
        </span>
      )}
    </div>
  );
}

const DIGITS = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

/**
 * Everything an encoder can show, as hidden copies stacked under its readout so the readout is
 * always as wide as the widest: turning the dial never moves the unit or wraps it under the value
 * ("0" turned to "+1" once dropped "semitones" to a second line and the screen under it jumped).
 * The range is sampled (a unit can change along it: Pitch's note name, Soft palate's "Shut"), and
 * digits are written as each digit in turn: Hershey has no tabular figures, and which digit is
 * widest differs by a fraction of a pixel between fonts (the plate's LCD digits are monospace, its
 * units are not), enough to nudge a centred readout by half a pixel.
 */
function readoutRoom(format: EncoderSpec["format"], at: (pos: number) => number) {
  const values = new Set<string>(), units = new Set<string>();
  for (let i = 0; i <= 96; i++) {
    const f = format(at(i / 96));
    for (const d of DIGITS) {
      values.add(f.value.replace(/\d/g, d));
      if (f.unit) units.add(f.unit.replace(/\d/g, d));
    }
  }
  return { values: [...values], units: [...units] };
}

export interface EncoderPage {
  name: string;
  encoders: EncoderSpec[];
  /** shown under this page's encoders (switches that go with them) */
  footer?: ReactNode;
}

/**
 * Four encoders at a time, with page tabs. The page shown is presentation only. Slots keep their
 * positions across pages (so a colour stays put); a single short page can use fewer columns.
 */
export function EncoderPages(props: { pages: EncoderPage[]; footer?: ReactNode; label: string; columns?: number }) {
  const cols = props.columns ?? 4;
  const [page, setPage] = useState(0);
  const p = props.pages[Math.min(page, props.pages.length - 1)];
  return (
    <div className="enc-pages">
      {props.pages.length > 1 && (
        <div className="enc-tabs" role="group" aria-label={`${props.label} pages`}>
          {props.pages.map((pg, i) => (
            <button key={pg.name} type="button" className={`enc-tab${i === page ? " on" : ""}`} aria-pressed={i === page} onClick={() => setPage(i)}>
              {pg.name}
            </button>
          ))}
        </div>
      )}
      <div className={`enc-row cols-${cols}`} role="group" aria-label={p.name}>
        {Array.from({ length: cols }, (_, i) => i).map((i) => (p.encoders[i] ? <Encoder key={`${p.name}-${p.encoders[i].label}`} {...p.encoders[i]} slot={i} /> : <div key={`empty-${i}`} className="encoder empty" aria-hidden="true" />))}
      </div>
      {p.footer && <div className="enc-footer">{p.footer}</div>}
      {props.footer && <div className="enc-footer">{props.footer}</div>}
    </div>
  );
}
