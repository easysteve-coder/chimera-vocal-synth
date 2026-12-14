# A head form (version 2) from the MakeHuman base mesh hm08 and its macro targets (CC0 assets,
# makehumancommunity/makehuman, makehuman/data): the mesh with a body's targets mixed in, set into
# the model frame by the upper incisors' edge and the eyes, cut into half-rings by height.
#   usage: python mh-head.py MAKEHUMAN_DATA template-rest.json OUT.json [male|female|child]
# MAKEHUMAN_DATA holds base.obj and the macrodetails *.target files.
import sys, os, json, numpy as np
from scipy.ndimage import gaussian_filter1d, minimum_filter1d, maximum_filter1d
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from head_tail import finish, bins, fill_inside
D, M, OUT = sys.argv[1], json.load(open(sys.argv[2])), sys.argv[3]
BODY = sys.argv[4] if len(sys.argv) > 4 else "male"
NA, DY = 97, 0.25
PITCH = float(os.environ.get("PITCH", "-3"))
PHI = np.linspace(0, np.pi, NA)

# ---- the mesh (decimetres; y up, z forward, x to the model's left), the three ethnic targets evenly
ETH = ("african", "asian", "caucasian")
MIX = {"male": [("male-young", 1.0)], "female": [("female-young", 1.0)],
       "child": [("male-child", 0.5), ("female-child", 0.5)]}[BODY]
V, G, F = [], {}, []
g = None
for line in open(os.path.join(D, "base.obj")):
    if line.startswith("v "): V.append([float(t) for t in line.split()[1:4]])
    elif line.startswith("g "): g = line.split()[1]
    elif line.startswith("f "):
        idx = [int(t.split("/")[0]) - 1 for t in line.split()[1:]]
        F.append((g, idx)); G.setdefault(g, set()).update(idx)
V = np.array(V)
for name, w in MIX:
    for e in ETH:
        for line in open(os.path.join(D, f"{e}-{name}.target")):
            if not line.strip() or line.startswith("#"): continue
            t = line.split(); V[int(t[0])] += (w / 3) * np.array([float(a) for a in t[1:4]])
c = lambda grp: V[sorted(G[grp])].mean(0)

# ---- into the model frame (cm; x forward, y up, z across): the upper incisors' edge onto the
# template's, scaled so the eyes are as high above it as the template's, upright (a few degrees of the
# template's tilt: its eye sits right over the incisors, a real one ~1.9 cm behind)
P = lambda v: np.c_[v[..., 2], v[..., 1]] * 10                          # sagittal (forward, up), cm
eye = (c("helper-l-eye") + c("helper-r-eye")) / 2
ut = V[sorted(G["helper-upper-teeth"])]
inc = ut[np.abs(ut[:, 0]) < 0.08]; inc = inc[np.argmax(inc[:, 2] - 0.5 * inc[:, 1])]
a, b = P(inc[None])[0], P(eye[None])[0]
A, Bt = np.array([6.19, 7.95]), np.array([6.15, 15.35])
s = (Bt - A)[1] / (b - a)[1]
th = np.radians(PITCH)
Rm = np.array([[np.cos(th), -np.sin(th)], [np.sin(th), np.cos(th)]])
# the app maps template cm into a body's (profile.ts bodyPoint): x, z and y above 7 by its scale, below
# 7 the pharynx's share besides; a smaller body's head is stored back in template cm, so the scale
# cancels and only the neck below 7 is stretched back
PH = {"male": 1.0, "female": 0.88, "child": 0.8}[BODY]
def rigid(v):
    q = (P(v) - a) @ Rm.T * s + A
    return np.c_[q[:, 0], q[:, 1], v[:, 0] * 10 * s]
# the app draws its own lips between the template's lip ends, the upper at the nose's base, the lower
# in the fold over the chin: the mesh's mouth is fitted onto them -- its subnasale and its chin's fold
# moved there, the face's front between and around them following (fading out sideways and up and down)
Xr = rigid(V)
# the midline's front by height: the skin cut by the plane z = 0
_faces = [idx for grp, idx in F if grp == "body"]
_tri = np.array([t for f in _faces for t in ([f[0], f[1], f[2]], [f[0], f[2], f[3]] if len(f) == 4 else [f])])
_T = Xr[_tri]; _cut = []
for j in range(3):
    p0, p1 = _T[:, j], _T[:, (j + 1) % 3]
    m = (p0[:, 2] > 0) != (p1[:, 2] > 0)
    t = np.where(m, (0 - p0[:, 2]) / np.where(m, p1[:, 2] - p0[:, 2], 1), np.nan)
    _cut.append(p0 + t[:, None] * (p1 - p0))
_cut = np.stack(_cut, 1)                                               # (n, 3 edges, 3)
_two = np.isfinite(_cut[:, :, 0]).sum(1) == 2
mid = []
for cc in _cut[_two]:
    a_, b_ = cc[np.isfinite(cc[:, 0])]
    mid.extend(a_ + u * (b_ - a_) for u in np.linspace(0, 1, 9))
mid = np.array(mid); mid = mid[mid[:, 0] > 0]
yb = np.arange(2.0, 14.0, 0.05)
xf = np.array([(lambda q: q.max() if len(q) else np.nan)(mid[np.abs(mid[:, 1] - y) < 0.08, 0]) for y in yb])
ok = np.isfinite(xf); xf = gaussian_filter1d(np.interp(yb, yb[ok], xf[ok]), 1.5)
win = lambda lo, hi: (yb > lo) & (yb < hi)
i_nose = int(np.argmax(np.where(win(10.0, 12.6), xf, -np.inf)))
i_ul = int(np.argmax(np.where(win(7.6, yb[i_nose] - 0.8), xf, -np.inf)))
i_sn = int(np.argmin(np.where(win(8.3, yb[i_nose]), xf, np.inf)))     # the hollow under the nose
i_ll = int(np.argmax(np.where(win(5.5, 7.6), xf, -np.inf)))
i_pg = int(np.argmax(np.where(win(2.5, yb[i_ll] - 1.0), xf, -np.inf)))
i_lm = i_pg + int(np.argmin(xf[i_pg:i_ll]))
SN, LM = np.array([xf[i_sn], yb[i_sn]]), np.array([xf[i_lm], yb[i_lm]])
UP, LO = np.array(M["upperLip"][-1]), np.array(M["lowerLip"][-1])
print(f"{BODY}: mesh subnasale {SN.round(2)} -> {UP}, chin fold {LM.round(2)} -> {LO}")
def to_model(v):
    q = rigid(v)
    x, y, z = q[:, 0], q[:, 1], q[:, 2]
    # heights: the subnasale onto the template's upper lip end, the upper lip stretched to it from the
    # chin's fold (which stays: moving it and the chin too folds the rig's skin at the mouth's corners
    # in a child's head turned and bent, tests/rig.test.ts), easing back to identity 2.5 cm above
    ys = np.array([LM[1], SN[1], SN[1] + 2.5]); yt = np.array([LM[1], UP[1], SN[1] + 2.5])
    y2 = np.where((y > ys[0]) & (y < ys[-1]), np.interp(y, ys, yt), y)
    # forward or back by what the midline needs there, over the face's front (not the cheeks' sides)
    dx = np.interp(y, [LM[1] - 2.0, LM[1], SN[1], SN[1] + 1.2], [0, LO[0] - LM[0], UP[0] - SN[0], 0])
    wz = np.exp(-(z / 3.2) ** 2)
    x2 = x + dx * wz * np.clip((x - 1.0) / 3.0, 0, 1)
    y2 = y + (y2 - y) * np.clip((x - 1.0) / 3.0, 0, 1)
    y2 = np.where(y2 >= 7, y2, 7 - (7 - y2) / PH)
    return np.c_[x2, y2, z]
X = to_model(V)
E = to_model(c("helper-l-eye")[None])[0]
print(f"{BODY}: scale {s:.3f}, eye {E.round(2)}")

# ---- the skin's faces (the body group), cut by planes y = const into half-rings
faces = [idx for grp, idx in F if grp == "body"]
tris = np.array([t for f in faces for t in ([f[0], f[1], f[2]], [f[0], f[2], f[3]] if len(f) == 4 else [f])])
T = X[tris]                                                            # (n, 3, 3)
keep = (T[:, :, 1].max(1) > -8) & (np.abs(T[:, :, 2]).max(1) < 13) & (T[:, :, 0].min(1) > -16)
T = T[keep]
top = X[sorted(G["body"]), 1].max()
Y = np.round(np.arange(-4.6, top - 0.1 + 1e-9, DY), 3)
# the axis through the vault's top
near = X[sorted(G["body"])]; near = near[near[:, 1] > top - 0.6]
CX = -2.8                                   # the same for every body, so their rings blend
R = np.full((len(Y), NA), np.nan)
for i, y in enumerate(Y):
    ys = T[:, :, 1]; above = ys > y
    cut = above.any(1) & ~above.all(1)
    pts = []
    for tri, ab in zip(T[cut], above[cut]):
        ps = []
        for j in range(3):
            p, q = tri[j], tri[(j + 1) % 3]
            if (p[1] > y) != (q[1] > y):
                t = (y - p[1]) / (q[1] - p[1]); ps.append(p + t * (q - p))
        if len(ps) == 2:
            for u in np.linspace(0, 1, 6): pts.append(ps[0] + u * (ps[1] - ps[0]))
    if not pts: continue
    pts = np.array(pts)
    r, _ = fill_inside(bins(np.c_[pts[:, 0], pts[:, 2]], CX, NA), NA)
    R[i] = r
# the ears out (the app draws its own): an opening across angles on the sides over the ears' heights
# (the ears' heights: from the eye's up a little to the nose's base and on; head-relative, so any body)
ey0, ey1 = E[1] - 9.2, E[1] + 1.1
print(f"ears y {ey0:.1f}..{ey1:.1f}")
R = np.nan_to_num(R, nan=0.0)
sector = (PHI > np.radians(25)) & (PHI < np.radians(125))
Ro = maximum_filter1d(minimum_filter1d(R, 24, axis=1, mode="nearest"), 24, axis=1, mode="nearest")
fade = np.clip(np.minimum(Y - ey0, ey1 - Y) / 1.0, 0, 1)[:, None] * sector[None, :]
R = R + (np.minimum(R, Ro) - R) * fade
# (and what the ears leave -- the pits behind them and under the lobes -- closed, then smoothed up and down)
Rc = minimum_filter1d(maximum_filter1d(R, 9, axis=1, mode="nearest"), 9, axis=1, mode="nearest")
Rc = np.maximum(Rc, minimum_filter1d(maximum_filter1d(R, 9, axis=0, mode="nearest"), 9, axis=0, mode="nearest"))
R = R + (Rc - R) * fade
R = R + (gaussian_filter1d(R, 2.5, axis=0, mode="nearest") - R) * fade
# the neck: the mesh's leans forward from its shoulders (stood upright here, its back would run out
# ~2.5 cm behind the template's spine), so under the head it is a column instead -- elliptic, from the
# throat over the template's larynx to its nape, as wide as the head's
# narrowest under the ears -- reached under the chin in front and from the occiput down behind
# (front and back as the template's neck: profile.ts's outline, so the body's rim meets what it did)
def neck_ring(y):
    xf_ = float(np.interp(y, [-4.6, -1.5, 0.4, 1.7], [2.3, 2.38, 2.52, 3.0]))
    xb_ = float(np.interp(y, [-4.6, 0.0, 4.0, 7.5], [-8.9, -8.7, -8.55, -8.35]))
    t_ = np.linspace(0, np.pi, 721)
    r_, _ = fill_inside(bins(np.c_[(xf_ + xb_) / 2 - (xf_ - xb_) / 2 * np.cos(t_), wN * np.sin(t_)], CX, NA), NA)
    return r_
j45 = int(np.argmin(np.abs(Y - 4.5)))
wN = 0.95 * float((R[j45] * np.sin(PHI)).max())
back = np.cos(PHI) > 0
ss = lambda a_, b_, x: (lambda u: u * u * (3 - 2 * u))(np.clip((x - a_) / (b_ - a_), 0, 1))
for i in range(len(Y)):
    w = np.where(back, 1 - ss(3.5, 7.0, Y[i]), 1 - ss(0.8, 2.2, Y[i]))   # behind from the occiput down; in front under the chin
    if w.max() > 0: R[i] = R[i] + (neck_ring(min(Y[i], 7.5)) - R[i]) * w
    # (and under the jaw, in front, no hollow inside the neck's column: the skin runs from it to the jaw's edge)
    if 0.8 <= Y[i] <= 4.5: R[i] = np.where(back, R[i], np.maximum(R[i], neck_ring(Y[i]) * (1 - ss(3.5, 4.5, Y[i])) + R[i] * ss(3.5, 4.5, Y[i])))
# the nape: behind, the column's top bridged to the occiput's underside by one smooth curve per angle
# (a monotone cubic in height, its ends' slopes kept). Left to the mesh, its nape stays where its
# forward-leaning neck put it, ~2 cm behind the column: a ledge over the column and a hump on it.
# From the column's top (3) to under the occiput (head-relative: 4.5 below the eyes), fading out
# towards the sides (the jaw's angle and under the ears keep the mesh's).
ia, ib = int(np.argmin(np.abs(Y - 3.0))), int(np.argmin(np.abs(Y - (E[1] - 4.5))))
L = Y[ib] - Y[ia]
m0 = (R[ia + 1] - R[ia - 1]) / (2 * DY); m1 = (R[ib + 1] - R[ib - 1]) / (2 * DY)
d = (R[ib] - R[ia]) / L
# (Fritsch-Carlson: no overshoot, so no new hump or hollow of its own)
dd = np.where(np.abs(d) < 1e-9, 1e-9, d)
m0 = np.where(m0 / dd < 0, 0, m0); m1 = np.where(m1 / dd < 0, 0, m1)
tau = np.minimum(1, 3 / np.maximum(np.hypot(m0 / dd, m1 / dd), 1e-9))
m0, m1 = m0 * tau, m1 * tau
wa = 1 - ss(np.radians(50), np.radians(85), PHI)
for i in range(ia + 1, ib):
    u = (Y[i] - Y[ia]) / L
    H = (2*u**3 - 3*u**2 + 1) * R[ia] + (u**3 - 2*u**2 + u) * L * m0 + (-2*u**3 + 3*u**2) * R[ib] + (u**3 - u**2) * L * m1
    R[i] = R[i] + (H - R[i]) * wa
# under the jaw, in front, the skin falls from the jaw's edge to the neck no flatter than 1.5 in 1 (a
# soft slope, not the mesh's near-shelf, which folds the rig's skin when the head turns, tests/rig.test.ts)
front_ = np.cos(PHI) < 0
for i in range(len(Y) - 2, -1, -1):
    if 0.0 <= Y[i] <= 5.0: R[i] = np.where(front_, np.maximum(R[i], R[i + 1] - 1.5 * DY), R[i])
# the chin's underside eased into the throat: the mesh's is almost a shelf there, which folds when the
# jaw opens wide (tests/rig.test.ts); smoothed up and down in front, between 1 and 4.5 cm
band = np.clip(np.minimum(Y - 0.5, 4.8 - Y) / 1.0, 0, 1)[:, None] * np.clip(-np.cos(PHI), 0, 1)[None, :] ** 0.5
R = R + (gaussian_filter1d(R, 5.0, axis=0, mode="nearest") - R) * band
# small pits anywhere off the face (the mesh's folds, cut ends) closed: a grey closing 5 x 5
from scipy.ndimage import grey_closing
# (not over the vault's last 4 cm: past the top the rows are empty, and a closing would carry the
# rows under them up into a flat lid)
off = (PHI < np.radians(150))[None, :] & (Y < top - 4)[:, None]
R = np.where(off, grey_closing(R, size=(5, 5), mode="nearest"), R)
alive = R.min(1) > 0.15
i1 = int(np.max(np.where(alive)[0]))
Y, R = Y[:i1 + 1], R[:i1 + 1]
R = gaussian_filter1d(gaussian_filter1d(R, 0.6, axis=0, mode="nearest"), 0.6, axis=1, mode="nearest")
print("rows", len(Y), "y", Y[0], Y[-1], "axis", CX, "neck half-width", round(wN, 2))
form = finish(Y, R, CX, NA, DY, PHI, (float(E[0]), float(E[1]), float(abs(E[2]))), M,
              f"MakeHuman hm08 base mesh, {BODY} targets (CC0 assets, makehumancommunity.org); tools/head/mh-head.py", BODY)
json.dump(form, open(OUT, "w"))
