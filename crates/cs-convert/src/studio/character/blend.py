# CONV-068: saves a .blend from a character exported as glTF binary (ENG-166).
#
# Run by cs-convert in Blender's background mode with factory settings, no add-ons and no network:
#     blender -b --factory-startup --offline-mode --python-exit-code 1 --python blend.py -- <file.glb> <file.blend>
# It imports the .glb with Blender's own glTF importer, applies the export's notes it can, and saves the .blend. The
# notes are the materials' extras, read from the .glb itself (the importer keeps them as custom properties too, which
# serve when the file has none for a material):
# - a material's blending follows its "cs_blend" note alone, never its name, with the engine's factors from
#   "cs_blend_factors" when the note has them:
#   - "add" (additive blending, which glTF cannot say) becomes an emission shader added over what is behind it,
#     Emission + Transparent through an Add Shader, drawn blended; with the source factor "src_alpha" the emission is
#     weighted by the material's alpha (a Mix Shader from Transparent to the sum, by alpha), as the engine weighs it;
#     with "zero" nothing is added (Transparent alone);
#   - "alpha" is drawn alpha-blended when the file's alphaMode is BLEND (or the file does not have the material), and
#     otherwise left as the importer set it from OPAQUE or MASK, which the export picks by the texture's alpha
#     (ENG-165, Q-2203); the factors of a multiplying blend ("zero" and "src_colour", or "dst_colour" and "zero")
#     make it a Transparent BSDF tinted by the base colour, which multiplies what is behind it;
#   - "none", no note or a value this script does not know leaves the material as imported (an unknown value is
#     logged on one line);
# - a material whose flipbook the export notes (Q-1865: "cs_texture_frames", the frame textures with "fps" or
#   "frame_rate" and an optional "loop_mode"; or "cs_texture_sequence", a texture sequence asset's) shows it as an
#   image sequence: each frame's image, embedded in the .glb under its texture's name, is written as numbered PNGs in
#   "<blend name>_frames/<material>/" beside the .blend, one image a scene frame over one cycle at the scene's frame
#   rate, and the material's image textures take that sequence (Image source SEQUENCE; the image user's duration,
#   start at the first frame of the animation the importer plays, cyclic unless the flipbook plays once, refreshed on
#   frame changes). Frames before the first that has a texture show that one, as the exported mesh draws it; a later
#   frame that draws nothing is a transparent image. Without every frame's image the material keeps its first frame,
#   logged on one line;
# - the "fx:" nodes (the effects' places, ENG-166) stay empties, shown as plain axes;
# - each armature's bones draw as their joints (Q-2204): a sphere at each joint and a cone to each child, in the bone's
#   own axes, as custom shapes of its pose bones, since Blender draws a bone along its local +Y and the player
#   skeletons' next joint lies along -Y or X. Display only: no bone is re-rolled or rotated, and no key changes.
# Unskinned plugs' and glows' flipbooks are STEP scale keys, which the importer animates as they are.
# Any error ends Blender with a non-zero exit code (--python-exit-code), and cs-convert keeps the .glb.

import json
import os
import re
import struct
import sys
import zlib

import bpy


def arguments():
    argv = sys.argv
    if "--" not in argv:
        raise SystemExit("usage: blend.py -- <file.glb> <file.blend>")
    rest = argv[argv.index("--") + 1:]
    if len(rest) != 2:
        raise SystemExit("usage: blend.py -- <file.glb> <file.blend>")
    return rest[0], rest[1]


def read_glb(path):
    """The JSON and the binary chunk of a glTF binary file."""
    with open(path, "rb") as file:
        data = file.read()
    magic, version, length = struct.unpack_from("<4sII", data, 0)
    if magic != b"glTF" or version != 2 or length > len(data):
        raise ValueError(f"{path} is not a glTF 2.0 binary")
    gltf, binary, offset = None, b"", 12
    while offset + 8 <= length:
        size, kind = struct.unpack_from("<II", data, offset)
        chunk = data[offset + 8:offset + 8 + size]
        if kind == 0x4E4F534A:
            gltf = json.loads(chunk.decode("utf-8"))
        elif kind == 0x004E4942:
            binary = chunk
        offset += 8 + size
    if gltf is None:
        raise ValueError(f"{path} has no JSON chunk")
    return gltf, binary


ALPHA_MODE = "gltf_alpha_mode"


def material_notes(gltf):
    """Each glTF material's extras, by its name (the importer names a material after it), with its alphaMode (glTF's
    default OPAQUE when absent) as `ALPHA_MODE`."""
    return {
        material["name"]: {**material.get("extras", {}), ALPHA_MODE: material.get("alphaMode", "OPAQUE")}
        for material in gltf.get("materials", [])
        if "name" in material
    }


def note(material, notes, key):
    """The export's note `key` of `material`: from the file's extras, else its custom properties."""
    extras = notes.get(material.name, {})
    if key in extras:
        return extras[key]
    return material[key] if key in material else None


def image_bytes(gltf, binary):
    """The PNG bytes of each embedded image, by its name (the export names it after its texture asset ID)."""
    images = {}
    for image in gltf.get("images", []):
        if "name" not in image or "bufferView" not in image:
            continue
        view = gltf["bufferViews"][image["bufferView"]]
        start = view.get("byteOffset", 0)
        images[image["name"]] = binary[start:start + view["byteLength"]]
    return images


def transparent_png():
    """A 1 by 1 transparent PNG: the frame of a flipbook that draws nothing."""

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    header = struct.pack(">IIBBBBB", 1, 1, 8, 6, 0, 0, 0)
    pixels = zlib.compress(b"\0\0\0\0\0")
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", pixels) + chunk(b"IEND", b"")


def flipbook(material, notes):
    """The material's flipbook from its notes (Q-1865): its frame textures (None for a frame that draws nothing), its
    rate in frames a second and how it ends ("loop", "once" or "ping-pong"); None without one."""
    frames = note(material, notes, "cs_texture_frames")
    if isinstance(frames, dict) and "frames" in frames:
        rate = frames.get("fps", frames.get("frame_rate"))
        end = frames.get("loop_mode", "loop")
    else:
        frames = note(material, notes, "cs_texture_sequence")
        if not isinstance(frames, dict) or "frames" not in frames:
            return None
        rate = frames.get("frame_rate")
        end = frames.get("loop_mode", "loop")
    textures = list(frames["frames"])
    if len(textures) < 2 or not rate or float(rate) <= 0 or end not in ("loop", "once", "ping-pong"):
        return None
    return textures, float(rate), end


def sequence_of(count, rate, end, fps):
    """The frame each image of the sequence shows, one image a scene frame at `fps` frames a second, over one cycle:
    the flipbook's frames at `rate` frames a second, then again ("loop"), back and on again ("ping-pong") or its last
    frame held ("once", the sequence not cycling)."""
    steps = 2 * (count - 1) if end == "ping-pong" else count
    length = max(1, round(steps * fps / rate))
    shown = []
    for image in range(length):
        step = image * steps // length
        shown.append(step if step < count else steps - step)
    return shown


def frames_folder(blend):
    """The folder beside the .blend that holds its image sequences."""
    stem = os.path.splitext(os.path.basename(blend))[0]
    return os.path.join(os.path.dirname(os.path.abspath(blend)), stem + "_frames")


def make_sequence(material, frames, images, blend, start, fps):
    """The material's image texture made an image sequence of its flipbook's frames (Q-1865), written as numbered
    PNGs beside the .blend, one a scene frame from frame `start`. Frames before the first that has a texture show that
    one, as the exported mesh draws it (and the engine's first frame does): the sequence starts on what the file
    shows. False, logged, when a frame's image is not in the file; False when no frame has a texture."""
    textures, rate, end = frames
    lead = next((index for index, texture in enumerate(textures) if texture is not None), None)
    if lead is None:
        return False
    textures = [textures[lead]] * lead + textures[lead:]
    missing = [texture for texture in textures if texture is not None and texture not in images]
    if missing:
        print(f"cs_texture_frames: material {material.name!r} lacks {len(missing)} frame images; it shows its first")
        return False
    nodes = [node for node in material.node_tree.nodes if node.type == "TEX_IMAGE" and node.image is not None]
    if not nodes:
        return False
    safe = re.sub(r"[^A-Za-z0-9._-]", "_", material.name)
    folder = os.path.join(frames_folder(blend), safe)
    os.makedirs(folder, exist_ok=True)
    shown = sequence_of(len(textures), rate, end, fps)
    blank = transparent_png()
    first = None
    for number, frame in enumerate(shown, start=1):
        path = os.path.join(folder, f"{number:04d}.png")
        texture = textures[frame]
        with open(path, "wb") as file:
            file.write(blank if texture is None else images[texture])
        first = first or path
    image = bpy.data.images.load(first)
    image.source = "SEQUENCE"
    image.filepath = "//" + os.path.relpath(first, os.path.dirname(os.path.abspath(blend))).replace(os.sep, "/")
    for node in nodes:
        node.image = image
        user = node.image_user
        user.frame_duration = len(shown)
        user.frame_start = int(start)
        user.frame_offset = 0
        user.use_cyclic = end != "once"
        user.use_auto_refresh = True
    material["cs_texture_frames_applied"] = len(shown)
    return True


def first_frame(scene):
    """The scene frame of an animation's time 0: the first frame of the action the importer plays, else the scene's
    first frame."""
    starts = [
        obj.animation_data.action.frame_range[0]
        for obj in bpy.data.objects
        if obj.animation_data is not None and obj.animation_data.action is not None
    ]
    return min(starts) if starts else scene.frame_start


def principled(nodes):
    return next((node for node in nodes if node.type == "BSDF_PRINCIPLED"), None)


def base_colour(nodes):
    """The base colour socket's link source and default of the material's Principled BSDF, if any."""
    node = principled(nodes)
    if node is None:
        return None, (1.0, 1.0, 1.0, 1.0)
    socket = node.inputs["Base Color"]
    source = socket.links[0].from_socket if socket.is_linked else None
    return source, tuple(socket.default_value)


def alpha_of(nodes):
    """The alpha socket's link source and default of the material's Principled BSDF, if any."""
    node = principled(nodes)
    if node is None or "Alpha" not in node.inputs:
        return None, 1.0
    socket = node.inputs["Alpha"]
    source = socket.links[0].from_socket if socket.is_linked else None
    return source, socket.default_value


def output_of(nodes):
    output = next((node for node in nodes if node.type == "OUTPUT_MATERIAL"), None)
    return output if output is not None else nodes.new("ShaderNodeOutputMaterial")


def blended(material, applied):
    if hasattr(material, "surface_render_method"):
        material.surface_render_method = "BLENDED"
    else:
        material.blend_method = "BLEND"
    material["cs_blend_applied"] = applied


def factors(material, notes):
    """The engine's (source, destination) blend factors, or None without the note."""
    pair = note(material, notes, "cs_blend_factors")
    if pair is None:
        return None
    pair = list(pair)
    return (str(pair[0]), str(pair[1])) if len(pair) == 2 else None


def make_additive(material, notes):
    """An emission shader added over the background: Emission + Transparent BSDF through an Add Shader, weighted by
    alpha for the source factor src_alpha; the source factor zero adds nothing."""
    material.use_nodes = True
    tree = material.node_tree
    nodes, links = tree.nodes, tree.links
    source_factor = (factors(material, notes) or ("one", "one"))[0]
    output = output_of(nodes)
    transparent = nodes.new("ShaderNodeBsdfTransparent")
    if source_factor == "zero":
        links.new(transparent.outputs["BSDF"], output.inputs["Surface"])
        blended(material, "add")
        return
    source, colour = base_colour(nodes)
    strength = 1.0
    for node in nodes:
        if node.type == "BSDF_PRINCIPLED" and "Emission Strength" in node.inputs:
            strength = max(strength, node.inputs["Emission Strength"].default_value)
    emission = nodes.new("ShaderNodeEmission")
    emission.inputs["Color"].default_value = colour
    emission.inputs["Strength"].default_value = strength
    if source is not None:
        links.new(source, emission.inputs["Color"])
    add = nodes.new("ShaderNodeAddShader")
    links.new(emission.outputs["Emission"], add.inputs[0])
    links.new(transparent.outputs["BSDF"], add.inputs[1])
    if source_factor == "src_alpha":
        alpha, weight = alpha_of(nodes)
        mix = nodes.new("ShaderNodeMixShader")
        mix.inputs["Fac"].default_value = weight
        if alpha is not None:
            links.new(alpha, mix.inputs["Fac"])
        links.new(transparent.outputs["BSDF"], mix.inputs[1])
        links.new(add.outputs["Shader"], mix.inputs[2])
        links.new(mix.outputs["Shader"], output.inputs["Surface"])
    else:
        links.new(add.outputs["Shader"], output.inputs["Surface"])
    blended(material, "add")


MULTIPLY = {("zero", "src_colour"), ("dst_colour", "zero")}


def make_alpha(material, notes):
    """Drawn alpha-blended over the background, its shader as imported, when the file blends it; as imported when the
    file says OPAQUE or MASK (Q-2203); a multiplying blend is a Transparent BSDF tinted by the base colour."""
    if factors(material, notes) in MULTIPLY:
        material.use_nodes = True
        nodes, links = material.node_tree.nodes, material.node_tree.links
        source, colour = base_colour(nodes)
        output = output_of(nodes)
        transparent = nodes.new("ShaderNodeBsdfTransparent")
        transparent.inputs["Color"].default_value = colour
        if source is not None:
            links.new(source, transparent.inputs["Color"])
        links.new(transparent.outputs["BSDF"], output.inputs["Surface"])
        blended(material, "multiply")
        return
    # Q-2203: the export picks OPAQUE, BLEND or MASK by the texture's alpha; only BLEND is drawn blended here.
    mode = notes.get(material.name, {}).get(ALPHA_MODE)
    if mode not in (None, "BLEND"):
        material["cs_blend_applied"] = "alpha:" + mode.lower()
        return
    blended(material, "alpha")


BLENDS = {"add": make_additive, "alpha": make_alpha, "none": None}


def apply_blend(material, notes):
    """The material's "cs_blend" note applied; without it, "none" or an unknown value, the material is left as is."""
    blend = note(material, notes, "cs_blend")
    if blend is None:
        return
    if blend not in BLENDS:
        print(f"cs_blend: material {material.name!r} has the unknown value {blend!r}; left as imported")
        return
    if BLENDS[blend] is not None:
        BLENDS[blend](material, notes)


def joint_display(armature):
    """Q-2204: each pose bone of `armature` draws as its joint, a sphere at the joint and a cone to each child in the
    bone's own axes; the shapes' objects are not linked to a scene. Bones and keys are left as they are."""
    import bmesh
    from mathutils import Matrix, Vector

    for pose_bone in armature.pose.bones:
        bone = pose_bone.bone
        mesh = bmesh.new()
        bmesh.ops.create_icosphere(mesh, subdivisions=2, radius=0.019 if bone.children else 0.011)
        for child in bone.children:
            offset = bone.matrix_local.inverted() @ child.head_local
            if offset.length < 1e-5:
                continue
            turn = Vector((0, 0, 1)).rotation_difference(offset.normalized()).to_matrix().to_4x4()
            bmesh.ops.create_cone(
                mesh,
                cap_ends=True,
                segments=8,
                radius1=0.011,
                radius2=0.005,
                depth=offset.length,
                matrix=turn @ Matrix.Translation((0, 0, offset.length / 2)),
            )
        shape = bpy.data.meshes.new("joint_shape_" + bone.name)
        mesh.to_mesh(shape)
        mesh.free()
        pose_bone.custom_shape = bpy.data.objects.new(shape.name, shape)
        pose_bone.use_custom_shape_bone_size = False
        # The importer leaves its own shape transform (a scale near bone length / 10); the shape is drawn as built.
        pose_bone.custom_shape_scale_xyz = (1.0, 1.0, 1.0)
        pose_bone.custom_shape_translation = (0.0, 0.0, 0.0)
        pose_bone.custom_shape_rotation_euler = (0.0, 0.0, 0.0)
    armature.data.show_bone_custom_shapes = True
    armature.show_in_front = True


def main():
    glb, blend = arguments()
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=glb)
    gltf, binary = read_glb(glb)
    notes = material_notes(gltf)
    images = image_bytes(gltf, binary)
    scene = bpy.context.scene
    fps = scene.render.fps / scene.render.fps_base
    start = first_frame(scene)
    for material in bpy.data.materials:
        apply_blend(material, notes)
        frames = flipbook(material, notes)
        if frames is not None:
            make_sequence(material, frames, images, blend, start, fps)
    for obj in bpy.data.objects:
        if obj.name.startswith("fx:") and obj.type == "EMPTY":
            obj.empty_display_type = "PLAIN_AXES"
    # Taken before the shapes add their objects.
    for armature in [obj for obj in bpy.data.objects if obj.type == "ARMATURE"]:
        joint_display(armature)
    bpy.ops.wm.save_as_mainfile(filepath=blend)


if __name__ == "__main__":
    main()
