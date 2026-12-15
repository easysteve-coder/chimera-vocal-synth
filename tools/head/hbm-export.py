# Blender script: the realistic male and female bodies of Blender Studio's Human Base Meshes bundle
# (CC0) as OBJ files at one multires level, and their eyes' centres and radius, for hbm-head.py.
#   blender -b --factory-startup --disable-autoexec human_base_meshes_bundle.blend \
#     --python tools/head/hbm-export.py -- OUT_DIR [LEVEL=1]
# The two bodies share one topology (the same faces, vertex for vertex), so their heads blend.
import bpy, sys, os, json
args = sys.argv[sys.argv.index("--") + 1:]
out, level = args[0], int(args[1]) if len(args) > 1 else 1
os.makedirs(out, exist_ok=True)
eyes = {}
for body in ("male", "female"):
    o = bpy.data.objects[f"GEO-body_{body}_realistic"]
    for m in o.modifiers:
        if m.type == 'MULTIRES': m.levels = level
    bpy.context.view_layer.update()
    ev = o.evaluated_get(bpy.context.evaluated_depsgraph_get())
    me, mw = ev.to_mesh(), o.matrix_world
    with open(os.path.join(out, f"{body}.obj"), "w") as f:
        for v in me.vertices:
            p = mw @ v.co
            f.write(f"v {p.x:.6f} {p.y:.6f} {p.z:.6f}\n")
        for p in me.polygons: f.write("f " + " ".join(str(i + 1) for i in p.vertices) + "\n")
    ev.to_mesh_clear()
    for side in "LR":
        e = bpy.data.objects[f"GEO-body_{body}_realistic.eye.{side}"]
        ps = [e.matrix_world @ v.co for v in e.data.vertices]
        c = sum(ps, ps[0] * 0) / len(ps)
        eyes[f"{body}.{side}"] = {"c": list(c), "r": max((p - c).length for p in ps)}
json.dump(eyes, open(os.path.join(out, "eyes.json"), "w"), indent=1)
