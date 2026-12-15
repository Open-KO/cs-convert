# CONV-068: checks blend.py's logic without Blender, with a stand-in bpy module.
#
#     python3 -I blend_harness.py <blend.py>
#
# The stand-in import gives materials noted "cs_blend": "add", "alpha", "none" and an unknown value, one without the
# note whose name looks like a glow's (the note alone decides, never the name) and a plain one, and the engine's
# factors on some ("src_alpha" and "one", "one" and "one", a multiplying "zero" and "src_colour", "src_alpha" and
# "inv_src_alpha"), one of them noted in the file alone, and a weapon glow's flipbook frame (a "glow:<slot>:frame:<k>"
# material noted "add"); an "fx:" empty, a weapon glow tail's "fx:" empty and an "fx:" node holding an effect mesh, a
# mesh, and an armature whose action starts at frame 5. The .glb it imports is written here, in the export's layout (ENG-166, Q-1865): materials with their
# extras, flipbooks among them ("cs_texture_frames" looping with a frame that draws nothing, and playing once;
# "cs_texture_sequence" ping-ponging; one whose frame image the file lacks), and their frame images named after
# their textures.
#
# After the script's main(): the "add" material is additive (Emission + Transparent through an Add Shader into the
# output, its base colour texture feeding the emission, drawn blended), weighted by the texture's alpha through a Mix
# Shader for "src_alpha"; the "alpha" one is drawn blended with its shader as imported, the multiplying one is a
# Transparent BSDF tinted by the texture; the others are untouched, the unknown value logged on one line; each
# flipbook is an image sequence of numbered PNGs beside the .blend (one image a scene frame at 24 frames a second,
# over one cycle), its image texture's image user set from the action's first frame, cyclic unless it plays once; the
# flipbook without its frame images keeps its image, logged on one line; the glow frame is additive as the "add" one
# is; the "fx:" empties show plain axes and the "fx:" mesh stays a mesh, as imported; the import
# and the save were asked for with the script's arguments. Prints "harness ok".

import contextlib
import importlib.util
import io
import json
import os
import shutil
import struct
import sys
import tempfile
import types

sys.dont_write_bytecode = True


class Socket:
    def __init__(self, name, default=None):
        self.name = name
        self.default_value = default
        self.links = []

    @property
    def is_linked(self):
        return bool(self.links)


class Image:
    def __init__(self, filepath):
        self.filepath = filepath
        self.source = "FILE"


class Node:
    def __init__(self, kind, inputs, outputs):
        self.type = kind
        self.inputs = {name: Socket(name, default) for name, default in inputs}
        self.outputs = {name: Socket(name) for name in outputs}
        if kind == "TEX_IMAGE":
            self.image = Image("first frame")
            self.image_user = types.SimpleNamespace(
                frame_duration=0, frame_start=0, frame_offset=7, use_cyclic=False, use_auto_refresh=False
            )


KINDS = {
    "ShaderNodeEmission": ("EMISSION", [("Color", (1.0, 1.0, 1.0, 1.0)), ("Strength", 1.0)], ["Emission"]),
    "ShaderNodeBsdfTransparent": ("BSDF_TRANSPARENT", [("Color", (1.0, 1.0, 1.0, 1.0))], ["BSDF"]),
    "ShaderNodeAddShader": ("ADD_SHADER", [(0, None), (1, None)], ["Shader"]),
    "ShaderNodeMixShader": ("MIX_SHADER", [("Fac", 0.5), (1, None), (2, None)], ["Shader"]),
    "ShaderNodeOutputMaterial": ("OUTPUT_MATERIAL", [("Surface", None)], []),
    "ShaderNodeBsdfPrincipled": (
        "BSDF_PRINCIPLED",
        [("Base Color", (0.5, 0.5, 0.5, 1.0)), ("Emission Strength", 3.0), ("Alpha", 1.0)],
        ["BSDF"],
    ),
    "ShaderNodeTexImage": ("TEX_IMAGE", [], ["Color", "Alpha"]),
}


class Link:
    def __init__(self, source, target):
        self.from_socket = source
        self.to_socket = target


class Nodes(list):
    def new(self, kind):
        node = Node(*KINDS[kind])
        self.append(node)
        return node


class Links(list):
    def new(self, source, target):
        for old in list(target.links):
            target.links.remove(old)
        link = Link(source, target)
        target.links.append(link)
        self.append(link)
        return link


class Tree:
    def __init__(self):
        self.nodes = Nodes()
        self.links = Links()


class Material(dict):
    """A material: its custom properties (the glTF extras) as the dictionary."""

    def __init__(self, name, extras):
        super().__init__(extras)
        self.name = name
        self.use_nodes = True
        self.surface_render_method = "DITHERED"
        self.node_tree = Tree()
        texture = self.node_tree.nodes.new("ShaderNodeTexImage")
        principled = self.node_tree.nodes.new("ShaderNodeBsdfPrincipled")
        output = self.node_tree.nodes.new("ShaderNodeOutputMaterial")
        self.node_tree.links.new(texture.outputs["Color"], principled.inputs["Base Color"])
        self.node_tree.links.new(texture.outputs["Alpha"], principled.inputs["Alpha"])
        self.node_tree.links.new(principled.outputs["BSDF"], output.inputs["Surface"])
        self.texture = texture
        self.output = output


class Object:
    def __init__(self, name, kind, action_range=None):
        self.name = name
        self.type = kind
        self.empty_display_type = "ARROWS"
        action = types.SimpleNamespace(frame_range=action_range) if action_range else None
        self.animation_data = types.SimpleNamespace(action=action) if action else None


class Images(list):
    def load(self, filepath):
        image = Image(filepath)
        self.append(image)
        return image


def glb_bytes(document, binary):
    """A glTF binary file of `document` and `binary`, each chunk padded to 4 bytes."""
    text = json.dumps(document).encode()
    text += b" " * (-len(text) % 4)
    binary += b"\0" * (-len(binary) % 4)
    body = struct.pack("<II", len(text), 0x4E4F534A) + text + struct.pack("<II", len(binary), 0x004E4942) + binary
    return struct.pack("<4sII", b"glTF", 2, 12 + len(body)) + body


# The frame images, by texture asset ID: stand-in PNG bytes, one per frame.
FRAMES = {f"item/flip_{k}.ktx2": b"\x89PNG frame %d" % k for k in range(3)}


def flipbook_glb():
    """Materials with their extras as the export writes them (flipbooks included) and the frame images."""
    binary = bytearray()
    views, images = [], []
    for name, data in FRAMES.items():
        while len(binary) % 4:
            binary.append(0)
        views.append({"buffer": 0, "byteOffset": len(binary), "byteLength": len(data)})
        binary.extend(data)
        images.append({"bufferView": len(views) - 1, "mimeType": "image/png", "name": name})
    frames = list(FRAMES)
    materials = [
        # Noted in the file alone: the importer kept no custom properties for it.
        {"name": "glow:right:3", "extras": {"cs_blend": "add", "cs_blend_factors": ["src_alpha", "one"]}},
        {"name": "part:upper:0", "extras": {"cs_texture_frames": {"fps": 12, "frames": [frames[0], frames[1], None]}}},
        {"name": "part:lower:0", "extras": {"cs_texture_frames": {"fps": 24, "frames": frames[:2], "loop_mode": "once"}}},
        {"name": "plug:right_hand:0", "extras": {
            "cs_texture_sequence": {"frames": frames, "frame_rate": 8, "loop_mode": "ping-pong"}}},
        {"name": "part:feet:0", "extras": {"cs_texture_frames": {"fps": 10, "frames": [frames[0], "item/lost.ktx2"]}}},
        # Starting with an empty frame: the exported mesh draws the first frame that has a texture.
        {"name": "part:hands:0", "extras": {"cs_texture_frames": {"fps": 12, "frames": [None, frames[1], None]}}},
        {"name": "part:hair:0", "extras": {"cs_texture_frames": {"fps": 12, "frames": [None, None]}}},
    ]
    document = {
        "asset": {"version": "2.0"},
        "materials": materials,
        "images": images,
        "bufferViews": views,
        "buffers": [{"byteLength": len(binary)}],
    }
    return glb_bytes(document, bytes(binary))


script = sys.argv[1]
folder = tempfile.mkdtemp(prefix="cs-blend-harness-")
glb_path = os.path.join(folder, "warrior.glb")
blend_path = os.path.join(folder, "warrior.blend")
with open(glb_path, "wb") as file:
    file.write(flipbook_glb())
calls = []
glow = Material("glow:right:0 noted", {"cs_blend": "add"})
named = Material("glow:right:0", {})
plain = Material("part:upper", {"cs_alpha_test": "greater"})
alpha = Material("fx:9:0:shape:0", {"cs_blend": "alpha"})
none = Material("glow:left:0", {"cs_blend": "none"})
unknown = Material("fx:9:1:shape:0", {"cs_blend": "subtract"})
weighted = Material("glow:right:1", {"cs_blend": "add", "cs_blend_factors": ["src_alpha", "one"]})
summed = Material("glow:right:2", {"cs_blend": "add", "cs_blend_factors": ["one", "one"]})
multiply = Material("fx:9:2:shape:0", {"cs_blend": "alpha", "cs_blend_factors": ["zero", "src_colour"]})
over = Material("fx:9:3:shape:0", {"cs_blend": "alpha", "cs_blend_factors": ["src_alpha", "inv_src_alpha"]})
file_noted = Material("glow:right:3", {})
glow_frame = Material("glow:right:frame:0", {"cs_blend": "add", "cs_blend_factors": ["src_alpha", "one"]})
looping = Material("part:upper:0", {})
once = Material("part:lower:0", {})
pingpong = Material("plug:right_hand:0", {})
lost = Material("part:feet:0", {})
late = Material("part:hands:0", {})
empty = Material("part:hair:0", {})
fx = Object("fx:glow:shape:0", "EMPTY")
tail = Object("fx:fx/glow_tail.cseffect:0", "EMPTY")
fx_mesh = Object("fx:fx/blade.cseffect:1", "MESH")
mesh = Object("part:upper:item/2_0101_10_0.part.glb", "MESH")
armature = Object("warrior", "ARMATURE", action_range=(5.0, 40.0))

bpy = types.ModuleType("bpy")
bpy.data = types.SimpleNamespace(
    materials=[glow, named, plain, alpha, none, unknown, weighted, summed, multiply, over, file_noted, glow_frame,
               looping, once, pingpong, lost, late, empty],
    objects=[fx, tail, fx_mesh, mesh, armature],
    images=Images(),
)
bpy.context = types.SimpleNamespace(
    scene=types.SimpleNamespace(render=types.SimpleNamespace(fps=24, fps_base=1.0), frame_start=1),
)


def operator(name):
    return lambda **arguments: calls.append((name, arguments))


bpy.ops = types.SimpleNamespace(
    wm=types.SimpleNamespace(
        read_factory_settings=operator("read_factory_settings"),
        save_as_mainfile=operator("save_as_mainfile"),
    ),
    import_scene=types.SimpleNamespace(gltf=operator("gltf")),
)
sys.modules["bpy"] = bpy
sys.argv = ["blender", "--", glb_path, blend_path]

spec = importlib.util.spec_from_file_location("blend_script", script)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
assert not calls, "importing the script runs nothing"
log = io.StringIO()
with contextlib.redirect_stdout(log):
    module.main()
lines = log.getvalue().splitlines()
assert len(lines) == 2, lines
assert "fx:9:1:shape:0" in lines[0] and "subtract" in lines[0], lines
assert "part:feet:0" in lines[1] and "1 frame images" in lines[1], lines

assert [name for name, _ in calls] == ["read_factory_settings", "gltf", "save_as_mainfile"], calls
assert calls[1][1] == {"filepath": glb_path}, calls
assert calls[2][1] == {"filepath": blend_path}, calls

# The noted material: additive.
add = glow.output.inputs["Surface"].links[0].from_socket
adder = next(node for node in glow.node_tree.nodes if node.type == "ADD_SHADER")
assert add is adder.outputs["Shader"], "the output takes the Add Shader"
emission = next(node for node in glow.node_tree.nodes if node.type == "EMISSION")
transparent = next(node for node in glow.node_tree.nodes if node.type == "BSDF_TRANSPARENT")
assert adder.inputs[0].links[0].from_socket is emission.outputs["Emission"]
assert adder.inputs[1].links[0].from_socket is transparent.outputs["BSDF"]
assert emission.inputs["Color"].links[0].from_socket is glow.texture.outputs["Color"]
assert emission.inputs["Strength"].default_value == 3.0
assert glow.surface_render_method == "BLENDED"
assert glow.get("cs_blend_applied") == "add"

# Without the note: untouched, whatever the name says.
# "alpha": blended, its shader as imported.
assert [node.type for node in alpha.node_tree.nodes] == ["TEX_IMAGE", "BSDF_PRINCIPLED", "OUTPUT_MATERIAL"]
assert alpha.output.inputs["Surface"].links[0].from_socket.name == "BSDF"
assert alpha.surface_render_method == "BLENDED"
assert alpha.get("cs_blend_applied") == "alpha"

for material in (named, plain, none, unknown):
    kinds = [node.type for node in material.node_tree.nodes]
    assert kinds == ["TEX_IMAGE", "BSDF_PRINCIPLED", "OUTPUT_MATERIAL"], (material.name, kinds)
    assert material.output.inputs["Surface"].links[0].from_socket.name == "BSDF", material.name
    assert material.surface_render_method == "DITHERED", material.name
    assert "cs_blend_applied" not in material, material.name

# cs_blend_factors: "src_alpha" weights the sum by the texture's alpha; "one" adds it as it is.
mix = next(node for node in weighted.node_tree.nodes if node.type == "MIX_SHADER")
adder = next(node for node in weighted.node_tree.nodes if node.type == "ADD_SHADER")
transparent = next(node for node in weighted.node_tree.nodes if node.type == "BSDF_TRANSPARENT")
assert weighted.output.inputs["Surface"].links[0].from_socket is mix.outputs["Shader"]
assert mix.inputs["Fac"].links[0].from_socket is weighted.texture.outputs["Alpha"]
assert mix.inputs[1].links[0].from_socket is transparent.outputs["BSDF"]
assert mix.inputs[2].links[0].from_socket is adder.outputs["Shader"]
assert weighted.surface_render_method == "BLENDED" and weighted.get("cs_blend_applied") == "add"
assert not any(node.type == "MIX_SHADER" for node in summed.node_tree.nodes)
adder = next(node for node in summed.node_tree.nodes if node.type == "ADD_SHADER")
assert summed.output.inputs["Surface"].links[0].from_socket is adder.outputs["Shader"]
# A multiplying blend: a Transparent BSDF tinted by the texture.
tint = next(node for node in multiply.node_tree.nodes if node.type == "BSDF_TRANSPARENT")
assert multiply.output.inputs["Surface"].links[0].from_socket is tint.outputs["BSDF"]
assert tint.inputs["Color"].links[0].from_socket is multiply.texture.outputs["Color"]
assert multiply.surface_render_method == "BLENDED" and multiply.get("cs_blend_applied") == "multiply"
# Plain alpha factors: blended, the shader as imported.
assert [node.type for node in over.node_tree.nodes] == ["TEX_IMAGE", "BSDF_PRINCIPLED", "OUTPUT_MATERIAL"]
assert over.surface_render_method == "BLENDED" and over.get("cs_blend_applied") == "alpha"

# The file's notes serve a material the importer kept no custom properties for.
assert any(node.type == "MIX_SHADER" for node in file_noted.node_tree.nodes)
assert file_noted.get("cs_blend_applied") == "add"

# Flipbooks (Q-1865): image sequences of numbered PNGs beside the .blend, one image a scene frame (24 a second).
sequences = os.path.join(folder, "warrior_frames")


def sequence(material, count):
    files = sorted(os.listdir(os.path.join(sequences, material.name.replace(":", "_"))))
    assert files == [f"{number:04d}.png" for number in range(1, count + 1)], files
    contents = []
    for name in files:
        with open(os.path.join(sequences, material.name.replace(":", "_"), name), "rb") as file:
            contents.append(file.read())
    return contents


blank = sequence(looping, 6)[4]
assert blank.startswith(b"\x89PNG\r\n\x1a\n") and b"IHDR" in blank, "a frame that draws nothing is transparent"
frame = [FRAMES[f"item/flip_{k}.ktx2"] for k in range(3)]
# 3 frames at 12 a second: each frame twice; the third draws nothing.
assert sequence(looping, 6) == [frame[0], frame[0], frame[1], frame[1], blank, blank]
# 2 frames at 24 a second, once: each once, the last held.
assert sequence(once, 2) == [frame[0], frame[1]]
# An empty first frame shows the first frame that has a texture, as the exported mesh does; a later empty frame
# draws nothing.
assert sequence(late, 6) == [frame[1], frame[1], frame[1], frame[1], blank, blank]
# 3 frames at 8 a second, ping-pong: 0, 1, 2, 1, each three times.
assert sequence(pingpong, 12) == [frame[0]] * 3 + [frame[1]] * 3 + [frame[2]] * 3 + [frame[1]] * 3
for material, count, cyclic in ((looping, 6, True), (once, 2, False), (pingpong, 12, True), (late, 6, True)):
    image = material.texture.image
    assert image in bpy.data.images and image.source == "SEQUENCE", material.name
    folder_name = material.name.replace(":", "_")
    assert image.filepath == f"//warrior_frames/{folder_name}/0001.png", image.filepath
    user = material.texture.image_user
    assert (user.frame_duration, user.frame_start, user.frame_offset) == (count, 5, 0), (material.name, vars(user))
    assert user.use_cyclic is cyclic and user.use_auto_refresh is True, material.name
    assert material.get("cs_texture_frames_applied") == count
# Without its frame images: as imported.
assert lost.texture.image.filepath == "first frame" and lost.texture.image.source == "FILE"
assert "cs_texture_frames_applied" not in lost
assert not os.path.exists(os.path.join(sequences, "part_feet_0"))
# No frame with a texture: as imported.
assert empty.texture.image.source == "FILE" and "cs_texture_frames_applied" not in empty
assert not os.path.exists(os.path.join(sequences, "part_hair_0"))
assert all(material.texture.image.source == "FILE" for material in (glow, named, plain, alpha, weighted))

# The weapon glow's flipbook frame: additive, weighted by its alpha, as the other "add" materials with those factors.
assert glow_frame.get("cs_blend_applied") == "add" and glow_frame.surface_render_method == "BLENDED"
assert any(node.type == "ADD_SHADER" for node in glow_frame.node_tree.nodes)
assert any(node.type == "MIX_SHADER" for node in glow_frame.node_tree.nodes)

assert fx.empty_display_type == "PLAIN_AXES" and tail.empty_display_type == "PLAIN_AXES"
assert fx_mesh.type == "MESH" and fx_mesh.empty_display_type == "ARROWS"
assert mesh.empty_display_type == "ARROWS"
shutil.rmtree(folder)
print("harness ok")
