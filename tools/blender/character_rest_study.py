"""Build the milestone 16 rest-pose study in Blender 4.5.2.

Run with: blender --background --python-exit-code 1 --python character_rest_study.py -- OUTPUT
The study saves the weighted rigs in rest pose, then saves and exports the authored clips.
"""

import json
import struct
import sys
from pathlib import Path

import bpy
from mathutils import Vector


def material(name, color):
    surface = bpy.data.materials.new(name)
    surface.diffuse_color = (*color, 1.0)
    surface.use_nodes = True
    shader = surface.node_tree.nodes.get("Principled BSDF")
    shader.inputs["Base Color"].default_value = surface.diffuse_color
    shader.inputs["Roughness"].default_value = 0.76
    return surface


def rig(name, bones):
    armature = bpy.data.armatures.new(name)
    actor = bpy.data.objects.new(name, armature)
    bpy.context.collection.objects.link(actor)
    bpy.context.view_layer.objects.active = actor
    actor.show_in_front = True
    bpy.ops.object.mode_set(mode="EDIT")
    for key, head, tail, parent in bones:
        bone = armature.edit_bones.new(key)
        bone.head, bone.tail = head, tail
        if parent:
            bone.parent = armature.edit_bones[parent]
    bpy.ops.object.mode_set(mode="OBJECT")
    return actor


def oval(name, center, radii, surface, bone=None, direction=None, angular=False):
    if angular:
        bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=2, location=center)
    else:
        bpy.ops.mesh.primitive_uv_sphere_add(segments=12, ring_count=8, location=center)
    obj = bpy.context.object
    obj.name = name
    obj.scale = radii
    if direction is not None:
        obj.rotation_mode = "QUATERNION"
        obj.rotation_quaternion = direction.to_track_quat("Z", "Y")
    obj.data.materials.append(surface)
    if bone:
        group = obj.vertex_groups.new(name=bone)
        group.add(list(range(len(obj.data.vertices))), 1.0, "REPLACE")
    return obj


def limb(name, start, end, widths, surface, bone):
    start, end = Vector(start), Vector(end)
    direction = end - start
    return oval(name, (start + end) * 0.5, (*widths, direction.length * 0.61), surface,
                bone, direction)


def join_parts(parts, name):
    bpy.ops.object.select_all(action="DESELECT")
    for part in parts:
        part.select_set(True)
    bpy.context.view_layer.objects.active = parts[0]
    bpy.ops.object.join()
    mesh = bpy.context.object
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    mesh.name = name
    return mesh


def skin(actor, parts):
    mesh = join_parts(parts, f"{actor.name} Mesh")
    mesh.parent = actor
    modifier = mesh.modifiers.new("Skin", "ARMATURE")
    modifier.object = actor
    return actor


def scout(palette):
    bones = [
        ("Root", (0, 0, 0), (0, 0, 0.25), None),
        ("Torso", (0, 0, 0.88), (0, 0, 1.45), "Root"),
        ("Head", (0, 0, 1.48), (0, 0, 1.75), "Torso"),
        ("HeadAim", (0, -0.02, 1.61), (0, -0.02, 1.69), "Head"),
    ]
    coat, cloth, leather, face, hair, brass = (palette[key] for key in
        ("coat", "cloth", "leather", "face", "hair", "brass"))
    parts = [
        oval("Tunic", (0, 0, 1.2), (0.24, 0.145, 0.32), coat, "Torso"),
        oval("Coat tails", (0, 0.01, 0.91), (0.225, 0.133, 0.215), coat, "Torso"),
        oval("Belt", (0, -0.006, 1.01), (0.227, 0.151, 0.051), leather, "Torso"),
        oval("Buckle", (0.032, -0.154, 1.015), (0.06, 0.023, 0.035), brass, "Torso", angular=True),
        oval("Collar", (0, 0.01, 1.45), (0.15, 0.112, 0.08), cloth, "Torso"),
        oval("Face", (0, -0.022, 1.63), (0.115, 0.108, 0.146), face, "Head"),
        oval("Hair", (0, 0.018, 1.694), (0.122, 0.104, 0.112), hair, "Head", angular=True),
        oval("Pack", (0, 0.145, 1.22), (0.164, 0.118, 0.2), leather, "Torso", angular=True),
    ]
    for sign, side in [(-1, "L"), (1, "R")]:
        shoulder, elbow, wrist = ((sign * 0.21, 0, 1.38), (sign * 0.31, -0.014, 1.19),
                                  (sign * 0.39, -0.062, 1.03))
        hip, knee, ankle = (sign * 0.102, 0, 0.92), (sign * 0.139, -0.008, 0.52), (sign * 0.15, 0.015, 0.13)
        upper, lower, hand = f"UpperArm.{side}", f"Forearm.{side}", f"Hand.{side}"
        thigh, shin, boot = f"Thigh.{side}", f"Shin.{side}", f"Foot.{side}"
        finger = (sign * 0.415, -0.07, 0.944)
        bones.extend([
            (upper, shoulder, elbow, "Torso"), (lower, elbow, wrist, upper),
            (hand, wrist, finger, lower), (thigh, hip, knee, "Root"),
            (shin, knee, ankle, thigh), (boot, ankle, (sign * 0.15, -0.15, 0.06), shin),
        ])
        parts.extend([
            limb(upper, shoulder, elbow, (0.088, 0.085), coat, upper),
            limb(lower, elbow, wrist, (0.067, 0.062), cloth, lower),
            limb(hand, wrist, finger, (0.049, 0.05), face, hand),
            limb(thigh, hip, knee, (0.115, 0.101), cloth, thigh),
            limb(shin, knee, ankle, (0.086, 0.085), leather, shin),
            oval(boot, (sign * 0.15, -0.052, 0.084), (0.087, 0.148, 0.084), leather, boot),
            oval(f"Eye.{side}", (sign * 0.041, -0.115, 1.643), (0.016, 0.014, 0.013), hair, "Head"),
        ])
    bones.append(("HandSocket", (0.407, -0.086, 0.985), (0.407, -0.086, 1.075), "Hand.R"))
    return skin(rig("Trail scout", bones), parts)


def mossback(name, shell, threatened, palette, armature=None):
    bones = [
        ("Root", (0, 0, 0), (0, 0, 0.24), None),
        ("Trunk", (0, 0.16, 0.53), (0, -0.27, 0.67), "Root"),
        ("Head", (0, -0.28, 0.62), (0, -0.63, 0.66), "Trunk"),
        ("HeadAim", (0, -0.58, 0.73), (0, -0.58, 0.79), "Head"),
        ("HandSocket", (0, -0.7, 0.53), (0, -0.7, 0.61), "Head"),
        ("Tail", (0, 0.32, 0.55), (0, 0.7, 0.42), "Trunk"),
    ]
    stone, dark, horn = palette["stone"], palette["hair"], palette["brass"]
    parts = [
        oval("Body", (0, 0.022, 0.56), (0.345, 0.53, 0.323), stone, "Trunk", angular=True),
        oval("Shell", (0, 0.097, 0.76), (0.375, 0.46, 0.285), shell, "Trunk", angular=True),
        oval("Muzzle", (0, -0.535, 0.575), (0.228, 0.235, 0.19), stone, "Head", angular=True),
        limb("Tail", (0, 0.34, 0.56), (0, 0.7, 0.41), (0.107, 0.098), stone, "Tail"),
    ]
    for sign, side in [(-1, "L"), (1, "R")]:
        parts.append(oval(f"Eye.{side}", (sign * 0.167, -0.665, 0.649), (0.047, 0.037, 0.043), horn, "Head"))
        parts.append(oval(f"Pupil.{side}", (sign * 0.18, -0.698, 0.651), (0.021, 0.017, 0.026), dark, "Head"))
        for longitudinal, row in [(-0.255, "Front"), (0.272, "Hind")]:
            joint = (sign * 0.233, longitudinal, 0.48)
            foot = (sign * 0.35, longitudinal - 0.055, 0.12)
            key = f"{row}Leg.{side}"
            bones.append((key, joint, foot, "Trunk"))
            parts.extend([
                limb(key, joint, foot, (0.121, 0.128), stone, key),
                oval(f"{row}Foot.{side}", (foot[0], foot[1] - 0.035, 0.09), (0.124, 0.142, 0.09), stone, key),
            ])
        if threatened:
            parts.append(limb(f"Guard horn.{side}", (sign * 0.158, -0.49, 0.69),
                              (sign * 0.278, -0.55, 1.15), (0.085, 0.079), horn, "Head"))
        else:
            parts.append(oval(f"Shell plate.{side}", (sign * 0.213, 0.085, 0.91),
                              (0.126, 0.21, 0.118), palette["moss_tip"], "Trunk", angular=True))
    if armature is None:
        actor = rig(name, bones)
    else:
        actor = bpy.data.objects.new(name, armature)
        bpy.context.collection.objects.link(actor)
        actor.show_in_front = True
    return skin(actor, parts)


def staff(palette):
    leather, brass, coat = (palette[key] for key in ("leather", "brass", "coat"))
    parts = [
        oval("Wooden shaft", (0, 0, -0.06), (0.026, 0.024, 0.49), leather),
        oval("Leather grip", (0, 0, 0), (0.034, 0.032, 0.105), palette["cloth"]),
        oval("Upper ferrule", (0, 0, 0.314), (0.065, 0.045, 0.076), brass, angular=True),
        oval("Trail stone", (0, 0, 0.397), (0.046, 0.034, 0.082), coat, angular=True),
        oval("Foot ferrule", (0, 0, -0.511), (0.032, 0.029, 0.056), brass),
    ]
    item = join_parts(parts, "Waystaff")
    return item


def aim(obj, point):
    obj.rotation_euler = (Vector(point) - obj.location).to_track_quat("-Z", "Y").to_euler()


def light(name, position, energy, size, color):
    data = bpy.data.lights.new(name, "AREA")
    data.energy, data.shape, data.size, data.color = energy, "DISK", size, color
    obj = bpy.data.objects.new(name, data)
    bpy.context.collection.objects.link(obj)
    obj.location = position
    aim(obj, (0, 0, 0.6))


def walk_pose(amount, humanoid):
    if humanoid:
        return {
            "Torso": ((0.04, amount * 0.04, 0.0), (0, 0.025 * abs(amount), 0)),
            "UpperArm.L": (-amount * 0.38, 0, 0), "UpperArm.R": (amount * 0.38, 0, 0),
            "Thigh.L": (amount * 0.55, 0, 0), "Thigh.R": (-amount * 0.55, 0, 0),
            "Shin.L": (max(0, -amount) * 0.35, 0, 0), "Shin.R": (max(0, amount) * 0.35, 0, 0),
        }
    return {
        "Trunk": ((0, amount * 0.07, 0), (0, 0, 0.025 * abs(amount))),
        "Head": (-amount * 0.07, 0, 0), "Tail": (0, 0, amount * 0.15),
        "FrontLeg.L": (amount * 0.36, 0, 0), "FrontLeg.R": (-amount * 0.36, 0, 0),
        "HindLeg.L": (-amount * 0.36, 0, 0), "HindLeg.R": (amount * 0.36, 0, 0),
    }


def clips(humanoid):
    neutral = {}
    rest = {"Torso": (0.025, -0.022, 0.012)} if humanoid else {"Head": (0.085, 0, 0), "Tail": (0, 0, 0.13)}
    if humanoid:
        windup = {"Torso": (-0.1, 0.26, 0.12), "UpperArm.R": (-0.62, 0.08, -0.28),
                  "Forearm.R": (-0.44, 0.0, 0.0), "Hand.R": (0.16, 0.0, 0.0)}
        contact = {"Torso": (0.12, -0.26, -0.09), "UpperArm.R": (0.96, -0.2, -0.35),
                   "Forearm.R": (0.32, 0, 0), "Hand.R": (-0.15, 0, 0)}
        fall = {"Root": ((-1.49, 0.0, 0.0), (0, 0.18, 0)), "UpperArm.R": (-0.5, 0, 0),
                "UpperArm.L": (0.32, 0, 0), "Thigh.R": (0.21, 0, 0)}
    else:
        windup = {"Head": (-0.25, 0, 0), "Trunk": (-0.11, 0, 0), "Tail": (0, 0, 0.27)}
        contact = {"Head": ((0.32, 0, 0), (0, 0.16, 0)), "Trunk": (0.13, 0, 0),
                   "FrontLeg.L": (0.25, 0, 0), "FrontLeg.R": (0.25, 0, 0)}
        fall = {"Root": ((0, -1.35, 0), (0, 0.42, 0)), "FrontLeg.L": (0.45, 0, 0), "Head": (0.19, 0, 0)}
    return {
        "Idle": [(1, neutral), (17, rest), (33, neutral)],
        "Walk": [(1, walk_pose(1, humanoid)), (7, walk_pose(0, humanoid)),
                 (13, walk_pose(-1, humanoid)), (19, walk_pose(0, humanoid)), (25, walk_pose(1, humanoid))],
        "Attack": [(1, neutral), (5, windup), (9, contact), (19, neutral)],
        "Death": [(1, neutral), (7, windup), (21, fall), (25, fall)],
    }


def author_clips(actor, humanoid):
    animation = actor.animation_data_create()
    animation.use_nla = False
    for role, keys in clips(humanoid).items():
        action = bpy.data.actions.new(f"{actor.name} {role}")
        animation.action = action
        for frame, pose in keys:
            for bone in actor.pose.bones:
                bone.rotation_mode = "XYZ"
                value = pose.get(bone.name, (0.0, 0.0, 0.0))
                if len(value) == 2:
                    rotation, location = value
                else:
                    rotation, location = value, (0.0, 0.0, 0.0)
                bone.rotation_euler = rotation
                bone.location = location
                bone.keyframe_insert(data_path="rotation_euler", frame=frame, group=bone.name)
                bone.keyframe_insert(data_path="location", frame=frame, group=bone.name)
        action_slot = animation.action_slot
        animation.action = None
        track = animation.nla_tracks.new()
        track.name = role
        strip = track.strips.new(role, keys[0][0], action)
        strip.action_slot = action_slot
    animation.use_nla = True


def export_character(actor, key, output, humanoid):
    actor.location = (0, 0, 0)
    author_clips(actor, humanoid)
    bpy.ops.object.select_all(action="DESELECT")
    actor.select_set(True)
    for child in actor.children:
        child.select_set(True)
    bpy.context.view_layer.objects.active = actor
    bpy.context.scene.frame_set(1)
    path = output / f"{key}.glb"
    bpy.ops.export_scene.gltf(filepath=str(path), export_format="GLB",
                             use_selection=True, export_animation_mode="NLA_TRACKS",
                             export_anim_slide_to_zero=True)
    encoded = path.read_bytes()
    (json_size,) = struct.unpack_from("<I", encoded, 12)
    names = {clip["name"] for clip in json.loads(encoded[20:20 + json_size])["animations"]}
    desired = {"Idle", "Walk", "Attack", "Death"}
    if names != desired:
        raise RuntimeError(f"{path.name}: expected clips {desired}, exported {names}")
    contact_time = (9 - 1) / bpy.context.scene.render.fps
    attack_markers = [{"name": "impact", "time": contact_time}]
    if humanoid:
        attack_markers.append({"name": "release", "time": contact_time})
    annotations = {
        "version": 1,
        "camera": "HeadAim",
        "hand": "HandSocket",
        "walk_stride": 2.0 if humanoid else 1.15,
        "roles": {name.lower(): name for name in sorted(names)},
        "markers": {"Attack": attack_markers},
    }
    (output / f"{key}.character.json").write_text(json.dumps(annotations, indent=2) + "\n", encoding="utf-8")


def main(output):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    palette = {key: material(key, color) for key, color in {
        "coat": (0.065, 0.32, 0.27), "cloth": (0.15, 0.17, 0.22),
        "leather": (0.22, 0.124, 0.065), "face": (0.58, 0.34, 0.208), "hair": (0.058, 0.035, 0.027),
        "brass": (0.72, 0.45, 0.16), "stone": (0.26, 0.34, 0.325),
        "moss": (0.20, 0.36, 0.105), "moss_tip": (0.39, 0.48, 0.18), "clay": (0.5, 0.185, 0.092),
    }.items()}
    player = scout(palette)
    monster = mossback("Mossback", palette["moss"], False, palette)
    guard = mossback("Mossback guard", palette["clay"], True, palette, monster.data)
    player.location.x = -1.48
    monster.location.x = 0.12
    guard.location.x = 1.65
    item = staff(palette)
    item.location = (player.location.x + 0.415, -0.108, 0.977)
    item.rotation_euler.y = -0.18

    bpy.ops.mesh.primitive_plane_add(size=200, location=(0, 0, -0.006))
    bpy.context.object.data.materials.append(material("Study floor", (0.162, 0.205, 0.205)))
    scene = bpy.context.scene
    scene.world = bpy.data.worlds.new("Study ambient")
    scene.world.use_nodes = True
    scene.world.node_tree.nodes.get("Background").inputs["Strength"].default_value = 0.34
    light("Key", (-3.5, -4.0, 5.2), 560, 4.2, (1.0, 0.89, 0.74))
    light("Fill", (3.0, -1.5, 3.1), 260, 3.3, (0.68, 0.82, 1.0))
    light("Rim", (0.5, 3.2, 4.4), 440, 3.0, (1.0, 0.84, 0.68))
    bpy.ops.object.camera_add(location=(1.95, -7.95, 3.86))
    camera = bpy.context.object
    aim(camera, (0.075, 0.0, 0.76))
    camera.data.type = "ORTHO"
    camera.data.ortho_scale = 5.25
    scene.camera = camera
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = 24
    scene.cycles.use_denoising = True
    scene.render.resolution_x = 1200
    scene.render.resolution_y = 580
    scene.render.resolution_percentage = 100
    output.mkdir(parents=True, exist_ok=True)
    scene.render.filepath = str(output / "character-rest-study.png")
    bpy.ops.wm.save_as_mainfile(filepath=str(output / "character-rest-study.blend"))
    bpy.ops.render.render(write_still=True)
    sources = output / "source" / "characters"
    sources.mkdir(parents=True, exist_ok=True)
    export_character(player, "trail-scout", sources, True)
    export_character(monster, "mossback", sources, False)
    export_character(guard, "mossback-guard", sources, False)
    item.location = (0, 0, 0)
    item.rotation_euler.y = 0
    bpy.ops.object.select_all(action="DESELECT")
    item.select_set(True)
    bpy.context.view_layer.objects.active = item
    items = sources / "items"
    items.mkdir(exist_ok=True)
    bpy.ops.export_scene.gltf(filepath=str(items / "waystaff.glb"), export_format="GLB",
                             use_selection=True, export_animations=False)
    player.location.x, monster.location.x, guard.location.x = -1.48, 0.12, 1.65
    item.location = (player.location.x + 0.415, -0.108, 0.977)
    item.rotation_euler.y = -0.18
    for actor in (player, monster, guard):
        for track in actor.animation_data.nla_tracks:
            track.mute = track.name != "Idle"
    scene.frame_set(1)
    bpy.ops.wm.save_as_mainfile(filepath=str(output / "character-animations.blend"))


if __name__ == "__main__":
    main(Path(sys.argv[sys.argv.index("--") + 1]).resolve())
