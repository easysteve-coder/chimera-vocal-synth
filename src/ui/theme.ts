/**
 * The app's look: the vector display (black screens, glowing beams) or the plate (an anatomy
 * book's paper and ink, the controls of a medical instrument). The view's "Old plate" switch sets
 * it; the wall mirrors it on <html data-theme> for the stylesheet, and the screens' canvases read
 * it here each frame (ink on a chart's paper instead of beams on black).
 */
export const theme = { plate: false };

/** the ground a plate's screen is drawn on: chart paper */
export const CHART = "#f6f1e4";
