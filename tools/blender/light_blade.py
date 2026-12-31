"""Export the original light blade, with the hand socket at its grip.

Run with: blender --background --python-exit-code 1 --python light_blade.py -- OUTPUT.glb
"""

import runpy
import sys
from pathlib import Path

import bpy


def light_blade(output):
    study = runpy.run_path(str(Path(__file__).with_name("character_rest_study.py")))
    material, oval, join_parts = (study[name] for name in ("material", "oval", "join_parts"))
    bpy.ops.wm.read_factory_settings(use_empty=True)
    steel = material("Blue steel face", (0.22, 0.42, 0.53))
    edge = material("Honed steel edge", (0.57, 0.77, 0.82))
    bronze = material("Bronze fittings", (0.64, 0.32, 0.09))
    leather = material("Russet leather grip", (0.24, 0.086, 0.043))

    # Diamond cross-sections make the blade read from the side and along its cutting edge.
    rings = [(0.10, 0.035, 0.012), (0.18, 0.061, 0.015), (0.53, 0.042, 0.009)]
    vertices = [
        point
        for height, width, depth in rings
        for point in [(width, 0, height), (0, depth, height),
                      (-width, 0, height), (0, -depth, height)]
    ]
    tip = len(vertices)
    vertices.append((0.015, 0, 0.68))
    faces = [(3, 2, 1, 0)]
    for base in (0, 4):
        for side in range(4):
            adjacent = (side + 1) % 4
            faces.append((base + side, base + adjacent, base + 4 + adjacent, base + 4 + side))
    faces.extend((8 + side, 8 + (side + 1) % 4, tip) for side in range(4))
    mesh = bpy.data.meshes.new("Faceted blade")
    mesh.from_pydata(vertices, [], faces)
    mesh.materials.append(steel)
    mesh.materials.append(edge)
    for face in mesh.polygons[1:]:
        face.material_index = (face.index // 2) % 2
    blade = bpy.data.objects.new("Steel blade", mesh)
    bpy.context.collection.objects.link(blade)
    parts = [
        blade,
        oval("Grip", (0, 0, 0), (0.031, 0.023, 0.103), leather),
        oval("Guard", (0, 0, 0.10), (0.113, 0.035, 0.025), bronze, angular=True),
        oval("Pommel", (0, 0, -0.105), (0.038, 0.029, 0.03), bronze, angular=True),
    ]
    join_parts(parts, "Light Blade")
    bpy.ops.export_scene.gltf(filepath=str(output), export_format="GLB",
                             use_selection=True, export_animations=False)


if __name__ == "__main__":
    light_blade(Path(sys.argv[sys.argv.index("--") + 1]).resolve())
