# The tail every head form shares: from half-rings R (heights Y, NA angles about x = CX) to the file's
# other parts -- the lip-free base over the mouth, the midline outline, the eyes, the warp that carries
# the template's cranial contents into the head, and version 1's tables.
import numpy as np

def bins(xz, CX, NA):
    x, z = xz[:, 0], np.abs(xz[:, 1])
    ph = np.arctan2(z, -(x - CX)); r = np.hypot(x - CX, z)
    j = np.clip(np.round(ph / np.pi * (NA - 1)).astype(int), 0, NA - 1)
    out = np.full(NA, np.nan)
    for k in range(NA):
        s = r[j == k]
        if len(s): out[k] = s.max()
    return out
def fill_inside(r, NA):
    ok = ~np.isnan(r)
    if ok.sum() < 2: return r, ok
    lo, hi = np.argmax(ok), NA - 1 - np.argmax(ok[::-1])
    o = r.copy(); idx = np.arange(NA)
    o[lo:hi + 1] = np.interp(idx[lo:hi + 1], idx[ok], r[ok])
    cov = np.zeros(NA, bool); cov[lo:hi + 1] = True
    return o, cov


def make_rings(X, tris, E, NA=97, DY=0.25, NAPE=(3.0, 4.5)):
    """half-rings by height (Y, R about x = CX) of the skin X[tris] in the model frame (cm), its eyes at E;
    also R as it was with the ears taken out, before the neck, nape and jaw were reshaped (Re), and with
    the neck and nape reshaped but not yet the chin's underside (Rn), so a mesh can follow the edits it
    needs (hbm-head.py: a mesh keeps its own chin; the slope under it is for the rig's coarse grid)"""
    import numpy as np
    from scipy.ndimage import gaussian_filter1d, minimum_filter1d, maximum_filter1d, grey_closing
    PHI = np.linspace(0, np.pi, NA)
    # ---- the skin's faces (the body group), cut by planes y = const into half-rings
    T = X[tris]                                                            # (n, 3, 3)
    keep = (T[:, :, 1].max(1) > -8) & (np.abs(T[:, :, 2]).max(1) < 13) & (T[:, :, 0].min(1) > -24)
    T = T[keep]
    top = X[np.unique(tris), 1].max()
    Y = np.round(np.arange(-4.6, top - 0.1 + 1e-9, DY), 3)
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
    Re = R.copy()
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
    # From the column's top (NAPE[0], 3 by default) to under the occiput (head-relative: NAPE[1], 4.5,
    # below the eyes), fading out
    # towards the sides (the jaw's angle and under the ears keep the mesh's).
    ia, ib = int(np.argmin(np.abs(Y - NAPE[0]))), int(np.argmin(np.abs(Y - (E[1] - NAPE[1]))))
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
    Rn = R.copy()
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
    # (not over the vault's last 4 cm: past the top the rows are empty, and a closing would carry the
    # rows under them up into a flat lid)
    off = (PHI < np.radians(150))[None, :] & (Y < top - 4)[:, None]
    R = np.where(off, grey_closing(R, size=(5, 5), mode="nearest"), R)
    alive = R.min(1) > 0.15
    i1 = int(np.max(np.where(alive)[0]))
    Y, R, Re, Rn = Y[:i1 + 1], R[:i1 + 1], Re[:i1 + 1], Rn[:i1 + 1]
    R = gaussian_filter1d(gaussian_filter1d(R, 0.6, axis=0, mode="nearest"), 0.6, axis=1, mode="nearest")
    print("rows", len(Y), "y", Y[0], Y[-1], "axis", CX, "neck half-width", round(wN, 2))
    return Y, R, Re, Rn, CX, PHI


def finish(Y, R, CX, NA, DY, PHI, EYE, M, note, body="male"):
    bins_ = lambda xz: bins(xz, CX, NA)
    fill = lambda r: fill_inside(r, NA)
    # ---- the lip-free base over the mouth: across |z| < 3 the front bowed smoothly from the cheeks
    lipTop, lipBot = M["upperLip"][-1][1], M["lowerLip"][-1][1]
    bare = {}
    for i, y in enumerate(Y):
        if not (lipBot - 0.5 <= y <= lipTop + 0.5): continue
        x = CX - R[i] * np.cos(PHI); z = R[i] * np.sin(PHI)
        front = np.arange(NA) >= np.argmax(z)
        zh = 3.0
        j = np.where(front & (z <= zh))[0]
        if len(j) < 3: continue
        j0 = j[0]
        xh = x[j0]; dxdz = (x[j0] - x[j0 - 1]) / (z[j0] - z[j0 - 1] - 1e-9)
        a = float(np.clip(-dxdz / (2 * zh), 0, 0.12))
        xb_ = np.minimum(x[j], xh + a * (zh ** 2 - z[j] ** 2))
        rb = R[i].copy()
        pts = np.c_[np.r_[x[~np.isin(np.arange(NA), j)], xb_], np.r_[z[~np.isin(np.arange(NA), j)], z[j]]]
        rb2, _ = fill(bins_(pts)); rb = np.where(np.isnan(rb2), rb, rb2)
        bare[round(float(y), 3)] = np.round(rb, 4).tolist()
    # ---- the midline outline (2D): front (phi = pi), back (phi = 0); pinned to the frame's lip ends
    xf = CX + R[:, -1]; xb = CX - R[:, 0]
    crown_y = float(Y[-1])
    def poly(ys, xs): return np.c_[xs, ys]
    ll, ul = M["lowerLip"][-1], M["upperLip"][-1]
    nk = (Y >= -4.6) & (Y < ll[1] - 0.15)
    neckFront = np.r_[poly(Y[nk], xf[nk]), [ll]]
    fc = Y > ul[1] + 0.15
    face = np.r_[[ul], poly(Y[fc], xf[fc])]
    # over the crown: front to back across the top row
    cr = poly(Y[::-1], xb[::-1])
    cranium = np.r_[[[float((xf[-1] + xb[-1]) / 2), crown_y + 0.15]], cr]
    def thin(a, step):
        keep = [0]
        for i in range(1, len(a) - 1):
            if np.hypot(*(a[i] - a[keep[-1]])) >= step: keep.append(i)
        keep.append(len(a) - 1); return a[keep]
    neckFront, face, cranium = thin(neckFront, 0.35), thin(face, 0.3), thin(cranium, 0.45)

    # ---- eyes
    ex, ey, ez = EYE

    # ---- the warp: template skin -> this skin above the mouth; the tract, palate and skull base held
    tpl = np.array(M["skinUpper"])
    def outline_his():
        return np.r_[poly(Y, xf), [[float((xf[-1] + xb[-1]) / 2), crown_y + 0.1]], poly(Y[::-1], xb[::-1])]
    his = outline_his()
    cen = np.array([-2.0, 12.0])
    def ray_hit(poly_, ang_):
        d = np.array([np.cos(ang_), np.sin(ang_)]); best = None
        for a, b in zip(poly_[:-1], poly_[1:]):
            e = b - a; M2 = np.array([d, -e]).T
            if abs(np.linalg.det(M2)) < 1e-9: continue
            s_, u = np.linalg.solve(M2, a - cen)
            if s_ > 0 and 0 <= u <= 1 and (best is None or s_ > best): best = s_
        return None if best is None else cen + best * d
    src, dst = [], []
    for a_ in np.radians(np.arange(-30, 215, 6)):
        p = ray_hit(tpl, a_); q = ray_hit(his, a_)
        if p is None or q is None or p[1] < 10.6: continue
        src.append(p); dst.append(q)
    # the back of the head down to 6 cm, the template's back to this one's
    for yy in np.arange(6.0, 10.6, 1.0):
        tb = tpl[np.argmin(np.abs(tpl[:, 1] - yy) + (tpl[:, 0] > -3) * 100)]
        src.append([tb[0], yy]); dst.append([float(np.interp(yy, Y, xb)), yy])
    anchors = [[x_, y_] for x_ in (-2.5, -1.0, 1.0, 3.0, 5.0) for y_ in (-4.0, -1.0, 2.0, 5.0, 8.0)]
    anchors += [[0.93, 9.6], [3.0, 9.5], [5.36, 9.36], [-0.5, 9.5], [-4.45, 9.6], [-3.35, 9.6], [-2.8, 9.45], [6.19, 7.95]]
    src += anchors; dst += anchors
    src, dst = np.array(src, float), np.array(dst, float)
    def U(r): return np.where(r > 0, r * r * np.log(r + 1e-12), 0)
    n = len(src); K = U(np.hypot(*(src[:, None, :] - src[None, :, :]).transpose(2, 0, 1)))
    Pm = np.c_[np.ones(n), src]
    A = np.zeros((n + 3, n + 3)); A[:n, :n] = K + 1e-3 * np.eye(n); A[:n, n:] = Pm; A[n:, :n] = Pm.T
    sol = np.linalg.solve(A, np.r_[dst, np.zeros((3, 2))])
    warp = {"centers": np.round(src, 4).tolist(), "w": np.round(sol[:n], 6).tolist(), "a": np.round(sol[n:], 6).tolist()}
    def warp_pt(p):
        r = np.hypot(*(src - p).T); return sol[n] + sol[n + 1] * p[0] + sol[n + 2] * p[1] + U(r) @ sol[:n]
    print("warp check: template eye", np.round(warp_pt(np.array([6.5, 15.4])), 2), "eye", ex, ey, "; crown", np.round(warp_pt(np.array([-2.2, 22.7])), 2))

    # ---- tables the format keeps (version 1's), derived from the rings
    xs_all = CX - R * np.cos(PHI); zs_all = R * np.sin(PHI)
    width = zs_all.max(1); jw = zs_all.argmax(1)
    widest = (xs_all[np.arange(len(Y)), jw] - xb) / np.maximum(1e-6, xf - xb)
    plane = []
    for i in range(len(Y)):
        fr = np.arange(NA) >= jw[i]; zz = zs_all[i, fr]; xx = xs_all[i, fr]
        plane.append(float(np.interp(2.0, zz[::-1], xx[::-1])))
    sel = (Y >= 3.4) & (Y <= 16.1)
    tab = lambda v, s=slice(None): np.round(np.c_[Y[s], np.asarray(v)[s]], 3).tolist()
    form = {"version": 2, "units": "cm", "body": body, "note": note,
            "neckFront": np.round(neckFront, 3).tolist(), "face": np.round(face, 3).tolist(), "cranium": np.round(cranium, 3).tolist(),
            "width": tab(np.clip(width, 0.25, 15)), "widest": tab(np.clip(widest, 0, 1)), "plane": tab(np.clip(plane, 2, 12), sel),
            "pf": tab(np.full(len(Y), 2.2)), "pb": tab(np.full(len(Y), 2.2)),
            "eye": [round(ex, 3), round(ey, 3)], "eyeZ": round(ez, 3), "grow": [0, 0, 0],
            "rings": {"y0": float(Y[0]), "dy": DY, "cx": CX, "r": np.round(R, 4).tolist(), "bare": bare},
            "warp": warp}
    return form
    print("eye", form["eye"], form["eyeZ"], "crown", crown_y, "neckFront", len(neckFront), "face", len(face), "cranium", len(cranium), "bare rows", len(bare))
    for y in (0, 4, 8, 10, 12, 14, 16, 18, 20, 22):
        i = int(np.argmin(np.abs(Y - y)))
        print(f"y {y:5.1f} front {xf[i]:6.2f} back {xb[i]:6.2f} halfwidth {width[i]:5.2f}")
