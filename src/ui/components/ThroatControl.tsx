import { useStore } from "../store.ts";

/** the engine's BodyMix::THROAT_RANGE (cm) */
const MIN = -1.5, MAX = 3;
const STEP = 0.1;

/**
 * The throat's length beyond the body's own (cm): a person's larynx can sit lower than the
 * calibrated average, which lengthens the pharynx and lowers the formants. Each step rebuilds the
 * voice (as a body change does); a double-click on the value sets it back to the body's own.
 */
export function ThroatControl() {
  const body = useStore((s) => s.body);
  const setBody = useStore((s) => s.setBody);
  const t = body.throat ?? 0;
  const set = (x: number) => {
    const v = Math.round(Math.min(MAX, Math.max(MIN, x)) / STEP) * STEP;
    if (Math.abs(v - t) > 1e-9) setBody({ ...body, throat: Math.abs(v) < 1e-9 ? 0 : v });
  };
  const text = `${t > 0 ? "+" : t < 0 ? "−" : "±"}${Math.abs(t).toFixed(1)} cm`;
  return (
    <div
      className="throat-control"
      role="spinbutton"
      tabIndex={0}
      aria-label="Throat length beyond the body's own"
      aria-valuenow={t}
      aria-valuemin={MIN}
      aria-valuemax={MAX}
      aria-valuetext={text}
      title="Throat: the pharynx longer (+) or shorter (−) than the body's own, as a lower or higher larynx makes it. Double-click the value: back to the body's own."
      onKeyDown={(e) => {
        const d = e.key === "ArrowUp" || e.key === "ArrowRight" ? STEP : e.key === "ArrowDown" || e.key === "ArrowLeft" ? -STEP : e.key === "Home" ? -t : null;
        if (d === null) return;
        e.preventDefault();
        set(t + d);
      }}
    >
      <span className="throat-label">Throat</span>
      <button type="button" tabIndex={-1} aria-hidden="true" onClick={() => set(t - STEP)} disabled={t <= MIN}>
        −
      </button>
      <output onDoubleClick={() => set(0)}>{text}</output>
      <button type="button" tabIndex={-1} aria-hidden="true" onClick={() => set(t + STEP)} disabled={t >= MAX}>
        +
      </button>
    </div>
  );
}
