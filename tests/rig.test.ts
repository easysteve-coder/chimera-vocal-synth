/**
 * The body rig (src/rig/): posing, skinning, and the CHIMERA head worn on it. On the real engine
 * (the head is fitted to a VoiceModel), without a GPU.
 */
import { beforeAll, describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import * as THREE from "three";
import { initEngine } from "./harness.ts";
import type { Rig as RigT } from "../src/rig/rig.ts";
import type { Pose } from "../src/rig/pose.ts";
import { arm, leg, neutral, pose, PRESETS, RANGE, serializePose } from "../src/rig/pose.ts";
import { aimNeck } from "../src/rig/aimNeck.ts";

test("copy pose round-trips presets and arbitrary joint angles", () => {
  let seed = 13;
  const randomPart = (ranges: Record<string, readonly [number, number]>) =>
    Object.fromEntries(Object.entries(ranges).map(([joint, [min, max]]) => {
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      return [joint, min + (max - min) * (seed / 2 ** 32)];
    }));
  const asymmetric = pose({
    body: randomPart(RANGE.body), spine: randomPart(RANGE.spine), neck: randomPart(RANGE.neck),
    arms: { R: arm(randomPart(RANGE.arm)), L: arm(randomPart(RANGE.arm)) },
    legs: { R: leg(randomPart(RANGE.leg)) },
  });
  const symmetric = pose({ bothArms: randomPart(RANGE.arm), bothLegs: randomPart(RANGE.leg) });
  for (const p of [...Object.values(PRESETS), asymmetric, symmetric]) {
    expect(new Function("pose", `return ${serializePose(p)}`)(pose)).toEqual(p);
  }
  expect(serializePose(neutral())).toBe("pose({})");
  expect(serializePose(PRESETS["T pose"])).toBe("pose({bothArms: {raise: 90}})");
  expect(serializePose(symmetric)).toContain("bothLegs");
});

type Mods = {
  Rig: typeof import("../src/rig/rig.ts").Rig;
  motion: typeof import("../src/rig/motion.ts");
  pose: typeof import("../src/rig/pose.ts");
  head: typeof import("../src/rig/head.ts");
  VoiceModel: typeof import("../src/ui/analysis.ts").VoiceModel;
  BODIES: typeof import("../src/ui/body.ts").PRESETS;
  REST_ARTIC: typeof import("../src/ui/render/anatomy3d.ts").REST_ARTIC;
  Anatomy3D: typeof import("../src/ui/render/anatomy3d.ts").Anatomy3D;
  nerves: typeof import("../src/rig/nerves.ts");
};
let M: Mods;
beforeAll(async () => {
  await initEngine();
  // the head reads the engine's tables as it loads: after the engine
  const [rig, pose, head, analysis, body, a3d, motion, nerves] = await Promise.all([import("../src/rig/rig.ts"), import("../src/rig/pose.ts"), import("../src/rig/head.ts"), import("../src/ui/analysis.ts"), import("../src/ui/body.ts"), import("../src/ui/render/anatomy3d.ts"), import("../src/rig/motion.ts"), import("../src/rig/nerves.ts")]);
  M = { Rig: rig.Rig, motion, pose, head, VoiceModel: analysis.VoiceModel, BODIES: body.PRESETS, REST_ARTIC: a3d.REST_ARTIC, Anatomy3D: a3d.Anatomy3D, nerves };
});

function loadRig(): RigT {
  const b = readFileSync(new URL("../src/rig/body.rig.bin", import.meta.url));
  return new M.Rig(b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength) as ArrayBuffer);
}

test("the neck aims at world-space cameras from a moved, turned and scaled figure", () => {
  const rig = loadRig();
  const p = pose({ body: { turn: 47, tip: -19, x: 30, y: -21, z: -40 }, spine: { bend: 23, twist: -32 }, neck: { twist: 15, bend: -13 } });
  const parent = new THREE.Matrix4().compose(
    new THREE.Vector3(30, 10, -50),
    new THREE.Quaternion().setFromEuler(new THREE.Euler(0.3, -0.4, 0.2)),
    new THREE.Vector3(0.65, 0.65, 0.65),
  );
  rig.pose(p);
  const neck = rig.bone("neck"), head = rig.bone("head");
  const trunk = rig.W[rig.bones[neck].parent].clone();
  const target = (x: number, y: number, z: number) =>
    new THREE.Vector3(x, y, z).applyQuaternion(trunk).add(rig.P[neck]).applyMatrix4(parent);
  for (const camera of [target(48, 10, 33), target(55, -25, -65), target(80, 54, 35), target(20, 0, 90)]) {
    const aimed = aimNeck(rig, parent, camera);
    rig.pose({ ...p, neck: aimed });
    const forward = new THREE.Vector3(1, 0, 0).applyQuaternion(rig.S[head]).transformDirection(parent);
    const ray = camera.sub(rig.P[head].clone().applyMatrix4(parent));
    expect(THREE.MathUtils.radToDeg(forward.angleTo(ray))).toBeLessThan(3);
  }
  expect(aimNeck(rig, parent, target(-80, 5, 50)).twist).toBe(RANGE.neck.twist[0]);
  expect(aimNeck(rig, parent, target(-80, 5, -50)).twist).toBe(RANGE.neck.twist[1]);
  expect(aimNeck(rig, parent, target(2, 200, 0)).flex).toBe(RANGE.neck.flex[0]);
  expect(aimNeck(rig, parent, target(2, -200, 0)).flex).toBe(RANGE.neck.flex[1]);
});

/** the mesh's edges that only one quad has, as vertex pairs */
function openEdges(rig: RigT): [number, number][] {
  const count = new Map<number, number>();
  for (let f = 0; f < rig.nq; f++) {
    for (let j = 0; j < 4; j++) {
      const a = rig.quads[4 * f + j], b = rig.quads[4 * f + ((j + 1) % 4)];
      const k = Math.min(a, b) * 1048576 + Math.max(a, b);
      count.set(k, (count.get(k) ?? 0) + 1);
    }
  }
  return [...count].filter(([, c]) => c === 1).map(([k]) => [Math.floor(k / 1048576), k % 1048576]);
}

const at = (P: ArrayLike<number>, i: number) => new THREE.Vector3(P[3 * i], P[3 * i + 1], P[3 * i + 2]);
const maxMove = (A: ArrayLike<number>, B: ArrayLike<number>, ids: Iterable<number>) => {
  let m = 0;
  for (const i of ids) m = Math.max(m, at(A, i).distanceTo(at(B, i)));
  return m;
};

describe("the body", () => {
  test("its only open edges are the neck's rim", () => {
    const rig = loadRig(), open = openEdges(rig);
    expect(open.length).toBe(rig.rim.length);
    const rim = new Set(rig.rim);
    expect(open.every(([a, b]) => rim.has(a) && rim.has(b))).toBe(true);
  });

  test("unposed, both skinnings give the rest mesh back", () => {
    const rig = loadRig(), out = new Float32Array(3 * rig.n);
    for (const method of ["cor", "lbs"] as const) {
      rig.skin(out, method);
      for (let i = 0; i < out.length; i++) expect(Math.abs(out[i] - rig.rest[i])).toBeLessThan(1e-3);
    }
  });

  test("at anatomical zero the arms hang straight down and the legs stand under the hips", () => {
    const rig = loadRig();
    rig.pose(M.pose.neutral());
    const down = (from: string, to: string) => rig.P[rig.bone(to)].clone().sub(rig.P[rig.bone(from)]).normalize().y;
    for (const s of ["R", "L"]) {
      expect(down(`upperarm.${s}`, `forearm.${s}`)).toBeLessThan(-0.999);
      expect(down(`forearm.${s}`, `hand.${s}`)).toBeLessThan(-0.999);
      // seen from the front the hip, knee and ankle are in one vertical line
      const hip = rig.P[rig.bone(`thigh.${s}`)], ankle = rig.P[rig.bone(`foot.${s}`)];
      expect(Math.abs(ankle.z - hip.z)).toBeLessThan(0.05);
    }
  });
});

describe("the head on the body", () => {
  /** the voices' bodies: the head is fitted to each (a child's has fewer rows under its mouth) */
  const BODIES = ["male", "female", "child"] as const;
  const wear = (body: (typeof BODIES)[number] = "male") => {
    const rig = loadRig(), model = new M.VoiceModel(M.BODIES[body], 48000), head = M.head.wearHead(rig, model);
    return { rig, model, head };
  };
  /** the lips' cut: pairs of head points that lie together at rest (each upper lip point and its lower copy) */
  const lipPairs = (rig: RigT) => {
    const pairs: [number, number][] = [];
    for (let i = rig.bodyVertices; i < rig.n; i++) for (let j = i + 1; j < rig.n; j++) if (at(rig.rest, i).distanceTo(at(rig.rest, j)) < 1e-5) pairs.push([i, j]);
    return pairs;
  };
  /** the body posed and skinned, with the head drawn and its face moved for an articulation */
  const frame = (w: ReturnType<typeof wear>, p: import("../src/rig/pose.ts").Pose, a: import("../src/wasm/types.ts").HumanArtic) => {
    const { rig, head } = w, base = new Float32Array(3 * rig.n), out = new Float32Array(3 * rig.n);
    rig.pose(p);
    rig.skin(base);
    head.update(new THREE.PerspectiveCamera(), a, null, 1 / 60);
    head.face(base, out);
    return { base, out };
  };

  test.each(BODIES)("the skin closes over the head: the only open edges are the lips' cut (%s)", (body) => {
    const { rig } = wear(body), open = openEdges(rig), pairs = lipPairs(rig);
    expect(pairs.length).toBeGreaterThan(2);
    const cut = new Set(pairs.flat());
    // the cut runs between the mouth's corners, which both lips share: each edge has at least one cut point, none a body point
    expect(open.length).toBe(2 * (pairs.length + 1));
    expect(open.every(([a, b]) => a >= rig.bodyVertices && b >= rig.bodyVertices && (cut.has(a) || cut.has(b)))).toBe(true);
  });

  /** a point's distance from a polyline (flat xyz) carried by a matrix */
  const fromLine = (p: THREE.Vector3, line: Float32Array, m: THREE.Matrix4) => {
    const a = new THREE.Vector3(), b = new THREE.Vector3(), seg = new THREE.Line3(), q = new THREE.Vector3();
    let d = Infinity;
    for (let i = 0; i + 5 < line.length; i += 3) {
      seg.set(a.fromArray(line, i).applyMatrix4(m), b.fromArray(line, i + 3).applyMatrix4(m));
      d = Math.min(d, seg.closestPointToPoint(p, true, q).distanceTo(p));
    }
    return d;
  };

  /** a point's distance from a polyline of points */
  const fromPoints = (p: THREE.Vector3, pts: THREE.Vector3[]) => {
    const seg = new THREE.Line3(), q = new THREE.Vector3();
    let d = Infinity;
    for (let i = 0; i + 1 < pts.length; i++) d = Math.min(d, seg.set(pts[i], pts[i + 1]).closestPointToPoint(p, true, q).distanceTo(p));
    return d;
  };

  test.each(BODIES)("the lips' cut lies on the lips the head draws: together at rest; apart, narrow or wide, with the head turned (%s)", (body) => {
    const w = wear(body), { rig } = w, pairs = lipPairs(rig);
    const shut = frame(w, M.pose.neutral(), M.REST_ARTIC).out;
    for (const [u, l] of pairs) expect(at(shut, u).distanceTo(at(shut, l))).toBeLessThan(1e-3);
    // the cut's corners: its ends, which both lips share
    const cut = new Set(pairs.flat()), corners = [...new Set(openEdges(rig).flat())].filter((i) => !cut.has(i));
    expect(corners.length).toBe(2);
    // each lip's side of the cut, corner to corner (at rest the cut runs across z)
    const byZ = (ids: number[]) => ids.sort((i, j) => rig.rest[3 * i + 2] - rig.rest[3 * j + 2]);
    const sides = [byZ([...corners, ...pairs.map(([u]) => u)]), byZ([...corners, ...pairs.map(([, l]) => l)])];
    const turned = M.pose.neutral();
    turned.neck.twist = 40;
    turned.neck.flex = 20;
    for (const p of [M.pose.neutral(), turned]) {
      for (const lipWidth of [0, 1]) {
        const a = { ...M.REST_ARTIC, jaw: 1.8, lipAp: 1.8, lipWidth };
        const { out } = frame(w, p, a);
        const e = w.head.head.lipEdges(w.model, a), m = w.head.mount.matrix;
        // apart (the drawn lips' gap at the middle, in body cm)
        const mid = 3 * Math.floor(e.upper.length / 6);
        expect(new THREE.Vector3().fromArray(e.upper, mid).distanceTo(new THREE.Vector3().fromArray(e.lower, mid)) / w.head.s).toBeGreaterThan(0.5);
        for (const [u, l] of pairs) {
          expect(fromLine(at(out, u), e.upper, m)).toBeLessThan(0.01);
          expect(fromLine(at(out, l), e.lower, m)).toBeLessThan(0.01);
        }
        // the cut's ends are the mouth's corners, however wide it is
        const ends = [new THREE.Vector3().fromArray(e.upper, 0), new THREE.Vector3().fromArray(e.upper, e.upper.length - 3)].map((c) => c.applyMatrix4(m));
        for (const c of corners) expect(Math.min(...ends.map((x) => x.distanceTo(at(out, c))))).toBeLessThan(0.01);
        // and the drawn lips are near the cut's edges all along (straight between the grid's
        // columns, so within a fraction of a column's width of the curve)
        [e.upper, e.lower].forEach((line, k) => {
          const edge = sides[k].map((i) => at(out, i));
          for (let i = 0; i < line.length; i += 3) expect(fromPoints(new THREE.Vector3().fromArray(line, i).applyMatrix4(m), edge)).toBeLessThan(0.4);
        });
      }
    }
  });

  test.each(BODIES)("the head's quads don't fold, the mouth wide open or pursed with the head bent and turned (%s)", (body) => {
    const w = wear(body), { rig } = w, p = M.pose.neutral();
    p.neck.flex = 40;
    p.neck.twist = 60;
    for (const a of [{ ...M.REST_ARTIC, jaw: 2.4, lipAp: 2.2, lipWidth: 1 }, { ...M.REST_ARTIC, jaw: 2.4, lipAp: 2.2, lipWidth: 0.05, lipProt: 1.4 }]) {
      const { out } = frame(w, p, a);
      for (let f = 0; f < rig.nq; f++) {
        const q = [0, 1, 2, 3].map((j) => rig.quads[4 * f + j]);
        if (q.every((i) => i < rig.bodyVertices)) continue;
        // the two triangles the view draws (a b c, a c d) face the same way
        const [A, B, C, D] = q.map((i) => at(out, i));
        const n1 = new THREE.Vector3().crossVectors(B.clone().sub(A), C.clone().sub(A)), n2 = new THREE.Vector3().crossVectors(C.clone().sub(A), D.clone().sub(A));
        if (n1.length() < 1e-6 || n2.length() < 1e-6) continue;
        expect(n1.normalize().dot(n2.normalize())).toBeGreaterThan(0);
      }
    }
  });

  test.each(BODIES)("the skin round the jaw's angle doesn't fold under with the mouth wide open (%s)", (body) => {
    // (once the angle swung back over the skin behind it, and the mandible showed through)
    const a3 = new M.Anatomy3D(), model = new M.VoiceModel(M.BODIES[body], 48000), k = model.tract.scale;
    const sh = a3.headShape(model), NT = 90, ys: number[] = [];
    for (let y = sh.y0 + 0.2; y < 12 * k; y += 0.2) ys.push(y);
    const rest: number[] = [], ok: boolean[] = [];
    for (const y of ys) for (let j = 0; j <= NT; j++) {
      const p = a3.skinAt(model, y, (j / NT) * Math.PI);
      ok.push(!!p);
      rest.push(p?.x ?? 0, y, p?.z ?? 0);
    }
    const n = rest.length / 3, jaw = new Float32Array(n), out = new Float32Array(3 * n);
    for (let i = 0; i < n; i++) jaw[i] = a3.skinWeights(model, rest[3 * i], rest[3 * i + 1]).jaw;
    a3.skinNow(model, { ...M.REST_ARTIC, jaw: 2.4, lipAp: 2.2 }, rest, jaw, new Float32Array(n), out);
    const normal = (P: ArrayLike<number>, a: number, b: number, c: number) => {
      const u = [0, 1, 2].map((d) => P[3 * b + d] - P[3 * a + d]), v = [0, 1, 2].map((d) => P[3 * c + d] - P[3 * a + d]);
      return new THREE.Vector3(u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]);
    };
    let folded = 0;
    for (let r = 0; r + 1 < ys.length; r++) for (let j = 0; j < NT; j++) {
      const a = r * (NT + 1) + j, b = a + 1, c = a + NT + 2;
      // the angle and behind it, where the cheek's side meets the neck
      if (!ok[a] || !ok[b] || !ok[c] || rest[3 * a] > 1.5 * k) continue;
      const n0 = normal(rest, a, b, c), n1 = normal(out, a, b, c);
      if (n0.length() < 1e-6) continue;
      // turned over, or squeezed to nothing
      if (n1.dot(n0) <= 0 || n1.length() / n0.length() < 0.05) folded++;
    }
    expect(folded).toBe(0);
  });

  test.each(BODIES)("a default head's skin mesh turns none of its triangles over away from the mouth, and few under the lower lip: jaw and lips open, rounded, spread (%s)", (body) => {
    // (its jaw weight once followed height and depth alone: the skin under the chin folded over the
    // throat; round the mouth the skin now goes with the lips, Anatomy3D.skinPosed: its edge laid on
    // the lips' outline, the skin round it carried. Rounded and pushed forward (and a child's wide
    // open), a few slivers under the lower lip's middle, where the mesh's lip curls under its border,
    // still turn edge-on and over; held at what they are: MOUTH_FLIPS)
    const MOUTH_FLIPS: Record<string, number> = { male: 14, female: 6, child: 20 };
    const a3 = new M.Anatomy3D(), model = new M.VoiceModel(M.BODIES[body], 48000), R = M.REST_ARTIC;
    const base = a3.skinPosed(model, R), idx = base.idx;
    // (round the mouth: a triangle with a point the lips carry)
    const lips = new Set(base.lips), round = (t: number) => lips.has(idx[t]) || lips.has(idx[t + 1]) || lips.has(idx[t + 2]);
    const normal = (Q: ArrayLike<number>, t: number) => {
      const [a, b, c] = [idx[t], idx[t + 1], idx[t + 2]];
      const u = [0, 1, 2].map((d) => Q[3 * b + d] - Q[3 * a + d]), v = [0, 1, 2].map((d) => Q[3 * c + d] - Q[3 * a + d]);
      return new THREE.Vector3(u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]);
    };
    const arts = { half: { ...R, jaw: 1.2, lipAp: 1.0 }, wide: { ...R, jaw: 2.4, lipAp: 2.2 }, rounded: { ...R, jaw: 0.6, lipAp: 0.4, lipWidth: 0.05, lipProt: 1.4 }, spread: { ...R, jaw: 0.6, lipAp: 0.6, lipWidth: 1, lipProt: -0.2 }, wideRounded: { ...R, jaw: 2.4, lipAp: 2.2, lipWidth: 0.05, lipProt: 1.4 } };
    for (const [name, a] of Object.entries(arts)) {
      const { pos } = a3.skinPosed(model, a);
      let away = 0, mouth = 0;
      for (let t = 0; t < idx.length; t += 3) if (normal(pos, t).dot(normal(base.pos, t)) < 0) (round(t) ? mouth++ : away++);
      expect([name, away]).toEqual([name, 0]);
      expect(mouth).toBeLessThanOrEqual(MOUTH_FLIPS[body]);
    }
  });

  test("the default heads blend by the body's weights: all child is the child's head, whatever the female share", async () => {
    const hf = await import("../src/ui/render/headForm.ts");
    const of = (female: number, child: number) => {
      const m = new M.VoiceModel({ ...M.BODIES.child, female, child }, 48000);
      return hf.headFormFor(m)!.rings!;
    };
    const a = of(0, 1), b = of(1, 1);
    expect(b.r.length).toBe(a.r.length);
    let d = 0;
    a.r.forEach((row, i) => row.forEach((v, j) => (d = Math.max(d, Math.abs(v - b.r[i][j])))));
    expect(d).toBeLessThan(1e-6);
  });

  test("the default heads' nape runs from the neck up to the occiput without a ledge or a hump (the mesh's own nape stood ~2 cm behind the neck)", async () => {
    const hf = await import("../src/ui/render/headForm.ts");
    for (const body of ["male", "female", "child"] as const) {
      const m = new M.VoiceModel(M.BODIES[body], 48000), k = m.tract.scale, f = hf.headFormFor(m)!, g = f.rings!;
      // the back's midline, from the neck's column (its top, 3.5 cm over the glottis) to 5 cm under the eyes
      let prev = Infinity, steep = 0;
      for (let i = 0; i < g.r.length; i++) {
        const y = g.y0 + i * g.dy;
        if (y < 3.5 * k || y > f.eye[1] - 5 * k) continue;
        const x = g.cx - g.r[i][0];
        if (Number.isFinite(prev)) steep = Math.max(steep, (prev - x) / g.dy);
        // (going up it only goes back: no hump)
        expect(x, `${body} at ${y.toFixed(2)}`).toBeLessThanOrEqual(prev + 0.01 * k);
        prev = x;
      }
      // (and never more than 1 cm back per cm up: no ledge. The Human Base Meshes' heads stand 6 to 7
      // cm behind the neck's column, a woman's and a child's: their nape climbs to 0.82 and 0.96; the
      // old ledge was a near-flat step)
      expect(steep, body).toBeLessThan(1.0);
    }
  });

  test("every point's weights sum to 1 (a fitted neck once dropped a share)", () => {
    const { rig } = wear();
    for (let i = 0; i < rig.n; i++) {
      let sum = 0;
      for (let j = 0; j < rig.INF; j++) sum += rig.skinWeight[rig.INF * i + j];
      expect(Math.abs(sum - 1)).toBeLessThan(1e-5);
    }
  });

  test("the head reads its parent's transform as it is now (the features dim with the face turned away)", () => {
    const w = wear(), parent = new THREE.Group(), camera = new THREE.PerspectiveCamera();
    parent.add(w.head.mount);
    camera.position.set(400, 60, 0);
    w.rig.pose(M.pose.neutral());
    w.head.update(camera, M.REST_ARTIC, null, 0);
    const facing = w.head.head.drawing.features;
    // the body turned round under its parent since the last frame: the face is away from the camera now
    parent.rotation.y = Math.PI;
    w.head.update(camera, M.REST_ARTIC, null, 0);
    expect(facing).toBeCloseTo(w.head.look.features, 3);
    expect(w.head.head.drawing.features).toBeLessThan(0.2 * w.head.look.features);
  });

  test("the face's motion moves the face only: not the crown, not the rim (a mouth opening once dented the crown)", () => {
    const w = wear(), { rig } = w;
    const p = M.pose.neutral();
    p.neck.twist = 40;
    p.neck.flex = 20;
    const { base, out } = frame(w, p, { ...M.REST_ARTIC, jaw: 1.8, lipAp: 1.8 });
    // the crown: the head's points above its eyes
    let top = -Infinity;
    for (let i = rig.bodyVertices; i < rig.n; i++) top = Math.max(top, rig.rest[3 * i + 1]);
    const crown = [...Array(rig.n).keys()].filter((i) => i >= rig.bodyVertices && rig.rest[3 * i + 1] > top - 6);
    expect(crown.length).toBeGreaterThan(20);
    expect(maxMove(base, out, crown)).toBeLessThan(1e-4);
    expect(maxMove(base, out, rig.rim)).toBe(0);
    expect(maxMove(base, out, lipPairs(rig).map(([, l]) => l))).toBeGreaterThan(0.5);
  });

  test("a measured head (headForm.ts) is worn by the male body only, closes like the template's, and its lips' cut holds through the mouth's moves", async () => {
    const hf = await import("../src/ui/render/headForm.ts");
    // a made-up head: the template's outline with a longer back, a higher vault and a wider face
    const T: [number, number][] = [[-4.6, 5.6], [0, 5.7], [4, 6.2], [8, 7.6], [12, 8.2], [16, 8.0], [20, 7.0], [23, 2.0]];
    const form = {
      version: 1,
      neckFront: [[2.6, -4.6], [2.7, -1.5], [2.9, 0.4], [3.4, 1.7], [5.5, 3.0], [7.3, 3.4], [7.9, 4.6], [6.61, 5.6]],
      face: [[6.86, 10.4], [7.05, 10.6], [7.75, 10.78], [8.75, 11.05], [9.25, 11.65], [8.95, 12.6], [8.35, 13.9], [7.7, 15.0], [7.95, 16.1], [7.9, 18.1], [6.9, 20.5]],
      cranium: [[3.0, 23.3], [-2.6, 23.1], [-8.0, 19.8], [-10.0, 15.4], [-10.2, 12.2], [-10.4, 9.5], [-10.0, 6.0], [-9.6, 2.0], [-9.4, -4.6]],
      width: T, widest: [[-4.6, 0.5], [10, 0.45], [23, 0.5]], plane: [[3.4, 7.0], [10, 7.6], [16.1, 7.4]],
      pf: [[-4.6, 2.2], [12, 2.5], [23, 2.2]], pb: [[-4.6, 2.0], [12, 2.3], [23, 2.1]], eye: [6.5, 15.4], grow: [0.2, 0.04, 0.1],
    };
    expect(hf.parseHeadForm(JSON.stringify({ ...form, version: 2 }))).toBeNull();
    expect(hf.parseHeadForm(JSON.stringify({ ...form, width: [[0, 5], [0, 6]] }))).toBeNull();
    expect(hf.parseHeadForm(JSON.stringify({ ...form, cranium: [...form.cranium].reverse() }))).toBeNull();
    // one that wouldn't meet the lips, a neck too short for the mouth's rows, a face plane behind the head
    expect(hf.parseHeadForm(JSON.stringify({ ...form, neckFront: form.neckFront.map(([x, y]) => [x, y + 2]) }))).toBeNull();
    expect(hf.parseHeadForm(JSON.stringify({ ...form, cranium: form.cranium.map(([x, y]) => [x, Math.max(y, 1)]) }))).toBeNull();
    expect(hf.parseHeadForm(JSON.stringify({ ...form, plane: [[3.4, -20], [16.1, -20]] }))).toBeNull();
    const parsed = hf.parseHeadForm(JSON.stringify(form));
    expect(parsed).not.toBeNull();
    const plain = { male: wear("male").rig.rest.slice(), female: wear("female").rig.rest.slice() };
    hf.setHeadForm(parsed);
    try {
      // the female head isn't touched; the male one is
      expect(wear("female").rig.rest).toEqual(plain.female);
      const w = wear("male"), { rig } = w;
      expect(rig.rest).not.toEqual(plain.male);
      for (let i = 0; i < rig.rest.length; i++) expect(Number.isFinite(rig.rest[i])).toBe(true);
      // closed as the template's: the only open edges are the lips' cut
      const open = openEdges(rig), pairs = lipPairs(rig), cut = new Set(pairs.flat());
      expect(pairs.length).toBeGreaterThan(2);
      expect(open.length).toBe(2 * (pairs.length + 1));
      expect(open.every(([a, b]) => cut.has(a) || cut.has(b))).toBe(true);
      // closed, wide open, rounded and pushed forward, spread: the lips part only as far as the mouth opens
      let top = -Infinity;
      for (let i = rig.bodyVertices; i < rig.n; i++) top = Math.max(top, rig.rest[3 * i + 1]);
      const crown = [...Array(rig.n).keys()].filter((i) => i >= rig.bodyVertices && rig.rest[3 * i + 1] > top - 6);
      for (const a of [{ jaw: 0, lipAp: 0 }, { jaw: 2.2, lipAp: 2.4 }, { jaw: 0.4, lipAp: 0.3, lipProt: 1, lipWidth: -1 }, { jaw: 0.6, lipAp: 0.8, lipWidth: 1 }]) {
        const { base, out } = frame(w, M.pose.neutral(), { ...M.REST_ARTIC, ...a });
        for (let i = 0; i < out.length; i++) expect(Number.isFinite(out[i])).toBe(true);
        expect(maxMove(base, out, crown)).toBeLessThan(1e-4);
        const gap = Math.max(...pairs.map(([u, l]) => Math.hypot(out[3 * u] - out[3 * l], out[3 * u + 1] - out[3 * l + 1], out[3 * u + 2] - out[3 * l + 2])));
        expect(gap).toBeLessThan(a.lipAp + a.jaw + 1.5);
        // and they do part when the mouth opens (a cut laid on one lip only would stay shut)
        if (a.lipAp > 1) expect(gap).toBeGreaterThan(1);
      }
    } finally {
      hf.setHeadForm(null);
    }
    expect(wear("male").rig.rest).toEqual(plain.male);
  });

  test("a measured skin (headForm.ts version 2: rings by height and a warp) is worn the same way: closed, its lips' cut holding", async () => {
    const hf = await import("../src/ui/render/headForm.ts");
    // a made-up measured head: elliptic rings between a front and a back outline, polar about cx
    const front: [number, number][] = [[-4.6, 3.0], [0, 3.6], [3, 6.0], [5.6, 6.6], [8, 6.9], [10.4, 6.9], [11.6, 9.0], [13.5, 8.0], [17, 7.6], [20.5, 5.0], [22.5, 1.5]];
    const back: [number, number][] = [[-4.6, -9.0], [6, -9.6], [12, -10.6], [17, -9.8], [20.5, -7.0], [22.5, -2.5]];
    const half: [number, number][] = [[-4.6, 5.4], [4, 6.0], [10, 7.2], [16, 7.6], [20.5, 6.2], [22.5, 2.5]];
    const at = (t: [number, number][], y: number) => {
      if (y <= t[0][0]) return t[0][1];
      for (let i = 1; i < t.length; i++) if (y <= t[i][0]) return t[i - 1][1] + ((t[i][1] - t[i - 1][1]) * (y - t[i - 1][0])) / (t[i][0] - t[i - 1][0]);
      return t[t.length - 1][1];
    };
    const NA = 49, cx = -1.5, y0 = -4.6, dy = 0.5, r: number[][] = [];
    for (let y = y0; y <= 22.5 + 1e-9; y += dy) {
      const F = at(front, y), B = at(back, y), b = at(half, y), xm = (F + B) / 2, a = (F - B) / 2, row: number[] = [];
      for (let j = 0; j < NA; j++) {
        // the ray from (cx, 0) at angle phi (0 back, pi front) to the ellipse
        const phi = (j / (NA - 1)) * Math.PI, dx = -Math.cos(phi), dz = Math.sin(phi), ox = cx - xm;
        const A = (dx / a) ** 2 + (dz / b) ** 2, Bq = (2 * ox * dx) / a ** 2, Cq = (ox / a) ** 2 - 1;
        row.push(+((-Bq + Math.sqrt(Bq * Bq - 4 * A * Cq)) / (2 * A)).toFixed(4));
      }
      r.push(row);
    }
    const outline = (t: [number, number][], from: number, to: number) => {
      const o: [number, number][] = [];
      for (let y = from; y <= to + 1e-9; y += 0.5) o.push([at(t, y), y]);
      return o;
    };
    const form = {
      version: 2,
      neckFront: [...outline(front, -4.6, 5.0), [6.61, 5.6]], face: [[6.86, 10.4], ...outline(front, 10.9, 22.5)], cranium: outline(back, -4.6, 22.5).reverse(),
      width: half, widest: [[-4.6, 0.5], [23, 0.5]], plane: [[3.4, 6.0], [16.1, 7.0]], pf: [[-4.6, 2.2], [23, 2.2]], pb: [[-4.6, 2.2], [23, 2.2]],
      eye: [5.2, 15.0], eyeZ: 3.0, grow: [0, 0, 0],
      rings: { y0, dy, cx, r, bare: {} },
      warp: { centers: [[0, 0], [1, 0], [0, 1]], w: [[0, 0], [0, 0], [0, 0]], a: [[0, 0], [1, 0], [0, 1]] },
    };
    const parsed = hf.parseHeadForm(JSON.stringify(form));
    expect(parsed?.version).toBe(2);
    expect(hf.parseHeadForm(JSON.stringify({ ...form, rings: { ...form.rings, r: r.map((row, i) => (i === 3 ? row.slice(1) : row)) } }))).toBeNull();
    const plain = wear("male").rig.rest.slice();
    hf.setHeadForm(parsed);
    try {
      const w = wear("male"), { rig } = w;
      expect(rig.rest).not.toEqual(plain);
      for (let i = 0; i < rig.rest.length; i++) expect(Number.isFinite(rig.rest[i])).toBe(true);
      const open = openEdges(rig), pairs = lipPairs(rig), cut = new Set(pairs.flat());
      expect(pairs.length).toBeGreaterThan(2);
      expect(open.length).toBe(2 * (pairs.length + 1));
      expect(open.every(([a, b]) => cut.has(a) || cut.has(b))).toBe(true);
      for (const a of [{ jaw: 0, lipAp: 0 }, { jaw: 2.2, lipAp: 2.4 }, { jaw: 0.4, lipAp: 0.3, lipProt: 1, lipWidth: -1 }]) {
        const { out } = frame(w, M.pose.neutral(), { ...M.REST_ARTIC, ...a });
        for (let i = 0; i < out.length; i++) expect(Number.isFinite(out[i])).toBe(true);
        const gap = Math.max(...pairs.map(([u, l]) => Math.hypot(out[3 * u] - out[3 * l], out[3 * u + 1] - out[3 * l + 1], out[3 * u + 2] - out[3 * l + 2])));
        expect(gap).toBeLessThan(a.lipAp + a.jaw + 1.5);
        if (a.lipAp > 1) expect(gap).toBeGreaterThan(1);
      }
    } finally {
      hf.setHeadForm(null);
    }
  });

  test("the words at a worn head's mouth are sized by the head's scale on screen whichever way the body faces (the camera's right was added in the head's frame: faced along the stage's z, it measured next to nothing)", () => {
    const rig = loadRig(), model = new M.VoiceModel(M.BODIES.male, 48000), head = M.head.wearHead(rig, model);
    head.resize(900, 900);
    const camera = new THREE.PerspectiveCamera(30, 1, 5, 5000), frame = model.frame(M.REST_ARTIC);
    /** px per cm at the lips, 150 cm in front of the face with the body turned this far */
    const pxPerCm = (turn: number) => {
      rig.pose(M.pose.pose({ body: { turn } }));
      head.update(camera, M.REST_ARTIC, null, 0);
      const g = head.head.headGroup.matrixWorld, mouth = new THREE.Vector3(8, 8, 0).applyMatrix4(g);
      camera.position.copy(mouth).add(new THREE.Vector3(1, 0, 0).transformDirection(g).multiplyScalar(150));
      camera.lookAt(mouth);
      camera.updateMatrixWorld(true);
      head.update(camera, M.REST_ARTIC, null, 0);
      return head.head.faceView(model, frame, M.REST_ARTIC, camera).pxPerCm;
    };
    const ahead = pxPerCm(0);
    expect(ahead).toBeGreaterThan(2);
    for (const turn of [90, -90, 45]) expect(pxPerCm(turn) / ahead).toBeCloseTo(1, 2);
  });
});

/**
 * The rig's own skeleton as a BVH file, as another tool would write it: bound at `bind`, then
 * posed through `frames` (half a second apart), turned `yaw`° about the vertical and measured in
 * `unit`s per cm, standing on the file's floor (y = 0) with its root's OFFSET at 0 as BVHs have;
 * without the `leave` joints (their parents end there).
 */
function toBVH(rig: RigT, bind: Pose, frames: Pose[], yaw: number, unit: number, leave: string[] = []): string {
  const G = new THREE.Quaternion().setFromAxisAngle(new THREE.Vector3(0, 1, 0), (yaw * Math.PI) / 180), Gi = G.clone().invert();
  const joints = rig.bones.map((_, i) => i).filter((i) => !rig.bones[i].helper && !leave.includes(rig.bones[i].name));
  const kids = (i: number) => joints.filter((j) => rig.bones[j].parent === i);
  rig.pose(bind);
  const Pb = rig.P.map((p) => p.clone()), Wb = rig.W.map((q) => q.clone().invert()), Sb = rig.S.map((q) => q.clone());
  const floor = Math.min(...rig.P.map((p) => p.y));
  const file = (v: THREE.Vector3) => v.clone().applyQuaternion(G).multiplyScalar(unit);
  const lines = ["HIERARCHY"], order: number[] = [];
  const write = (i: number, pad: string) => {
    order.push(i);
    const par = rig.bones[i].parent, o = par < 0 ? new THREE.Vector3() : file(Pb[i].clone().sub(Pb[par]));
    lines.push(`${pad}${par < 0 ? "ROOT" : "JOINT"} ${rig.bones[i].name.replace(".", "_")}`, `${pad}{`, `${pad}  OFFSET ${o.x} ${o.y} ${o.z}`);
    lines.push(`${pad}  CHANNELS ${par < 0 ? "6 Xposition Yposition Zposition " : "3 "}Zrotation Xrotation Yrotation`);
    for (const j of kids(i)) write(j, pad + "  ");
    if (!kids(i).length) {
      const t = file(new THREE.Vector3().fromArray(rig.bones[i].tail).sub(rig.H[i]).applyQuaternion(Sb[i]));
      lines.push(`${pad}  End Site`, `${pad}  {`, `${pad}    OFFSET ${t.x} ${t.y} ${t.z}`, `${pad}  }`);
    }
    lines.push(`${pad}}`);
  };
  write(0, "");
  lines.push("MOTION", `Frames: ${frames.length}`, "Frame Time: 0.5");
  for (const f of frames) {
    rig.pose(f);
    const R = rig.W.map((w, i) => G.clone().multiply(w).multiply(Wb[i]).multiply(Gi));
    const vals: number[] = [];
    for (const i of order) {
      const par = rig.bones[i].parent;
      if (par < 0) vals.push(...file(rig.P[0].clone().sub(new THREE.Vector3(0, floor, 0))).toArray());
      const e = new THREE.Euler().setFromQuaternion(par < 0 ? R[i] : R[par].clone().invert().multiply(R[i]), "ZXY");
      vals.push(...[e.z, e.x, e.y].map((a) => (a * 180) / Math.PI));
    }
    lines.push(vals.join(" "));
  }
  return lines.join("\n");
}
const buffer = (text: string) => new TextEncoder().encode(text).buffer as ArrayBuffer;
/** how far (degrees) the hands of `b` are turned from `a`'s */
const handsApart = (a: RigT, b: RigT) => Math.max(...["hand.L", "hand.R"].map((h) => (a.S[a.bone(h)].angleTo(b.S[b.bone(h)]) * 180) / Math.PI));
/** the farthest any joint of `b` is from `a`'s, measured from each one's root (or not) */
function jointsApart(a: RigT, b: RigT, fromRoot: boolean): { cm: number; at: string } {
  let cm = 0, at = "";
  a.bones.forEach((bone, i) => {
    if (bone.helper) return;
    const d = fromRoot ? a.P[i].clone().sub(a.P[0]).distanceTo(b.P[i].clone().sub(b.P[0])) : a.P[i].distanceTo(b.P[i]);
    if (!(d <= cm)) [cm, at] = [Number.isNaN(d) ? Infinity : d, bone.name];
  });
  return { cm, at };
}

/**
 * A small skeleton as other tools make them: Mixamo's names, a T pose (palms down), y up, facing
 * +z, in metres. `change` can add to it or move it before it's used.
 */
function mixamo(change?: (b: Record<string, THREE.Bone>) => void): Record<string, THREE.Bone> {
  const b: Record<string, THREE.Bone> = {};
  const bone = (name: string, parent: string | null, x: number, y: number, z: number) => {
    const o = (b[name] = new THREE.Bone());
    o.name = name;
    o.position.set(x, y, z);
    if (parent) b[parent].add(o);
  };
  bone("Hips", null, 0, 1, 0);
  bone("Spine", "Hips", 0, 0.1, 0);
  bone("Chest", "Spine", 0, 0.2, 0);
  bone("Neck", "Chest", 0, 0.2, 0);
  bone("Head", "Neck", 0, 0.1, 0);
  bone("HeadTop_End", "Head", 0, 0.18, 0);
  for (const [s, x] of [["Left", 1], ["Right", -1]] as const) {
    bone(`${s}Shoulder`, "Chest", 0.05 * x, 0.15, 0);
    bone(`${s}Arm`, `${s}Shoulder`, 0.12 * x, 0, 0);
    bone(`${s}ForeArm`, `${s}Arm`, 0.27 * x, 0, 0);
    bone(`${s}Hand`, `${s}ForeArm`, 0.27 * x, 0, 0);
    bone(`${s}HandMiddle1`, `${s}Hand`, 0.1 * x, 0, 0);
    bone(`${s}HandPinky1`, `${s}Hand`, 0.09 * x, 0, -0.03);
    bone(`${s}UpLeg`, "Hips", 0.09 * x, -0.05, 0);
    bone(`${s}Leg`, `${s}UpLeg`, 0, -0.45, 0);
    bone(`${s}Foot`, `${s}Leg`, 0, -0.42, 0);
    bone(`${s}ToeBase`, `${s}Foot`, 0, -0.06, 0.12);
  }
  change?.(b);
  return b;
}
/** a clip turning bones (by name) about an axis, through angles (degrees), a key every 0.05 s */
function turning(turns: Record<string, { axis: [number, number, number]; degrees: number[] }>): THREE.AnimationClip {
  return new THREE.AnimationClip("turning", -1, Object.entries(turns).map(([name, { axis, degrees }]) => new THREE.QuaternionKeyframeTrack(
    `${name}.quaternion`, degrees.map((_, i) => 0.05 * i),
    degrees.flatMap((d) => new THREE.Quaternion().setFromAxisAngle(new THREE.Vector3(...axis), (d * Math.PI) / 180).toArray()),
  )));
}
/** how far (degrees) a rig bone points from the source's bone (its joint to the next one's), in the rig's frame */
function aimedApart(motion: InstanceType<Mods["motion"]["Motion"]>, bone: string, next: string, from: THREE.Object3D, to: THREE.Object3D): number {
  const r = motion.rig, p = (o: THREE.Object3D) => o.getWorldPosition(new THREE.Vector3());
  const want = p(to).sub(p(from)).applyQuaternion(motion.C).normalize();
  return (r.P[r.bone(next)].clone().sub(r.P[r.bone(bone)]).normalize().angleTo(want) * 180) / Math.PI;
}

describe("motion from other tools", () => {
  test("bones are matched by name across tools' conventions; twist bones, fingers and end sites aren't", () => {
    const cases: Record<string, string | null> = {
      // Mixamo (FBX and glTF, as three.js's loaders name them), CMU and DAZ BVHs
      "mixamorig:LeftArm": "upperarm.L", mixamorigRightForeArm: "forearm.R", mixamorig1LeftUpLeg: "thigh.L", mixamorigLeftShoulder: "clavicle.L",
      mixamorigRightToeBase: "toes.R", mixamorigHead: "head", mixamorigLeftHandIndex1: null, mixamorigLeftToe_End: null, mixamorigHeadTop_End: null,
      LeftLeg: "shin.L", RightFoot: "foot.R", LHipJoint: null, LeftFingerBase: null, lShldr: "upperarm.L", rCollar: "clavicle.R", rShin: "shin.R", lButtock: null, head: "head",
      // VRM and VRoid, Unreal, Rigify, 3ds Max Biped, and the rig's own
      leftUpperArm: "upperarm.L", rightLowerLeg: "shin.R", J_Bip_L_UpperArm: "upperarm.L", J_Bip_C_Head: "head", J_Bip_R_ToeBase: "toes.R",
      upperarm_l: "upperarm.L", calf_r: "shin.R", ball_l: "toes.L", upperarm_twist_01_l: null, "DEF-upper_arm.L": "upperarm.L", "DEF-upper_armL": "upperarm.L",
      "DEF-upper_arm.L.001": null, "Bip01 L Thigh": "thigh.L", "Bip01 R Calf": "shin.R", "Bip01 L Toe0": "toes.L",
      "forearm.R": "forearm.R", "upperarm2.R": null, "shoulderHelper.L": null, "pelvis.R": null,
    };
    for (const [name, want] of Object.entries(cases)) expect([name, M.motion.rigName(name)]).toEqual([name, want]);
  });

  test("the rig's own poses come back through a BVH, whatever its bind, facing and units", async () => {
    const { PRESETS } = M.pose, names = Object.keys(PRESETS);
    // the clip comes back round to neutral, so its last pose isn't the loop's wrap
    const frames = [...names.map((n) => PRESETS[n]), PRESETS.neutral];
    for (const [bind, yaw, unit] of [["neutral", 90, 1 / 2.54], ["T pose", -30, 0.01]] as const) {
      const src = loadRig(), dst = loadRig();
      // the source's thigh twists about the thigh: the rig's own posing twists it about the
      // vertical, a few degrees off, which bends its second half off the line
      src.settings.thighTwist = 1;
      const motion = await M.motion.Motion.load(dst, buffer(toBVH(src, PRESETS[bind], frames, yaw, unit)), "rig.bvh");
      names.forEach((name, k) => {
        src.pose(PRESETS[name]);
        motion.pose(0.5 * k);
        expect([bind, name, jointsApart(src, dst, true).cm < 0.1, handsApart(src, dst) < 0.5]).toEqual([bind, name, true, true]);
      });
    }
  });

  test("a skeleton without toes, or with a clip of one frame, still plays; seeking goes anywhere in any order", async () => {
    const { PRESETS } = M.pose, names = ["run", "lotus", "twist & look", "wrists"];
    const src = loadRig(), dst = loadRig();
    src.settings.thighTwist = 1;
    const motion = await M.motion.Motion.load(dst, buffer(toBVH(src, PRESETS.neutral, [...names.map((n) => PRESETS[n]), PRESETS.neutral], 0, 1, ["toes.L", "toes.R"])), "rig.bvh");
    expect(motion.bones["toes.L"]).toBeUndefined();
    // [time in frames, the frame it shows]: past the end (2 s) it loops
    for (const [k, shows] of [[3, 3], [0, 0], [2, 2], [1, 1], [6, 2]]) {
      src.pose(PRESETS[names[shows]]);
      motion.pose(0.5 * k);
      expect(jointsApart(src, dst, true).cm).toBeLessThan(0.1);
    }
    const ref = loadRig(), still = await M.motion.Motion.load(loadRig(), buffer(toBVH(loadRig(), PRESETS.neutral, [PRESETS.run], 0, 1)), "rig.bvh");
    expect(still.duration).toBe(0);
    still.pose(3.7);
    ref.pose(PRESETS.run);
    expect(jointsApart(ref, still.rig, true).cm).toBeLessThan(0.1);
  });

  test("standing on its floor, the source's hips put the rig's where they'd stand", async () => {
    const { PRESETS } = M.pose, frames = ["neutral", "T pose", "arms forward", "flex biceps", "neutral"].map((n) => PRESETS[n]);
    const src = loadRig(), dst = loadRig();
    src.settings.thighTwist = 1;
    const motion = await M.motion.Motion.load(dst, buffer(toBVH(src, PRESETS["T pose"], frames, 45, 1)), "rig.bvh");
    frames.forEach((f, k) => {
      src.pose(f);
      motion.pose(0.5 * k);
      expect(jointsApart(src, dst, false).cm).toBeLessThan(0.1);
    });
  });

  test("an explicit map wins; of two bones that could be one of the rig's, the one the clip moves", () => {
    const { Motion } = M.motion;
    const withControl = () => mixamo((b) => {
      // a control bone that also reads as the left upper arm
      b.upperarm_L = new THREE.Bone();
      b.upperarm_L.name = "upperarm_L";
      b.Hips.add(b.upperarm_L);
    });
    const raise = { axis: [0, 0, 1] as [number, number, number], degrees: [0, 45] };
    let b = withControl();
    expect(new Motion(loadRig(), b.Hips, turning({ LeftArm: raise })).bones["upperarm.L"]).toBe("LeftArm");
    b = withControl();
    expect(() => new Motion(loadRig(), b.Hips, turning({ LeftArm: raise, upperarm_L: raise }))).toThrow(/could be/);
    b = withControl();
    expect(new Motion(loadRig(), b.Hips, turning({ LeftArm: raise, upperarm_L: raise }), { map: { LeftArm: "upperarm.L" } }).bones["upperarm.L"]).toBe("LeftArm");
  });

  test("a pivot between the chest and a shoulder is fine; an unevenly scaled or unstanding source is refused", () => {
    const { Motion } = M.motion;
    const b = mixamo((b) => {
      const pivot = new THREE.Bone();
      pivot.name = "ShoulderPivot";
      b.Chest.add(pivot);
      pivot.add(b.LeftShoulder);
    });
    const motion = new Motion(loadRig(), b.Hips, turning({ LeftArm: { axis: [0, 1, 0], degrees: [0, 90] }, LeftForeArm: { axis: [0, 0, 1], degrees: [0, 60] } }));
    motion.pose(0.05);
    expect(aimedApart(motion, "upperarm.L", "forearm.L", b.LeftArm, b.LeftForeArm)).toBeLessThan(0.1);
    expect(aimedApart(motion, "forearm.L", "hand.L", b.LeftForeArm, b.LeftHand)).toBeLessThan(0.1);
    const squashed = mixamo((b) => b.Chest.scale.set(1, 2, 1));
    expect(() => new Motion(loadRig(), squashed.Hips, turning({ LeftArm: { axis: [0, 1, 0], degrees: [0, 90] } }))).toThrow(/unevenly/);
    // sitting: the knees forward, the feet as high as the hips
    const seated = mixamo((b) => {
      for (const s of ["Left", "Right"]) b[`${s}Leg`].position.set(0, 0, 0.45);
      for (const s of ["Left", "Right"]) b[`${s}Foot`].position.set(0, 0, 0.42);
    });
    expect(() => new Motion(loadRig(), seated.Hips, turning({ LeftArm: { axis: [0, 1, 0], degrees: [0, 90] } }))).toThrow(/standing/);
  });

  test("the forearm doesn't snap as the wrist turns through half a turn", () => {
    const b = mixamo(), rig = loadRig();
    const motion = new M.motion.Motion(rig, b.Hips, turning({ LeftHand: { axis: [1, 0, 0], degrees: Array.from({ length: 41 }, (_, i) => 160 + i) } }));
    const bones = ["forearm.L", "forearm2.L", "hand.L"].map((n) => rig.bone(n));
    let last: THREE.Quaternion[] | null = null, most = 0;
    for (let t = 0; t <= 2; t += 0.01) {
      motion.pose(t);
      const now = bones.map((i) => rig.W[i].clone());
      if (last) most = Math.max(most, ...now.map((q, k) => (q.angleTo(last![k]) * 180) / Math.PI));
      last = now;
    }
    // the wrist turns 0.2° a step
    expect(most).toBeLessThan(2);
  });

  test("the source can be put anywhere in a scene, by its parent", async () => {
    const { PRESETS } = M.pose, frames = ["neutral", "run", "neutral"].map((n) => PRESETS[n]);
    const src = loadRig(), dst = loadRig(), still = loadRig();
    const text = toBVH(src, PRESETS.neutral, frames, 0, 1);
    const moved = await M.motion.Motion.load(dst, buffer(text), "rig.bvh");
    const motion = await M.motion.Motion.load(still, buffer(text), "rig.bvh");
    const parent = new THREE.Group();
    parent.position.set(30, -20, 5);
    parent.quaternion.setFromEuler(new THREE.Euler(0.3, 1.2, -0.2));
    parent.scale.setScalar(2.5);
    parent.add(moved.root);
    parent.updateMatrixWorld(true);
    moved.pose(0.5);
    motion.pose(0.5);
    expect(jointsApart(dst, still, false).cm).toBeLessThan(0.01);
  });
});

describe("the nerve x-ray", () => {
  test("its nerves follow every pose without one pulled across the body (a hanging hand's once bound to the thigh beside it)", () => {
    const rig = loadRig(), head = M.head.wearHead(rig, new M.VoiceModel(M.BODIES.male, 48000));
    const nerves = new M.nerves.Nerves(rig, head), camera = new THREE.PerspectiveCamera();
    // each fibre's gaps between its control points, at the neutral pose it was built in
    const gaps = nerves.fibres.map((f) => f.p.slice(1).map((p, i) => p.distanceTo(f.p[i])));
    const pulled: string[] = [];
    for (const [name, pose] of Object.entries(M.pose.PRESETS)) {
      rig.pose(pose);
      head.update(camera, M.REST_ARTIC, null, 0);
      nerves.pose();
      nerves.fibres.forEach((f, i) => {
        f.p.forEach((p, j) => {
          if (![p.x, p.y, p.z].every(Number.isFinite)) pulled.push(`${name}: fibre ${i} point ${j} isn't finite`);
          const was = gaps[i][j - 1], now = j ? p.distanceTo(f.p[j - 1]) : 0;
          if (j && now > Math.max(2.5 * was, was + 6)) pulled.push(`${name}: fibre ${i} (kind ${f.kind}) gap ${j}: ${was.toFixed(1)} → ${now.toFixed(1)} cm at y ${p.y.toFixed(0)}`);
        });
      });
    }
    expect(pulled).toEqual([]);
  });

  test("where nerves meet they stay met in every pose, and a twig stays on its nerve as drawn (a plexus once came apart at the armpit by 11 cm, a twig off its curve by 1.5 cm)", () => {
    const rig = loadRig(), head = M.head.wearHead(rig, new M.VoiceModel(M.BODIES.male, 48000));
    const nerves = new M.nerves.Nerves(rig, head), camera = new THREE.PerspectiveCamera();
    // the points that are one place at the neutral pose the nerves were built in
    const groups = new Map<string, THREE.Vector3[]>();
    for (const f of nerves.fibres) {
      for (const p of f.p) {
        const k = [p.x, p.y, p.z].map((c) => Math.round(c * 100)).join();
        groups.set(k, [...(groups.get(k) ?? []), p]);
      }
    }
    const joins = [...groups.values()].filter((g) => g.length > 1);
    expect(joins.length).toBeGreaterThan(100);
    /** how far a point is off a polyline */
    const off = (q: THREE.Vector3, line: THREE.Vector3[]) => Math.min(...line.slice(1).map((b, i) => new THREE.Line3(line[i], b).closestPointToPoint(q, true, new THREE.Vector3()).distanceTo(q)));
    const apart: string[] = [];
    for (const [name, pose] of Object.entries(M.pose.PRESETS)) {
      rig.pose(pose);
      head.update(camera, M.REST_ARTIC, null, 0);
      nerves.pose();
      for (const g of joins) {
        const d = Math.max(...g.map((p) => p.distanceTo(g[0])));
        if (d > 0.05) apart.push(`${name}: a junction at y ${g[0].y.toFixed(0)} came ${d.toFixed(2)} cm apart`);
      }
      // against the line its nerve is drawn along (a curve through its points, not the straight line between them)
      for (const f of nerves.fibres) {
        if (!f.twig?.first) continue;
        const d = off(f.p[0], M.nerves.drawnLine(f.twig.of));
        if (d > 0.01) apart.push(`${name}: a twig ${d.toFixed(2)} cm off its nerve as drawn`);
      }
    }
    expect(apart).toEqual([]);
  });

  test("the x-ray's depth colours don't jump as the camera comes in (the range once switched from the body's to the head's at 150 cm)", () => {
    const rig = loadRig(), head = M.head.wearHead(rig, new M.VoiceModel(M.BODIES.male, 48000));
    const view = new M.nerves.NerveView(new M.nerves.Nerves(rig, head)), camera = new THREE.PerspectiveCamera(30, 1, 5, 5000);
    const U = view.mat.uniforms, target = new THREE.Vector3(1, 12, 0).applyMatrix4(head.mount.matrix);
    // straight in at the face, 1 cm at a time, from the whole body to close up
    let last: [number, number] | null = null, worst = 0;
    for (let d = 400; d >= 40; d--) {
      camera.position.copy(target).add(new THREE.Vector3(d, 0.1 * d, 0.45 * d).normalize().multiplyScalar(d));
      camera.lookAt(target);
      camera.updateMatrixWorld(true);
      view.update(camera, M.REST_ARTIC, null, 0, 900);
      const now: [number, number] = [U.uNear.value, U.uFar.value];
      // how far the range's ends move against its width: a sudden shift recolours everything
      if (last) worst = Math.max(worst, ...now.map((v, i) => Math.abs(v - last![i]) / (now[1] - now[0])));
      else {
        // far off, the body's range: the hips ± 30 cm
        const hips = -rig.P[0].clone().applyMatrix4(camera.matrixWorldInverse).z;
        expect((now[0] + now[1]) / 2).toBeCloseTo(hips, 3);
        expect(now[1] - now[0]).toBeCloseTo(60, 3);
      }
      last = now;
    }
    expect(worst).toBeLessThan(0.05);
    // close up, the head's: ± 14 cm
    expect(last![1] - last![0]).toBeCloseTo(28, 3);
  });

  test("the by-function look is calmed from the torso view in, not only at the head (its arms and cord washed out white there)", () => {
    const rig = loadRig(), head = M.head.wearHead(rig, new M.VoiceModel(M.BODIES.male, 48000));
    const view = new M.nerves.NerveView(new M.nerves.Nerves(rig, head)), camera = new THREE.PerspectiveCamera(30, 1, 5, 5000);
    const target = new THREE.Vector3(1, 12, 0).applyMatrix4(head.mount.matrix);
    /** how calmed it is with the head at this many px per cm on a 900 px canvas */
    const close = (look: "function" | "xray", pxPerCm: number) => {
      view.look = look;
      const d = 900 / (2 * pxPerCm * Math.tan((15 * Math.PI) / 180));
      camera.position.copy(target).add(new THREE.Vector3(1, 0.1, 0.45).normalize().multiplyScalar(d));
      camera.lookAt(target);
      camera.updateMatrixWorld(true);
      view.update(camera, M.REST_ARTIC, null, 0, 900);
      // what the look is drawn with follows it
      expect(view.mat.uniforms.uBright.value).toBeCloseTo(1 - 0.35 * view.close, 6);
      return view.close;
    };
    // the playground's body, torso and head views on a 900 px canvas: about 3.5, 8.6 and 16
    expect(close("function", 3.5)).toBe(0);
    expect(close("function", 8.6)).toBeGreaterThan(0.5);
    expect(close("function", 16)).toBe(1);
    // the x-ray by depth wasn't washed out there: as it was
    expect(close("xray", 8.6)).toBeLessThan(0.01);
  });

  test("its nerves are in the rig's own frame, wherever the rig's parent puts it (the head's were once moved by it twice)", () => {
    const rig = loadRig(), head = M.head.wearHead(rig, new M.VoiceModel(M.BODIES.male, 48000));
    const nerves = new M.nerves.Nerves(rig, head), view = new M.nerves.NerveView(nerves), camera = new THREE.PerspectiveCamera();
    camera.position.set(300, 40, 175);
    /** the nerves' points in the rig's frame, and where the clearing behind the right eye is in the world */
    const posed = () => {
      rig.pose(M.pose.PRESETS.run);
      view.update(camera, M.REST_ARTIC, null, 1 / 60, 900);
      view.pose();
      const eye = (view.mat.uniforms.uClear.value as THREE.Vector4[])[0];
      return { points: nerves.fibres.flatMap((f) => f.p.map((p) => p.clone())), eye: new THREE.Vector3(eye.x, eye.y, eye.z), radius: eye.w };
    };
    const alone = posed();
    // the same rig put 30 cm along by a parent of the nerves' mesh and the head's mount
    const parent = new THREE.Group();
    parent.position.set(30, 0, -12);
    parent.scale.setScalar(0.65);
    parent.add(view.mesh, head.mount);
    // (its world matrix not brought up to date first: update does that)
    const moved = posed();
    expect(Math.max(...alone.points.map((p, i) => p.distanceTo(moved.points[i])))).toBeLessThan(1e-4);
    expect(moved.eye.distanceTo(parent.localToWorld(alone.eye))).toBeLessThan(1e-4);
    expect(moved.radius).toBeCloseTo(0.65 * alone.radius, 6);
    expect(alone.points.every((p) => [p.x, p.y, p.z].every(Number.isFinite))).toBe(true);
    expect((view.mesh.geometry as THREE.InstancedBufferGeometry).instanceCount).toBeGreaterThan(10000);
  });
});
