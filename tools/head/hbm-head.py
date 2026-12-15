# The default head forms (version 2) and their shared skin mesh, from Blender Studio's Human Base
# Meshes bundle (v1.4.1, CC0: https://www.blender.org/download/demo-files/ -> Asset Bundles ->
# Human Base Meshes, "License: CC0"; https://download.blender.org/demo/asset-bundles/human-base-meshes/).
# Its realistic male and female bodies share one topology, so their heads blend vertex by vertex; the
# child's is the two averaged in a child's proportions (childlike). Each is set into the model frame by
# its lips' meeting point and its eyes, fitted onto the template's mouth, its neck stood up onto the
# template's (upright), and
#   - cut into half-rings by height (head_tail.make_rings: the plate's lines, the rig, the parts inside);
#   - kept as a mesh (the shaded skin; multires level 1, ~16k points), following the rings at the nape,
#     cut at the neck over a tube down the rings, and cut clean round the app's lips' patch.
#   usage: blender ... --python hbm-export.py -- HBM_DIR 1   (the bodies at multires level 1)
#          python -I hbm-head.py HBM_DIR template-rest.json OUT_DIR
# writes OUT_DIR/{male,female,child}.json (each body's rings, warp and vertex positions) and
# OUT_DIR/mesh.json (the triangles, shared).
import sys, os, json, base64, numpy as np
from scipy.ndimage import gaussian_filter1d
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from head_tail import finish, make_rings
D, M, OUT = sys.argv[1], json.load(open(sys.argv[2])), sys.argv[3]
NA, DY = 97, 0.25
PITCH = float(os.environ.get("PITCH", "0"))
EYES = json.load(open(os.path.join(D, "eyes.json")))
# the template's lips meet at x 7.12 (their fronts' mean at the meeting row), y 7.85; its eye is at 15.35
STOM_T, EYE_TY = np.array([7.12, 7.85]), 15.35


def load(body):
    V, F = [], []
    for line in open(os.path.join(D, f"{body}.obj")):
        if line.startswith("v "): V.append([float(t) for t in line.split()[1:4]])
        elif line.startswith("f "): F.append([int(t) - 1 for t in line.split()[1:]])
    V = np.array(V)
    eL, eR = np.array(EYES[f"{body}.L"]["c"]), np.array(EYES[f"{body}.R"]["c"])
    xc = (eL[0] + eR[0]) / 2
    # Blender's metres (x the body's left, -y forward, z up) -> cm: x forward, y up, z across
    S = lambda p: np.c_[-p[..., 1] * 100, p[..., 2] * 100, (p[..., 0] - xc) * 100]
    return S(V), F, S(eL[None])[0], EYES[f"{body}.L"]["r"] * 100


def tris_of(F):
    return np.array([t for f in F for t in ([f[0], f[1], f[2]], [f[0], f[2], f[3]] if len(f) == 4 else [f])])


def midline(X, tris, lo, hi, step=0.05):
    """the skin's front in the midline by height: where the plane z = 0 cuts it, the frontmost"""
    T = X[tris]; cut = []
    for j in range(3):
        p0, p1 = T[:, j], T[:, (j + 1) % 3]
        m = (p0[:, 2] > 0) != (p1[:, 2] > 0)
        t = np.where(m, (0 - p0[:, 2]) / np.where(m, p1[:, 2] - p0[:, 2], 1), np.nan)
        cut.append(p0 + t[:, None] * (p1 - p0))
    cut = np.stack(cut, 1)
    two = np.isfinite(cut[:, :, 0]).sum(1) == 2
    mid = []
    for cc in cut[two]:
        a_, b_ = cc[np.isfinite(cc[:, 0])]
        mid.extend(a_ + u * (b_ - a_) for u in np.linspace(0, 1, 9))
    mid = np.array(mid)
    yb = np.arange(lo, hi, step)
    xf = np.array([(lambda q: q.max() if len(q) else np.nan)(mid[np.abs(mid[:, 1] - y) < step * 1.6, 0]) for y in yb])
    ok = np.isfinite(xf)
    return yb, np.interp(yb, yb[ok], xf[ok])


ss = lambda a_, b_, x: (lambda u: u * u * (3 - 2 * u))(np.clip((x - a_) / (b_ - a_), 0, 1))


def childlike(S, tris, eye):
    """an adult head in a child's proportions (about eight years old; rounded from Farkas'
    anthropometric norms, Anthropometry of the Head and Face, 1994): the face below the eyes 0.9 of the
    adult's height while the vault keeps its size (head length and width ~97% of the adult's, face
    height n-gn ~88%), what stands out of the face (nose, lips, chin) 0.8 as far (nasal tip
    protrusion ~85%, a flatter chin), and the face narrower (below)"""
    S = S.copy()
    x, y = S[:, 0], S[:, 1]
    ye = eye[1]
    below = y < ye
    S[:, 1] = np.where(below, ye - (ye - y) * 0.9, y)
    # the face's plane: the midline's front at the eyes' height, less the nose's 1.5 cm
    yb, xf = midline(S, tris, ye - 12, ye + 3)
    plane = float(np.interp(ye, yb, xf)) - 1.5
    wy = 1 - ss(ye - 0.5, ye + 1.5, S[:, 1])                    # the face below the brows
    wz = np.exp(-(S[:, 2] / 4.0) ** 2)                          # its front, not the cheeks' sides
    S[:, 0] = np.where(x > plane, plane + (x - plane) * (1 - 0.2 * wy * wz), x)
    # and the face 0.85 as wide (bizygomatic and bigonial breadth ~85-90% of the adult's, against the
    # vault's ~97%; the rig's grid holds from 0.8 to 1, tests/rig.test.ts)
    # (fading out up to the eyes and back to the ears, over centimetres: a narrower band put a ridge round
    # the head)
    wn = (1 - ss(ye - 4.0, ye + 0.5, S[:, 1])) * ss(eye[0] - 8.0, eye[0] - 3.0, S[:, 0])
    S[:, 2] = S[:, 2] * (1 - 0.15 * wn)
    return S


def landmarks(S, tris, eye):
    """the lips' meeting point (stomion) on the midline: the hollow between the lips' fronts"""
    yb, xf = midline(S, tris, eye[1] - 11, eye[1] - 3)
    xf = gaussian_filter1d(xf, 1.0)
    w = (yb > eye[1] - 9.5) & (yb < eye[1] - 5.0)
    i_ul = int(np.argmax(np.where(w & (yb > eye[1] - 7.3), xf, -np.inf)))      # the upper lip's front
    i_ll = int(np.argmax(np.where(w & (yb < yb[i_ul] - 0.6), xf, -np.inf)))    # the lower lip's
    i_st = i_ll + int(np.argmin(xf[i_ll:i_ul + 1]))
    return np.array([xf[i_st], yb[i_st]])


def to_model_fn(S, tris, eye, body):
    st = landmarks(S, tris, eye)
    s = (EYE_TY - STOM_T[1]) / (eye[1] - st[1])
    th = np.radians(PITCH)
    Rm = np.array([[np.cos(th), -np.sin(th)], [np.sin(th), np.cos(th)]])
    PH = {"male": 1.0, "female": 0.88, "child": 0.8}[body]

    def rigid(v):
        q = (v[:, :2] - st) @ Rm.T * s + STOM_T
        return np.c_[q[:, 0], q[:, 1], v[:, 2] * s]
    # the app draws its own lips between the template's lip ends, the upper at the nose's base, the
    # lower in the fold over the chin: the mesh's subnasale is moved there and its chin's fold forward
    # or back (as mh-head.py did for MakeHuman's), the face's front between following
    Xr = rigid(S)
    yb, xf = midline(Xr, tris, 2.0, 14.0)
    xf = gaussian_filter1d(xf, 1.5)
    win = lambda lo, hi: (yb > lo) & (yb < hi)
    i_nose = int(np.argmax(np.where(win(10.0, 12.6), xf, -np.inf)))
    i_sn = int(np.argmin(np.where(win(8.3, yb[i_nose]), xf, np.inf)))
    i_ll = int(np.argmax(np.where(win(5.5, 7.7), xf, -np.inf)))
    i_pg = int(np.argmax(np.where(win(2.5, yb[i_ll] - 1.0), xf, -np.inf)))
    i_lm = i_pg + int(np.argmin(xf[i_pg:i_ll]))
    SN, LM = np.array([xf[i_sn], yb[i_sn]]), np.array([xf[i_lm], yb[i_lm]])
    UP, LO = np.array(M["upperLip"][-1]), np.array(M["lowerLip"][-1])
    print(f"{body}: scale {s:.3f}, stomion {st.round(2)}; subnasale {SN.round(2)} -> {UP}, chin fold {LM.round(2)} -> {LO}")

    def to_model(v):
        q = rigid(v)
        x, y, z = q[:, 0], q[:, 1], q[:, 2]
        ys = np.array([LM[1], SN[1], SN[1] + 2.5]); yt = np.array([LM[1], UP[1], SN[1] + 2.5])
        y2 = np.where((y > ys[0]) & (y < ys[-1]), np.interp(y, ys, yt), y)
        dx = np.interp(y, [LM[1] - 2.0, LM[1], SN[1], SN[1] + 1.2], [0, LO[0] - LM[0], UP[0] - SN[0], 0])
        wz = np.exp(-(z / 3.2) ** 2)
        x2 = x + dx * wz * np.clip((x - 1.0) / 3.0, 0, 1)
        y2 = y + (y2 - y) * np.clip((x - 1.0) / 3.0, 0, 1)
        y2 = np.where(y2 >= 7, y2, 7 - (7 - y2) / PH)
        return np.c_[x2, y2, z]
    return to_model, s


def ring_r(Rt, Y, PHI, y, ph):
    """a ring table's radius at heights y and angles ph (bilinear)"""
    u = np.clip((y - Y[0]) / DY, 0, len(Y) - 1.0001); i = np.floor(u).astype(int); t = u - i
    v = np.clip(ph / np.pi * (len(PHI) - 1), 0, len(PHI) - 1.0001); j = np.floor(v).astype(int); w = v - j
    return (Rt[i, j] * (1 - w) + Rt[i, j + 1] * w) * (1 - t) + (Rt[i + 1, j] * (1 - w) + Rt[i + 1, j + 1] * w) * t


def upright(X, tris):
    """the mesh's neck brought onto the rings' column by a smooth shift and scale by height: its
    slice's centre on the midline moved onto the column's (these heads' throats stand 2-3.5 cm behind
    the template's larynx), its depth and width scaled to the column's, as measured on the clean neck
    (the highest slices over the shoulders and under the chin), all of it up to there and fading out
    over 3 cm above (the jaw's angle and the chin go along unbent: a projection along the rays there
    crushed the jaw's underside into the neck)"""
    T = X[tris]; cut = []
    for j in range(3):
        p0, p1 = T[:, j], T[:, (j + 1) % 3]
        m = (p0[:, 2] > 0) != (p1[:, 2] > 0)
        t = np.where(m, -p0[:, 2] / np.where(m, p1[:, 2] - p0[:, 2], 1), np.nan)
        cut.append(p0 + t[:, None] * (p1 - p0))
    cut = np.concatenate(cut); cut = cut[np.isfinite(cut[:, 0])]
    clean = []
    for h in np.arange(-1.5, 2.51, 0.25):
        mid = np.r_[cut[np.abs(cut[:, 1] - h) < 0.35], X[(np.abs(X[:, 1] - h) < 0.35) & (np.abs(X[:, 2]) < 1.5)]]
        mid = mid[(mid[:, 0] > -16) & (mid[:, 0] < 8)]
        if not len(mid): continue
        xf, xb = mid[:, 0].max(), mid[:, 0].min()
        sl = X[(np.abs(X[:, 1] - h) < 0.3) & (X[:, 0] > xb - 0.5) & (X[:, 0] < xf + 0.5)]
        zw = np.abs(sl[:, 2]).max()
        # (a whole neck's slice: its back there, no chin in front, no shoulders to the sides)
        if xb < -10 and xf < 1.0 and zw < 7.6: clean.append((h, xf, xb, zw))
    clean = clean[-4:]
    # the column (head_tail.make_rings neck_ring: front and back as the template's neck, as wide as
    # 0.95 of the head's widest at 4.5 cm)
    cw = 0.95 * np.abs(X[np.abs(X[:, 1] - 4.5) < 0.2, 2]).max()
    c0, c1, kx, kz = [], [], [], []
    for h, xf, xb, zw in clean:
        cf = float(np.interp(h, [-4.6, -1.5, 0.4, 1.7], [2.3, 2.38, 2.52, 3.0]))
        cb = float(np.interp(h, [-4.6, 0.0, 4.0, 7.5], [-8.9, -8.7, -8.55, -8.35]))
        c0.append((xf + xb) / 2); c1.append((cf + cb) / 2); kx.append((cf - cb) / (xf - xb)); kz.append(cw / zw)
    c0, c1, kx, kz = (float(np.mean(v)) for v in (c0, c1, kx, kz))
    top = clean[-1][0]
    print(f"upright: neck measured at {clean[0][0]:.2f}..{top:.2f}: throat {c1 - c0:+.2f} cm, depth x{kx:.2f}, width x{kz:.2f}")
    y = X[:, 1]
    b = 1 - ss(top, top + 3.0, y)
    out = X.copy()
    out[:, 0] = X[:, 0] + ((c1 + (X[:, 0] - c0) * kx) - X[:, 0]) * b
    out[:, 2] = X[:, 2] * (1 + (kz - 1) * b)
    return out


def conform(X, Y, R, Re, CX, PHI, E):
    """the mesh moved along the rings' rays where the rings were reshaped and a mesh needs it too:
    behind, the nape (the mesh's stands ~2 cm behind the column; upright() has stood the neck onto
    it). Everything else keeps the mesh's own: there the rings only smoothed what the mesh has (eyes'
    pits, ears' roots)."""
    dx, z = X[:, 0] - CX, np.abs(X[:, 2])
    ph = np.arctan2(z, -dx); r = np.hypot(dx, z)
    y = X[:, 1]
    back = np.cos(ph) > 0
    # the nape: behind (fading out towards the sides), from the column up to under the occiput, only
    # what lies on the outside
    d = ring_r(R - Re, Y, PHI, y, ph) * (1 - ss(np.radians(50), np.radians(80), ph))
    d = d * (1 - ss(0.6, 1.5, np.abs(r - ring_r(Re, Y, PHI, y, ph)))) * (1 - ss(E[1] - 5.5, E[1] - 4.0, y))
    rn = r + d
    k = rn / np.maximum(r, 1e-9)
    out = X.copy()
    out[:, 0] = CX + dx * k
    out[:, 2] = X[:, 2] * k
    return out


def onto_rings_at_mouth(X, Y, R, CX, PHI):
    """round the mouth's hole, the skin laid onto the rings: the lips' patch filling the hole runs out
    onto the rings' surface (anatomy3d.ts lipPatch, `seam`), so the mesh's edge meets it there (fading
    out within 0.4 cm above and below, 0.8 to the sides; under the nose the rings stand ahead of the
    mesh by its nostrils)"""
    lo, hi = M["lowerLip"][-1][1], M["upperLip"][-1][1]
    y, z = X[:, 1], np.abs(X[:, 2])
    # (all the way out to where the patch's sides end on the skin, 3.4: anatomy3d.ts lipSurface
    # `reach`; the patch lay over a skin 1-2 mm off it there, its rectangle showing)
    w = (1 - ss(0, 0.4, y - hi)) * (1 - ss(0, 0.4, lo - y)) * (1 - ss(3.4, 4.2, z)) * (X[:, 0] > 1.0)
    dx = X[:, 0] - CX
    ph = np.arctan2(z, -dx); r = np.hypot(dx, z)
    k = (r + (ring_r(R, Y, PHI, y, ph) - r) * w) / np.maximum(r, 1e-9)
    out = X.copy()
    out[:, 0] = CX + dx * k
    out[:, 2] = X[:, 2] * k
    return out


def split(X, tris, axis, c, near):
    """the triangles cut along the plane X[:, axis] = c where `near` (a test on a triangle's points)
    holds: new points on the edges it crosses (as (a, b) pairs, so every body puts its own there)"""
    g = X[:, axis] - c
    out, new, edge = [], [], {}
    def mid(a_, b_):
        key = (min(a_, b_), max(a_, b_))
        if key not in edge:
            edge[key] = len(X) + len(new); new.append(key)
        return edge[key]
    for t in tris:
        s_ = np.sign(g[t])
        if not near(X[t]) or not ((s_ > 0).any() and (s_ < 0).any()):
            out.append(t); continue
        sides = ([], [])
        for i in range(3):
            a_, b_ = t[i], t[(i + 1) % 3]
            if s_[i] >= 0: sides[0].append(a_)
            if s_[i] <= 0: sides[1].append(a_)
            if s_[i] * s_[(i + 1) % 3] < 0:
                m_ = mid(a_, b_); sides[0].append(m_); sides[1].append(m_)
        for poly in sides:
            for i in range(1, len(poly) - 1): out.append([poly[0], poly[i], poly[i + 1]])
    return np.array(out), new


def with_splits(X, splits):
    """X with the points the cuts added, on each cut's plane as this body's edges cross it"""
    for axis, c, new in splits:
        a_, b_ = np.array(new).T
        ga, gb = X[a_, axis] - c, X[b_, axis] - c
        t = np.clip(ga / np.where(np.abs(ga - gb) < 1e-12, 1e-12, ga - gb), 0, 1)[:, None]
        X = np.r_[X, X[a_] + t * (X[b_] - X[a_])]
    return X


def loop_angle(P, CX):
    """the angle round the neck's axis, unwrapped along the loop, and the direction it runs"""
    th = np.unwrap(np.arctan2(P[:, 2], P[:, 0] - CX))
    return th, np.sign(th[-1] - th[0])


def neck_quads(loop, NJ, nv):
    """the tube's triangles: under each edge of the loop (as the mesh runs it, so the same winding)
    a column of NJ quads down to the neck's foot"""
    L = len(loop)
    col = lambda i, j: loop[i] if j == 0 else nv + (j - 1) * L + i
    tris = []
    for i in range(L):
        i2 = (i + 1) % L
        for j in range(NJ):
            a0, b0, a1, b1 = col(i, j), col(i2, j), col(i, j + 1), col(i2, j + 1)
            tris += [[b0, a0, a1], [b0, a1, b1]]
    return np.array(tris)


def neck_tube(P, loop, Y, R, CX, PHI, NJ):
    """the tube's points under the mesh's cut: NJ rows down the rings to the neck's foot, one under
    each of the loop's points, evened out round the neck over the first rows; over the first 2 cm
    from the loop's radius and slope on (the mesh's, by angle) onto the rings' column"""
    th, sg = loop_angle(P[loop], CX)
    L = len(loop)
    r0 = np.hypot(P[loop, 0] - CX, P[loop, 2])
    u = (th - th[0]) * sg
    even = th[0] + sg * 2 * np.pi * np.arange(L) / L
    y0 = P[loop, 1].mean()
    up = P[(P[:, 1] > y0 + 0.2) & (P[:, 1] < y0 + 0.5)]
    ta = np.arctan2(up[:, 2], up[:, 0] - CX); ra = np.hypot(up[:, 0] - CX, up[:, 2]); ya = up[:, 1]
    rr = lambda t: np.interp((t - th[0]) * sg, np.r_[u, 2 * np.pi], np.r_[r0, r0[0]])
    def slope(t):
        tt = np.arctan2(np.sin(t), np.cos(t)); d = np.empty(L); rt = rr(t)
        for i in range(L):
            near = np.abs(np.angle(np.exp(1j * (ta - tt[i])))) < 0.06
            d[i] = np.mean((ra[near] - rt[i]) / (ya[near] - y0)) if near.any() else 0.0
        # (no more than the neck's own flare: over the throat, a chin close above pulled it out)
        d = np.clip(d, -0.6, 0.6)
        for _ in range(4): d = (np.roll(d, 1) + 2 * d + np.roll(d, -1)) / 4
        return d
    dr = slope(th)
    out = []
    for j in range(1, NJ + 1):
        t = th + (even - th) * ss(0, 4, j)
        rt = rr(t)
        ph = np.arctan2(np.abs(np.sin(t)), -np.cos(t)); zs = np.where(np.sin(t) < 0, -1.0, 1.0)
        y = np.full(L, y0 + (Y[0] - y0) * j / NJ)
        r = rt - dr * (y0 - y) + (ring_r(R, Y, PHI, y, ph) - rt + dr * (y0 - y)) * ss(0, 2.0, y0 - y)
        out.append(np.c_[CX - r * np.cos(ph), y, zs * r * np.sin(ph)])
    return np.concatenate(out)


def ease_loop(P, loop, CX, y):
    """the loop laid level at y and its radius eased round it: the mesh is cut along its triangles
    (a plane's cut left slivers there that a turning jaw flipped), so its edge zigzags up to a
    triangle's height above y and in and out, and the tube under it would carry that down as ridges"""
    P = P.copy()
    d = P[loop][:, [0, 2]] - [CX, 0]
    r = np.hypot(d[:, 0], d[:, 1]); r0 = r.copy()
    for _ in range(6): r = (np.roll(r, 1) + 2 * r + np.roll(r, -1)) / 4
    P[loop, 0] = CX + d[:, 0] * r / r0
    P[loop, 2] = d[:, 1] * r / r0
    P[loop, 1] = y
    return P


def smooth_neck(P, faces, y0, y1, passes, fixed):
    """the mesh's neck over the cut eased (mean of neighbours, fading out from y0 to y1): its
    sculpted folds end at the cut, where the tube's plain column takes over"""
    n = len(P)
    nb = [[] for _ in range(n)]
    for f in faces:
        for a_, b_ in ((f[0], f[1]), (f[1], f[2]), (f[2], f[0])):
            nb[a_].append(b_); nb[b_].append(a_)
    w = 1 - ss(y0, y1, P[:, 1])
    idx = np.where(w > 0)[0]
    yf = P[fixed, 1].copy()
    for _ in range(passes):
        Q = P.copy()
        for i in idx:
            if nb[i]: Q[i] = P[i] + (P[nb[i]].mean(0) - P[i]) * w[i] * 0.6
        # (the loop stays level; a boundary's mean lies inward of it: only its height is held, and
        # its radius kept)
        r_ = np.hypot(P[fixed, 0] - CXN[0], P[fixed, 2]); q_ = np.hypot(Q[fixed, 0] - CXN[0], Q[fixed, 2])
        Q[fixed, 0] = CXN[0] + (Q[fixed, 0] - CXN[0]) * r_ / q_; Q[fixed, 2] *= r_ / q_
        Q[fixed, 1] = yf
        P = Q
    return P


def b64(a, dtype):
    return base64.b64encode(np.ascontiguousarray(a, dtype=dtype).tobytes()).decode()


# the nape's curve from the neck's column to the occiput (head_tail.make_rings) starts a cm lower than
# for MakeHuman's heads: these stand further back behind the neck (the woman's 6 cm, the child's 7)
NAPE = (2.0, 4.5)
Y_CUT = 1.0     # the mesh's neck is cut here (the man's; over the shoulders), the rings' tube below
os.makedirs(OUT, exist_ok=True)
keep_v = None
CXN = [0.0]
for body in ("male", "female", "child"):
    if body == "child":
        # the man's and the woman's heads half and half (set on their eyes), in a child's proportions
        Sm, F, em, erm = load("male"); Sf, _, ef, erf = load("female")
        S, eye, er = (Sm - em + Sf - ef) / 2 + ef, ef, (erm + erf) / 2
    else:
        S, F, eye, er = load(body)
    tris = tris_of(F)
    if body == "child": S = childlike(S, tris, eye)
    to_model, s = to_model_fn(S, tris, eye, body)
    X = to_model(S)
    E = to_model(eye[None])[0]
    # the neck stood up onto the column first, so the rings, cut from the mesh as it then is, and the
    # mesh agree (the rings' own reshaping is then small, and the mesh can follow it)
    X = upright(X, tris)
    T = X[tris]
    near = (T[:, :, 1].min(1) > -8) & (np.abs(T[:, :, 2]).max(1) < 13)
    Y, R, Re, Rn, CX, PHI = make_rings(X, tris[near], E, NA, DY, NAPE)
    form = finish(Y, R, CX, NA, DY, PHI, (float(E[0]), float(E[1]), float(abs(E[2]))), M,
                  f"Blender Studio Human Base Meshes v1.4.1, realistic {'male and female averaged, in a child' + chr(39) + 's proportions' if body == 'child' else body} (CC0, blender.org); tools/head/hbm-head.py", body)
    # over the mouth the rings are the lip-free base: the app draws its own lips there, and these
    # heads' sculpted lips (0.6 cm proud) in the rings folded the rig's grid round a pursed child's mouth
    # (tests/rig.test.ts); the mesh keeps its lips, cut out under the app's
    for key, row in form["rings"]["bare"].items():
        i = int(round((float(key) - Y[0]) / DY))
        form["rings"]["r"][i] = row; R[i] = row
    form["eyeR"] = round(float(er * s), 3)
    # the ear's extent in the side view (the points standing out of the rings, which have none), so
    # the plate's ear lines (anatomy3d.ts EAR_*) go where the mesh's ear is
    dx_, z_ = X[:, 0] - CX, np.abs(X[:, 2])
    ph_ = np.arctan2(z_, -dx_)
    ear = (X[:, 1] > E[1] - 9.5) & (X[:, 1] < E[1] + 1.5) & (X[:, 0] < E[0] - 4) & (ph_ > np.radians(25)) & (ph_ < np.radians(125)) \
        & (np.hypot(dx_, z_) - ring_r(Re, Y, PHI, X[:, 1], ph_) > 0.35)
    form["ear"] = [round(float(v), 3) for v in (X[ear, 0].min(), X[ear, 0].max(), X[ear, 1].min(), X[ear, 1].max())]
    print(body, "ear", form["ear"], ear.sum(), "points")
    Xc = conform(X, Y, Rn, Re, CX, PHI, E)
    if keep_v is None:
        # the mouth's hole (anatomy3d.ts: the lips' patch fills it, y between the lips' ends, |z| < 3)
        # cut clean along its edges, so the triangles left out leave exactly it
        lo, hi = M["lowerLip"][-1][1], M["upperLip"][-1][1]
        splits, tris_s, Xs = [], tris, Xc
        for axis, c, near in ((1, hi, lambda P: (P[:, 0] > 1).all() & (np.abs(P[:, 2]) < 4).all()),
                              (1, lo, lambda P: (P[:, 0] > 1).all() & (np.abs(P[:, 2]) < 4).all()),
                              (2, 3.0, lambda P: (P[:, 0] > 1).all() & (P[:, 1] > lo - 1).all() & (P[:, 1] < hi + 1).all()),
                              (2, -3.0, lambda P: (P[:, 0] > 1).all() & (P[:, 1] > lo - 1).all() & (P[:, 1] < hi + 1).all())):
            tris_s, new = split(Xs, tris_s, axis, c, near)
            splits.append((axis, c, new)); Xs = with_splits(Xs, [splits[-1]])
        print("mouth cut:", sum(len(n) for _, _, n in splits), "points added")
    Xc = onto_rings_at_mouth(with_splits(Xc, splits), Y, R, CX, PHI)
    if keep_v is None:
        tris = tris_s
        # the mesh above the neck's cut (the male's: the same faces for every body), its lower edge
        # as one loop, and under it a tube down the rings
        keep_f = (Xc[:, 1] >= Y_CUT - 1e-6)[tris].all(1)
        while True:
            edges = {}
            for f in tris[keep_f]:
                for a_, b_ in ((f[0], f[1]), (f[1], f[2]), (f[2], f[0])):
                    edges[(a_, b_)] = edges.get((a_, b_), 0) + 1
            low = {(a_, b_) for (a_, b_) in edges if (b_, a_) not in edges and max(Xc[a_, 1], Xc[b_, 1]) < Y_CUT + 1.5}
            # (a triangle with all its corners on the edge lies flat once the edge is laid level, and
            # a turning jaw flips it: left out, its inner edge becomes the loop's)
            on = np.zeros(len(Xc), bool); on[[a_ for a_, _ in low]] = True
            flat = keep_f & on[tris].all(1)
            if not flat.any(): break
            keep_f &= ~flat
        keep_v = np.unique(tris[keep_f])
        remap = np.full(len(Xc), -1); remap[keep_v] = np.arange(len(keep_v))
        faces = remap[tris[keep_f]]
        low = {(remap[a_], remap[b_]) for a_, b_ in low}
        nxt = dict(low)
        loop = [next(iter(nxt))]
        while nxt[loop[-1]] != loop[0]: loop.append(nxt[loop[-1]])
        assert len(loop) == len(low), (len(loop), len(low))
        NJ = int(np.ceil((Y_CUT - Y[0]) / 0.45))
        nv, L = len(keep_v), len(loop)
        head_faces = faces
        faces = np.r_[faces, neck_quads(loop, NJ, nv)]
        json.dump({"note": "triangles of the default heads' skin (tools/head/hbm-head.py); vertices per body in heads/<body>.json mesh",
                   "n": int(nv + NJ * L), "tris": b64(faces, "<u2")}, open(os.path.join(OUT, "mesh.json"), "w"))
        print("mesh", nv + NJ * L, "vertices", len(faces), "triangles; neck loop", L, "x", NJ)
    Pk = Xc[keep_v].copy()
    Pk = ease_loop(Pk, loop, CX, Y_CUT)
    CXN[0] = CX
    Pk = smooth_neck(Pk, head_faces, Y_CUT + 1.5, Y_CUT + 3.5, 24, loop)
    P = np.r_[Pk, neck_tube(Pk, loop, Y, Rn, CX, PHI, NJ)]
    form["mesh"] = b64(np.round(P * 100), "<i2")
    json.dump(form, open(os.path.join(OUT, f"{body}.json"), "w"))
    print(body, "eye", E.round(2), "eyeR", form["eyeR"])
