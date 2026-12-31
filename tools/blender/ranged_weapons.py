"""Export original ranged encounter attachments, with origins at their grips.

Run with: blender --background --python-exit-code 1 --python ranged_weapons.py -- OUTPUT_DIRECTORY
"""

import runpy
import sys
from pathlib import Path

import bpy
from mathutils import Vector

study = runpy.run_path(str(Path(__file__).with_name("character_rest_study.py")))
material, oval, join_parts = (study[name] for name in ("material", "oval", "join_parts"))


def segment(label, start, end, radius, surface):
    start = Vector(start)
    end = Vector(end)
    direction = end - start
    bpy.ops.mesh.primitive_cylinder_add(
        vertices=8, radius=radius, depth=direction.length, location=(start + end) / 2,
    )
    part = bpy.context.object
    part.name = label
    part.rotation_mode = "QUATERNION"
    part.rotation_quaternion = direction.to_track_quat("Z", "Y")
    part.data.materials.append(surface)
    return part


def limbs(points, surface):
    return [
        segment("Laminated limb", start, end, radius, surface)
        for (start, end, radius) in zip(points, points[1:], (0.024, 0.037, 0.037, 0.024))
    ]


def bow(ash, brass, cord):
    points = [(0.16, 0, -0.64), (0.04, 0, -0.39), (0, 0, 0),
              (0.04, 0, 0.39), (0.16, 0, 0.64)]
    return limbs(points, ash) + [
        segment("Bowstring", points[0], points[-1], 0.007, cord),
        oval("Bow wrap", (0, 0, 0), (0.048, 0.043, 0.105), brass),
    ]


def crossbow(ash, brass, cord):
    points = [(-0.36, 0, 0.32), (-0.20, 0, 0.44), (0, 0, 0.49),
              (0.20, 0, 0.44), (0.36, 0, 0.32)]
    return limbs(points, brass) + [
        segment("Crossbow string", points[0], points[-1], 0.007, cord),
        oval("Ash stock", (0, 0, 0.15), (0.063, 0.07, 0.39), ash, angular=True),
        oval("Brass bridge", (0, 0, 0.34), (0.085, 0.083, 0.066), brass, angular=True),
    ]


def launcher(ash, brass, stone):
    return [
        oval("Ash grip", (0, 0, 0), (0.057, 0.072, 0.13), ash),
        oval("Ceramic barrel", (0, 0, 0.29), (0.12, 0.115, 0.34), stone, angular=True),
        oval("Cast brass collar", (0, 0, 0.42), (0.15, 0.144, 0.071), brass, angular=True),
        oval("Front stone recess", (0, 0, 0.60), (0.083, 0.080, 0.047), ash, angular=True),
    ]


def export(output):
    output.mkdir(parents=True, exist_ok=True)
    for name, model in [
        ("trail-bow", bow), ("field-crossbow", crossbow), ("stone-launcher", launcher),
    ]:
        bpy.ops.wm.read_factory_settings(use_empty=True)
        ash = material("Dark ash", (0.32, 0.14, 0.047))
        brass = material("Warm brass", (0.74, 0.43, 0.11))
        accent = (0.16, 0.37, 0.41) if model is launcher else (0.55, 0.46, 0.29)
        parts = model(ash, brass, material("Accent", accent))
        join_parts(parts, name)
        bpy.ops.export_scene.gltf(
            filepath=str(output / f"{name}.glb"),
            export_format="GLB", use_selection=True, export_animations=False,
        )


if __name__ == "__main__":
    export(Path(sys.argv[sys.argv.index("--") + 1]).resolve())
