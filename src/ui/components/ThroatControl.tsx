import { useStore } from "../store.ts";
import { Encoder } from "./Encoder.tsx";

/** the engine's BodyMix::THROAT_REALISTIC and THROAT_RANGE (cm) */
export const THROAT_REALISTIC = [-1.5, 3] as const;
export const THROAT_RANGE = [-3, 8] as const;
const STEP = 0.1;

/** Whether a throat (cm) is outside what a person has (as BodyMix::throat_experimental). */
export const throatExperimental = (t: number) => t < THROAT_REALISTIC[0] - 1e-9 || t > THROAT_REALISTIC[1] + 1e-9;

/** "+1.2", "−0.5", "±0.0" */
export const throatText = (t: number) => `${t > 0.05 ? "+" : t < -0.05 ? "−" : "±"}${Math.abs(t).toFixed(1)}`;

/**
 * The throat's length beyond the body's own (cm), a dial: a person's larynx can sit lower or
 * higher than the calibrated average, which lengthens or shortens the pharynx and moves the
 * formants. It turns the playing voice's pharynx at once, also while a note sounds (the voice is
 * rebuilt only when its sections no longer fit, once the dial has rested and the voice is quiet).
 * Past what people have, the scale is marked red and the readout says EXPERIMENTAL.
 */
export function ThroatControl() {
  const t = useStore((s) => s.body.throat ?? 0);
  const setThroat = useStore((s) => s.setThroat);
  const set = (x: number) => {
    const v = Math.round(Math.min(THROAT_RANGE[1], Math.max(THROAT_RANGE[0], x)) / STEP) * STEP;
    const r = Math.abs(v) < 1e-9 ? 0 : Number(v.toFixed(1));
    if (Math.abs(r - t) > 1e-9) setThroat(r);
  };
  return (
    <div className="throat-control" title="Throat length: the pharynx longer (+) or shorter (−) than the body's own, as a lower or higher larynx makes it. Red on the scale: longer or shorter than any person's (experimental). Double-click: back to the body's own." onDoubleClick={() => set(0)}>
      <Encoder
        className="throat-dial"
        slot={0}
        color="var(--blue)"
        label="Throat length"
        value={t}
        min={THROAT_RANGE[0]}
        max={THROAT_RANGE[1]}
        step={STEP}
        origin={0}
        onChange={set}
        format={(v) => ({ value: throatText(v), unit: "cm" })}
        zones={[
          { from: THROAT_RANGE[0], to: THROAT_REALISTIC[0] },
          { from: THROAT_REALISTIC[1], to: THROAT_RANGE[1] },
        ]}
        warning={{ text: "Experimental", on: throatExperimental(t) }}
      />
    </div>
  );
}
