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
