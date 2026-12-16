/**
 * The 3D head's parts as shaded surfaces, the way an anatomy atlas paints them: skin, skull, brain,
 * spine, teeth, mandible, eyes and ears, each in its tissue's colour (plate.ts TISSUE), lit from the upper
 * front. The wireframe (beams3d.ts) is the same head with these surfaces left out.
 *
 * Shapes come from the renderer's rest geometry (anatomy3d.ts): rings by height for the skin, skull
 * and brain, prisms for the teeth, a ribbon between the mandible's borders, a dish for each ear. With the cut on, the
 * outer shells (skin, skull, brain) keep only their far half (z ≤ 0), the classic midsagittal
 * cut-away, so the airway and the articulators drawn on the midline stay in view.
 */
import * as THREE from "three";
import { TISSUE } from "./plate.ts";

export type V3 = [number, number, number];

/** a triangle mesh under construction */
export class MeshData {
  pos: number[] = [];
  idx: number[] = [];

  /** a vertex; its index */
  v(x: number, y: number, z: number): number {
    this.pos.push(x, y, z);
    return this.pos.length / 3 - 1;
  }

  quad(a: number, b: number, c: number, d: number): void {
    this.idx.push(a, b, c, a, c, d);
  }

  /** rows of points (each `cols` long, flat xyz), joined into a grid; `wrap` closes each row */
  grid(rows: number[][], wrap: boolean): void {
    if (rows.length < 2) return;
    const n = rows[0].length / 3;
    const base: number[] = [];
    for (const r of rows) {
      if (r.length / 3 !== n) continue;
      base.push(this.pos.length / 3);
      for (let i = 0; i < r.length; i++) this.pos.push(r[i]);
    }
    for (let j = 0; j < base.length - 1; j++) {
      const a = base[j], b = base[j + 1];
      const m = wrap ? n : n - 1;
      for (let i = 0; i < m; i++) {
        const i1 = (i + 1) % n;
        this.quad(a + i, a + i1, b + i1, b + i);
      }
    }
  }

  /** a row of points (flat xyz) closed by a fan to its centre: a shell's crown; `wrap` for a full ring */
  fan(row: number[], wrap: boolean): void {
    const n = row.length / 3;
    if (n < 3) return;
    let cx = 0, cy = 0, cz = 0;
    for (let i = 0; i < n; i++) {
      cx += row[3 * i];
      cy += row[3 * i + 1];
      cz += row[3 * i + 2];
    }
    const c = this.v(cx / n, cy / n, cz / n), base = this.pos.length / 3;
    for (let i = 0; i < row.length; i++) this.pos.push(row[i]);
    for (let i = 0; i < (wrap ? n : n - 1); i++) this.idx.push(c, base + i, base + ((i + 1) % n));
  }

  /** a closed polygon (flat, roughly planar) extruded by `d` along `dir` */
  prism(poly: V3[], dir: V3, d: number): void {
    const n = poly.length;
    const top = poly.map((p) => this.v(...p));
    const bot = poly.map((p) => this.v(p[0] + dir[0] * d, p[1] + dir[1] * d, p[2] + dir[2] * d));
    for (let i = 1; i < n - 1; i++) {
      this.idx.push(top[0], top[i], top[i + 1]);
      this.idx.push(bot[0], bot[i + 1], bot[i]);
    }
    for (let i = 0; i < n; i++) this.quad(top[i], top[(i + 1) % n], bot[(i + 1) % n], bot[i]);
  }

  /** an elliptic cylinder round the y axis at (cx, cz), from y0 to y1, capped */
  cylinder(cx: number, cz: number, rx: number, rz: number, y0: number, y1: number, seg = 20): void {
    const lo: number[] = [], hi: number[] = [];
    for (let i = 0; i < seg; i++) {
      const t = (i / seg) * Math.PI * 2, x = cx + rx * Math.cos(t), z = cz + rz * Math.sin(t);
      lo.push(this.v(x, y0, z));
      hi.push(this.v(x, y1, z));
    }
    for (let i = 0; i < seg; i++) this.quad(lo[i], lo[(i + 1) % seg], hi[(i + 1) % seg], hi[i]);
    const c0 = this.v(cx, y0, cz), c1 = this.v(cx, y1, cz);
    for (let i = 0; i < seg; i++) {
      this.idx.push(c0, lo[(i + 1) % seg], lo[i]);
      this.idx.push(c1, hi[i], hi[(i + 1) % seg]);
    }
  }

  /** a sphere */
  sphere(c: V3, r: number, seg = 16): void {
    const rows: number[][] = [];
    for (let j = 0; j <= seg / 2; j++) {
      const ph = (j / (seg / 2)) * Math.PI, row: number[] = [];
      for (let i = 0; i < seg; i++) {
        const th = (i / seg) * Math.PI * 2;
        row.push(c[0] + r * Math.sin(ph) * Math.cos(th), c[1] + r * Math.cos(ph), c[2] + r * Math.sin(ph) * Math.sin(th));
      }
      rows.push(row);
    }
    this.grid(rows, true);
  }

  geometry(): THREE.BufferGeometry {
    const g = new THREE.BufferGeometry();
    g.setAttribute("position", new THREE.Float32BufferAttribute(this.pos, 3));
    g.setIndex(this.idx);
    g.computeVertexNormals();
    return g;
  }
}

/** The parts a surface belongs to (as the view's part switches name them). */
/** (the tongue moves every frame: its surface, and its section on the midline when cut open) */
export type SurfacePart = "skin" | "ears" | "skull" | "brain" | "spine" | "jaw" | "teeth" | "eyes" | "iris" | "tongue" | "tongueCut" | "lips";

/** each tissue's colour: the plate's washes, a little deeper where lighting pales them */
const COLOR: Record<SurfacePart, string> = {
  skin: TISSUE.flesh,
  ears: TISSUE.flesh,
  skull: TISSUE.bone,
  brain: "#dcaea0",
  spine: TISSUE.bone,
  jaw: TISSUE.bone,
  teeth: TISSUE.tooth,
  eyes: TISSUE.white,
  // (coloured per vertex: the pupil, the iris, its darker rim)
  iris: "#ffffff",
  tongue: TISSUE.lip,
  tongueCut: TISSUE.muscle,
  // (the lips' patch is coloured per vertex: vermilion to the border, skin beyond)
  lips: "#ffffff",
};

/** the lips' two colours, as the patch's vertices take them */
export const LIP_COLORS = { lip: TISSUE.lip, skin: TISSUE.flesh } as const;

/** the eye's colours: the pupil, the iris (round the pupil and out), the limbus at its rim */
export const IRIS_COLORS = { pupil: "#15100e", inner: "#8a6a45", outer: "#5e4428", limbus: "#2c2016" } as const;

/** A part's material: its colour as a display value (the view renders without colour conversion),
 *  pushed a little back in depth so the ink lines lying on it are drawn over it. */
export function surfaceMaterial(part: SurfacePart): THREE.MeshLambertMaterial {
  const color = new THREE.Color().setStyle(COLOR[part], THREE.LinearSRGBColorSpace);
  // (the lips' patch a little less far back than the skin: over a skin mesh it lies on the skin's edge)
  return new THREE.MeshLambertMaterial({ color, vertexColors: part === "lips" || part === "iris", side: THREE.DoubleSide, fog: true, polygonOffset: true, polygonOffsetFactor: 1, polygonOffsetUnits: part === "lips" ? 0 : 2 });
}

/** Light for the surfaces: sky and ground, and a key light from the upper front. */
export function surfaceLights(): THREE.Group {
  const g = new THREE.Group();
  g.add(new THREE.HemisphereLight(0xfff6e8, 0x8a7864, 2.0));
  const key = new THREE.DirectionalLight(0xffffff, 1.6);
  key.position.set(60, 80, 90);
  g.add(key);
  const back = new THREE.DirectionalLight(0xffffff, 0.5);
  back.position.set(-60, 20, -80);
  g.add(back);
  return g;
}
