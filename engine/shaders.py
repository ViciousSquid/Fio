import os
import platform
import re
import sys



# ==============================================================================
# PLATFORM: which lighting shader variant this machine should run
# ------------------------------------------------------------------------------
# The ``*_arm`` variants trade light capacity and per-fragment precision for a
# smaller uniform footprint and less shader work. That is the right trade on
# low-power hardware and the wrong one everywhere else, so what this answers is
# "is this a low-power part?" — *not* "is this ARM?". The two are not the same
# question and never were: a Surface Pro X's SQ3 (a Snapdragon 8cx) wants the
# cheap shaders, while Apple Silicon and a Snapdragon X Elite have desktop-class
# GPUs and want the full ones, and all three are aarch64.
#
# The rule is therefore "ARM, minus the parts known to be fast". A new fast ARM
# part that is not yet listed gets the conservative treatment rather than a
# broken one, and anybody can override the guess outright in settings.ini.
#
# One implementation, used by both the renderer and the Settings window — they
# used to detect this separately and could disagree about the same machine.
# ==============================================================================

#: Substrings of a CPU's model name that mark it as *not* low-power, matched
#: case-insensitively. Snapdragon X Elite/Plus report as "Snapdragon(R) X Elite
#: - X1E..." / "X Plus - X1P..."; Oryon is their core. Ampere/Graviton/Neoverse
#: are server parts that turn up in CI and remote desktops.
_FAST_ARM_MARKERS = (
    'x elite', 'x1e', 'x plus', 'x1p', 'oryon',
    'ampere', 'graviton', 'neoverse',
)


def _arm_cpu_name():
    """The CPU's model name, as specifically as this OS will give it.

    Windows on ARM reports a useless generic string in ``PROCESSOR_IDENTIFIER``
    ("ARMv8 (64-bit) Family 8 Model 1..."), so the friendly name is read from
    the registry where the part is actually identified. Best-effort throughout:
    an empty string just means the caller falls back to the conservative guess.
    """
    if sys.platform == 'win32':
        try:
            import winreg
            key = winreg.OpenKey(
                winreg.HKEY_LOCAL_MACHINE,
                r"HARDWARE\DESCRIPTION\System\CentralProcessor\0")
            try:
                name, _ = winreg.QueryValueEx(key, "ProcessorNameString")
            finally:
                winreg.CloseKey(key)
            if name:
                return str(name)
        except Exception:
            pass
        return os.environ.get('PROCESSOR_IDENTIFIER', '')

    if sys.platform.startswith('linux'):
        try:
            with open('/proc/cpuinfo', 'r') as handle:
                fields = []
                for line in handle:
                    label = line.split(':', 1)
                    if len(label) == 2 and label[0].strip().lower() in (
                            'model name', 'hardware', 'cpu part', 'cpu implementer'):
                        fields.append(label[1].strip())
            if fields:
                return ' '.join(fields)
        except OSError:
            pass

    try:
        return platform.processor() or ''
    except Exception:
        return ''


def detect_low_power_arm():
    """``(is_low_power, reason)`` for this machine.

    ``reason`` is a short human-readable phrase the Settings window shows.
    """
    override = os.environ.get('FIO_ARM_MODE', '').strip().lower()
    if override in ('1', 'true', 'yes', 'on'):
        return True, "forced by FIO_ARM_MODE"
    if override in ('0', 'false', 'no', 'off'):
        return False, "disabled by FIO_ARM_MODE"

    machine = platform.machine().lower()
    is_arm_cpu = 'arm' in machine or 'aarch' in machine
    if not is_arm_cpu and sys.platform == 'win32':
        # Windows lies about the architecture to an emulated x64 process.
        is_arm_cpu = (
            os.environ.get('PROCESSOR_ARCHITECTURE', '').upper() == 'ARM64'
            or os.environ.get('PROCESSOR_ARCHITEW6432', '').upper() == 'ARM64'
        )

    if not is_arm_cpu:
        return False, "x64/x86 processor detected"

    if sys.platform == 'darwin':
        return False, "Apple Silicon detected - desktop-class GPU"

    name = _arm_cpu_name().lower()
    for marker in _FAST_ARM_MARKERS:
        if marker in name:
            return False, "high-performance ARM detected - desktop-class GPU"

    return True, "low-power ARM detected"


# ==============================================================================
# SHADOW MAPPING (depth cube-map, omnidirectional point-light shadows)
# ------------------------------------------------------------------------------
# Shared GLSL injected into every lighting fragment shader that *receives*
# shadows.  A shadow-casting point light renders scene depth into a cube-map
# (linear distance / far_plane stored per texel); receivers reconstruct the
# distance and compare it against the fragment's distance to the light.
#
# NOTE: In GLSL 3.30 a sampler array may only be indexed with a *constant*
# expression, so the cube lookup uses an explicit if-ladder instead of
# dynamic indexing (which is only legal from GLSL 4.00 onwards).  Keeping the
# indices constant makes the shaders portable across desktop GL 3.3 drivers.
# ==============================================================================
MAX_SHADOW_LIGHTS = 8

# A shadow-casting Light's default filter (engine.constants).
from engine.constants import SHADOW_BIAS_DEFAULT, SHADOW_SOFTNESS_DEFAULT  # noqa: E402

# ==============================================================================
# DYNAMIC LIGHT CAPACITY
# ------------------------------------------------------------------------------
# How many point lights a lighting shader can hold. This is the *only* place the
# number is written down: the shader sources below are built from it and
# `ForwardRenderer.MAX_LIGHTS` reads it, because the renderer's budget and the
# shader's array have to be the same number.
#
# They used not to be. The renderer uploaded up to 32 lights and set
# `active_lights` to that count, while `lit.frag` and `textured.frag` declared
# `lights[8]` and looped to `active_lights` with no bound — so any scene with
# more than eight lights had the shader read past the end of the array, which is
# undefined behaviour, and 24 of the "32" lights never worked in the first
# place. Every loop over `active_lights` is now clamped to its own array as
# well, so a mismatch can never be more than lights quietly not contributing.
MAX_LIGHTS = 128

# The Android/GLES player keeps 32. Its shared light block packs each light
# into three vec4s, and some Android GLES translators count block members
# against the default-uniform budget, whose ES 3.0 minimum is 224 vectors: 32
# lights (96 vectors) fit with room to spare, 128 (384) would not link there;
# and a phone's fragment loop is the cost that matters most.
MAX_LIGHTS_PLAYER = 32

# The ARM/low-power variants keep a smaller array than the desktop's, sized
# for their uniform storage and fragment cost: the per-fragment loop runs
# `active_lights` times, so a lower cap costs a dense scene some of its lights
# and an ordinary one nothing at all.
MAX_LIGHTS_ARM = 48

# Water and terrain light themselves from a handful of the nearest lights rather
# than the whole set; their shaders are sized for that on purpose and the
# renderer clamps `active_lights` to match (see ForwardRenderer._shader_light_cap).
MAX_LIGHTS_WATER = 8
MAX_LIGHTS_TERRAIN = 8
MAX_TERRAIN_STAMPS = 32
MAX_TERRAIN_STAMP_TEXTURES = 16

# GL 3.3 UBO binding used by every lighting shader.  The binding is assigned
# from Python with glUniformBlockBinding rather than using a GLSL 4.2-style
# explicit binding qualifier, keeping this portable to the engine's GL 3.3
# target.
LIGHT_UBO_BINDING = 2
#: The light volumes' boxes (LIGHT_VOLUME_GLSL FioVolumeBlock), beside it.
LIGHT_VOLUME_UBO_BINDING = 4
#: How far past its faces a light volume's light softens out, world units.
VOLUME_EDGE = 16.0

_LIGHT_DECL_RE = re.compile(
    r"struct\s+Light\s*\{.*?\};\s*uniform\s+Light\s+lights\s*\[\s*(\d+)\s*\]\s*;",
    re.DOTALL,
)


#: A light whose source has a size is not a point. A point light is at its
#: brightest on whatever is nearest it -- a spot on the wall behind a neon
#: tube -- where a tube lights that wall evenly and faintly along its length.
#: So such a light fades in over its source's half-size: what is right next
#: to it gets little, what is a tube-length away gets all of it. Size 0 (every
#: Light, Effect and decal) is a point, exactly as before.
LIGHT_SOURCE_SIZE_GLSL = """
float fioSourceFade(float size, highp vec3 toLight) {
    if (size <= 0.0) return 1.0;
    return smoothstep(0.0, size, length(toLight));
}
"""


#: The texture unit of the shared light-cookie array (engine.light_cookies).
#: Above every unit a fragment stage already uses (0..15: diffuse, terrain,
#: shadow cube-maps, heights, paint, geometry transforms, panorama); GL 3.3
#: guarantees 48 combined units and GLES 3.0 32, and the fragment-stage
#: sampler count stays within 16 because only one more sampler is added.
COOKIE_TEXTURE_UNIT = 16

#: How many mip levels blurrier a cookie is at the light's radius than at its
#: centre. Linear in distance / radius: the near image is sharp, the far one
#: soft but still recognisable (a level is half the resolution).
COOKIE_SOFTEN_LODS = 3.0

#: Projected-image lighting (engine.light_cookies). ``fioLightColor`` stands
#: in for a light's colour in every light loop. For an ordinary light --
#: ``indices.z`` 0, the dynamically uniform branch every fragment of the draw
#: takes together -- it returns the colour itself and samples nothing.
#:
#: A cookie light reads its image along the direction from the light's centre
#: to the fragment, with an octahedral map (centre = down, corners = up), so
#: the image stretches with distance as a projection does. The level of
#: detail is chosen explicitly -- the light loop is non-uniform control flow,
#: where implicit derivatives are undefined, and the octahedral fold would
#: give a seam if they were taken there: the pixel's world size (taken once
#: at the top of main, in uniform flow) over the texel's world size at that
#: distance picks the level that does not alias, and a distance bias of up to
#: COOKIE_SOFTEN_LODS levels softens it toward the radius. One textureLod:
#: the blur is the hardware's trilinear filter over the mip chain.
LIGHT_COOKIE_GLSL = """
uniform mediump sampler2DArray fioCookies;
highp float fioCookiePixel;
vec2 fioOctahedral(highp vec3 d) {
    d /= (abs(d.x) + abs(d.y) + abs(d.z));
    vec2 p = d.xz;
    if (d.y > 0.0) {
        vec2 s = vec2(p.x >= 0.0 ? 1.0 : -1.0, p.y >= 0.0 ? 1.0 : -1.0);
        p = (1.0 - abs(p.yx)) * s;
    }
    return p * 0.5 + 0.5;
}
vec3 fioLightColor(int i, highp vec3 fragPos) {
#ifdef FIO_LIGHT_VOLUMES
    // A light volume (engine.light_volumes): its colour, as bright as the
    // fragment's place in its box makes it; black outside the box.
    if (fioVolumeShape[i].w > 0.0)
        return lights[i].color.xyz * fioVolumeFalloff(i, fragPos);
#endif
#ifdef FIO_CAUSTICS
    // A water caustic (engine.water_caustics): its colour is the light the
    // water casts here, a moving network, instead of a plain colour.
    if (lights[i].indices.w > 0 && lights[i].indices.z <= 0)
        return lights[i].color.xyz * fioCaustic(i, fragPos);
#endif
    int layer = lights[i].indices.z;
    if (layer <= 0) return lights[i].color.xyz;
    highp vec3 fromLight = fragPos - lights[i].position.xyz;
    highp float dist = max(length(fromLight), 0.001);
    vec2 uv = fioOctahedral(fromLight / dist);
    // An octahedral texel spans about sqrt(4 pi) / size radians.
    highp float texel = dist * 3.5449 / float(textureSize(fioCookies, 0).x);
    float lod = log2(max(fioCookiePixel / texel, 1.0))
              + """ + repr(COOKIE_SOFTEN_LODS) + """ * clamp(dist / max(lights[i].params.y, 1.0), 0.0, 1.0);
    return lights[i].color.xyz * textureLod(fioCookies, vec3(uv, float(layer - 1)), lod).rgb;
}
// A cookie light's own shadow darkens its image but never erases it: its
// visibility is max(1 - shadow, floor), the floor being the light's
// cookie_shadow_floor (params.w). Only this light's shadow is involved; an
// ordinary light's shadow is returned unchanged.
float fioCookieShadow(int i, float shadow) {
    if (lights[i].indices.z <= 0) return shadow;
    return min(shadow, 1.0 - clamp(lights[i].params.w, 0.0, 1.0));
}
"""

#: Water caustics (engine.water_caustics): the light water casts on what is
#: around it. A caustic light -- ``indices.w`` its mode (1 up, 2 sideways,
#: 3 both) -- stands in the water; ``position.w`` / ``color.w`` are the
#: water's half widths (x, z), ``indices.y`` its half depth, ``params.w`` the
#: water's clock and ``params.y`` its radius (the water's half diagonal plus
#: how far its caustics reach). Its colour at a fragment is a moving network
#: of light projected from the water: up, over the water's footprint (what is
#: above it, and its bed), spreading and fading with height; sideways, beside
#: its sides, in the plane of the wall it falls on. Elsewhere it is black, so
#: the light adds nothing there. Desktop shaders only (light_ubo_source).
CAUSTIC_GLSL = """
#define FIO_CAUSTICS 1
// How many warps make a tile of the network: fewer on low-power GPUs
// (CAUSTIC_LOW_GLSL), where one tile is used instead of two.
#ifndef FIO_CAUSTIC_STEPS
#define FIO_CAUSTIC_STEPS 4
#define FIO_CAUSTIC_DIVIDE 4.0
#endif
// A network of bright lines that drift and change: an iterated warp over one
// tile (uv in tiles), as its coordinates were made for -- within the tile,
// offset far from the origin, where the terms stay finite.
float fioCausticTile(highp vec2 uv, highp float t) {
    highp vec2 p = mod(uv * 6.2831853, 6.2831853) - 250.0;
    highp vec2 i = p;
    highp float c = 1.0;
    const highp float inten = 0.005;
    for (int n = 0; n < FIO_CAUSTIC_STEPS; n++) {
        highp float tt = t * (1.0 - (3.5 / float(n + 1)));
        i = p + vec2(cos(tt - i.x) + sin(tt + i.y), sin(tt - i.y) + cos(tt + i.x));
        c += 1.0 / length(vec2(p.x / (sin(i.x + tt) / inten), p.y / (cos(i.y + tt) / inten)));
    }
    c /= FIO_CAUSTIC_DIVIDE;
    c = 1.17 - pow(c, 1.4);
    return clamp(pow(abs(c), 8.0), 0.0, 1.0);
}
// Two tiles of different sizes, one turned, so neither repeats visibly;
// *scale* grows with distance from the water (a broader, softer pattern).
float fioCausticNet(highp vec2 p, highp float scale, highp float t) {
#ifdef FIO_CAUSTICS_LOW
    return fioCausticTile(p / (300.0 * scale), t);
#endif
    highp vec2 q = vec2(p.x * 0.866 - p.y * 0.5, p.x * 0.5 + p.y * 0.866);
    return max(fioCausticTile(p / (260.0 * scale), t),
               0.8 * fioCausticTile(q / (410.0 * scale), t * 0.83 + 7.0));
}
"""

#: The rest of the caustics: their colour at a fragment (fioLightColor).
CAUSTIC_SHADE_GLSL = """
vec3 fioCaustic(int i, highp vec3 fragPos) {
    int mode = lights[i].indices.w;
    highp vec3 lp = lights[i].position.xyz;
    highp vec2 halfXZ = vec2(lights[i].position.w, lights[i].color.w);
    highp float halfY = max(float(lights[i].indices.y), 1.0);
    // An upward caustic's light stands just under the surface, a sideways
    // one half way down (engine.water_caustics UP_DEPTH): the top from it.
    highp float top = lp.y + ((mode & 2) != 0 ? halfY : min(8.0, halfY));
    highp float bottom = top - 2.0 * halfY;
    highp float reach = max(lights[i].params.y - length(halfXZ), 16.0);
    highp float t = lights[i].params.w * 0.6;
    highp vec2 outside = max(abs(fragPos.xz - lp.xz) - halfXZ, vec2(0.0));
    highp float off = length(outside);          // how far beside the water
    float light = 0.0;
    if ((mode & 1) != 0) {
        // Up: over the footprint -- above the surface, and on the bed.
        highp float h = abs(fragPos.y - top);
        float mask = (1.0 - smoothstep(0.0, 24.0 + h * 0.35, off))
                   * (1.0 - smoothstep(reach * 0.5, reach, h));
        if (mask > 0.0) {
            light = max(light, mask * fioCausticNet(fragPos.xz, 1.0 + h * 0.0015, t));
        }
    }
    if ((mode & 2) != 0 && off > 0.0) {
        // Sideways: beside the sides, about the water's own height.
        highp float vertical = fragPos.y > top ? fragPos.y - top
                             : (fragPos.y < bottom ? bottom - fragPos.y : 0.0);
        float mask = (1.0 - smoothstep(reach * 0.5, reach, off))
                   * (1.0 - smoothstep(0.0, 24.0 + off * 0.35, vertical));
        if (mask > 0.0) {
            // In the plane of the surface it falls on: along a wall and up
            // it, or across a floor or ceiling (which a wall's plane would
            // stretch into streaks).
            highp float faceLength = max(length(fioFace), 1.0e-6);
            highp vec2 wall = abs(fioFace.y) / faceLength > 0.7 ? fragPos.xz
                            : (outside.x > outside.y ? fragPos.zy : fragPos.xy);
            light = max(light, mask * fioCausticNet(wall, 1.0 + off * 0.0015, t));
        }
    }
    // A side face takes the light of all the water in front of it, not of
    // one point: it is lit at least about as well as 0.6 of a face that
    // looks straight at the water, however slanting fioToLight's point.
    highp vec3 toLight = fioToLight(i, fragPos);
    highp float faceLength = length(fioFace);
    highp float toLength = length(toLight);
    if (light > 0.0 && faceLength > 0.0 && toLength > 0.0) {
        float facing = dot(fioFace / faceLength, toLight / toLength);
        if (facing > 0.05) light *= clamp(0.6 / facing, 1.0, 3.0);
    }
    return vec3(light * 2.5);
}
"""

#: Where a surface sees a light from (fioToLight) and where its shadow is
#: looked up from (fioShadowVector): spliced in with caustics or light
#: volumes, either of which lights from somewhere other than one point.
TO_LIGHT_GLSL = """
// Where a surface sees a light from. A caustic light: the nearest point of
// the water (its surface, for what is above it; its box, for what is beside
// it), a little inside, rather than one point under its middle -- caustics
// come from the whole of the water, so a beam's side turned away from the
// water's middle still catches them. A light volume: its source, without
// fall-off. Every other light: its position.
highp vec3 fioFace;     // the fragment's face, towards the eye (main())
highp vec3 fioToLight(int i, highp vec3 fragPos) {
    highp vec3 lp = lights[i].position.xyz;
#ifdef FIO_LIGHT_VOLUMES
    // A light volume (LIGHT_VOLUME_GLSL): the light comes from its source,
    // but how bright it is depends only on where in its box the fragment
    // is, so the loop's fall-off with distance must not apply. A vector
    // pointing at the source, too short for any fall-off to show.
    if (fioVolumeShape[i].w > 0.0) {
        highp vec3 toSource = lp - fragPos;
        highp float sourceDistance = length(toSource);
        return sourceDistance > 0.0 ? toSource * (0.001 / sourceDistance)
                                    : vec3(0.0, 0.001, 0.0);
    }
#endif
#ifdef FIO_CAUSTICS
    int mode = lights[i].indices.w;
    if (mode <= 0 || lights[i].indices.z > 0) return lp - fragPos;
    highp vec2 halfXZ = vec2(lights[i].position.w, lights[i].color.w);
    highp float halfY = max(float(lights[i].indices.y), 1.0);
    highp float top = lp.y + ((mode & 2) != 0 ? halfY : min(8.0, halfY));
    highp vec2 inset = max(halfXZ - vec2(8.0), vec2(0.0));
    if ((mode & 1) != 0 && fragPos.y >= top) {
        // Out over the water the way the face looks, as far as it is above
        // the water: a ceiling sees the water under it, a beam's side the
        // water in front of it (none, when the water is behind it).
        highp float faceLength = length(fioFace);
        highp vec3 face = faceLength > 0.0 ? fioFace / faceLength : vec3(0.0, -1.0, 0.0);
        highp vec2 aim = fragPos.xz + face.xz * (fragPos.y - top);
        highp vec2 near = clamp(aim, lp.xz - inset, lp.xz + inset);
        return vec3(near.x, top - min(16.0, halfY), near.y) - fragPos;
    }
    if ((mode & 2) != 0) {
        highp float insetY = max(halfY - 8.0, 0.0);
        highp float middle = top - halfY;
        highp vec3 near = clamp(fragPos, vec3(lp.x - inset.x, middle - insetY, lp.z - inset.y),
                                vec3(lp.x + inset.x, middle + insetY, lp.z + inset.y));
        highp vec3 toNear = near - fragPos;
        // A floor (or ceiling) beside the water, level with some of it: the
        // nearest point of the water is level with it too, and would only
        // graze it -- no light at all. The light leaves the water's side
        // above it (below it, for a ceiling) and falls across it at a
        // slant: seen from there, as far away as the nearest point (the
        // same fall-off: brightest at the water's side).
        highp float faceLength = length(fioFace);
        if (faceLength > 0.0 && abs(fioFace.y) > 0.7 * faceLength) {
            highp float edge = fioFace.y > 0.0 ? middle + insetY : middle - insetY;
            highp vec3 slant = vec3(near.x, edge, near.z) - fragPos;
            if (slant.y * fioFace.y > 0.0)
                return normalize(slant) * max(length(toNear), 1.0);
        }
        return toNear;
    }
#endif
    return lp - fragPos;
}
// A light's shadow map is drawn from its position, at its true distance:
// whatever fioToLight gave the shading, its shadow is looked up from there.
highp vec3 fioShadowVector(int i, highp vec3 fragPos, highp vec3 toLight) {
#ifdef FIO_LIGHT_VOLUMES
    if (fioVolumeShape[i].w > 0.0) return lights[i].position.xyz - fragPos;
#endif
    return toLight;
}
"""

#: Light volumes (engine.light_volumes): a light that lights its box only,
#: from its source. The box of light *i* is in a block of its own, beside
#: the light block and indexed alike -- ``fioVolumeCentre[i].xyz`` its
#: centre, ``fioVolumeShape[i].xyz`` its half sizes and ``.w`` its falloff
#: (1 round, 2 flat; 0 for a light that is not a volume). Its size is fixed
#: (MAX_LIGHTS), whatever the shader's own light count, so that every
#: program reads the one buffer at the same offsets. Desktop shaders only.
LIGHT_VOLUME_GLSL = """
#define FIO_LIGHT_VOLUMES 1
layout(std140) uniform FioVolumeBlock {
    highp vec4 fioVolumeCentre[""" + str(MAX_LIGHTS) + """];
    highp vec4 fioVolumeShape[""" + str(MAX_LIGHTS) + """];
};
// How bright light volume *i* is at *fragPos*: 1 at its brightest, 0
// outside its box. The box is lit to its faces -- a floor the box rests on is
// inside it -- and softens over a few units past them (VOLUME_EDGE). Within
// it, flat: even throughout; round: brightest at the centre, fading towards
// the corners (an ellipsoid through them), so the middle of each face keeps
// about half.
float fioVolumeFalloff(int i, highp vec3 fragPos) {
    highp vec3 offset = fragPos - fioVolumeCentre[i].xyz;
    highp vec3 halfSize = max(fioVolumeShape[i].xyz, vec3(1.0));
    vec3 past = clamp((abs(offset) - halfSize) / """ + repr(VOLUME_EDGE) + """, 0.0, 1.0);
    vec3 inside = 1.0 - past * past * (3.0 - 2.0 * past);
    float box = inside.x * inside.y * inside.z;
    if (fioVolumeShape[i].w > 1.5 || box <= 0.0) return box;
    highp vec3 p = min(abs(offset) / halfSize, vec3(1.0));
    float left = clamp(1.0 - dot(p, p) / 3.0, 0.0, 1.0);
    return box * left * left;
}
"""

#: Classic's caustics (and so those of low-power GPUs): one tile of the
#: network, of two warps, instead of the HD renderer's two tiles of four -- a simpler
#: pattern, for about a quarter of the work.
#: Fewer warps make thinner, darker lines: divided by 3 rather than 2, two
#: warps light as much of the surface, as brightly, as the full network.
CAUSTIC_LOW_GLSL = ("\n#define FIO_CAUSTICS_LOW 1\n#define FIO_CAUSTIC_STEPS 2\n"
                    "#define FIO_CAUSTIC_DIVIDE 3.0\n")

_COOKIE_MARKER = "\n// <fio light cookies>\n"
_MAIN_RE = re.compile(r"void\s+main\s*\(\s*(?:void)?\s*\)\s*\{")


#: The cookie shadow floor a Light starts with (``cookie_shadow_floor``).
COOKIE_SHADOW_FLOOR = 0.15

_SHADOW_CALL_RE = re.compile(r"calcPointShadow\(\s*lights\[([^]]+)\]\.shadowIndex\b")


def _floor_cookie_shadows(source):
    """Wrap each light loop's ``calcPointShadow(lights[i].shadowIndex, ...)``
    in ``fioCookieShadow(i, ...)`` (LIGHT_COOKIE_GLSL)."""
    out, pos = [], 0
    for match in _SHADOW_CALL_RE.finditer(source):
        depth, end = 0, match.start() + len("calcPointShadow")
        for end in range(end, len(source)):
            if source[end] == "(":
                depth += 1
            elif source[end] == ")":
                depth -= 1
                if not depth:
                    break
        out.append(source[pos:match.start()])
        out.append("fioCookieShadow(" + match.group(1) + ", "
                   + source[match.start():end + 1] + ")")
        pos = end + 1
    out.append(source[pos:])
    return "".join(out)


#: A shader that decodes a lamp's colour to linear light before it adds the
#: lamps up (HD's surface shader, fioToLinear: a 2.2 power) would take a
#: light volume's edge fade to that power too: two volumes meeting across
#: VOLUME_EDGE, a half each, would add to 0.44 -- a dark line along the
#: seam. In such a shader fioVolumeFalloff takes the fade to the 1 / 2.2
#: power first (VOLUME_LINEAR_GLSL), so the decoded fade is the fade and the
#: halves add to one, as in Classic. Classic's shaders are left as they were.
_DECODES_LIGHT_RE = re.compile(r"fioToLinear\(\s*lights\[")
_VOLUME_BOX_RETURN = "    if (fioVolumeShape[i].w > 1.5 || box <= 0.0) return box;\n"
VOLUME_LINEAR_GLSL = "    box = pow(max(box, 0.0), 1.0 / 2.2);  // decoded linear: the fade itself\n"


def light_ubo_source(source, caustics=True, volumes=False):
    """Rewrite a legacy Light[] fragment shader to the shared std140 UBO.

    *caustics*: whether a caustic light is drawn as one (CAUSTIC_GLSL), and
    ``'low'`` for the cheaper pattern of low-power GPUs (CAUSTIC_LOW_GLSL);
    the Android player, which packs other values into those components and
    has no caustic lights, passes False. *volumes*: whether a light volume
    is drawn as one (LIGHT_VOLUME_GLSL), lighting its box only.

    The original shader interface is intentionally accepted here so the source
    files remain readable and the same transform applies to loose shaders,
    fallback strings, ARM variants and instanced variants alike.
    """
    if not source or 'uniform Light lights[' not in source:
        return source

    match = _LIGHT_DECL_RE.search(source)
    if match is None:
        return source

    count = int(match.group(1))
    # The name the shader gives the fragment's world position: every light
    # loop takes ``lights[i].position - <that>``. FragPos here; the Android
    # player's adaptation of these shaders renames it first.
    where = re.search(r"lights\[[^]]+\]\.position\s*-\s*([A-Za-z_]\w*)", source)
    fragment_position = where.group(1) if where else "FragPos"
    block = (
        "struct Light {\n"
        "    highp vec4 position;\n"
        "    vec4 color;\n"
        "    vec4 params;       // x=intensity, y=radius, z=source size, w=cookie shadow floor\n"
        "    ivec4 indices;     // x=shadow index, z=cookie layer + 1 (0: none)\n"
        "};\n"
        "layout(std140) uniform FioLightBlock {\n"
        f"    Light lights[{count}];\n"
        "};\n"
        + LIGHT_SOURCE_SIZE_GLSL
        + _COOKIE_MARKER
    )
    result = _LIGHT_DECL_RE.sub(lambda _m: block, source, count=1)

    result = re.sub(r"lights\[([^]]+)\]\.position\b", r"lights[\1].position.xyz", result)
    if volumes:
        # A light volume's shadow is looked up at its source's true
        # distance, whatever fioToLight gives its shading.
        result = re.sub(
            r"calcPointShadow\(\s*lights\[([^]]+)\]\.shadowIndex\s*,\s*([A-Za-z_]\w*)\s*,",
            r"calcPointShadow(lights[\1].shadowIndex, fioShadowVector(\1, "
            + fragment_position + r", \2),", result)
    if caustics or volumes:
        # A caustic light is seen from the part of its water a surface
        # faces, a light volume from its source without fall-off
        # (TO_LIGHT_GLSL fioToLight).
        result = re.sub(
            r"lights\[([^]]+)\]\.position\.xyz\s*-\s*" + re.escape(fragment_position) + r"\b",
            r"fioToLight(\1, " + fragment_position + ")", result)
    # A light's colour comes through its cookie (identity without one). The
    # helper is spliced in after these rewrites, so its own reads stay as
    # written; it needs the pixel footprint from the top of main().
    main = _MAIN_RE.search(result)
    if main is not None:
        result = _floor_cookie_shadows(result)
        result = re.sub(r"lights\[([^]]+)\]\.color\b",
                        r"fioLightColor(\1, " + fragment_position + ")", result)
        face = ""
        if caustics:
            face = ("\n    fioFace = cross(dFdx(" + fragment_position + "), dFdy("
                    + fragment_position + "));")
        result = (result[:main.end()]
                  + "\n    fioCookiePixel = max(length(dFdx(" + fragment_position + ")), "
                  "length(dFdy(" + fragment_position + ")));" + face
                  + result[main.end():])
    else:
        result = re.sub(r"lights\[([^]]+)\]\.color\b", r"lights[\1].color.xyz", result)
    # A light with a source size (an emissive brush: a tube, not a point)
    # fades in over that distance. Every light loop takes the fragment's
    # offset from the light as ``lights[i].position - FragPos``.
    result = re.sub(
        r"lights\[([^]]+)\]\.intensity\b",
        r"(lights[\1].params.x * fioSourceFade("
        r"lights[\1].params.z, lights[\1].position.xyz - " + fragment_position + "))",
        result)
    result = re.sub(r"lights\[([^]]+)\]\.radius\b", r"lights[\1].params.y", result)
    result = re.sub(
        r"lights\[([^]]+)\]\.shadowIndex\b",
        r"int(lights[\1].indices.x)",
        result,
    )
    lighting = ""
    if main is not None:
        lighting = LIGHT_VOLUME_GLSL if volumes else ""
        if volumes and _DECODES_LIGHT_RE.search(source):
            lighting = lighting.replace(_VOLUME_BOX_RETURN,
                                        VOLUME_LINEAR_GLSL + _VOLUME_BOX_RETURN)
        if caustics:
            lighting += (CAUSTIC_LOW_GLSL if caustics == 'low' else "") + CAUSTIC_GLSL
        if caustics or volumes:
            lighting += TO_LIGHT_GLSL
        if caustics:
            lighting += CAUSTIC_SHADE_GLSL
        lighting += LIGHT_COOKIE_GLSL
    return result.replace(_COOKIE_MARKER, lighting)

SHADOW_GLSL = """
#define MAX_SHADOW_LIGHTS """ + str(MAX_SHADOW_LIGHTS) + """
uniform samplerCube shadowMaps[""" + str(MAX_SHADOW_LIGHTS) + """];

highp float _sampleShadowCube(int idx, highp vec3 dir) {
    if (idx == 0) return texture(shadowMaps[0], dir).r;
    else if (idx == 1) return texture(shadowMaps[1], dir).r;
    else if (idx == 2) return texture(shadowMaps[2], dir).r;
    else if (idx == 3) return texture(shadowMaps[3], dir).r;
    else if (idx == 4) return texture(shadowMaps[4], dir).r;
    else if (idx == 5) return texture(shadowMaps[5], dir).r;
    else if (idx == 6) return texture(shadowMaps[6], dir).r;
    return texture(shadowMaps[7], dir).r;
}

// The cube-map's face width in texels (every face of a cube is square).
highp float _shadowCubeTexels(int idx) {
    if (idx == 0) return float(textureSize(shadowMaps[0], 0).x);
    else if (idx == 1) return float(textureSize(shadowMaps[1], 0).x);
    else if (idx == 2) return float(textureSize(shadowMaps[2], 0).x);
    else if (idx == 3) return float(textureSize(shadowMaps[3], 0).x);
    else if (idx == 4) return float(textureSize(shadowMaps[4], 0).x);
    else if (idx == 5) return float(textureSize(shadowMaps[5], 0).x);
    else if (idx == 6) return float(textureSize(shadowMaps[6], 0).x);
    return float(textureSize(shadowMaps[7], 0).x);
}

// Each shadow slot's filter, from the Light that owns it: x = softness (the
// PCF disk radius in cube-map texels), y = bias multiplier. 0 stands for the
// default, so a program nobody has given values to still filters sensibly.
uniform vec2 uShadowFilter[MAX_SHADOW_LIGHTS];
vec2 _shadowFilter(int idx) {
    vec2 f = uShadowFilter[idx];
    return vec2(f.x > 0.0 ? f.x : """ + repr(SHADOW_SOFTNESS_DEFAULT) + """,
                f.y > 0.0 ? f.y : """ + repr(SHADOW_BIAS_DEFAULT) + """);
}

// idx          : which cube-map (0..7), or <0 for a non-shadow-casting light
// fragToLight  : lightPos - fragmentWorldPos (world space)
// farPlane     : the light radius used when the cube-map was rendered
// ndotl        : diffuse term, used to scale the slope bias
// Returns 0 (fully lit) .. 1 (fully shadowed).  highp throughout because the
// world coordinates can be in the thousands and mediump would band badly.
float calcPointShadow(int idx, highp vec3 fragToLight, highp float farPlane, float ndotl) {
    if (idx < 0) return 0.0;
    highp float currentDepth = length(fragToLight);
    if (currentDepth >= farPlane) return 0.0;   // beyond the light's reach
    // The cube-map was rendered from the light looking outward, so the lookup
    // direction runs light -> fragment, i.e. the negation of fragToLight.
    highp vec3 lookDir = -fragToLight;
    // One cube-map texel at this distance, in world units: a face spans 90
    // degrees -- 2 units across at unit distance -- over its width in texels.
    // The filter and the bias are measured in texels, so a shadow is as sharp
    // as its map resolves and keeps thin casters (railings, grating) solid.
    // They used to be fractions of the light's radius -- the same blur for a
    // 2048-unit light at any resolution, ~20 world units wide, which smeared
    // a catwalk's bars into a faint grey and dropped thin ones altogether.
    highp float texel = currentDepth * 2.0 / _shadowCubeTexels(idx);
    vec2 shadowFilter = _shadowFilter(idx);
    highp float diskRadius = texel * shadowFilter.x;
    // Bias covers the depth spread across one texel and the PCF disk on a
    // surface sloped away from the light (the tangent of its angle, capped),
    // so lit surfaces don't self-shadow ("shadow acne"), scaled by the
    // light's bias multiplier.
    highp float slope = clamp(sqrt(max(1.0 - ndotl * ndotl, 0.0)) / max(ndotl, 0.1),
                              0.0, 10.0);
    highp float bias = (diskRadius + (texel + diskRadius) * (1.0 + slope)) * shadowFilter.y;
    vec3 sampleDirs[20] = vec3[](
        vec3( 1, 1, 1), vec3( 1,-1, 1), vec3(-1,-1, 1), vec3(-1, 1, 1),
        vec3( 1, 1,-1), vec3( 1,-1,-1), vec3(-1,-1,-1), vec3(-1, 1,-1),
        vec3( 1, 1, 0), vec3( 1,-1, 0), vec3(-1,-1, 0), vec3(-1, 1, 0),
        vec3( 1, 0, 1), vec3(-1, 0, 1), vec3( 1, 0,-1), vec3(-1, 0,-1),
        vec3( 0, 1, 1), vec3( 0,-1, 1), vec3( 0,-1,-1), vec3( 0, 1,-1)
    );
    float shadow = 0.0;
    for (int s = 0; s < 20; ++s) {
        highp float closest = _sampleShadowCube(idx, lookDir + sampleDirs[s] * diskRadius) * farPlane;
        if (currentDepth - bias > closest) shadow += 1.0;
    }
    return shadow / 20.0;
}
"""
# ==============================================================================
# DISTANCE FOG + GLOBAL AMBIENT
# ------------------------------------------------------------------------------
# Shared GLSL injected into every fragment shader that draws world geometry.
#
# Far-plane fog. The camera's far plane is adjustable (engine.view_distance), and
# a far plane on its own pops geometry out of existence at a hard edge. So every
# surface fades toward `uFogColor` as it recedes, and the CPU side guarantees
# `uFogEnd` lands strictly before the clip -- by default at 92% of the view
# distance -- so a fragment is already fully fogged by the time the depth test
# would have discarded it. The frame is cleared to the same colour, so what the
# fog dissolves into and what lies past the far plane are the same pixel value
# and the boundary is not visible at all.
#
# Distance is radial from the eye (`length(FragPos - uFogCamPos)`), not
# view-space depth: the fog wall is then a sphere concentric with the cull
# sphere the broad phase already uses, so a surface does not lighten or darken
# just because the camera turned to put it off-axis.
#
# `uFogDensity` > 0 layers an exponential-squared curve on top of the linear
# ramp (taking whichever is thicker), which deepens the near half of the band
# without moving the opaque point -- the clip stays hidden at any density.
#
# Global ambient. `uAmbient` is a flat omnidirectional term added to every lit
# surface: the `ambient` console command, i.e. a level-wide Light entity that
# does not exist in the world. It is *added* to each shader's own baked ambient
# constant rather than replacing it, so the default of black leaves every
# existing map rendering exactly as before.
#
# Both are declared in one chunk so a shader opts into the pair with a single
# splice, and both are inert at their defaults (uFogEnabled 0, uAmbient black).
# ==============================================================================
FOG_GLSL = """
uniform int   uFogEnabled;
uniform vec3  uFogColor;
uniform float uFogStart;
uniform float uFogEnd;
uniform float uFogDensity;
uniform highp vec3 uFogCamPos;
uniform vec3  uAmbient;

// 0 at uFogStart, 1 at uFogEnd and beyond. Returns 0 outright when fog is off
// so the branch costs a uniform read and nothing else.
float fogFactor(highp vec3 fragPos) {
    if (uFogEnabled == 0) return 0.0;
    highp float d = length(fragPos - uFogCamPos);
    float band = max(uFogEnd - uFogStart, 1e-4);
    float f = clamp((d - uFogStart) / band, 0.0, 1.0);
    if (uFogDensity > 0.0) {
        float e = uFogDensity * max(d - uFogStart, 0.0);
        f = max(f, clamp(1.0 - exp(-e * e), 0.0, 1.0));
    }
    return f;
}

vec3 applyFog(vec3 color, highp vec3 fragPos) {
    return mix(color, uFogColor, fogFactor(fragPos));
}
"""

# ==============================================================================
# DEFAULT SHADER SOURCES
# These are the fallback strings used if the .vert/.frag files are missing from
# disk (e.g. in a packaged build that doesn't include loose shader files).
# Keep these in sync with the files under assets/shaders/.
# ==============================================================================
#: Screen-space reflections fade out with distance from the camera: full
#: strength out to REFLECTION_FADE_START world units, none from
#: REFLECTION_FADE_END -- where no ray is marched at all. A far reflection
#: is a few pixels, each a full ray march; nobody can see it.
REFLECTION_FADE_START = 1024.0
REFLECTION_FADE_END = 1536.0

#: Screen-space reflection, shared by the water and wet decals. The host
#: shader declares ``sceneDepth``, ``sceneColor`` (copies of the frame so
#: far), ``projection`` and ``invProjection``.
SSR_GLSL = """
// 1 near the camera, 0 from REFLECTION_FADE_END on (see engine/shaders.py):
// a reflection is not traced where this is 0.
float reflectionFade(highp vec3 viewPos) {
    return 1.0 - smoothstep(""" + repr(REFLECTION_FADE_START) + """, """ + \
    repr(REFLECTION_FADE_END) + """, length(viewPos));
}
highp vec3 viewPosFromDepth(highp vec2 uv, highp float depth) {
    highp vec4 p = invProjection * vec4(uv * 2.0 - 1.0, depth * 2.0 - 1.0, 1.0);
    return p.xyz / p.w;
}

// Screen-space reflection: march the reflected ray through the copied depth
// buffer for the surface it hits. True with the hit's uv in the frame copy,
// how far along the ray it lies (view units) and a confidence; false for a
// miss. 10 linear steps with a growing stride, then a short binary
// refinement.
bool marchReflection(highp vec3 originView, highp vec3 dirView,
                     highp float firstStride, out highp vec2 hitUV,
                     out highp float hitS, out float hitFade) {
    hitUV = vec2(0.0);
    hitS = 0.0;
    hitFade = 0.0;
    // The ray's clip-space position is affine in the distance travelled
    // along it, so a step is a multiply-add, not a matrix multiply: the same
    // points as stepping the view-space position and projecting each.
    highp vec4 clipOrigin = projection * vec4(originView, 1.0);
    highp vec4 clipDir = projection * vec4(dirView, 0.0);
    highp float stride = firstStride;
    highp float s = 0.0;
    highp float prevS = 0.0;
    for (int i = 0; i < 10; i++) {
        prevS = s;
        s += stride;
        stride *= 1.22;
        highp float pz = originView.z + dirView.z * s;
        if (pz > -0.5) break;
        highp vec4 c = clipOrigin + clipDir * s;
        highp vec2 uv = c.xy / c.w * 0.5 + 0.5;
        if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) break;
        // textureLod: no implicit derivatives inside the loop.
        highp float d = textureLod(sceneDepth, uv, 0.0).r;
        if (d >= 0.99999) continue;
        highp float sceneZ = viewPosFromDepth(uv, d).z;
        highp float gap = sceneZ - pz;
        // Only a ray that has just gone behind a surface hits it. Without a
        // cap on how far behind, a ray passing behind a thin object (a box
        // standing in the water) counted as hitting it and smeared a long
        // streak of it across the water.
        highp float thickness = clamp(stride * 1.5, 2.0, 48.0);
        if (gap > 0.0 && gap < thickness) {
            highp float lo = prevS;
            highp float hi = s;
            for (int j = 0; j < 5; j++) {
                highp float mid = (lo + hi) * 0.5;
                highp vec4 mc = clipOrigin + clipDir * mid;
                highp vec2 muv = mc.xy / mc.w * 0.5 + 0.5;
                highp float mz = viewPosFromDepth(muv, textureLod(sceneDepth, muv, 0.0).r).z;
                if (mz > originView.z + dirView.z * mid) hi = mid; else lo = mid;
            }
            highp vec4 hc = clipOrigin + clipDir * hi;
            highp vec2 huv = hc.xy / hc.w * 0.5 + 0.5;
            highp float hz = viewPosFromDepth(huv, textureLod(sceneDepth, huv, 0.0).r).z;
            if (hz - (originView.z + dirView.z * hi) > thickness) return false;
            vec2 edge = smoothstep(vec2(0.0), vec2(0.08), huv)
                      * smoothstep(vec2(0.0), vec2(0.08), vec2(1.0) - huv);
            hitUV = huv;
            hitS = hi;
            hitFade = edge.x * edge.y * (1.0 - smoothstep(7.0, 10.0, float(i)));
            return true;
        }
    }
    return false;
}

// The scene colour the reflected ray hits (rgb), sharp, and a confidence
// (a); 0 for a miss.
vec4 traceReflectionStride(highp vec3 originView, highp vec3 dirView,
                           highp float firstStride) {
    highp vec2 uv;
    highp float s;
    float fade;
    if (!marchReflection(originView, dirView, firstStride, uv, s, fade))
        return vec4(0.0);
    return vec4(textureLod(sceneColor, uv, 0.0).rgb, fade);
}

// The water's march: its first stride grows with distance. A decal that
// must reach a few hundred units starts with a longer one.
vec4 traceReflection(highp vec3 originView, highp vec3 dirView) {
    return traceReflectionStride(originView, dirView, max(2.0, -originView.z * 0.02));
}
"""

#: The sky panorama's equirectangular lookup, shared by the sky pass
#: (``void_background.frag``) and the water that reflects it, so a reflection
#: samples the very texel the sky shows in that direction.
PANORAMA_GLSL = """
const float PANORAMA_PI = 3.14159265358979323846;
// Texture coordinates of the panorama in the unit world direction *dir*.
highp vec2 panoramaUV(highp vec3 dir) {
    return vec2(atan(dir.x, -dir.z) / (2.0 * PANORAMA_PI) + 0.5,
                0.5 - asin(clamp(dir.y, -1.0, 1.0)) / PANORAMA_PI);
}
"""


DEFAULT_SHADERS = {
    'simple.vert': """#version 330 core
precision highp float;
layout (location = 0) in vec3 aPos;
uniform mat4 model;
uniform mat4 view;
uniform mat4 projection;
void main() {
    gl_Position = projection * view * model * vec4(aPos, 1.0);
}""",
    'simple.frag': """#version 330 core
precision mediump float;
out vec4 FragColor;
uniform vec3 color;
uniform float alpha;
void main() {
    FragColor = vec4(color, alpha);
}""",

    'lit.vert': """#version 330 core
precision highp float;
layout (location = 0) in vec3 aPos;
layout (location = 1) in vec3 aNormal;
out vec3 FragPos;         // implicitly highp
out mediump vec3 Normal;  // explicit mediump to match frag default
uniform mat4 model;
uniform mat4 view;
uniform mat4 projection;
uniform mat3 normalMatrix;
void main() {
    FragPos = vec3(model * vec4(aPos, 1.0));
    Normal = normalize(normalMatrix * aNormal);
    gl_Position = projection * view * vec4(FragPos, 1.0);
}""",
    'lit.frag': """#version 330 core
precision mediump float;
out vec4 FragColor;
in highp vec3 FragPos;
in vec3 Normal;
uniform vec3 object_color;
uniform float alpha;
uniform vec3 emissive_factor;
struct Light { highp vec3 position; vec3 color; float intensity; highp float radius; int shadowIndex; };
uniform Light lights[""" + str(MAX_LIGHTS) + """];
uniform int active_lights;""" + SHADOW_GLSL + FOG_GLSL + """
void main() {
    vec3 norm = normalize(Normal);
    vec3 result = (vec3(0.1) + uAmbient) * object_color;
    for(int i = 0; i < active_lights && i < """ + str(MAX_LIGHTS) + """; i++) {
        highp vec3  toLight  = lights[i].position - FragPos;
        highp float distSq   = dot(toLight, toLight);
        highp float radiusSq = lights[i].radius * lights[i].radius;
        if(distSq < radiusSq) {
            highp float dist = sqrt(distSq);
            vec3  lightDir = toLight / dist;
            float diff = max(dot(norm, lightDir), 0.0);
            float att  = 1.0 - (dist / lights[i].radius);
            att = att * att;
            float shadow = calcPointShadow(lights[i].shadowIndex, toLight, lights[i].radius, diff);
            result += (1.0 - shadow) * (diff * lights[i].color * lights[i].intensity * att) * object_color;
        }
    }
    result += emissive_factor;
    FragColor = vec4(applyFog(result, FragPos), alpha);
}""",

    'textured.vert': """#version 330 core
precision highp float;
layout (location = 0) in vec3 aPos;
layout (location = 1) in vec3 aNormal;
layout (location = 2) in vec2 aTexCoords;

out vec3 FragPos;
out mediump vec3 Normal;
out vec2 TexCoords;

uniform mat4 model;
uniform mat4 view;
uniform mat4 projection;
uniform vec2 tex_scale;   // per-face stretch / tiling factor
uniform float tex_angle;  // per-face free rotation in radians
uniform vec2 tex_shift;   // per-face UV offset (in texture repeats)
uniform mat3 normalMatrix;

void main() {
    FragPos = vec3(model * vec4(aPos, 1.0));
    Normal = normalize(normalMatrix * aNormal);
    // Surface-inspector transform: rotate the base 0..1 face UVs about their
    // centre, then apply stretch and shift (Radiant-style free controls).
    vec2 uv = aTexCoords - vec2(0.5);
    float s = sin(tex_angle);
    float c = cos(tex_angle);
    uv = vec2(uv.x * c - uv.y * s, uv.x * s + uv.y * c);
    TexCoords = (uv + vec2(0.5)) * tex_scale + tex_shift;
    gl_Position = projection * view * vec4(FragPos, 1.0);
}""",
    'textured.frag': """#version 330 core
precision mediump float;
out vec4 FragColor;

in highp vec3 FragPos;
in vec3 Normal;
in highp vec2 TexCoords;

uniform sampler2D texture_diffuse;
uniform vec4 model_tint;
uniform vec3 emissive_factor;
struct Light { highp vec3 position; vec3 color; float intensity; highp float radius; int shadowIndex; };
uniform Light lights[""" + str(MAX_LIGHTS) + """];
uniform int active_lights;""" + SHADOW_GLSL + FOG_GLSL + """
void main() {
    vec4 texColor = texture(texture_diffuse, TexCoords);
    if(texColor.a < 0.1) discard;
    // A model's tint; all zeros (the default) leaves the texture as it is.
    texColor.rgb *= mix(vec3(1.0), model_tint.rgb, model_tint.a);

    vec3 norm = normalize(Normal);
    vec3 result = (vec3(0.1) + uAmbient) * texColor.rgb;

    for(int i = 0; i < active_lights && i < """ + str(MAX_LIGHTS) + """; i++) {
        highp vec3  toLight  = lights[i].position - FragPos;
        highp float distSq   = dot(toLight, toLight);
        highp float radiusSq = lights[i].radius * lights[i].radius;
        if(distSq < radiusSq) {
            highp float dist = sqrt(distSq);
            vec3  lightDir = toLight / dist;
            float diff = max(dot(norm, lightDir), 0.0);
            float att  = 1.0 - (dist / lights[i].radius);
            att = att * att;
            float shadow = calcPointShadow(lights[i].shadowIndex, toLight, lights[i].radius, diff);
            result += (1.0 - shadow) * (diff * lights[i].color * lights[i].intensity * att) * texColor.rgb;
        }
    }
    result += emissive_factor;
    FragColor = vec4(applyFog(result, FragPos), texColor.a);
}""",

    'sprite.vert': """#version 330 core
precision highp float;
layout (location = 0) in vec2 aPos;
out vec2 TexCoords;
out vec3 FragPos;
uniform mat4 projection;
uniform mat4 view;
uniform vec3 sprite_pos_world;
uniform vec2 sprite_size;
uniform bool use_fixed_facing;
layout (location = 3) in float sprite_fixed_yaw;
void main() {
    TexCoords = aPos + 0.5;
    vec3 cameraRight = vec3(view[0][0], view[1][0], view[2][0]);
    vec3 cameraUp = vec3(view[0][1], view[1][1], view[2][1]);
    if (use_fixed_facing && sprite_fixed_yaw > -9999.0) {
        float yaw = sprite_fixed_yaw;
        cameraRight = vec3(cos(yaw), 0.0, -sin(yaw));
        cameraUp = vec3(0.0, 1.0, 0.0);
    }
    if (sprite_fixed_yaw < -20000.5) {
        // Stood along another up (a monster in a gravity volume): -20001 - k
        // names it, k indexing +Y, -Y, +Z, -Z, +X, -X. Upright along it as
        // the screen allows; facing the camera still.
        float k = -20001.0 - sprite_fixed_yaw;
        vec3 localUp = k < 0.5 ? vec3(0.0, 1.0, 0.0) : k < 1.5 ? vec3(0.0, -1.0, 0.0)
                     : k < 2.5 ? vec3(0.0, 0.0, 1.0) : k < 3.5 ? vec3(0.0, 0.0, -1.0)
                     : k < 4.5 ? vec3(1.0, 0.0, 0.0) : vec3(-1.0, 0.0, 0.0);
        vec3 cameraBack = vec3(view[0][2], view[1][2], view[2][2]);
        vec3 upright = localUp - cameraBack * dot(localUp, cameraBack);
        if (dot(upright, upright) > 1e-4) {
            cameraUp = normalize(upright);
            cameraRight = normalize(cross(cameraUp, cameraBack));
        }
    }
    vec3 worldPos = sprite_pos_world
                  + cameraRight * aPos.x * sprite_size.x
                  + cameraUp * aPos.y * sprite_size.y;
    FragPos = worldPos;
    gl_Position = projection * view * vec4(worldPos, 1.0);
}""",
    'sprite.frag': """#version 330 core
precision mediump float;
out vec4 FragColor;
in highp vec2 TexCoords;
uniform sampler2D sprite_texture;
in highp vec3 FragPos;""" + FOG_GLSL + """
void main() {
    vec4 texColor = texture(sprite_texture, TexCoords);
    if(texColor.a < 0.1) discard;
    FragColor = vec4(applyFog(texColor.rgb, FragPos), texColor.a);
}""",

    'fog.vert': """#version 330 core
precision highp float;
layout (location = 0) in vec3 a_pos;

uniform mat4 model;
uniform mat4 view;
uniform mat4 projection;

out vec3 localPos;

void main() {
    localPos = a_pos;
    gl_Position = projection * view * model * vec4(a_pos, 1.0);
}""",

    'fog.frag': """#version 330 core
precision mediump float;
out vec4 FragColor;
in highp vec3 localPos;

uniform highp mat4 model;
uniform highp mat4 inverseModel;
uniform highp vec3 viewPos;

uniform float density;
uniform vec3 fogColor;
uniform sampler3D noiseTexture;
uniform float noiseScale;
uniform highp float time;

highp vec2 intersectBox(highp vec3 rayOrigin, highp vec3 rayDir) {
    highp vec3 tMin = (-0.5 - rayOrigin) / rayDir;
    highp vec3 tMax = ( 0.5 - rayOrigin) / rayDir;
    highp vec3 t1 = min(tMin, tMax);
    highp vec3 t2 = max(tMin, tMax);
    return vec2(max(max(t1.x, t1.y), t1.z),
                min(min(t2.x, t2.y), t2.z));
}

void main() {
    highp vec3 fragWorldPos = vec3(model * vec4(localPos, 1.0));
    highp vec3 rayDirWorld  = normalize(fragWorldPos - viewPos);

    highp vec3 rayOriginLocal = (inverseModel * vec4(viewPos,       1.0)).xyz;
    highp vec3 rayDirLocal    = normalize((inverseModel * vec4(rayDirWorld, 0.0)).xyz);

    highp vec2 t = intersectBox(rayOriginLocal, rayDirLocal);
    if (t.x >= t.y) discard;

    highp float tNear    = max(0.0, t.x);
    highp float stepSize = (t.y - tNear) / 16.0;

    vec4  acc        = vec4(0.0);
    highp float timeOffset = time * 0.1;

    for (int i = 0; i < 16; ++i) {
        highp vec3 sp = rayOriginLocal + rayDirLocal * (tNear + float(i) * stepSize);
        float n       = texture(noiseTexture, sp * noiseScale + vec3(0.0, 0.0, timeOffset)).r;
        float tr      = exp(-density * n * stepSize);
        acc.rgb      += fogColor * (1.0 - tr) * (1.0 - acc.a);
        acc.a        += (1.0 - tr);
        if (acc.a > 0.99) break;
    }

    FragColor = vec4(acc.rgb, clamp(acc.a, 0.0, 1.0));
}""",

    'water.vert': """#version 330 core
precision highp float;
layout (location = 0) in vec3 aPos;
layout (location = 1) in vec3 aNormal;
layout (location = 2) in vec2 aTexCoords;

out vec3 FragPos;
out vec2 TexCoords;
out mediump vec3 Normal;
out mediump float WaveCrest;
out mediump float ShoreDist;
out highp float RestY;       // height of the still surface under this vertex
out highp vec3 LocalPos;     // the vertex in the brush's unit box (box water)
out highp vec2 SkyUV;        // the sky panorama texel this vertex reflects
// The wave spacing and flow this vertex used: its brush's own, blended toward
// a neighbour's near a side they share (see Joins below; also water.frag).
out highp float SpreadV;
out highp vec2 FlowV;
// Which side wall this vertex belongs to (one-hot -X, +X, -Z, +Z; zero on the
// top and the bottom): water.frag leaves out a wall shared with another brush.
out highp vec4 FaceSide;

uniform mat4 model;
uniform mat4 view;
uniform mat4 projection;
uniform highp float time;
uniform mat3 normalMatrix;

uniform float waveAmp;    // total wave amplitude in world units
uniform highp vec3 brushSize;   // world-space brush dimensions (also water.frag)
uniform highp int reflectSky;   // 1: the map has a sky panorama to reflect (also water.frag)
uniform float waveSpread; // "Wave Spacing": 0 tight and choppy, 1 broad
// "Direction": how far the surface has flowed (world x, z), so its pattern
// is sampled that far upstream. Zero -- still water -- leaves every
// position exactly as it is (also water.frag).
uniform highp vec2 flowOffset;
// Joins (engine/water_joins.py): where a side of this box meets another water
// brush at the same height, over the stretch [joinLo, joinHi] along that side
// (unit box), the waves are not pinned there; instead the wave height,
// spacing and flow blend to the values both brushes reach at the shared edge
// (seam*: the mean of the two), so the two surfaces meet without a seam.
// Sides in order: -X, +X, -Z, +Z. All zero (no joins) leaves the water as it
// always was -- and is what a renderer that sets none of them gets.
uniform highp vec4 joinedSides;
uniform highp vec4 joinLo;
uniform highp vec4 joinHi;
uniform highp vec4 seamAmp;
uniform highp vec4 seamSpread;
uniform highp vec4 seamFlowX;
uniform highp vec4 seamFlowZ;

""" + PANORAMA_GLSL + """
// One Gerstner wave: displaces the vertex and accumulates normal derivatives.
void addWave(vec2 dir, float wavelength, float amp, float speed, vec2 p,
             inout float dy, inout vec2 dxz, inout vec3 n)
{
    float k = 6.2831853 / wavelength;
    float f = k * dot(dir, p) + speed * time;
    float s = sin(f);
    float c = cos(f);
    float steep = min(0.8 / (k * max(amp, 0.0001) * 4.0), 1.2);
    dy  += amp * s;
    dxz += steep * amp * c * dir;
    n.x -= dir.x * k * amp * c;
    n.z -= dir.y * k * amp * c;
    n.y -= steep * k * amp * s * 0.25;
}

void main()
{
    vec3 worldPos = vec3(model * vec4(aPos, 1.0));
    RestY = worldPos.y;

    // World-space distance from this vertex to each lateral side (-X, +X,
    // -Z, +Z), and where along that side it is (unit box).
    highp vec4 sideDist = vec4((aPos.x + 0.5) * brushSize.x, (0.5 - aPos.x) * brushSize.x,
                               (aPos.z + 0.5) * brushSize.z, (0.5 - aPos.z) * brushSize.z);
    highp vec4 along = vec4(aPos.z, aPos.z, aPos.x, aPos.x);
    // 1 where this vertex faces a stretch of side shared with other water.
    highp vec4 joined = joinedSides * step(joinLo - 1.0e-4, along) * step(along, joinHi + 1.0e-4);
    // Waves are pinned to zero at the edges so the surface always meets the
    // side faces / pool walls exactly (keeps the volume watertight) -- but not
    // at a shared stretch, where the water runs on into the next brush.
    highp vec4 openDist = mix(sideDist, vec4(1.0e6), joined);
    float edgeWorld = min(min(openDist.x, openDist.y), min(openDist.z, openDist.w));
    float fadeW = clamp(min(brushSize.x, brushSize.z) * 0.25, 4.0, 48.0);
    float edgeFade = smoothstep(0.0, fadeW, edgeWorld);

    // Toward a shared edge the wave height, spacing and flow blend to the
    // values both brushes reach there, over up to half the brush.
    highp vec4 blendW = vec4(clamp(brushSize.x * 0.5, 8.0, 160.0), clamp(brushSize.x * 0.5, 8.0, 160.0),
                             clamp(brushSize.z * 0.5, 8.0, 160.0), clamp(brushSize.z * 0.5, 8.0, 160.0));
    highp vec4 toSeam = joined * (vec4(1.0) - smoothstep(vec4(0.0), blendW, sideDist));
    float ampHere = waveAmp;
    highp float spreadHere = waveSpread;
    highp vec2 flowHere = flowOffset;
    for (int side = 0; side < 4; ++side) {
        ampHere = mix(ampHere, seamAmp[side], toSeam[side]);
        spreadHere = mix(spreadHere, seamSpread[side], toSeam[side]);
        flowHere = mix(flowHere, vec2(seamFlowX[side], seamFlowZ[side]), toSeam[side]);
    }
    SpreadV = spreadHere;
    FlowV = flowHere;
    // The swell's sideways sway must not open the join: across a shared X
    // side no sway in x, across a shared Z side none in z (along it both
    // brushes sway alike).
    highp vec2 swayKeep = vec2(
        mix(1.0, smoothstep(0.0, blendW.x, sideDist.x), joined.x)
            * mix(1.0, smoothstep(0.0, blendW.y, sideDist.y), joined.y),
        mix(1.0, smoothstep(0.0, blendW.z, sideDist.z), joined.z)
            * mix(1.0, smoothstep(0.0, blendW.w, sideDist.w), joined.w));

    float topVert = step(0.49, aPos.y);   // only the top surface deforms
    float amp = ampHere * edgeFade * topVert;

    float dy = 0.0;
    vec2 dxz = vec2(0.0);
    vec3 n = vec3(0.0, 1.0, 0.0);
    if (amp > 0.001) {
        // Wavelengths in world units (a player is ~64 tall). At 190, 118, 74
        // and 38 -- "Wave Spacing" fully left -- crests are a couple of
        // strides apart: tight, choppy water. Fully right (the default)
        // each is 2.2x longer, and slower by sqrt(2.2), as longer waves on
        // real water are: a broad, calm swell.
        float longer = mix(1.0, 2.2, clamp(spreadHere, 0.0, 1.0));
        float slower = inversesqrt(longer);
        highp vec2 wavePos = worldPos.xz - flowHere;
        addWave(vec2( 0.788,  0.616), 190.0 * longer, amp * 0.42, 1.05 * slower, wavePos, dy, dxz, n);
        addWave(vec2(-0.552,  0.834), 118.0 * longer, amp * 0.28, 1.45 * slower, wavePos, dy, dxz, n);
        addWave(vec2( 0.943, -0.333),  74.0 * longer, amp * 0.19, 1.95 * slower, wavePos, dy, dxz, n);
        addWave(vec2(-0.673, -0.740),  38.0 * longer, amp * 0.11, 2.70 * slower, wavePos, dy, dxz, n);
        worldPos.y  += dy;
        worldPos.xz += dxz * 0.75 * edgeFade * swayKeep;
    }

    vec3 baseNormal = normalize(normalMatrix * aNormal);
    // Only the upward-facing surface takes the wave normal; side walls keep
    // their flat normals even at their top verts (which do get displaced)
    float topFaceVert = topVert * step(0.5, aNormal.y);
    Normal    = normalize(mix(baseNormal, normalize(n), topFaceVert));
    FragPos   = worldPos;
    TexCoords = aTexCoords;
    WaveCrest = clamp(dy / max(ampHere * 0.85, 0.001) * 0.5 + 0.5, 0.0, 1.0);
    ShoreDist = edgeWorld;          // no shore foam along a shared stretch
    LocalPos  = aPos;
    FaceSide  = vec4(step(aNormal.x, -0.5), step(0.5, aNormal.x),
                     step(aNormal.z, -0.5), step(0.5, aNormal.z));
    SkyUV     = vec2(0.0);
    if (reflectSky == 1) {
        // Where in the panorama this vertex's reflection points, by the sky
        // pass's own mapping: worked out here, per vertex, so a pixel pays
        // one texture read and no trigonometry (water.frag skyColor). The
        // horizontal coordinate is taken relative to the camera's heading,
        // so the texture's seam (GL_REPEAT wraps it) stays behind the
        // camera instead of cutting across a triangle in view.
        vec3 eyePos = -transpose(mat3(view)) * view[3].xyz;
        vec3 reflected = reflect(normalize(worldPos - eyePos), Normal);
        vec3 forward = -vec3(view[0][2], view[1][2], view[2][2]);
        highp vec2 uv = panoramaUV(reflected);
        highp float headingU = panoramaUV(forward).x;
        highp float relative = uv.x - headingU;
        relative -= floor(relative + 0.5);
        SkyUV = vec2(headingU + relative, uv.y);
    }

    gl_Position = projection * view * vec4(worldPos, 1.0);
}""",

    'water.frag': """#version 330 core
precision mediump float;
out vec4 FragColor;

in highp vec3 FragPos;
in highp vec2 TexCoords;
in vec3 Normal;
in float WaveCrest;
in float ShoreDist;
in highp float RestY;
in highp vec3 LocalPos;
in highp vec2 SkyUV;
in highp float SpreadV;     // the wave spacing and flow water.vert used here
in highp vec2 FlowV;
in highp vec4 FaceSide;     // which side wall this is (water.vert)

struct Light {
    highp vec3 position;
    vec3 color;
    float intensity;
    highp float radius;
};

#define MAX_LIGHTS """ + str(MAX_LIGHTS_WATER) + """
uniform Light lights[MAX_LIGHTS];
uniform int active_lights;
// highp as in the vertex stage: GLSL ES links a shared uniform only when
// both stages declare the same precision (the player's GLES path).
uniform highp mat4 view;
uniform highp mat4 projection;
uniform highp vec3 viewPos;
uniform sampler2D normalMap;
uniform sampler2D sceneColor;
uniform highp float time;
// The map's sky panorama, reflected instead of the procedural sky whenever
// the map has one (reflectSky 1, high quality and cheap alike); 0 is the
// procedural sky, as always.
uniform sampler2D skyPanorama;
uniform highp int reflectSky;
// Box water's side walls, high quality: localEye is the camera in the box's
// unit space, sideSkipMargin the highest crest above its still top (box
// units). See main().
uniform int skipCoveredSides;
uniform highp vec3 localEye;
uniform float sideSkipMargin;
uniform highp vec3 brushSize;   // world size of the brush (shared with water.vert)

// The brush's own "Wave Spacing" and "Direction" reach this stage blended
// with a neighbour's near a shared side, as SpreadV and FlowV (water.vert).
// The sides shared with another water brush (water.vert Joins): their walls
// are not drawn, so two brushes side by side are one body of water.
uniform highp vec4 joinedSides;
uniform highp vec4 joinLo;
uniform highp vec4 joinHi;
uniform float waterOpacity;
uniform float waterReflectivity;
uniform float distortionStrength;
uniform float refractionIndex;
uniform float roughness;
uniform float fresnelIntensity;
uniform vec2 screenSize;
uniform vec3 waterTint;
// 1 for emissive water (it glows in its tint, whatever light falls on it);
// 0 for all other water, which this then leaves exactly as it was.
uniform float waterEmissive;

// Scene depth, copied once per water pass alongside sceneColor. With it the
// water knows how much of it lies in front of the bed: colour absorption by
// depth, soft foamy shorelines, caustics and screen-space reflections. With
// hasSceneDepth == 0 (no depth buffer to copy) the shader falls back to the
// depth-less look.
uniform highp sampler2D sceneDepth;
uniform int hasSceneDepth;
uniform int ssrEnabled;
uniform highp mat4 invProjection;
// Effects (ORB, FIRE, custom GIFs) reflected directly: the nearest few drawn
// this frame, as the camera-facing quads they are. xyz centre (world), w
// half width; the half heights beside them.
#define MAX_REFLECTED_EFFECTS 4
uniform int effectCount;
uniform highp vec4 effectQuads[MAX_REFLECTED_EFFECTS];
uniform float effectHalfHeights[MAX_REFLECTED_EFFECTS];""" + FOG_GLSL + """

const vec3 SUN_DIR   = vec3(0.4767, 0.6555, 0.5859);  // pre-normalized
const vec3 SUN_COLOR = vec3(1.00, 0.95, 0.82);

highp float hash21(highp vec2 p) {
    return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453123);
}
highp float vnoise(highp vec2 p) {
    highp vec2 i = floor(p);
    highp vec2 f = fract(p);
    highp vec2 u = f * f * (3.0 - 2.0 * f);
    float a = hash21(i);
    float b = hash21(i + vec2(1.0, 0.0));
    float c = hash21(i + vec2(0.0, 1.0));
    float d = hash21(i + vec2(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

""" + SSR_GLSL + """
// An effect is a flat, camera-facing quad: the ray march above steps through
// or past it. It is reflected directly instead. Where the reflected ray
// passes the effect's centre, its offset from the centre says which texel of
// the quad it meets; that texel is on screen, in the scene copy. The depth
// copy says whether the effect's solid part is really what is drawn there
// (the effect pass writes it for texels at least half opaque), so neither
// the transparent corners of the quad nor something standing in front of it
// is reflected. Returns the colour (rgb) and a confidence (a).
vec4 reflectEffects(highp vec3 P, vec3 R) {
    vec3 camRight = vec3(view[0][0], view[1][0], view[2][0]);
    vec3 camUp = vec3(view[0][1], view[1][1], view[2][1]);
    // "Up" and "right" across the ray.
    vec3 upAcross = vec3(0.0, 1.0, 0.0) - R * R.y;
    float upLength = length(upAcross);
    if (upLength < 0.001) return vec4(0.0);
    upAcross /= upLength;
    vec3 rightAcross = cross(upAcross, R);
    if (dot(rightAcross, camRight) < 0.0) rightAcross = -rightAcross;
    for (int i = 0; i < effectCount && i < MAX_REFLECTED_EFFECTS; i++) {
        highp vec3 centre = effectQuads[i].xyz;
        float halfWidth = effectQuads[i].w;
        float halfHeight = effectHalfHeights[i];
        highp float along = dot(centre - P, R);
        if (along <= 0.0) continue;
        highp vec3 offset = P + R * along - centre;
        float ox = dot(offset, rightAcross);
        float oy = dot(offset, upAcross);
        if (abs(ox) >= halfWidth || abs(oy) >= halfHeight) continue;
        highp vec3 texel = centre + camRight * ox + camUp * oy;
        highp vec4 clip = projection * view * vec4(texel, 1.0);
        if (clip.w <= 0.0) continue;
        highp vec2 uv = clip.xy / clip.w * 0.5 + 0.5;
        if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) continue;
        // Is the effect's solid part drawn there? At that pixel or beside
        // it: an animated texture has pin-holes just under half opaque,
        // which would otherwise speckle the reflection.
        highp float texelZ = (view * vec4(texel, 1.0)).z;
        highp float tolerance = 2.0 + abs(texelZ) * 0.004;
        highp vec2 px = 1.5 / vec2(textureSize(sceneDepth, 0));
        float solid = 0.0;
        for (int k = 0; k < 5; k++) {
            highp vec2 at = uv + px * (k == 0 ? vec2(0.0)
                                    : k == 1 ? vec2(1.0, 0.0) : k == 2 ? vec2(-1.0, 0.0)
                                    : k == 3 ? vec2(0.0, 1.0) : vec2(0.0, -1.0));
            highp float d = textureLod(sceneDepth, at, 0.0).r;
            if (d < 0.99999 && abs(viewPosFromDepth(at, d).z - texelZ) <= tolerance) {
                solid = 1.0;
                break;
            }
        }
        if (solid == 0.0) continue;
        vec2 edge = smoothstep(vec2(0.0), vec2(0.04), uv)
                  * smoothstep(vec2(0.0), vec2(0.04), vec2(1.0) - uv);
        return vec4(textureLod(sceneColor, uv, 0.0).rgb, edge.x * edge.y);
    }
    return vec4(0.0);
}

// The ripple of this pixel (main), which nudges the reflected panorama.
vec2 skyRipple = vec2(0.0);

// The sky the water reflects: the map's panorama when it has one, else the
// procedural sky it has always reflected. The
// panorama is looked up where the vertices worked out (SkyUV), shimmering
// with the ripple: one texture read and no trigonometry, cheaper than the
// procedural sky itself -- not the exact per-pixel direction, and nobody
// can tell on moving water.
vec3 skyColor(vec3 dir) {
    if (reflectSky == 1) {
        return textureLod(skyPanorama, SkyUV + skyRipple * 0.03, 0.0).rgb;
    }
    float h = clamp(dir.y, 0.0, 1.0);
    vec3 sky = mix(vec3(0.66, 0.76, 0.83),
                   vec3(0.19, 0.38, 0.66),
                   pow(h, 0.55));
    float sunAmount = max(dot(dir, SUN_DIR), 0.0);
    sky += SUN_COLOR * (
        pow(sunAmount, 350.0) * 3.0 +
        pow(sunAmount, 24.0) * 0.18
    );
    return sky;
}

void main()
{
    // A wall between two water brushes is not there: they are one body. It
    // is written fully transparent rather than discarded, as the covered
    // walls are below: a shader that can discard loses early depth testing.
    if (dot(FaceSide, joinedSides) > 0.5) {
        highp vec4 along = vec4(LocalPos.z, LocalPos.z, LocalPos.x, LocalPos.x);
        highp vec4 joinedHere = joinedSides * step(joinLo - 1.0e-3, along) * step(along, joinHi + 1.0e-3);
        if (dot(FaceSide, joinedHere) > 0.5) {
            FragColor = vec4(0.0);
            return;
        }
    }

    if (skipCoveredSides == 1) {
        // A high-quality top surface is opaque and drawn after the walls: a
        // wall fragment the view ray reaches through the top is overwritten
        // by it, so it is not worth shading (it writes nothing instead). The ray from the eye enters the
        // box's column (|x|, |z| <= 0.5) at tEnter; above the highest crest
        // there, it must pass the top surface before it reaches this wall --
        // and, to leave the top's own edge pixels alone, cross the still top
        // plane at least two of the top's pixels inside the column (its
        // footprint, which at a grazing angle is far more than the wall's).
        highp vec3 ray = LocalPos - localEye;
        highp vec2 top = localEye.xz
            + ray.xz * ((0.5 - localEye.y) / min(ray.y, -1.0e-6));
        highp vec2 topPerPixel = fwidth(top);
        highp float tEnter = 0.0;
        if (abs(localEye.x) > 0.5 && abs(ray.x) > 1.0e-6)
            tEnter = max(tEnter, (sign(localEye.x) * 0.5 - localEye.x) / ray.x);
        if (abs(localEye.z) > 0.5 && abs(ray.z) > 1.0e-6)
            tEnter = max(tEnter, (sign(localEye.z) * 0.5 - localEye.z) / ray.z);
        highp float twoPixels = 2.0 * max(topPerPixel.x, topPerPixel.y);
        highp float inset = 0.5 - twoPixels;
        // Wave troughs dip below the still top: the ray must also be below
        // the deepest of them two pixels before it reaches this wall, or it
        // could pass over a trough and see the wall's upper strip.
        highp float before = LocalPos.y
            - ray.y * twoPixels / max(length(ray.xz), 1.0e-6);
        // Not at a grazing angle (under about 11 degrees): seen that flat,
        // the wave mesh can leave pixel-wide cracks the wall shows through.
        highp vec3 worldRay = ray * brushSize;
        bool steep = -worldRay.y > 0.2 * length(worldRay.xz);
        if (steep && localEye.y + tEnter * ray.y > 0.5 + sideSkipMargin
                && before < 0.5 - sideSkipMargin
                && abs(top.x) < inset && abs(top.y) < inset) {
            // Not discard: a shader that can discard loses early depth
            // testing for every draw made with it, the top surface's too.
            // Alpha 0 under SRC_ALPHA / ONE_MINUS_SRC_ALPHA leaves the
            // pixel exactly as it was.
            FragColor = vec4(0.0);
            return;
        }
    }
    highp vec3 toView = viewPos - FragPos;
    highp float viewDist = length(toView);
    vec3 viewDir = toView / max(viewDist, 0.0001);

    vec3 geoN = normalize(Normal);
    // Above or below the water is decided against the still surface, not
    // per pixel: with the eye near the waterline, wave crests rise above it,
    // and a per-pixel test flipped those crests to the underwater look.
    bool topSurface = abs(geoN.y) > 0.5;
    bool backside = topSurface ? (viewPos.y < RestY) : (dot(geoN, viewDir) < 0.0);
    if (backside) geoN = -geoN;

    float topFace = step(0.35, abs(geoN.y));

    // World-space animated normal-map detail.  This is also the normal used
    // by Snell/Fresnel, so the optical effects follow the visible ripples.
    // Flowing water ("Direction") samples it all upstream, by its flow:
    // ripples, foam and the broad variation drift with the waves.
    highp vec2 flowPos = FragPos.xz - FlowV;
    highp vec2 wuv;
    if (topFace > 0.5) {
        wuv = flowPos;
    } else if (abs(geoN.x) > abs(geoN.z)) {
        wuv = vec2(flowPos.y, FragPos.y - time * 6.0);
    } else {
        wuv = vec2(flowPos.x, FragPos.y - time * 6.0);
    }
    // The ripple detail is spread with the waves ("Wave Spacing"): the same
    // pattern, up to 1.7x broader.
    highp vec2 ruv = wuv * mix(1.0, 0.59, clamp(SpreadV, 0.0, 1.0));
    vec2 r1 = texture(normalMap, ruv * 0.0110 + time * vec2( 0.021,  0.014)).xy - 0.5;
    vec2 r2 = texture(normalMap, ruv * 0.0047 + time * vec2(-0.011,  0.008)).xy - 0.5;
    vec2 r3 = texture(normalMap, ruv * 0.0310 + time * vec2( 0.016, -0.029)).xy - 0.5;
    vec2 ripple = r1 + r2 * 0.65 + r3 * 0.35;

    // Broad world-space variation breaks up normal-map repetition on large water brushes.
    highp vec2 broadNoise = vec2(
        vnoise(flowPos * 0.006 + vec2(time * 0.004, -time * 0.003)),
        vnoise(flowPos * 0.008 + vec2(-time * 0.003, time * 0.005))
    ) - 0.5;
    broadNoise += (vec2(
        vnoise(flowPos * 0.0037 + vec2(-time * 0.002, time * 0.001)),
        vnoise(flowPos * 0.0051 + vec2(time * 0.001, time * 0.002))
    ) - 0.5) * 0.55;
    ripple += broadNoise * 0.55;
    skyRipple = ripple;

    float detailFade = 1.0 / (1.0 + viewDist * 0.0009);
    float rippleStrength = (0.34 + WaveCrest * 0.18) * detailFade;

    vec3 N;
    if (topFace > 0.5) {
        N = normalize(vec3(
            geoN.x + ripple.x * rippleStrength,
            geoN.y,
            geoN.z + ripple.y * rippleStrength
        ));
    } else {
        vec3 up = vec3(0.0, 1.0, 0.0);
        vec3 tangent = normalize(cross(up, geoN));
        N = normalize(
            geoN +
            (tangent * ripple.x + up * ripple.y) *
            rippleStrength * 0.6
        );
    }

    // ------------------------------------------------------------------
    // Refraction / transmission: the same screen-space optical treatment
    // used by Glass, but driven by the water's perturbed surface normal.
    // ------------------------------------------------------------------
    float ior = max(refractionIndex, 1.0);
    // Air -> water above the surface; water -> air when viewed from below.
    float eta = backside ? ior : (1.0 / ior);
    highp vec3 straightDir = -viewDir;
    highp vec3 refractDir = refract(straightDir, N, eta);
    // Past the critical angle (looking up at the surface from below at a
    // grazing angle) there is no refracted ray: total internal reflection.
    // refract() returns zero there, which used to fling the screen-space
    // offset across the frame; look straight through instead and let the
    // water body colour take over (see totalInternal below).
    float totalInternal = 0.0;
    if (dot(refractDir, refractDir) < 0.25) {
        refractDir = straightDir;
        totalInternal = 1.0;
    }
    highp vec3 refractDeltaView = mat3(view) * (refractDir - straightDir);
    highp float refractDeltaLen = length(refractDeltaView);
    if (refractDeltaLen > 1.0e-5) {
        refractDeltaView /= refractDeltaLen;
    } else {
        refractDeltaView = vec3(0.0);
    }

    highp vec2 projectionScale =
        vec2(projection[0][0], projection[1][1]);
    highp vec2 normalView =
        normalize(mat3(view) * N).xy;
    highp float grazing =
        1.0 - clamp(abs(dot(viewDir, N)), 0.0, 1.0);

    highp vec2 refractionWarp =
        refractDeltaView.xy *
        projectionScale *
        (0.055 + 0.035 * grazing);
    highp vec2 normalWarp =
        normalView *
        (0.012 + 0.010 * grazing);

    highp float nWarp1 =
        vnoise(FragPos.xz * 0.08 + TexCoords * 3.0);
    highp float nWarp2 =
        vnoise(FragPos.xy * 0.11 + TexCoords * 5.0);
    highp vec2 microWarp =
        (vec2(nWarp1, nWarp2) - 0.5) * 0.020;

    highp vec2 screenUV =
        gl_FragCoord.xy / max(screenSize, vec2(1.0));
    highp vec2 uvOffset =
        (refractionWarp + normalWarp + microWarp) *
        distortionStrength;
    highp vec2 refractUV = clamp(
        screenUV + uvOffset,
        vec2(0.001),
        vec2(0.999)
    );

    // How much water the view ray crosses before it reaches the bed, and
    // where that bed is (for caustics). Refracted samples of anything in
    // front of the water - a bank, a wading monster - would smear it into
    // the surface, so those fall back to the unrefracted pixel.
    bool haveDepth = hasSceneDepth == 1 && !backside;
    highp vec3 surfaceView = (view * vec4(FragPos, 1.0)).xyz;
    highp float thickness = 1.0e4;
    highp float bedDepth = 1.0e4;       // vertical depth of the bed below the surface
    highp vec3 bedWorld = FragPos - vec3(0.0, 1.0e4, 0.0);
    bool bedVisible = false;
    if (haveDepth) {
        // The refracted sample is the bed unless it lies in front of the
        // surface; only then is the unrefracted pixel read instead.
        highp float dBed = textureLod(sceneDepth, refractUV, 0.0).r;
        highp vec3 bedView = viewPosFromDepth(refractUV, dBed);
        if (bedView.z > surfaceView.z) {
            refractUV = clamp(screenUV, vec2(0.001), vec2(0.999));
            dBed = textureLod(sceneDepth, refractUV, 0.0).r;
            bedView = viewPosFromDepth(refractUV, dBed);
        }
        if (dBed < 0.99999) {
            thickness = max(length(bedView) - length(surfaceView), 0.0);
            bedWorld = viewPos - viewDir * length(bedView);
            bedDepth = max(FragPos.y - bedWorld.y, 0.0);
            bedVisible = true;
        }
    }

    vec3 transmitted = texture(sceneColor, refractUV).rgb;
    if (roughness > 0.001) {
        highp vec2 blurStep = roughness * 4.0 / max(screenSize, vec2(1.0));
        transmitted += texture(
            sceneColor,
            clamp(refractUV + vec2(blurStep.x, 0.0),
                  vec2(0.001), vec2(0.999))).rgb;
        transmitted += texture(
            sceneColor,
            clamp(refractUV - vec2(blurStep.x, 0.0),
                  vec2(0.001), vec2(0.999))).rgb;
        transmitted += texture(
            sceneColor,
            clamp(refractUV + vec2(0.0, blurStep.y),
                  vec2(0.001), vec2(0.999))).rgb;
        transmitted /= 4.0;
    }

    // ------------------------------------------------------------------
    // Water body / shallow colour and subsurface-looking crest scatter.
    // ------------------------------------------------------------------
    float NdV = max(dot(N, viewDir), 0.0);
    vec3 deepCol = waterTint * 0.55;
    vec3 shallowCol =
        waterTint * 1.25 +
        vec3(0.02, 0.10, 0.09);
    vec3 bodyCol =
        mix(deepCol, shallowCol,
            pow(1.0 - NdV, 1.5) * 0.7 + 0.15);

    float sss =
        pow(WaveCrest, 2.0) *
        pow(
            max(
                dot(
                    viewDir,
                    -normalize(vec3(SUN_DIR.x, 0.0, SUN_DIR.z))
                ),
                0.0
            ),
            2.0
        );
    bodyCol +=
        (waterTint * 0.8 + vec3(0.05, 0.22, 0.18)) * sss;

    bodyCol *=
        0.45 + 0.55 * max(dot(N, SUN_DIR), 0.0);

    vec3 transmission;
    // Caustics: light focused by the ripples dances over the bed, strongest
    // in the shallows. Sampled on the top surface only, where they are used:
    // haveDepth and topFace hold for a whole primitive, so the mipmapped
    // lookups stay in uniform control flow (bedVisible does not, and stays
    // inside).
    if (haveDepth) {
        if (topFace > 0.5) {
            highp vec2 cuv = (bedWorld.xz - FlowV) * 0.03;
            float c1 = texture(normalMap, cuv + time * vec2(0.031, 0.022)).x;
            float c2 = texture(normalMap, cuv * 1.37 - time * vec2(0.024, 0.037)).y;
            if (bedVisible) {
                float caustic = pow(1.0 - abs(c1 + c2 - 1.0), 10.0);
                transmitted *= 1.0 + caustic * 0.55 * exp(-bedDepth * 0.03) * detailFade;
            }
        }
        // Beer-Lambert absorption: red goes first, so the shallows stay clear
        // and deeper water turns to the tint colour.
        // Authored opacity sets how murky the water is: 0.5 is the default.
        vec3 absorb = ((vec3(1.0) - clamp(waterTint, 0.0, 1.0)) * 0.018 + 0.002)
                    * clamp(waterOpacity, 0.05, 1.0) * 2.0;
        vec3 extinction = exp(-absorb * thickness);
        transmission = transmitted * extinction + bodyCol * (vec3(1.0) - extinction);
    } else {
        // Mix the refracted scene with the water's own body colour so shallow
        // geometry remains visible instead of replacing the water with a flat
        // post-process image.
        vec3 transmittedTinted =
            transmitted * mix(vec3(1.0), waterTint, 0.35);
        transmission =
            mix(transmittedTinted, bodyCol, 0.45);
    }

    // ------------------------------------------------------------------
    // Fresnel: physical R0 for water (~0.0204), multiplied by the authored
    // Fresnel/reflectivity intensity so existing maps retain their control.
    // ------------------------------------------------------------------
    float f0 = 0.020373;
    float fresnel =
        f0 + (1.0 - f0) * pow(1.0 - NdV, 5.0);
    fresnel = clamp(
        fresnel * clamp(fresnelIntensity, 0.0, 4.0),
        0.0, 1.0
    );

    vec3 R = reflect(-viewDir, N);
    vec3 reflection = skyColor(R);
    float sceneReflection = 0.0;
    // The scene's reflection fades out with distance; past the fade no ray
    // is marched, and the sky is what the far water reflects.
    float ssrFade = reflectionFade(surfaceView);
    if (haveDepth && ssrEnabled == 1 && topFace > 0.5 && ssrFade > 0.0) {
        // Reflect the scene itself where the ray finds it on screen; the sky
        // fills in everywhere else. Rougher water blurs towards the sky.
        vec4 ssr = traceReflection(surfaceView, normalize(mat3(view) * R));
        sceneReflection = ssr.a * (1.0 - roughness * 0.6) * ssrFade;
        reflection = mix(reflection, ssr.rgb, sceneReflection);
        if (effectCount > 0) {
            // By the wave's own normal, with only a little of the ripple
            // detail: a small object a few hundred units off, reflected by
            // the full detail normal, scatters into speckle.
            vec3 calm = normalize(mix(geoN, N, 0.2));
            vec4 effect = reflectEffects(FragPos, reflect(-viewDir, calm));
            effect.a *= ssrFade;
            if (effect.a > 0.0) {
                reflection = mix(reflection, effect.rgb, effect.a);
                sceneReflection = max(sceneReflection, effect.a);
            }
        }
    }

    // Keep authored reflectivity visible at normal viewing angles. Physical
    // water Fresnel starts around 2%, which is too weak to make the optional
    // reflection perceptible from above on its own; grazing angles still get
    // the full Fresnel response.
    float reflectionWeight = max(
        fresnel,
        clamp(waterReflectivity, 0.0, 1.0) * 0.5
    );
    // Reflections of the scene are what make water read as water from
    // normal viewing heights, where physical Fresnel is only a few percent:
    // let the authored reflectivity carry them further.
    reflectionWeight = max(reflectionWeight,
        clamp(waterReflectivity, 0.0, 1.0) * 0.8 * sceneReflection);
    vec3 color = mix(transmission, reflection, reflectionWeight);

    // ------------------------------------------------------------------
    // Dynamic lights / specular / foam.
    // ------------------------------------------------------------------
    vec3 diffuseAcc = vec3(0.0);
    vec3 specAcc = vec3(0.0);
    for (int i = 0; i < active_lights && i < MAX_LIGHTS; i++) {
        highp vec3 toL = lights[i].position - FragPos;
        highp float dist = length(toL);
        if (dist < lights[i].radius) {
            vec3 Ldir = toL / dist;
            float att =
                1.0 - smoothstep(0.0, lights[i].radius, dist);
            vec3 lc =
                lights[i].color * lights[i].intensity * att;
            diffuseAcc += max(dot(N, Ldir), 0.0) * lc;
            vec3 Hl = normalize(Ldir + viewDir);
            float ndh = max(dot(N, Hl), 0.0);
            specAcc +=
                (pow(ndh, 240.0) * 1.6 +
                 pow(ndh, 28.0) * 0.15) * lc;
        }
    }
    color += color * diffuseAcc * 0.45;

    vec3 Hs = normalize(SUN_DIR + viewDir);
    float sunSpec =
        pow(max(dot(N, Hs), 0.0), 320.0);
    float sparkle =
        vnoise(wuv * 0.9 +
               vec2(time * 1.7, -time * 1.3)) *
        vnoise(wuv * 1.7 -
               vec2(time * 0.9, -time * 1.1));
    sunSpec *=
        (1.0 + sparkle * 6.0) *
        detailFade;
    vec3 specular =
        SUN_COLOR * sunSpec * 2.2 + specAcc;

    // Only the top surface foams (topFace is 0 or 1): the walls skip it.
    float foam = 0.0;
    if (topFace > 0.5) {
        float foamNoise =
            vnoise(wuv * 0.16 +
                   vec2(time * 0.05, -time * 0.04)) * 0.6 +
            vnoise(wuv * 0.45 -
                   vec2(time * 0.07, time * 0.06)) * 0.4;
        float crestFoam =
            smoothstep(0.68, 0.92, WaveCrest) *
            smoothstep(0.35, 0.75, foamNoise);
        float shoreWave =
            0.5 + 0.5 * sin(ShoreDist * 0.30 - time * 1.8);
        float shoreFoam =
            (1.0 - smoothstep(2.0, 26.0, ShoreDist)) *
            (0.30 + 0.70 * shoreWave) *
            smoothstep(0.25, 0.60, foamNoise + 0.15);
        if (haveDepth) {
            // Foam along the line where the water touches anything, not only at
            // the brush edges. Measured vertically, so a shallow flat stays clear
            // and only the waterline itself foams.
            float contact = 1.0 - smoothstep(0.0, 2.5, bedDepth);
            float lapping = 0.5 + 0.5 * sin(bedDepth * 2.5 - time * 2.2);
            shoreFoam = max(shoreFoam,
                            contact * (0.35 + 0.65 * lapping) *
                            smoothstep(0.2, 0.55, foamNoise + 0.1));
        }
        foam = clamp(crestFoam + shoreFoam, 0.0, 1.0);
    }

    color += specular * (0.35 + 0.65 * waterReflectivity);
    color = mix(
        color,
        vec3(0.90, 0.95, 0.96),
        foam * 0.85
    );

    float alpha =
        clamp(waterOpacity, 0.05, 1.0) *
        (0.60 + 0.40 * (1.0 - NdV));
    alpha = clamp(
        alpha +
        fresnel * 0.35 +
        foam * 0.45 +
        sunSpec * 0.4,
        0.05,
        1.0
    );

    if (haveDepth && topFace > 0.5) {
        // The refracted, absorbed scene is already in the colour, so the
        // surface is opaque - blending it over the scene again would let the
        // unabsorbed bed show through. It only fades out where the water
        // meets the shore, so there is no hard seam.
        alpha = smoothstep(0.0, 1.5, bedDepth);
    }

    if (backside && totalInternal > 0.5) {
        // Total internal reflection mirrors the underwater world, which is
        // mostly the water's own body colour.
        color = mix(color, bodyCol, 0.85);
    }

    if (backside) {
        color = mix(
            color,
            waterTint * 1.4 + vec3(0.10, 0.18, 0.20),            0.35
        );
        alpha = min(alpha + 0.15, 1.0);
    }

    if (waterEmissive > 0.0) {
        // Glowing water: its own colour shows through the reflections and
        // the dark, strongest where the surface is seen square on.
        color = mix(color, waterTint * 1.6 + vec3(0.04), 0.7 * waterEmissive);
        alpha = min(alpha + 0.3 * waterEmissive, 1.0);
    }

    FragColor = vec4(applyFog(color, FragPos), alpha);
}""",

    'glass.vert': """#version 330 core
precision highp float;
layout (location = 0) in vec3 aPos;
layout (location = 1) in vec3 aNormal;
layout (location = 2) in vec2 aTexCoords;

out highp vec3 FragPos;
out mediump vec3 Normal;
out highp vec2 TexCoords;
out highp vec3 ViewFragPos;

uniform mat4 model;
uniform mat4 view;
uniform mat4 projection;
uniform mat3 normalMatrix;

void main() {
    FragPos     = vec3(model * vec4(aPos, 1.0));
    Normal      = normalize(normalMatrix * aNormal);
    TexCoords   = aTexCoords;
    ViewFragPos = vec3(view * vec4(FragPos, 1.0));
    gl_Position = projection * vec4(ViewFragPos, 1.0);
}""",

    'glass.frag': """#version 330 core
precision mediump float;
out vec4 FragColor;

in highp vec3 FragPos;
in vec3 Normal;
in highp vec2 TexCoords;
in highp vec3 ViewFragPos;

uniform highp vec3 viewPos;
// highp as in the vertex stage: GLSL ES links a shared uniform only when
// both stages declare the same precision (the player's GLES path).
uniform highp mat4 view;
uniform highp mat4 projection;
uniform vec3 waterColor;
uniform float distortionStrength;
uniform float fresnelIntensity;
uniform float glassOpacity;
uniform float refractionIndex;
uniform float roughness;
uniform sampler2D sceneColor;
uniform vec2 screenSize;""" + FOG_GLSL + """

void main() {
    highp vec3 viewDir = normalize(viewPos - FragPos);
    highp vec3 baseNormal = normalize(Normal);

    // Screen-space transmission needs an authored, visible warp. The old
    // implementation projected a unit ray delta and then divided it by
    // scene depth, which leaves the resulting UV displacement well below a
    // pixel on normal editor/game distances. Keep the Snell direction so the
    // IOR slider still has a physical relationship to the result, but map the
    // angular change into a bounded screen-space offset controlled directly by
    // the distortion slider.
    float ior = max(refractionIndex, 1.0);
    float eta = 1.0 / ior;
    highp vec3 straightDir = -viewDir;
    highp vec3 refractDir = refract(straightDir, baseNormal, eta);
    highp vec3 refractDeltaView = mat3(view) * (refractDir - straightDir);
    highp float refractDeltaLen = length(refractDeltaView);
    if (refractDeltaLen > 1.0e-5) {
        refractDeltaView /= refractDeltaLen;
    } else {
        refractDeltaView = vec3(0.0);
    }

    highp vec2 projectionScale = vec2(projection[0][0], projection[1][1]);
    highp vec2 normalView = normalize(mat3(view) * baseNormal).xy;
    highp float grazing = 1.0 - clamp(abs(dot(viewDir, baseNormal)), 0.0, 1.0);

    // The refracted direction supplies the broad warp; the view-space normal
    // keeps a flat sheet of glass visibly responsive even when the ray delta is
    // tiny; grazing angles get a little more displacement, like real glass.
    highp vec2 refractionWarp =
        refractDeltaView.xy * projectionScale * (0.055 + 0.035 * grazing);
    highp vec2 normalWarp = normalView * (0.012 + 0.010 * grazing);

    highp vec2 screenUV = gl_FragCoord.xy / screenSize;

    // Keep the warp entirely on the core refraction/normal path. The former
    // procedural hash/noise helper triggered an Intel GLSL compiler failure on
    // some older integrated-GPU drivers.
    highp vec2 uvOffset =
        (refractionWarp + normalWarp) * distortionStrength;

    highp vec2 refractUV = clamp(
        screenUV + uvOffset,
        vec2(0.001),
        vec2(0.999)
    );

    // Roughness is a real filter over the transmitted scene rather than merely
    // changing a highlight exponent. Four taps are cheap, deterministic, and
    // make the control visibly useful on GL 3.3 hardware.
    highp vec2 blurStep = roughness * 4.0 / screenSize;
    vec3 transmitted = texture(sceneColor, refractUV).rgb;
    if (roughness > 0.001) {
        transmitted += texture(sceneColor, clamp(refractUV + vec2(blurStep.x, 0.0),
                                                 vec2(0.001), vec2(0.999))).rgb;
        transmitted += texture(sceneColor, clamp(refractUV - vec2(blurStep.x, 0.0),
                                                 vec2(0.001), vec2(0.999))).rgb;
        transmitted += texture(sceneColor, clamp(refractUV + vec2(0.0, blurStep.y),
                                                 vec2(0.001), vec2(0.999))).rgb;
        transmitted /= 4.0;
    }

    // Tint the transmitted scene without replacing it with a flat glass colour.
    vec3 filteredScene = transmitted * mix(vec3(1.0), waterColor, 0.35);

    // Schlick Fresnel: refractionIndex supplies the physically derived F0, while
    // the authored Fresnel slider controls its strength.
    float cosTheta = clamp(dot(viewDir, baseNormal), 0.0, 1.0);
    float f0 = pow((ior - 1.0) / (ior + 1.0), 2.0);
    float fresnel = f0 + (1.0 - f0) * pow(1.0 - cosTheta, 5.0);
    fresnel = clamp(fresnel * fresnelIntensity, 0.0, 1.0);

    vec3 reflectionColor = vec3(0.96, 0.99, 1.0);
    vec3 finalRGB = mix(filteredScene, reflectionColor, fresnel);

    // A compact view-dependent glint keeps Fresnel readable without requiring
    // the glass pass to upload the whole light table a second time.
    highp vec3 halfDir = normalize(viewDir + vec3(0.35, 0.9, 0.2));
    float shininess = mix(128.0, 12.0, roughness);
    float specular = pow(max(dot(baseNormal, halfDir), 0.0), shininess);
    finalRGB += vec3(specular * (0.15 + 0.55 * fresnel));

    float edgeAlpha = fresnel * 0.65 + roughness * 0.20;
    float alpha = clamp(
        glassOpacity + edgeAlpha * (1.0 - glassOpacity),
        0.05,
        1.0
    );

    FragColor = vec4(applyFog(finalRGB, FragPos), alpha);
}""",

    # Depth cube-map pass: renders scene geometry from a point light's position
    # into one cube face, storing linear distance (0..1 = 0..far_plane) so the
    # lighting shaders can do an omnidirectional shadow test.  One draw per face
    # (6 faces) keeps this portable to GL 3.3 with no geometry-shader dependency.
    'depth_cube.vert': """#version 330 core
layout (location = 0) in vec3 aPos;
uniform mat4 model;
uniform mat4 lightSpaceMatrix;   // proj * view for the current cube face
out vec3 FragPos;
void main() {
    vec4 world = model * vec4(aPos, 1.0);
    FragPos = world.xyz;
    gl_Position = lightSpaceMatrix * world;
}""",
    'depth_cube.frag': """#version 330 core
in vec3 FragPos;
uniform vec3 lightPos;
uniform float far_plane;
void main() {
    // Store distance to the light, normalised into [0, 1].
    gl_FragDepth = length(FragPos - lightPos) / far_plane;
}""",

    'terrain.vert': """#version 330 core
precision highp float;
precision highp int;
// Terrain drawn from a heightfield: no vertex buffer at all.
//
// Each chunk is drawn as 6 vertices per quad, in exactly the order the CPU
// mesh used -- quad q = ix * res + iz, triangle 1 at (ix,iz)(ix+1,iz)(ix,iz+1)
// and triangle 2 at (ix+1,iz)(ix+1,iz+1)(ix,iz+1) -- and every attribute the
// 14-float vertex carried is rebuilt here from the chunk's height grid:
// position, the flat face normal, the per-triangle colour, the UV and the
// smooth normal. The arithmetic follows the old NumPy builder step by step
// (float32 throughout), including its quirks, which are preserved on purpose:
// the face normal points down (cross(+x, +z) = -y), colour is normalised by
// the chunk's own height range, and the "variation" seed reduces to iz.
out vec3 FragPos;
out mediump vec3 Normal;
out mediump vec3 VertexColor;
out vec2 TexCoords;
out vec2 PaintCoords;
out mediump vec3 SmoothNormal;

uniform mat4 projection;
uniform mat4 view;

// Height grid of the chunk: texel (x = k + 1, y = i + 1) holds grid point
// (i, k). The one-texel ring around it (i or k = -1 or res + 1) lies beyond
// the chunk's edges and is sampled only for smooth normals.
uniform highp sampler2DArray uHeights;
uniform ivec2 uChunkI;     // (quads per side, texture layer)
uniform vec3  uChunkX;     // (world x, world z, grid step), as float32
uniform vec2  uChunkY;     // (chunk min height, height range; 1 when flat)
uniform float uTiling;     // Terrain.TILING_SCALE
uniform int   uFlatMode;

// The biome colour gradient, pre-cast exactly as the CPU cast it: stop
// heights and colours, and per segment the float32 width (h1 - h0, or 0 when
// h1 <= h0) and colour delta (c1 - c0).
#define MAX_GRADIENT_STOPS 32
uniform int   uGradCount;
uniform float uGradH[MAX_GRADIENT_STOPS];
uniform vec3  uGradC[MAX_GRADIENT_STOPS];
uniform float uGradW[MAX_GRADIENT_STOPS];
uniform vec3  uGradD[MAX_GRADIENT_STOPS];

float heightAt(int i, int k) {
    return texelFetch(uHeights, ivec3(k + 1, i + 1, uChunkI.y), 0).r;
}

vec3 gridPoint(ivec2 p) {
    return vec3(uChunkX.x + float(p.x) * uChunkX.z,
                heightAt(p.x, p.y),
                uChunkX.y + float(p.y) * uChunkX.z);
}

// Central differences everywhere, the chunk's edge included: the border ring
// supplies the sample beyond it, so both chunks sharing an edge compute the
// same smooth normal there. (The CPU mesh took one-sided differences at the
// edge -- np.gradient's edge_order=1 -- which kinked the normal by a few
// degrees and showed as a seam in the texture blend.)
float gradientAlong(int i, int k, bool alongX) {
    ivec2 a = alongX ? ivec2(i - 1, k) : ivec2(i, k - 1);
    ivec2 b = alongX ? ivec2(i + 1, k) : ivec2(i, k + 1);
    return (heightAt(b.x, b.y) - heightAt(a.x, a.y)) / (2.0 * uChunkX.z);
}

vec3 gradientColour(float h) {
    if (uGradCount == 0) return vec3(0.5);
    vec3 result = vec3(0.0);
    for (int s = 0; s < uGradCount - 1; ++s) {
        if (h >= uGradH[s] && h <= uGradH[s + 1]) {
            float t = uGradW[s] > 0.0 ? (h - uGradH[s]) / uGradW[s] : 0.0;
            result = uGradC[s] + t * uGradD[s];
        }
    }
    if (h > uGradH[uGradCount - 1]) result = uGradC[uGradCount - 1];
    return result;
}

void main() {
    int res = uChunkI.x;
    int quad = gl_VertexID / 6;
    int corner = gl_VertexID - quad * 6;
    int ix = quad / res;
    int iz = quad - ix * res;
    bool second = corner >= 3;

    ivec2 a = second ? ivec2(ix + 1, iz)     : ivec2(ix, iz);
    ivec2 b = second ? ivec2(ix + 1, iz + 1) : ivec2(ix + 1, iz);
    ivec2 c = ivec2(ix, iz + 1);
    int own = second ? corner - 3 : corner;
    ivec2 me = own == 0 ? a : (own == 1 ? b : c);

    vec3 pa = gridPoint(a);
    vec3 pb = gridPoint(b);
    vec3 pc = gridPoint(c);
    vec3 p  = own == 0 ? pa : (own == 1 ? pb : pc);

    // Flat face normal: cross(v1 - v0, v2 - v0) / |.|, as stored.
    vec3 n = cross(pb - pa, pc - pa);
    float nlen = sqrt(dot(n, n));
    Normal = nlen == 0.0 ? n : n / nlen;

    if (uFlatMode != 0) {
        VertexColor = vec3(0.7);
    } else {
        float meanHeight = (pa.y + pb.y + pc.y) / 3.0;   // "centroid" is reserved
        float norm = clamp((meanHeight - uChunkY.x) / uChunkY.y, 0.0, 1.0);
        int seed = second ? ((ix + 1000) * 1000 + iz + 1000) % 100
                          : (ix * 1000 + iz) % 100;
        float variation = (float(seed) / 100.0 - 0.5) * 0.08;
        VertexColor = clamp(gradientColour(norm) + variation, 0.0, 1.0);
    }

    float gx = gradientAlong(me.x, me.y, true);
    float gz = gradientAlong(me.x, me.y, false);
    SmoothNormal = vec3(-gx, 1.0, -gz) / sqrt(gx * gx + 1.0 + gz * gz);

    TexCoords = p.xz / uTiling;
    PaintCoords = vec2(float(me.x), float(me.y)) / float(max(res, 1));
    FragPos = p;
    gl_Position = projection * view * vec4(p, 1.0);
}""",

    # Blocks terracing: square land columns and their walls, built on the
    # CPU per chunk (engine.terrain_style.build_block_mesh), because a height
    # grid cannot hold vertical walls. Same outputs as terrain.vert.
    'terrain_mesh.vert': """#version 330 core
precision highp float;
layout (location = 0) in vec3 aPos;
layout (location = 1) in vec3 aNormal;
layout (location = 2) in vec3 aColor;
layout (location = 3) in vec2 aTexCoord;
layout (location = 4) in vec3 aSmoothNormal;

out vec3 FragPos;
out mediump vec3 Normal;
out mediump vec3 VertexColor;
out vec2 TexCoords;
out vec2 PaintCoords;
out mediump vec3 SmoothNormal;

uniform mat4 projection;
uniform mat4 view;

void main() {
    FragPos      = aPos;
    Normal       = aNormal;
    VertexColor  = aColor;
    TexCoords    = aTexCoord;
    PaintCoords  = aTexCoord;
    SmoothNormal = aSmoothNormal;
    gl_Position  = projection * view * vec4(aPos, 1.0);
}""",

    'terrain.frag': """#version 330 core
precision mediump float;
out vec4 FragColor;

in highp vec3 FragPos;
in vec3 Normal;
in vec3 VertexColor;
in highp vec2 TexCoords;
in highp vec2 PaintCoords;
in vec3 SmoothNormal;

uniform sampler2D texGrass;
uniform sampler2D texRock;
uniform sampler2D texSand;
uniform sampler2D texSnow;
uniform int use_textures;

// Baked terrain material paint. The editor composites source images into a
// persistent per-chunk RGBA8 terrain map, so this is one terrain lookup rather
// than a per-fragment loop over independent stamp/decal records.
uniform sampler2DArray terrainPaintMap;
uniform int uPaintLayer;
uniform int uPaintEnabled;

// Height texture layers. uHeightRange is the terrain's world-space height
// range; uLayerHeights are the sand->grass, grass->rock and rock->snow
// boundaries as fractions of it.
uniform highp vec2 uHeightRange;
uniform vec3 uLayerHeights;
uniform float uLayerBlend;
uniform float uSlopeRock;

// Appearance options (engine/terrain_style.py). Each one is independent.
uniform int uColorMode;              // 0 natural, 1 palette by height, 2 bands
uniform vec3 uPalette[8];
uniform int uPaletteSize;
uniform highp float uBandHeight;
uniform float uContour;
uniform float uContourWidth;
uniform float uGrid;
uniform highp float uGridSize;
uniform highp vec2 uGridOrigin;
uniform float uCellVariation;
uniform vec3 uWallColor;
uniform float uWall;
uniform float uWallStripes;
uniform vec3 uSpeckleColor;
uniform float uSpeckle;
uniform vec3 uPatchColor;
uniform float uPatch;
uniform int uSmoothShading;
uniform int uLightSteps;
uniform int uDither;
// 1: the terrain's own fixed sun and sky (TerrainAppearance.fixed_lighting);
// 0: lit as brushes are, by the map's ambient and lights.
uniform int uFixedLight;

struct Light {
    highp vec3 position;
    vec3 color;
    float intensity;
    highp float radius;
    int shadowIndex;
};

uniform Light lights[""" + str(MAX_LIGHTS_TERRAIN) + """];
uniform int active_lights;
""" + SHADOW_GLSL + FOG_GLSL + """
highp float hash(highp vec2 p) {
    return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453123);
}
highp float noise(highp vec2 p) {
    highp vec2 i = floor(p);
    highp vec2 f = fract(p);
    float a = hash(i);
    float b = hash(i + vec2(1.0, 0.0));
    float c = hash(i + vec2(0.0, 1.0));
    float d = hash(i + vec2(1.0, 1.0));
    highp vec2 u = f * f * (3.0 - 2.0 * f);
    return mix(a, b, u.x) + (c - a) * u.y * (1.0 - u.x) + (d - b) * u.x * u.y;
}
float fbm2(highp vec2 p) {
    return noise(p) * 0.6 + noise(p * 2.03 + 17.1) * 0.3 + noise(p * 4.1 + 5.3) * 0.1;
}

float heightFraction(highp float y) {
    return clamp((y - uHeightRange.x) / max(uHeightRange.y - uHeightRange.x, 1e-3), 0.0, 1.0);
}

// Sand, grass, rock and snow weights. Each boundary is a smoothstep, so the
// weights always sum to one; a little noise wobbles the edges so they read
// as natural rather than as contour lines. Steep ground turns to rock.
vec4 layerWeights(highp vec3 worldPos, float slope) {
    float h = heightFraction(worldPos.y)
            + (fbm2(worldPos.xz * 0.01) - 0.5) * uLayerBlend * 2.0;
    float b = max(uLayerBlend, 1e-3);
    float s0 = smoothstep(uLayerHeights.x - b, uLayerHeights.x + b, h);
    float s1 = smoothstep(uLayerHeights.y - b, uLayerHeights.y + b, h);
    float s2 = smoothstep(uLayerHeights.z - b, uLayerHeights.z + b, h);
    vec4 w = vec4(1.0 - s0, s0 - s1, s1 - s2, s2);
    float steep = smoothstep(0.25, 0.5, slope) * uSlopeRock;
    return mix(w, vec4(0.0, 0.0, 1.0, 0.0), steep);
}

vec3 paletteAt(float t) {
    int n = max(uPaletteSize, 1);
    float x = clamp(t, 0.0, 1.0) * float(n - 1);
    int i = int(floor(x));
    int j = min(i + 1, n - 1);
    return mix(uPalette[i], uPalette[j], fract(x));
}

// Index of the colour band / terrace a height belongs to. Terrace flats sit
// exactly on multiples of the band height; the offset keeps each riser with
// the level below it until just under the lip, where the contour line runs.
float bandIndex(highp float y) {
    return floor(y / max(uBandHeight, 1e-3) + 0.12);
}

// Ordered-dither threshold in [0, 1) from a 4x4 Bayer matrix, computed
// arithmetically (no arrays, no integer maths) for the widest driver support.
float bayer2(vec2 a) {
    a = floor(a);
    return fract(dot(a, vec2(0.5, a.y * 0.75)));
}
float bayer4(vec2 fragCoord) {
    return bayer2(fragCoord * 0.5) * 0.25 + bayer2(fragCoord);
}

void main() {
    vec3 smoothNorm = normalize(SmoothNormal);
    vec3 faceNorm = normalize(Normal);
    // The ground is seen from above: keep the face normal on the same side
    // as the (always upward) smooth normal.
    if (dot(faceNorm, smoothNorm) < 0.0) faceNorm = -faceNorm;
    vec3 norm = (uSmoothShading == 1) ? smoothNorm : faceNorm;
    float faceSlope = 1.0 - clamp(faceNorm.y, 0.0, 1.0);
    float flatness = 1.0 - smoothstep(0.15, 0.35, faceSlope);
    vec3 texColor;

    // ---- Base colour --------------------------------------------------
    if (uColorMode == 1) {
        // Palette graded by height, stepped with the terraces.
        highp float y = bandIndex(FragPos.y) * uBandHeight;
        texColor = paletteAt(heightFraction(y));
    } else if (uColorMode == 2) {
        // Strata: each band is one flat colour taken from the palette at
        // the band's height, so colours climb the terrain in order (shore,
        // grass, earth, rock, ...). Neighbouring bands alternate slightly
        // lighter and darker, with a little jitter, so the layers read as
        // separate beds of the same material rather than a smooth ramp.
        highp float band = bandIndex(FragPos.y);
        texColor = paletteAt(heightFraction(band * uBandHeight));
        float alternate = mod(band, 2.0) < 0.5 ? 1.0 : 0.93;
        float jitter = 0.97 + 0.06 * hash(vec2(band, 3.7));
        texColor *= alternate * jitter;
    } else if (use_textures == 1) {
        vec4 splat = layerWeights(FragPos, 1.0 - max(smoothNorm.y, 0.0));

        vec4 grass_col = texture(texGrass, TexCoords * 1.0);
        vec4 rock_col  = texture(texRock,  TexCoords * 0.5);
        vec4 sand_col  = texture(texSand,  TexCoords * 1.5);
        vec4 snow_col  = texture(texSnow,  TexCoords * 0.8);

        vec3 splatColor = (
            sand_col.rgb  * splat.x +
            grass_col.rgb * splat.y +
            rock_col.rgb  * splat.z +
            snow_col.rgb  * splat.w
        );
        // The splat textures are the surface colour. (They used to be
        // multiplied by the biome vertex colour as well, which roughly
        // squared the darkness -- green grass times green vertex colour --
        // and carried the vertex colour's per-chunk seams into textured mode.)
        texColor = splatColor * 1.1;
    } else {
        texColor = VertexColor * 1.1;
    }

        // ---- Baked terrain material paint -------------------------------
    if (uPaintEnabled == 1) {
        vec4 paint = texture(
            terrainPaintMap, vec3(clamp(PaintCoords.yx, 0.0, 1.0),
                                  float(uPaintLayer)));
        texColor = mix(texColor, paint.rgb * 1.1, paint.a);
    }

// ---- Surface details ---------------------------------------------
    highp vec2 cellCoord = (FragPos.xz - uGridOrigin) / max(uGridSize, 1e-3);
    if (uCellVariation > 0.0) {
        float jitter = hash(floor(cellCoord) + vec2(0.37, 0.71)) - 0.5;
        texColor *= 1.0 + jitter * uCellVariation * 0.5;
    }

    if (uPatch > 0.0) {
        float n = fbm2(FragPos.xz * 0.006);
        float m = smoothstep(0.50, 0.58, n) * uPatch * flatness;
        float grain = mix(0.88, 1.06, noise(FragPos.xz * 0.45));
        vec3 patchCol = uPatchColor * grain * mix(0.8, 1.0, smoothstep(0.5, 0.62, n));
        texColor = mix(texColor, patchCol, m);
    }

    if (uWall > 0.0) {
        float wallMask = smoothstep(0.35, 0.7, faceSlope) * uWall;
        highp float yb = FragPos.y / max(uBandHeight, 1e-3);
        vec3 wallCol = uWallColor * mix(0.78, 1.06, fract(yb));
        float stripe = step(fract(yb * 2.0), 0.18);
        wallCol *= 1.0 - stripe * uWallStripes * 0.35;
        texColor = mix(texColor, wallCol, wallMask);
    }

    if (uSpeckle > 0.0) {
        highp vec2 sc = FragPos.xz / 3.0;
        vec2 ci = floor(sc);
        vec2 cf = fract(sc);
        float density = uSpeckle * smoothstep(0.3, 0.7, noise(FragPos.xz * 0.02)) * flatness;
        vec2 centre = vec2(hash(ci + 7.3), hash(ci + 19.1)) * 0.6 + 0.2;
        float dotMask = step(hash(ci), density)
                      * (1.0 - smoothstep(0.16, 0.26, length(cf - centre)));
        // Far away the dots are smaller than a pixel: use their average.
        float farFade = smoothstep(0.15, 0.5, length(fwidth(sc)));
        float amount = mix(dotMask, density * 0.15, farFade);
        texColor = mix(texColor, uSpeckleColor * mix(0.8, 1.1, hash(ci + 3.1)), amount);
    }

    if (uGrid > 0.0) {
        vec2 fw = max(fwidth(cellCoord), vec2(1e-4));
        vec2 d = abs(fract(cellCoord - 0.5) - 0.5) / fw;
        float line = 1.0 - smoothstep(0.5, 1.5, min(d.x, d.y));
        line *= 1.0 - smoothstep(0.15, 0.4, max(fw.x, fw.y));
        texColor *= 1.0 - line * uGrid * (1.0 - smoothstep(0.3, 0.6, faceSlope));
    }

    if (uContour > 0.0) {
        highp float coord = FragPos.y / max(uBandHeight, 1e-3) + 0.12;
        float fw = max(fwidth(coord), 1e-4);
        float f = fract(coord);
        float d = min(f, 1.0 - f) / fw;
        float line = 1.0 - smoothstep(uContourWidth * 0.5 - 0.5, uContourWidth * 0.5 + 0.5, d);
        line *= 1.0 - smoothstep(0.3, 0.6, fw);
        texColor *= 1.0 - line * uContour;
    }

    // ---- Lighting -----------------------------------------------------
    // Lit as a brush is (textured.frag): the map's ambient and its lights,
    // falling off alike, so the same lamp looks the same on the ground as on
    // a floor. Light Bands steps each light's level. With Fixed Lighting
    // (uFixedLight, the terrain's look before) its own light instead: a sky
    // over it and a sun and a fill from fixed directions, whatever lights the
    // map has, its lamps falling off more softly, and a touch more colour.
    vec3 result;
    bool fixedLight = uFixedLight > 0;
    vec3 skyColor = vec3(0.6, 0.75, 0.9);
    if (fixedLight) {
        vec3 groundColor = vec3(0.3, 0.25, 0.2);
        float skyFactor  = (norm.y + 1.0) * 0.5;
        result = (mix(groundColor, skyColor, skyFactor) * 0.3 + uAmbient) * texColor;
        vec3 sunDir  = normalize(vec3(0.4, 0.7, 0.3));
        vec3 sunColor = vec3(1.0, 0.95, 0.85);
        float sunDiff    = max(dot(norm, sunDir), 0.0);
        float wrappedDiff = (sunDiff + 0.3) / 1.3;
        if (uLightSteps > 0) {
            float steps = float(uLightSteps);
            wrappedDiff = floor(wrappedDiff * steps + 0.5) / steps;
        }
        result += wrappedDiff * sunColor * 0.7 * texColor;
        vec3 fillDir  = normalize(vec3(-0.3, 0.2, -0.4));
        float fillDiff = max(dot(norm, fillDir), 0.0) * 0.2;
        result += fillDiff * skyColor * texColor;
    } else {
        result = (vec3(0.1) + uAmbient) * texColor;
    }

    for (int i = 0; i < active_lights && i < """ + str(MAX_LIGHTS_TERRAIN) + """; i++) {
        highp vec3  toLight  = lights[i].position - FragPos;
        highp float lightDist = length(toLight);
        if (lightDist < lights[i].radius) {
            vec3  lightDir    = toLight / lightDist;
            float diff        = max(dot(norm, lightDir), 0.0);
            float attenuation = fixedLight ? 1.0 - smoothstep(0.0, lights[i].radius, lightDist)
                                           : 1.0 - lightDist / lights[i].radius;
            attenuation       = attenuation * attenuation;
            float shadow      = calcPointShadow(lights[i].shadowIndex, toLight, lights[i].radius, diff);
            float level       = diff * attenuation;
            if (!fixedLight && uLightSteps > 0) {
                float steps = float(uLightSteps);
                level = floor(level * steps + 0.5) / steps;
            }
            result += (1.0 - shadow) * level * lights[i].color * lights[i].intensity * texColor;
        }
    }

    if (fixedLight) {
        float gray = dot(result, vec3(0.299, 0.587, 0.114));
        result = mix(vec3(gray), result, 1.15);
    }

    result = applyFog(result, FragPos);
    if (uDither > 0) {
        float levels = float(uDither);
        result = floor(clamp(result, 0.0, 1.0) * levels + bayer4(gl_FragCoord.xy)) / levels;
    }
    FragColor = vec4(result, 1.0);
}""",

    'grass.vert': """#version 330 core

// One instance is one grass blade. The CPU supplies the root position (already
// sitting on the terrain surface), a size, a yaw/seed and a colour variation;
// the GPU builds the tapered blade from gl_VertexID.
//
// A blade with S segments is (S - 1) quads followed by a tip triangle, so a
// draw uses (S - 1) * 6 + 3 vertices per instance. Near chunks draw several
// segments; far chunks draw the S = 1 blade, which is the tip triangle alone.
// Between uLodStart and uLodEnd every blade morphs its width, bend and wind
// profile onto that single triangle, so the swap is invisible.
layout (location = 2) in vec3 iPosition;
layout (location = 3) in float iSize;
layout (location = 4) in float iPhase;
layout (location = 5) in float iVariation;
layout (location = 6) in vec3 iGround;     // colour of the ground under the blade

out vec3 FragPos;
out vec3 BladeNormal;
out float BladeHeight;
out vec3 BladeTint;
out vec3 GroundColor;

uniform mat4 projection;
uniform mat4 view;
uniform float time;
uniform float windStrength;
uniform vec3 cameraPos;
uniform int uSegments;
uniform float uLodStart;
uniform float uLodEnd;
uniform float uFadeStart;
uniform float uFadeEnd;
uniform float uBladeHeight;
uniform float uBladeWidth;

float hash1(float n) {
    return fract(sin(n) * 43758.5453123);
}

// Classic Perlin 2D noise by Stefan Gustavson (MIT).
vec4 permute(vec4 x) { return mod(((x * 34.0) + 1.0) * x, 289.0); }
vec2 fade(vec2 t) { return t * t * t * (t * (t * 6.0 - 15.0) + 10.0); }
float cnoise(vec2 P) {
    vec4 Pi = floor(P.xyxy) + vec4(0.0, 0.0, 1.0, 1.0);
    vec4 Pf = fract(P.xyxy) - vec4(0.0, 0.0, 1.0, 1.0);
    Pi = mod(Pi, 289.0);
    vec4 ix = Pi.xzxz;
    vec4 iy = Pi.yyww;
    vec4 fx = Pf.xzxz;
    vec4 fy = Pf.yyww;
    vec4 i = permute(permute(ix) + iy);
    vec4 gx = 2.0 * fract(i * 0.0243902439) - 1.0;
    vec4 gy = abs(gx) - 0.5;
    vec4 tx = floor(gx + 0.5);
    gx = gx - tx;
    vec2 g00 = vec2(gx.x, gy.x);
    vec2 g10 = vec2(gx.y, gy.y);
    vec2 g01 = vec2(gx.z, gy.z);
    vec2 g11 = vec2(gx.w, gy.w);
    vec4 norm = 1.79284291400159 - 0.85373472095314 *
                vec4(dot(g00, g00), dot(g01, g01), dot(g10, g10), dot(g11, g11));
    g00 *= norm.x; g01 *= norm.y; g10 *= norm.z; g11 *= norm.w;
    float n00 = dot(g00, vec2(fx.x, fy.x));
    float n10 = dot(g10, vec2(fx.y, fy.y));
    float n01 = dot(g01, vec2(fx.z, fy.z));
    float n11 = dot(g11, vec2(fx.w, fy.w));
    vec2 fade_xy = fade(Pf.xy);
    vec2 n_x = mix(vec2(n00, n01), vec2(n10, n11), fade_xy.x);
    return 2.3 * mix(n_x.x, n_x.y, fade_xy.y);
}

// Quadratic bezier from 0 to 1 with a low control point: a blade that stays
// upright at the root and curls over towards the tip.
float bezier(float t, float p1) {
    float it = 1.0 - t;
    return 2.0 * it * t * p1 + t * t;
}

float bendT(float h, float bendStart) {
    return clamp((h - bendStart) / (1.0 - bendStart), 0.0, 1.0);
}

// Horizontal displacement of the blade's centre line at height fraction h.
vec2 centreOffset(float h, float lod, vec2 forward, vec2 windDir,
                  float bendStrength, float bendStart, float strong, float gentle) {
    float bend = mix(bezier(bendT(h, bendStart), 0.1), h, lod);
    float sway = mix(bendT(h, bendStart), h, lod);
    float windProfile = mix(h * h, h, lod);
    return forward * (bendStrength * bend + gentle * sway)
         + windDir * (strong * windProfile);
}

void main() {
    int segments = max(uSegments, 1);
    int bodyQuads = segments - 1;
    int quad = gl_VertexID / 6;
    int corner = gl_VertexID - quad * 6;

    float level;
    float side;
    if (quad < bodyQuads) {
        // (L,i) (R,i) (L,i+1) / (L,i+1) (R,i) (R,i+1)
        int up = (corner == 2 || corner == 3 || corner == 5) ? 1 : 0;
        side = (corner == 1 || corner == 4 || corner == 5) ? 1.0 : -1.0;
        level = float(quad + up) / float(segments);
    } else {
        level = (corner == 2) ? 1.0 : float(bodyQuads) / float(segments);
        side = (corner == 0) ? -1.0 : ((corner == 1) ? 1.0 : 0.0);
    }

    float dist = distance(cameraPos.xz, iPosition.xz);
    float lod = (segments == 1) ? 1.0 : smoothstep(uLodStart, uLodEnd, dist);
    float distanceScale = 1.0 - smoothstep(uFadeStart, uFadeEnd, dist);

    float seedA = hash1(iPhase * 12.9898 + iVariation * 78.233);
    float seedB = hash1(seedA * 91.7 + 3.1);
    float seedC = hash1(seedB * 47.3 + 7.9);

    float height = uBladeHeight * iSize * mix(0.7, 1.3, seedC) * distanceScale;
    float halfWidth = uBladeWidth * mix(0.8, 1.2, seedB) * (0.5 + 0.5 * distanceScale);

    // Static curl direction is fixed in the world. The flat side of the
    // blade turns towards the camera (with a stable per-blade offset) so a
    // field never shows its blades edge-on.
    vec2 forward = vec2(cos(iPhase), sin(iPhase));
    vec2 toCamera = cameraPos.xz - iPosition.xz;
    toCamera = dot(toCamera, toCamera) > 1e-6 ? normalize(toCamera) : vec2(0.0, 1.0);
    float turn = (seedA - 0.5) * 1.2;
    vec2 cameraSide = vec2(-toCamera.y, toCamera.x);
    vec2 sideDir = vec2(cameraSide.x * cos(turn) - cameraSide.y * sin(turn),
                        cameraSide.x * sin(turn) + cameraSide.y * cos(turn));

    // Wind: a slow Perlin field rolling across the world, biased downwind,
    // plus a small per-blade flutter.
    vec2 windDir = normalize(vec2(1.0, 0.35));
    float wave = cnoise(iPosition.xz * 0.012 - windDir * time * 0.6);
    float strong = (wave * 0.5 + 0.2) * windStrength * height;
    float gentle = sin(time * 1.9 + seedA * 10.0) * 0.08 * height;
    float bendStrength = mix(0.15, 0.45, seedA) * height;
    float bendStart = mix(0.0, 0.3, seedB);

    // Taper: the detailed blade narrows gently and then closes in the tip
    // triangle; the far blade is a plain triangle. Morph between the two.
    float widthHigh = halfWidth * (1.0 - 0.45 * level);
    float widthLow = halfWidth * (1.0 - level);
    float width = mix(widthHigh, widthLow, lod);

    vec2 offset = centreOffset(level, lod, forward, windDir,
                               bendStrength, bendStart, strong, gentle);
    // Keep the blade roughly its own length as it leans over.
    float rise = level * height;
    float y = sqrt(max(rise * rise - dot(offset, offset) * 0.6, 0.2 * rise * rise));

    vec3 root = iPosition;
    vec3 p = vec3(root.x + offset.x + sideDir.x * side * width,
                  root.y + y,
                  root.z + offset.y + sideDir.y * side * width);

    // Surface normal from the bent centre line and the blade's width axis,
    // then tilted across the width so the flat card shades like a rounded
    // blade.
    float h2 = min(level + 0.05, 1.0);
    float h1 = h2 - 0.05;
    vec2 o1 = centreOffset(h1, lod, forward, windDir, bendStrength, bendStart, strong, gentle);
    vec2 o2 = centreOffset(h2, lod, forward, windDir, bendStrength, bendStart, strong, gentle);
    vec3 tangent = vec3(o2.x - o1.x, (h2 - h1) * height, o2.y - o1.y);
    vec3 side3 = vec3(sideDir.x, 0.0, sideDir.y);
    vec3 n = cross(side3, tangent);
    n = dot(n, n) > 1e-10 ? normalize(n) : vec3(0.0, 1.0, 0.0);
    if (dot(n, cameraPos - p) < 0.0) n = -n;
    BladeNormal = normalize(n + side3 * side * 0.6);

    // Colour variation: a large-scale patchiness across the field and a few
    // sun-dried blades.
    float fieldPatch = cnoise(iPosition.xz * 0.0035) * 0.5 + 0.5;
    float dry = smoothstep(0.78, 1.0, seedC) * 0.7;
    BladeTint = mix(vec3(1.0), vec3(1.25, 1.1, 0.55), dry)
              * mix(0.82, 1.12, fieldPatch) * iVariation;

    GroundColor = iGround;
    FragPos = p;
    BladeHeight = level;
    gl_Position = projection * view * vec4(p, 1.0);
}

""",

    'grass.frag': """#version 330 core
out vec4 FragColor;

in vec3 FragPos;
in vec3 BladeNormal;
in float BladeHeight;
in vec3 BladeTint;
in vec3 GroundColor;

uniform vec3 grassColor;       // blade colour, when one was chosen
uniform vec3 grassTipColor;    // tip colour, when one was chosen
uniform int uMatchGround;      // 1: blades take the colour of their ground
uniform int uTipAuto;          // 1: tips are a sun-bleached shade of the blade
uniform vec3 cameraPos;
// 1: the terrain's fixed sun and sky (TerrainAppearance.fixed_lighting);
// 0: lit as the ground is then, by the map's ambient and lights.
uniform int uFixedLight;
struct Light { highp vec3 position; vec3 color; float intensity; highp float radius; int shadowIndex; };
uniform Light lights[""" + str(MAX_LIGHTS_TERRAIN) + """];
uniform int active_lights;
""" + FOG_GLSL + """
void main() {
    // Shaded roots rising through the blade colour to the tip colour.
    float g = smoothstep(0.0, 1.0, BladeHeight);
    vec3 bladeColor = (uMatchGround == 1) ? GroundColor : grassColor;
    vec3 tipColor = (uTipAuto == 1)
        ? mix(min(bladeColor * 1.3, vec3(1.0)), vec3(0.80, 0.78, 0.55), 0.3)
        : grassTipColor;
    vec3 rootColor = bladeColor * 0.45;
    vec3 albedo = (g < 0.5 ? mix(rootColor, bladeColor, g * 2.0)
                           : mix(bladeColor, tipColor, g * 2.0 - 1.0)) * BladeTint;

    vec3 n = normalize(BladeNormal);
    // Lean the lighting normal towards the ground normal so a field reads
    // as one surface lit the same way as the terrain under it.
    vec3 nLight = normalize(mix(n, vec3(0.0, 1.0, 0.0), 0.45));
    vec3 viewDir = normalize(cameraPos - FragPos);

    vec3 sunDir = normalize(vec3(0.4, 0.7, 0.3));
    vec3 sunColor = vec3(1.0, 0.95, 0.85);
    vec3 skyColor = vec3(0.6, 0.75, 0.9);
    vec3 groundColor = vec3(0.3, 0.25, 0.2);

    float diffuse = (max(dot(nLight, sunDir), 0.0) + 0.3) / 1.3;
    // Light shining through the blade when looking towards the sun.
    float translucency = pow(max(dot(-viewDir, sunDir), 0.0), 4.0) * 0.45 * g;
    float specular = pow(max(dot(reflect(-sunDir, n), viewDir), 0.0), 24.0) * 0.12 * g;
    float occlusion = mix(0.55, 1.0, g);

    vec3 color;
    if (uFixedLight > 0) {
        vec3 ambient = mix(groundColor, skyColor, (nLight.y + 1.0) * 0.5) * 0.3 + uAmbient;
        color = albedo * (ambient * occlusion + sunColor * (diffuse * 0.7 + translucency))
              + sunColor * specular;
        float gray = dot(color, vec3(0.299, 0.587, 0.114));
        color = mix(vec3(gray), color, 1.15);
    } else {
        // As the ground under it is lit (terrain.frag): the map's ambient
        // and its lights, falling off as on a brush. (No shadows on blades.)
        color = albedo * (vec3(0.1) + uAmbient) * occlusion;
        for (int i = 0; i < active_lights && i < """ + str(MAX_LIGHTS_TERRAIN) + """; i++) {
            highp vec3 toLight = lights[i].position - FragPos;
            highp float lightDist = length(toLight);
            if (lightDist < lights[i].radius) {
                vec3 lightDir = toLight / lightDist;
                float attenuation = 1.0 - lightDist / lights[i].radius;
                attenuation = attenuation * attenuation;
                float level = max(dot(nLight, lightDir), 0.0) * attenuation;
                color += albedo * level * lights[i].color * lights[i].intensity;
            }
        }
    }
    FragColor = vec4(applyFog(color, FragPos), 1.0);
}
""",

}

# ----- Low-power shaders (used by ForwardRenderer when lowpower_mode is True) ----
DEFAULT_SHADERS['lit_arm.vert'] = """#version 330 core
layout (location = 0) in vec3 aPos;
layout (location = 1) in vec3 aNormal;
out vec3 FragPos;
out vec3 Normal;
uniform mat4 model;
uniform mat4 view;
uniform mat4 projection;
uniform mat3 normalMatrix;
void main() {
    FragPos = vec3(model * vec4(aPos, 1.0));
    Normal = normalMatrix * aNormal;
    gl_Position = projection * view * vec4(FragPos, 1.0);
}"""

DEFAULT_SHADERS['lit_arm.frag'] = """#version 330 core
out vec4 FragColor;
in vec3 FragPos;
in vec3 Normal;
uniform vec3 object_color;
uniform float alpha;
uniform vec3 emissive_factor;
struct Light { vec3 position; vec3 color; float intensity; float radius; int shadowIndex; };
uniform Light lights[""" + str(MAX_LIGHTS_ARM) + """];
uniform int active_lights;""" + SHADOW_GLSL + FOG_GLSL + """
void main() {
    vec3 norm = normalize(Normal);
    vec3 result = (vec3(0.12) + uAmbient) * object_color;
    for(int i = 0; i < active_lights && i < """ + str(MAX_LIGHTS_ARM) + """; i++) {
        vec3 toLight = lights[i].position - FragPos;
        float distSq = dot(toLight, toLight);
        float radiusSq = lights[i].radius * lights[i].radius;
        if(distSq < radiusSq) {
            float dist = sqrt(distSq);
            vec3 lightDir = toLight / dist;
            float diff = max(dot(norm, lightDir), 0.0);
            float att = 1.0 - (dist / lights[i].radius);
            att = att * att;
            float shadow = calcPointShadow(lights[i].shadowIndex, toLight, lights[i].radius, diff);
            result += (1.0 - shadow) * (diff * lights[i].color * lights[i].intensity * att) * object_color;
        }
    }
    result += emissive_factor;
    FragColor = vec4(applyFog(result, FragPos), alpha);
}"""

DEFAULT_SHADERS['textured_arm.vert'] = """#version 330 core
layout (location = 0) in vec3 aPos;
layout (location = 1) in vec3 aNormal;
layout (location = 2) in vec2 aTexCoords;
out vec3 FragPos;
out vec3 Normal;
out vec2 TexCoords;
uniform mat4 model;
uniform mat4 view;
uniform mat4 projection;
uniform mat3 normalMatrix;
uniform vec2 tex_scale;   // per-face stretch / tiling factor
uniform float tex_angle;  // per-face free rotation in radians
uniform vec2 tex_shift;   // per-face UV offset (in texture repeats)
void main() {
    FragPos = vec3(model * vec4(aPos, 1.0));
    Normal = normalMatrix * aNormal;
    // Surface-inspector transform: rotate the base 0..1 face UVs about their
    // centre, then apply stretch and shift (Radiant-style free controls).
    vec2 uv = aTexCoords - vec2(0.5);
    float s = sin(tex_angle);
    float c = cos(tex_angle);
    uv = vec2(uv.x * c - uv.y * s, uv.x * s + uv.y * c);
    TexCoords = (uv + vec2(0.5)) * tex_scale + tex_shift;
    gl_Position = projection * view * vec4(FragPos, 1.0);
}"""

DEFAULT_SHADERS['textured_arm.frag'] = """#version 330 core
out vec4 FragColor;
in vec3 FragPos;
in vec3 Normal;
in vec2 TexCoords;
uniform sampler2D texture_diffuse;
uniform vec4 model_tint;
uniform vec3 emissive_factor;
struct Light { vec3 position; vec3 color; float intensity; float radius; int shadowIndex; };
uniform Light lights[""" + str(MAX_LIGHTS_ARM) + """];
uniform int active_lights;""" + SHADOW_GLSL + FOG_GLSL + """void main() {
    vec4 texColor = texture(texture_diffuse, TexCoords);
    if(texColor.a < 0.1) discard;
    // A model's tint; all zeros (the default) leaves the texture as it is.
    texColor.rgb *= mix(vec3(1.0), model_tint.rgb, model_tint.a);
    vec3 norm = normalize(Normal);
    vec3 result = (vec3(0.12) + uAmbient) * texColor.rgb;
    for(int i = 0; i < active_lights && i < """ + str(MAX_LIGHTS_ARM) + """; i++) {
        vec3 toLight = lights[i].position - FragPos;
        float distSq = dot(toLight, toLight);
        float radiusSq = lights[i].radius * lights[i].radius;
        if(distSq < radiusSq) {
            float dist = sqrt(distSq);
            vec3 lightDir = toLight / dist;
            float diff = max(dot(norm, lightDir), 0.0);
            float att = 1.0 - (dist / lights[i].radius);
            att = att * att;
            float shadow = calcPointShadow(lights[i].shadowIndex, toLight, lights[i].radius, diff);
            result += (1.0 - shadow) * (diff * lights[i].color * lights[i].intensity * att) * texColor.rgb;
        }
    }
    result += emissive_factor;
    FragColor = vec4(applyFog(result, FragPos), texColor.a);
}"""

DEFAULT_SHADERS['fog_arm.frag'] = """#version 330 core
out vec4 FragColor;
in vec3 localPos;
uniform mat4 model;
uniform mat4 inverseModel;
uniform vec3 viewPos;
uniform float density;
uniform vec3 fogColor;
uniform sampler3D noiseTexture;
uniform float noiseScale;
uniform float time;

vec2 intersectBox(vec3 rayOrigin, vec3 rayDir) {
    vec3 tMin = (-0.5 - rayOrigin) / rayDir;
    vec3 tMax = ( 0.5 - rayOrigin) / rayDir;
    vec3 t1 = min(tMin, tMax);
    vec3 t2 = max(tMin, tMax);
    float tNear = max(max(t1.x, t1.y), t1.z);
    float tFar  = min(min(t2.x, t2.y), t2.z);
    return vec2(tNear, tFar);
}

void main() {
    vec3 fragWorldPos   = vec3(model * vec4(localPos, 1.0));
    vec3 rayDirWorld    = normalize(fragWorldPos - viewPos);
    vec3 rayOriginLocal = (inverseModel * vec4(viewPos,       1.0)).xyz;
    vec3 rayDirLocal    = normalize((inverseModel * vec4(rayDirWorld, 0.0)).xyz);
    vec2 t = intersectBox(rayOriginLocal, rayDirLocal);
    float tNear = t.x;
    float tFar  = t.y;
    if (tNear >= tFar) discard;
    tNear = max(0.0, tNear);

    int   num_steps = 16;
    float stepSize  = (tFar - tNear) / float(num_steps);
    vec4  accumulatedColor = vec4(0.0);

    for (int i = 0; i < num_steps; ++i) {
        float currentT   = tNear + float(i) * stepSize;
        vec3  samplePos  = rayOriginLocal + rayDirLocal * currentT;
        vec3  noiseCoord = samplePos * noiseScale + vec3(0.0, 0.0, time * 0.1);
        float noiseValue = texture(noiseTexture, noiseCoord).r;
        float stepDensity   = density * noiseValue;
        float transmittance = exp(-stepDensity * stepSize);
        accumulatedColor.rgb += fogColor * (1.0 - transmittance) * (1.0 - accumulatedColor.a);
        accumulatedColor.a   += (1.0 - transmittance);
        if (accumulatedColor.a > 0.95) break;
    }
    accumulatedColor.a = clamp(accumulatedColor.a, 0.0, 1.0);
    FragColor = accumulatedColor;
}"""

# ----- Portal shaders (used by ForwardRenderer for stencil portals) -----
DEFAULT_SHADERS['portal_mask.vert'] = """#version 330 core
layout(location = 0) in vec3 aPos;
uniform mat4 projection;
uniform mat4 view;
void main() {
    gl_Position = projection * view * vec4(aPos, 1.0);
}"""

DEFAULT_SHADERS['portal_mask.frag'] = """#version 330 core
out vec4 FragColor;
void main() {
    FragColor = vec4(0.0);
}"""

# A fading portal: what was behind the aperture, laid back over the portal's
# view with alpha (1 - fade), so the view's opacity is the portal's fade.
DEFAULT_SHADERS['portal_fade.frag'] = """#version 330 core
out vec4 FragColor;
uniform sampler2D behind;
uniform vec4 viewport_rect;
uniform float alpha;
void main() {
    vec2 uv = (gl_FragCoord.xy - viewport_rect.xy) / viewport_rect.zw;
    FragColor = vec4(texture(behind, uv).rgb, alpha);
}"""

DEFAULT_SHADERS['portal_rim.vert'] = """#version 330 core
layout(location = 0) in vec3 aPos;
uniform mat4 projection;
uniform mat4 view;
void main() {
    gl_Position = projection * view * vec4(aPos, 1.0);
}"""

DEFAULT_SHADERS['portal_rim.frag'] = """#version 330 core
out vec4 FragColor;
uniform vec4 rim_color;
void main() {
    FragColor = rim_color;
}"""


DEFAULT_SHADERS['decal.vert'] = """#version 330 core
precision highp float;
// A projected decal: its box, drawn as the unit cube. One instance a decal.
layout (location = 0) in vec3 aPos;
layout (location = 3) in vec4 iModel0;
layout (location = 4) in vec4 iModel1;
layout (location = 5) in vec4 iModel2;
layout (location = 6) in vec4 iModel3;
layout (location = 7) in vec4 iParams;      // variant, opacity, kind, flags
// The box's inverse, worked out once on the CPU when the row was made
// (DecalTable), not for every vertex of every frame.
layout (location = 8) in vec4 iInverse0;
layout (location = 9) in vec4 iInverse1;
layout (location = 10) in vec4 iInverse2;
layout (location = 11) in vec4 iInverse3;

uniform mat4 projection;
uniform mat4 view;

flat out mat4 WorldToBox;
flat out vec4 Params;

void main() {
    mat4 model = mat4(iModel0, iModel1, iModel2, iModel3);
    WorldToBox = mat4(iInverse0, iInverse1, iInverse2, iInverse3);
    Params = iParams;
    gl_Position = projection * view * model * vec4(aPos, 1.0);
}"""

DEFAULT_SHADERS['decal.frag'] = """#version 330 core
precision highp float;
// The surface under this pixel -- whatever was drawn there, read back from
// the depth copy -- is put in the decal box's own space. Inside the box it
// takes the decal's texture; outside, nothing. So one box paints a wall,
// the floor below it and the corner between, without knowing either.
//
// Kinds (Params.z): 0/1 blood on a wall/floor (a variant within that kind's
// images), 2 a placed image, 3 a placed wet patch (the image is a mask of
// where the surface is wet). The wet rows are drawn by a second draw of the
// same pass (wetPass 1), over a copy of the frame so far, darkening the
// surface and reflecting the scene in it.
out vec4 FragColor;

flat in mat4 WorldToBox;
flat in vec4 Params;

uniform highp sampler2D sceneDepth;
uniform mediump sampler2DArray decalTextures;
// Placed images: each sits unstretched in its layer of their own array, from
// the corner, filling this much of it (useLayerScale 1 while drawing them).
uniform vec2 imageLayerScale[64];
uniform int useLayerScale;
uniform vec4 decalRanges;       // first layer and count: wall images, floor images
uniform mat4 invViewProjection;
uniform vec4 viewport;          // x, y, width, height of the depth copy
uniform vec3 viewPos;
// The wet pass: the frame so far, and what the reflection march needs.
uniform int wetPass;
uniform int reflectionsOn;      // 'reflections 0' turns every one off
uniform float decalFadeEnd;     // 'decalfade': no reflection from here on
uniform sampler2D sceneColor;
uniform highp mat4 view;
uniform highp mat4 projection;
uniform highp mat4 invProjection;
""" + SSR_GLSL + """
// A wet surface's reflection of the hit at *uv*, *travelled* view units up
// the ray from *originView*: glossy, not a mirror. A cone of half-angle
// atan(coneTan) widens along the ray, so the reflection is sharp where the
// reflected thing meets the surface and softer the further away it is --
// read from the frame copy's mip chain at the cone's width on screen -- and
// smeared upright, as light on a wet floor is.
vec3 glossyReflection(highp vec2 uv, highp float travelled,
                      highp vec3 originView, highp vec3 dirView, float coneTan) {
    highp vec3 hit = originView + dirView * travelled;
    highp float height = float(textureSize(sceneColor, 0).y);
    highp float radiusPx = travelled * coneTan * projection[1][1] * 0.5 * height
                         / max(-hit.z, 1.0);
    float lod = clamp(log2(max(radiusPx, 1.0)), 0.0, 7.0);
    highp vec2 smear = vec2(0.0, radiusPx * 1.2 / height);
    return (textureLod(sceneColor, uv, lod).rgb * 2.0
            + textureLod(sceneColor, clamp(uv + smear, 0.0, 1.0), lod).rgb
            + textureLod(sceneColor, clamp(uv - smear, 0.0, 1.0), lod).rgb) * 0.25;
}

const float BLOOD_STRENGTH = 2.6;
const float IMAGE_STRENGTH = 2.0;   // modulate 2x: mid grey leaves it as it is

highp vec3 hash3(highp vec3 p) {
    p = fract(p * vec3(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yxz + 33.33);
    return fract((p.xxy + p.yxx) * p.zyx);
}

void main() {
    bool wetRow = Params.z > 2.5;
    // Flag 8: an emissive decal. Its own draw (wetPass 2), painted as it is.
    bool glow = !wetRow && Params.w > 7.5;
    // A per-instance test: every pixel of a 2x2 quad shares it.
    if ((wetRow ? 1 : (glow ? 2 : 0)) != wetPass) discard;   // another draw's rows
    // From here to the texture read below there is no discard. The facing
    // (dFdx/dFdy) and the texture's mip level (texture()'s own derivatives)
    // read the neighbouring pixels of the 2x2 quad, which GLSL leaves
    // undefined once one of them has discarded. Mesa computes a discarded
    // pixel on regardless, so it never showed there; Apple's GPUs do not,
    // and at the box's edge sampled a tiny, averaged mip level -- a dark
    // frame round every sign. So every value is worked out first, as Mesa
    // did, and the surface tests below drop the pixel afterwards.
    vec2 uv = (gl_FragCoord.xy - viewport.xy) / viewport.zw;
    float depth = texture(sceneDepth, uv).r;
    vec4 clip = vec4(uv * 2.0 - 1.0, depth * 2.0 - 1.0, 1.0);
    vec4 world = invViewProjection * clip;
    world /= world.w;
    vec3 local = (WorldToBox * world).xyz;              // -0.5..0.5 inside

    // The surface's facing, from how the world position changes across the
    // pixel, in the box's space. The box's z is the way the decal was
    // thrown: a surface facing that way (the far side of a thin wall) gets
    // none.
    vec3 normal = normalize(cross(dFdx(world.xyz), dFdy(world.xyz)));
    if (dot(normal, viewPos - world.xyz) < 0.0) normal = -normal;
    vec3 facing = normalize(mat3(WorldToBox) * normal);

    // Across a surface square to the throw the texture lies on the box's
    // x and y. On one that turns away -- the floor under a wall, a side
    // wall -- it is unfolded about the box's middle: the distance out from
    // the wall carries on from where the wall left off, so a run that
    // reaches the foot of a wall goes on across the floor and nothing is
    // smeared along the throw.
    vec2 at = local.xy + facing.xy * local.z;
    float layer;
    if (Params.z > 1.5) {
        layer = Params.x;                               // a placed decal's image
    } else {
        vec2 range = Params.z > 0.5 ? decalRanges.zw : decalRanges.xy;
        layer = range.x + mod(Params.x, max(range.y, 1.0));
    }
    // Flags: 1 mirrored, 2 selected by the editor's Decal tool (tinted),
    // 4 a sign's white words (they lighten past the framebuffer's 1; below),
    // 8 emissive (above).
    bool mirrored = mod(Params.w, 2.0) > 0.5;
    bool picked = mod(floor(Params.w * 0.5), 2.0) > 0.5;
    bool lighten = mod(floor(Params.w * 0.25), 2.0) > 0.5;
    // The box's x runs to the left of someone looking along the throw (its
    // up is up, its z into the surface), so the image is read along -x: its
    // left is on the viewer's left, and text reads the right way round.
    float across = mirrored ? at.x : -at.x;
    vec2 st = vec2(across + 0.5, 0.5 - at.y);
    if (useLayerScale == 1) {
        int index = int(layer + 0.5);
        if (index < 64) st *= imageLayerScale[index];
    }
    vec4 texel = texture(decalTextures, vec3(st, layer));

    if (depth >= 0.99999) discard;                      // sky: no surface
    if (any(greaterThan(abs(local), vec3(0.5)))) discard;
    if (facing.z > 0.35) discard;
    if (any(greaterThan(abs(at), vec2(0.5)))) discard;

    // A placed decal's tint, less one, rides in the bottom row of its box's
    // inverse -- (0, 0, 0, 1) for any box, and read by nothing above -- so
    // an untinted decal, and blood, multiply by white.
    vec3 tint = vec3(1.0) + vec3(WorldToBox[0].w, WorldToBox[1].w, WorldToBox[2].w);
    const vec3 PICKED = vec3(1.0, 0.55, 0.1);
    // Fade at the box's near and far ends rather than cut.
    float ends = 1.0 - smoothstep(0.38, 0.5, abs(local.z));
    float amount = texel.a * Params.y * ends;
    if (amount <= 0.004) discard;

    if (wetRow) {
        // Wet: where the mask is strongest, standing water -- flat, a glossy
        // reflection, sharp at contact and softening with distance; towards
        // its edges, damp -- a duller, broken-up, blurrier one.
        // Either way the surface darkens, which is most of looking wet. The
        // reflection fades out with distance and past that is not traced.
        float puddle = smoothstep(0.45, 0.9, texel.a);
        vec3 base = texture(sceneColor, uv).rgb;
        vec3 colour = base * mix(0.6, 0.45, puddle) * tint;
        highp vec3 surfaceView = (view * world).xyz;
        // Full strength to two thirds of the fade distance, none from it on.
        float fade = reflectionsOn == 1 && decalFadeEnd > 0.0
            ? 1.0 - smoothstep(decalFadeEnd * 0.6667, decalFadeEnd, length(surfaceView))
            : 0.0;
        if (fade > 0.0) {
            float rough = mix(0.32, 0.015, puddle);
            vec3 n = normalize(normal + (hash3(floor(world.xyz * 4.0)) - 0.5) * rough);
            vec3 nView = normalize(mat3(view) * n);
            vec3 toSurface = normalize(surfaceView);
            float facingCam = clamp(dot(nView, -toSurface), 0.0, 1.0);
            float fresnel = 0.04 + 0.96 * pow(1.0 - facingCam, 5.0);
            float strength = mix(0.3, 0.95, puddle) * mix(0.6, 1.0, fresnel);
            // A longer first stride than the water's: a puddle reflects the
            // crate standing a few hundred units off, not just its own rim.
            highp vec3 dirView = reflect(toSurface, nView);
            highp vec2 hitUV;
            highp float hitS;
            float hitFade;
            if (marchReflection(surfaceView, dirView, max(6.0, -surfaceView.z * 0.06),
                                hitUV, hitS, hitFade)) {
                vec3 glossy = glossyReflection(hitUV, hitS, surfaceView, dirView,
                                               mix(0.30, 0.12, puddle));
                // Far things reflect fainter, as they do on a wet floor.
                float reach = 1.0 - 0.6 * smoothstep(0.0, 900.0, hitS);
                colour = mix(colour, glossy, hitFade * strength * fade * reach);
            }
        }
        if (picked) colour = mix(colour, PICKED, 0.35);
        FragColor = vec4(colour, amount);               // over what is there
        return;
    }
    if (glow) {
        // Emissive: a screen, a lit sign. Painted over the surface in its
        // own colours, whatever light falls there -- the whole face equally
        // bright, in a dark room as in a lit one -- not stained into it.
        vec3 lit = texel.rgb * tint;
        if (picked) lit = mix(lit, PICKED, 0.5);
        FragColor = vec4(lit, amount);                  // over what is there
        return;
    }
    // Stained, not painted: the blend is dst * (src.rgb + 1 - src.a), so
    // the surface keeps its own light and shadow -- blood in a dark room is
    // dark -- while the colour, pushed past 1, stays red on a grey wall
    // instead of going to black. A placed image modulates 2x: grey leaves
    // the surface alone, darker parts darken it, lighter parts lighten it.
    float strength = Params.z > 1.5 ? IMAGE_STRENGTH : BLOOD_STRENGTH;
    vec3 stain = picked ? mix(texel.rgb * tint, PICKED, 0.5) : texel.rgb * tint;
    vec3 colour = stain * (amount * strength);
    float over = max(colour.r, max(colour.g, colour.b)) - 1.0;
    if (lighten && !picked && over > 0.0) {
        // A sign's white words: the framebuffer stops src.rgb at 1, so the
        // part past 1 goes in alpha -- dst * (rgb + 1 - a) is unchanged, up
        // to twice the surface's own brightness, its light still kept.
        FragColor = vec4(max(colour - over, 0.0), amount - over);
        return;
    }
    FragColor = vec4(colour, amount);
}"""


def _terrain_indexed_sources():
    """The heightfield terrain program as it is drawn: ``terrain_indexed.vert``
    and ``terrain_flat.frag``, derived from ``terrain.vert``/``terrain.frag``.

    ``terrain.vert`` draws a chunk as six unshared vertices a quad, and works
    out a triangle's flat normal and colour at each of its three vertices.
    Here the two are ``flat`` outputs, taken from the triangle's provoking
    vertex (its last: GL's default convention, which nothing in Fio changes),
    and the chunk is drawn indexed (``engine.terrain.heightfield_indices``)
    over two layers of the grid's points:

    * layer 0, ``id = i * (res + 1) + k``: grid point (i, k), carrying the
      face values of the first triangle of quad (i, k);
    * layer 1, ``id = (res + 1)^2 + i * (res + 1) + k``: the same point,
      carrying those of the second triangle of quad (i - 1, k - 1).

    So ``2 (res + 1)^2`` vertices are shaded instead of ``6 res^2`` (4,802
    against 13,824 at res 48). Every value that reaches a fragment comes from
    the same expressions on the same operands as in ``terrain.vert``, which
    stays as the reference the parity tests capture vertex by vertex;
    ``terrain.frag`` (smooth inputs) still serves the block-terrace mesh.
    """
    vert = DEFAULT_SHADERS['terrain.vert']
    head, marker, _ = vert.partition('void main() {')
    assert marker, 'terrain.vert: main() not found'
    for name in ('Normal', 'VertexColor'):
        old = 'out mediump vec3 %s;' % name
        assert old in head, name
        head = head.replace(old, 'flat ' + old)
    main = """void main() {
    int res = uChunkI.x;
    int side = res + 1;
    int points = side * side;
    bool second = gl_VertexID >= points;
    int g = second ? gl_VertexID - points : gl_VertexID;
    int i = g / side;
    int k = g - i * side;
    ivec2 me = ivec2(i, k);

    // The triangle this vertex provokes, with terrain.vert's corners a, b, c:
    // the first of quad (i, k), or the second of quad (i - 1, k - 1).
    int ix = second ? i - 1 : i;
    int iz = second ? k - 1 : k;
    ivec2 a = second ? ivec2(ix + 1, iz)     : ivec2(ix, iz);
    ivec2 b = second ? ivec2(ix + 1, iz + 1) : ivec2(ix + 1, iz);
    ivec2 c = ivec2(ix, iz + 1);

    vec3 pa = gridPoint(a);
    vec3 pb = gridPoint(b);
    vec3 pc = gridPoint(c);
    vec3 p  = second ? pb : pa;

    // Flat face normal: cross(v1 - v0, v2 - v0) / |.|, as stored.
    vec3 n = cross(pb - pa, pc - pa);
    float nlen = sqrt(dot(n, n));
    Normal = nlen == 0.0 ? n : n / nlen;

    if (uFlatMode != 0) {
        VertexColor = vec3(0.7);
    } else {
        float meanHeight = (pa.y + pb.y + pc.y) / 3.0;
        float norm = clamp((meanHeight - uChunkY.x) / uChunkY.y, 0.0, 1.0);
        int seed = second ? ((ix + 1000) * 1000 + iz + 1000) % 100
                          : (ix * 1000 + iz) % 100;
        float variation = (float(seed) / 100.0 - 0.5) * 0.08;
        VertexColor = clamp(gradientColour(norm) + variation, 0.0, 1.0);
    }

    float gx = gradientAlong(me.x, me.y, true);
    float gz = gradientAlong(me.x, me.y, false);
    SmoothNormal = vec3(-gx, 1.0, -gz) / sqrt(gx * gx + 1.0 + gz * gz);

    TexCoords = p.xz / uTiling;
    PaintCoords = vec2(float(me.x), float(me.y)) / float(max(res, 1));
    FragPos = p;
    gl_Position = projection * view * vec4(p, 1.0);
}"""
    frag = DEFAULT_SHADERS['terrain.frag']
    for name in ('Normal', 'VertexColor'):
        old = 'in vec3 %s;' % name
        assert frag.count(old) == 1, name
        frag = frag.replace(old, 'flat in vec3 %s;' % name)
    return head + main, frag


(DEFAULT_SHADERS['terrain_indexed.vert'],
 DEFAULT_SHADERS['terrain_flat.frag']) = _terrain_indexed_sources()


# ==============================================================================
# Welded terrains: one terrain's look blended into its neighbour's
# ==============================================================================
# Terrains that touch are welded (engine.terrain_set): their surfaces meet,
# and across a band either side of the join their looks blend too. A
# terrain's chunks near a join are drawn again, once a neighbour, with that
# neighbour's appearance uniforms and ``uWeldPass`` its number (1 on); the
# pass's alpha is the neighbour's share of the weld weights, the same
# smoothstep of the (jittered) distance into each terrain's rectangle the
# surface is merged with (Terrain._weld_weight), so the two sides of a join
# agree. The
# chunks' own pass has ``uWeldPass`` 0 -- the uniform's default -- and is the
# terrain as it always was: a lone terrain's pixels do not change.

#: Most terrains one terrain's weld passes blend (itself and its neighbours).
TERRAIN_WELD_MAX = 8
#: Jitter waves per terrain (Terrain.WELD_WAVES): the join meanders.
TERRAIN_WELD_WAVES = 3
#: Most holes (other terrains, under Big World's terrain fill) one terrain's
#: draw cuts away (``uHoles``; the nearest the camera when it has more).
TERRAIN_HOLES_MAX = 16

_WELD_MAIN_RE = re.compile(r"\bvoid\s+main\s*\(\s*\)")

TERRAIN_WELD_GLSL = """
uniform int uWeldPass;
uniform highp vec4 uWeldRect[%(max)d];   // x0, x1, z0, z1: this terrain first
uniform highp vec4 uWeldHole[%(max)d];   // each one's hole by the join (x0 < x1)
uniform highp float uWeldBand;
// Each one's jitter waves (kx, kz, phase, amplitude): Terrain._weld_waves.
uniform highp vec4 uWeldWave[%(waves_all)d];
// Holes: where another terrain is (Big World's terrain fill), cut away
// this far in from their edges (under the other terrain's own edge).
uniform int uHoleCount;
uniform highp vec4 uHoles[%(holes)d];
uniform highp float uHoleInset;
highp float fioWeldInside(highp vec4 r, highp vec2 p) {
    highp float dx = max(max(r.x - p.x, p.x - r.y), 0.0);
    highp float dz = max(max(r.z - p.y, p.y - r.w), 0.0);
    if (dx > 0.0 || dz > 0.0) return -sqrt(dx * dx + dz * dz);
    return min(min(p.x - r.x, r.y - p.x), min(p.y - r.z, r.w - p.y));
}
highp float fioWeldWeight(int j, highp vec2 p) {
    highp float d = fioWeldInside(uWeldRect[j], p);
    highp vec4 h = uWeldHole[j];
    if (h.x < h.y) d = min(d, -fioWeldInside(h, p));
    for (int k = 0; k < %(waves)d; ++k) {
        highp vec4 wave = uWeldWave[j * %(waves)d + k];
        d += wave.w * sin(wave.x * p.x + wave.y * p.y + wave.z);
    }
    highp float t = clamp(0.5 + d / (2.0 * max(uWeldBand, 1e-3)), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}
void main() {
    for (int i = 0; i < %(holes)d; ++i) {
        if (i >= uHoleCount) break;
        highp vec4 h = uHoles[i];
        if (FragPos.x > h.x + uHoleInset && FragPos.x < h.y - uHoleInset
                && FragPos.z > h.z + uHoleInset && FragPos.z < h.w - uHoleInset)
            discard;
    }
    fioWeldMain();
    if (uWeldPass > 0) {
        // Over the passes before it, this one's share: w_i / (w_0 + .. + w_i),
        // which composites to the weights' mean.
        highp vec2 p = FragPos.xz;
        highp float w = fioWeldWeight(uWeldPass, p);
        highp float total = w;
        for (int j = 0; j < %(max)d; ++j) {
            if (j >= uWeldPass) break;
            total += fioWeldWeight(j, p);
        }
        float a = total > 0.0 ? float(w / total) : 0.0;
        if (a <= 0.0) discard;
        FragColor.a = a;
    }
}
""" % {'max': TERRAIN_WELD_MAX, 'holes': TERRAIN_HOLES_MAX,
       'waves': TERRAIN_WELD_WAVES, 'waves_all': TERRAIN_WELD_MAX * TERRAIN_WELD_WAVES}


def terrain_weld_source(source):
    """The terrain fragment shader *source* (finished: every other rewrite
    already applied) with the weld passes added (see TERRAIN_WELD_GLSL).
    *source* itself when it has not one ``main``, or has them already."""
    if not source or 'fioWeldMain' in source:
        return source
    found = list(_WELD_MAIN_RE.finditer(source))
    if len(found) != 1 or 'FragPos' not in source:
        return source
    at = found[0]
    return (source[:at.start()] + 'void fioWeldMain()' + source[at.end():]
            + TERRAIN_WELD_GLSL)


# ==============================================================================
# The terrain's edge: a cliff wall of rock strata
# ==============================================================================
# Where the terrain ends (the edge of the world) its side is drawn as a cut
# through the ground, like a geologist's block diagram: the ground itself at
# the lip, its topsoil with roots, a paler subsoil, then folded sedimentary
# beds -- sandstones, shales, limestone blocks, chalk, the odd coal seam,
# fossils and ore -- over a folded metamorphic band and a crystalline
# basement. Drawn by TerrainGL._draw_skirts, one triangle strip a chunk side,
# from the same height grid the chunk itself is drawn from, so the wall's top
# is exactly the terrain's edge.
#
# Both stages are built on the terrain's own: the vertex shader hands the
# fragment shader terrain.vert's outputs for the rim point above each
# fragment, and the fragment shader runs terrain.frag's material code there
# (textures, layers, biomes, paint, the palette looks), so the top layer is
# always the colour of the ground it lies under.
_SKIRT_VERT_DECLS = """
// The wall: which side of the chunk, its foot, the terrain's rectangle, and
// how far the face leans out per unit of drop. A sheer wall faces away from
// a camera above the ground, so the top-down view would never see it; a
// steep escarpment it can.
uniform int uSide;              // 0: -x, 1: +x, 2: -z, 3: +z
uniform highp float uFloor;     // the wall's foot, world y
uniform highp vec4 uEdge;       // the terrain's min x, max x, min z, max z
uniform float uLean;
out highp vec3 WallPos;
out highp float SurfaceY;
flat out vec3 WallNormal;
"""

_SKIRT_VERT_MAIN = """void main() {
    int res = uChunkI.x;
    int j = gl_VertexID / 2;
    // Top first on the -x and +z sides, foot first on the others, so every
    // strip is counter-clockwise seen from outside (back faces are culled).
    bool flip = uSide == 1 || uSide == 2;
    bool top = ((gl_VertexID & 1) == 0) != flip;
    ivec2 g = uSide == 0 ? ivec2(0, j)
            : uSide == 1 ? ivec2(res, j)
            : uSide == 2 ? ivec2(j, 0)
            :              ivec2(j, res);
    vec3 rim = gridPoint(g);
    highp float h = rim.y;
    highp vec3 p = rim;
    vec2 out2 = uSide == 0 ? vec2(-1.0, 0.0)
              : uSide == 1 ? vec2( 1.0, 0.0)
              : uSide == 2 ? vec2(0.0, -1.0)
              :              vec2(0.0,  1.0);
    if (!top) {
        highp float foot = min(uFloor, h - 1.0);
        highp float reach = (h - foot) * uLean;
        // At the world's corners the foot is mitred, so the two faces meet
        // along the diagonal with no gap between them.
        highp float eps = uChunkX.z * 0.01;
        vec2 along = vec2(abs(out2.y), abs(out2.x));
        highp float a = dot(p.xz, along);
        highp float lo = uSide < 2 ? uEdge.z : uEdge.x;
        highp float hi = uSide < 2 ? uEdge.w : uEdge.y;
        float mitre = a <= lo + eps ? -1.0 : (a >= hi - eps ? 1.0 : 0.0);
        p.xz += (out2 + along * mitre) * reach;
        p.y = foot;
    }
    WallNormal = normalize(vec3(out2.x, uLean, out2.y));
    SurfaceY = h;
    WallPos = p;

    // The ground at the rim, as terrain.vert hands it to terrain.frag --
    // as open, flat ground: the rim of a world's edge is often steep, and
    // the material would turn it to bare rock, where the top layer is to be
    // the colour of the land itself.
    SmoothNormal = vec3(0.0, 1.0, 0.0);
    Normal = SmoothNormal;
    if (uFlatMode != 0) {
        VertexColor = vec3(0.7);
    } else {
        // Read against the chunk's own height range, as terrain.vert does.
        float norm = clamp((h - uChunkY.x) / uChunkY.y, 0.0, 1.0);
        VertexColor = gradientColour(norm);
    }
    // Down the face the ground is read as if folded back inward over the
    // land (as far in as the point is below the rim), so its textures, grain
    // and speckles run on down the face rather than streaking straight down
    // it, and every sample stays over the terrain's biome map and paint.
    vec2 inward = -out2 * (h - p.y);
    TexCoords = (rim.xz + inward) / uTiling;
    PaintCoords = (vec2(float(g.x), float(g.y)) + inward / uChunkX.z) / float(max(res, 1));
    FragPos = vec3(rim.x + inward.x, h, rim.z + inward.y);
    gl_Position = projection * view * vec4(p, 1.0);
}
"""

_SKIRT_FRAG_DECLS = """
in highp vec3 WallPos;
in highp float SurfaceY;
flat in vec3 WallNormal;
uniform highp float uFloor;      // the wall's foot
uniform highp float uBasement;   // top of the crystalline basement
uniform highp float uMeta;       // top of the folded metamorphic band
uniform highp float uBand;       // a sedimentary bed's mean thickness
uniform highp float uSoil;       // scale of the soil horizons

"""

_SKIRT_STRATA_HELPERS = """// ---- noise --------------------------------------------------------------
float hash11(float p) {
    p = fract(p * 0.1031);
    p *= p + 33.33;
    p *= p + p;
    return fract(p);
}
float hash12(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}
vec2 hash22(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * vec3(0.1031, 0.1030, 0.0973));
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.xx + p3.yz) * p3.zy);
}
float vnoise(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    vec2 u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash12(i), hash12(i + vec2(1.0, 0.0)), u.x),
               mix(hash12(i + vec2(0.0, 1.0)), hash12(i + vec2(1.0, 1.0)), u.x), u.y);
}
float fbm(vec2 p) {
    float a = 0.5;
    float s = 0.0;
    for (int i = 0; i < 4; ++i) {
        s += a * vnoise(p);
        p = p * 2.03 + 17.1;
        a *= 0.5;
    }
    return s / 0.9375;
}
// Distance to the nearest and second-nearest feature point of a jittered
// grid, and the nearest cell (for blocky crystalline rock).
vec3 voronoi(vec2 p, out vec2 cell) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    float d1 = 8.0;
    float d2 = 8.0;
    cell = i;
    for (int y = -1; y <= 1; ++y) {
        for (int x = -1; x <= 1; ++x) {
            vec2 o = vec2(float(x), float(y));
            vec2 r = o + hash22(i + o) * 0.85 + 0.075 - f;
            float d = dot(r, r);
            if (d < d1) { d2 = d1; d1 = d; cell = i + o; }
            else if (d < d2) { d2 = d; }
        }
    }
    return vec3(sqrt(d1), sqrt(d2), 0.0);
}
// 1 inside a line |x| < w, anti-aliased over aa (world units a pixel).
float lineAA(float x, float w, float aa) {
    return 1.0 - smoothstep(w - aa, w + aa, abs(x));
}

// ---- rock ---------------------------------------------------------------
vec3 bedColour(int t) {
    if (t == 0) return vec3(0.62, 0.29, 0.21);   // red sandstone
    if (t == 1) return vec3(0.80, 0.74, 0.60);   // buff limestone
    if (t == 2) return vec3(0.37, 0.51, 0.53);   // teal shale
    if (t == 3) return vec3(0.29, 0.30, 0.33);   // grey mudstone
    if (t == 4) return vec3(0.79, 0.56, 0.49);   // pink siltstone
    if (t == 5) return vec3(0.78, 0.60, 0.36);   // ochre sandstone
    if (t == 6) return vec3(0.52, 0.59, 0.66);   // blue-grey limestone
    return vec3(0.89, 0.86, 0.77);               // chalk
}

// A fossil in the bed, or alpha 0. q is the point relative to the fossil's
// centre, R its size, kind which fossil.
vec4 fossil(vec2 q, float R, float kind, float aa) {
    vec3 bone = vec3(0.92, 0.87, 0.74);
    vec3 dark = vec3(0.30, 0.25, 0.20);
    float r = length(q);
    if (kind < 0.30) {
        // Ammonite: a coiled shell with its whorls and ribs.
        if (r > R) return vec4(0.0);
        float a = atan(q.y, q.x) / 6.2831853;
        float coil = fract(log(r / R + 0.04) * 1.9 - a);
        float ribs = fract(a * 26.0 + r / R * 2.0);
        float rim = 1.0 - smoothstep(R - 1.5 * aa - 0.6, R, r);
        vec3 c = bone * (0.82 + 0.18 * smoothstep(0.0, 0.5, coil));
        c = mix(c, dark, (1.0 - smoothstep(0.0, 0.12, coil)) * 0.8);
        c = mix(c, c * 0.8, step(0.75, ribs) * 0.6);
        c = mix(dark, c, rim);
        return vec4(c, 1.0);
    }
    if (kind < 0.55) {
        // Fish skeleton: spine, ribs and a skull.
        float x = q.x / R;
        float y = q.y / R;
        float spine = lineAA(y, 0.06, aa / R) * step(abs(x + 0.15), 1.05);
        float ribEnv = max(0.0, 0.48 * (1.0 - abs(x + 0.1) / 1.0));
        float ribs = lineAA(fract(x * 4.5) - 0.5, 0.11, aa * 4.5 / R)
                   * step(abs(y), ribEnv) * step(-1.0, x) * step(x, 0.75);
        float skull = 1.0 - smoothstep(0.30, 0.30 + aa / R, length(vec2((x - 1.05) * 0.9, y)));
        float eye = 1.0 - smoothstep(0.07, 0.07 + aa / R, length(vec2(x - 1.12, y - 0.06)));
        float tail = step(x, -1.05) * step(-1.5, x) * step(abs(y), (-1.05 - x) * 0.9 + 0.04);
        float m = max(max(spine, ribs), max(skull, tail));
        if (m <= 0.0) return vec4(0.0);
        return vec4(mix(bone, dark, eye * 0.9), m);
    }
    if (kind < 0.80) {
        // Bivalve: a ribbed fan.
        vec2 s = vec2(q.x, q.y + R * 0.55);
        float sr = length(s);
        float sa = atan(s.x, s.y);
        if (sr > R * 1.15 || abs(sa) > 1.0) return vec4(0.0);
        float ribs = 0.5 + 0.5 * cos(sa * 22.0);
        float edge = 1.0 - smoothstep(R * 1.15 - 2.0 * aa, R * 1.15, sr);
        vec3 c = bone * (0.78 + 0.22 * ribs);
        return vec4(mix(dark, c, edge), 1.0);
    }
    // Trilobite: a segmented oval.
    vec2 e = q / vec2(R * 0.62, R);
    float er = length(e);
    if (er > 1.0) return vec4(0.0);
    float seg = fract(e.y * 5.5);
    float lobe = abs(abs(e.x) - 0.33);
    vec3 c = bone * 0.86;
    c = mix(c, dark, (1.0 - smoothstep(0.0, 0.18, seg)) * 0.55 * step(e.y, 0.45));
    c = mix(c, dark, lineAA(lobe, 0.03, aa / R) * 0.5);
    c = mix(dark, c, 1.0 - smoothstep(1.0 - 2.0 * aa / R, 1.0, er));
    return vec4(c, 1.0);
}

"""

_SKIRT_STRATA_MAIN = """
    vec3 p = WallPos;
    vec2 hp = p.xz;
    // Along the wall: x + z runs continuously round the world's corners.
    float s = p.x + p.z;
    float aa = max(max(fwidth(s), fwidth(p.y)), 1e-3);   // world units a pixel
    // Fine detail fades out where a pixel covers more than it can show.
    float detail = 1.0 - smoothstep(1.2, 4.0, aa);
    float depth = SurfaceY - p.y;
    float grain = vnoise(vec2(s, p.y) * 0.55) - 0.5;
    float grain2 = vnoise(vec2(s, p.y) * 2.3 + 7.0) - 0.5;
    vec3 col;

    // ---- soil horizons, following the surface --------------------------
    // The top layer is the ground's own colour: the lip exactly, the rest of
    // the topsoil a little darker with depth.
    float topsoil = (15.0 + 8.0 * vnoise(vec2(s / 45.0, 1.3))) * uSoil;
    float lip = topsoil * (0.3 + 0.15 * vnoise(vec2(s * 0.35, 3.0)));
    float subsoil = topsoil + (13.0 + 11.0 * vnoise(vec2(s / 140.0, 7.7))) * uSoil;
    // Bedrock reaches up into the subsoil in weathered, broken blocks.
    vec2 rubbleCell;
    vec3 rv = voronoi(vec2(s, p.y) / (6.0 * uSoil), rubbleCell);
    float rockhead = subsoil + (vnoise(vec2(s / 60.0, 2.2)) - 0.5) * 10.0 * uSoil;
    float rubble = step(hash12(rubbleCell), 0.55) * step(rv.x, 0.42)
                 * smoothstep(rockhead - 10.0 * uSoil, rockhead, depth);

    // ---- bedrock --------------------------------------------------------
    // Beds were laid flat and have since been folded: a bed's level is the
    // height minus a broad and a tighter fold.
    float fold = (fbm(hp / 1600.0) - 0.5) * min(uBand * 10.0, 520.0)
               + (fbm(hp / 420.0 + 5.3) - 0.5) * min(uBand * 2.4, 110.0);
    float g = p.y - fold;
    float u = g / uBand;
    u += 1.25 * vnoise(vec2(u * 0.2, 3.7)) + 0.3 * vnoise(vec2(u * 0.9, 8.1));   // uneven beds
    float id = floor(u);
    float f = fract(u);
    float uaa = max(fwidth(u), 1e-4);
    int kind = int(hash11(id * 1.37 + 11.0) * 8.0);
    vec3 rock = bedColour(kind) * (0.88 + 0.22 * hash11(id * 7.13 + 2.0));
    float bedPx = uBand;                                // a bed's thickness in units
    // Each kind's own texture.
    if (kind == 0 || kind == 5) {
        // Sandstone: grain and slanted cross-bedding.
        float dir = hash11(id * 3.1) < 0.5 ? 1.0 : -1.0;
        float bedLine = fract((g + dir * s * 0.45) / (bedPx * 0.16));
        rock *= 1.0 - 0.10 * lineAA(bedLine - 0.5, 0.06, uaa * 6.0) * detail;
        rock *= 1.0 + 0.16 * grain * detail;
    } else if (kind == 1 || kind == 6) {
        // Limestone: blocks with mortar-like joints, two courses a bed.
        float rowv = f * 2.0;
        float row = floor(rowv);
        float jx = s / (bedPx * 1.25) + hash11(id * 5.0 + row * 1.7) * 7.0;
        float vj = 1.0 - smoothstep(0.0, max(fwidth(jx) * 1.5, 0.015), min(fract(jx), 1.0 - fract(jx)));
        float hj = 1.0 - smoothstep(0.0, max(fwidth(rowv) * 1.5, 0.02), min(fract(rowv), 1.0 - fract(rowv)));
        float block = hash12(vec2(floor(jx), id * 2.0 + row));
        rock *= 0.92 + 0.14 * block;
        rock *= 1.0 - 0.38 * max(vj, hj) * detail;
        rock *= 1.0 + 0.10 * grain2 * detail;
    } else if (kind == 2 || kind == 3) {
        // Shale and mudstone: tight laminations.
        float lam = sin(g * 1.9 + vnoise(vec2(s * 0.02, g * 0.1)) * 4.0);
        rock *= 1.0 + 0.09 * lam * detail;
        rock *= 1.0 + 0.08 * grain * detail;
    } else if (kind == 4) {
        float lam = sin(g * 0.9 + grain * 2.0);
        rock *= 1.0 + 0.07 * lam * detail;
        rock *= 1.0 + 0.10 * grain2 * detail;
    } else {
        // Chalk with a line of dark flint nodules.
        vec2 fc = vec2(s / 9.0, id);
        float fh = hash12(floor(fc));
        float fx = fract(fc.x) - 0.5;
        float fy = (f - (0.3 + 0.4 * hash11(id * 9.0))) * bedPx / 9.0;
        float nodule = step(fh, 0.45) * (1.0 - smoothstep(0.18, 0.18 + aa / 9.0, length(vec2(fx, fy * 1.6))));
        rock = mix(rock * (1.0 + 0.06 * grain), vec3(0.20, 0.21, 0.24), nodule * detail);
    }
    // A coal seam at the foot of some beds.
    float coal = step(0.86, hash11(id * 3.33 + 1.0)) * (1.0 - smoothstep(0.10, 0.10 + uaa, f));
    rock = mix(rock, vec3(0.08, 0.08, 0.09) + 0.05 * grain2, coal);
    // The contact between beds: a fine dark parting.
    float contact = 1.0 - smoothstep(0.0, uaa * 1.5, min(f, 1.0 - f) - 0.008);
    rock = mix(rock, rock * 0.5, contact * 0.7);
    // Weathering: blotchy stains, a little longer than they are wide.
    rock *= 1.0 - 0.07 * smoothstep(0.55, 0.9, fbm(vec2(s / 26.0, p.y / 48.0) + 2.0));

    // Fossils, in the sedimentary beds only.
    float C = max(30.0, uBand * 0.85);
    vec2 fpos = vec2(s, g);
    vec2 cell = floor(fpos / C);
    if (hash12(cell + 0.5) < 0.07 && detail > 0.0) {
        vec2 jit = hash22(cell);
        vec2 centre = (cell + 0.25 + 0.5 * jit) * C;
        float R = C * (0.20 + 0.12 * hash12(cell + 3.7));
        vec2 q = fpos - centre;
        float ang = (hash12(cell + 9.1) - 0.5) * 1.2;
        q = mat2(cos(ang), -sin(ang), sin(ang), cos(ang)) * q;
        vec4 fo = fossil(q, R, hash12(cell + 1.9), aa);
        rock = mix(rock, fo.rgb, fo.a * detail);
    }
    // Ore: rare gold nuggets.
    float O = max(22.0, uBand * 0.65);
    vec2 ocell = floor(vec2(s, g) / O);
    if (hash12(ocell + 4.2) < 0.02) {
        vec2 oc = (ocell + 0.3 + 0.4 * hash22(ocell + 2.0)) * O;
        vec2 q = vec2(s, g) - oc;
        float a = hash12(ocell) * 3.14159;
        vec2 rq = mat2(cos(a), -sin(a), sin(a), cos(a)) * q;
        float r = (2.2 + 1.6 * hash12(ocell + 8.0)) * O / 22.0;
        float d = abs(rq.x) * 0.9 + abs(rq.y) * 1.35 + 0.35 * abs(rq.x + rq.y);
        float nug = 1.0 - smoothstep(r - aa, r + aa, d);
        float rim = 1.0 - smoothstep(r * 0.7 - aa, r * 0.7 + aa, d);
        vec3 gold = mix(vec3(0.55, 0.38, 0.08), vec3(0.98, 0.78, 0.22) * (0.9 + 0.2 * grain2), rim);
        rock = mix(rock, gold, nug);
    }
    // ---- folded metamorphic band and the crystalline basement ---------
    float baseTop = uBasement + (fbm(vec2(s / 500.0, 9.0)) - 0.5) * 90.0;
    float metaTop = uMeta + (fbm(vec2(s / 650.0, 5.0)) - 0.5) * 110.0;
    if (p.y < metaTop) {
        // Schist: tight, swirling folds in reds and browns.
        float sw = p.y * 0.22 + (fbm(vec2(s, p.y) / 70.0) - 0.5) * 9.0
                 + (fbm(vec2(s, p.y) / 22.0 + 3.0) - 0.5) * 2.5;
        float band = 0.5 + 0.5 * sin(sw);
        vec3 schist = mix(vec3(0.44, 0.20, 0.16), vec3(0.62, 0.32, 0.24), band);
        schist = mix(schist, vec3(0.30, 0.14, 0.11), lineAA(fract(sw / 6.2831853) - 0.5, 0.035, fwidth(sw) / 6.2831853) * detail * 0.7);
        schist *= 1.0 + 0.10 * grain2 * detail;
        float unconf = 1.0 - smoothstep(0.0, aa * 1.5, abs(p.y - metaTop) - 0.6);
        rock = mix(schist, vec3(0.12, 0.10, 0.09), unconf * 0.85);
    }
    if (p.y < baseTop) {
        // Granite / basalt: dark angular blocks with lighter fractures.
        vec2 bc;
        vec2 warp = vec2(fbm(vec2(s, p.y) / 90.0), fbm(vec2(s, p.y) / 90.0 + 4.0)) - 0.5;
        vec3 v = voronoi(vec2(s, p.y) / 26.0 + warp * 1.4, bc);
        float tone = hash12(bc);
        vec3 crystal = mix(vec3(0.17, 0.18, 0.21), vec3(0.34, 0.35, 0.38), tone);
        crystal *= 0.85 + 0.3 * smoothstep(0.0, 0.6, v.x);
        float crack = 1.0 - smoothstep(0.0, max(aa / 26.0 * 1.5, 0.015), v.y - v.x - 0.03);
        crystal = mix(crystal, vec3(0.07, 0.07, 0.08), crack * 0.9);
        crystal *= 1.0 + 0.12 * grain2 * detail;
        // Pale feldspar and quartz grains.
        crystal = mix(crystal, vec3(0.62, 0.60, 0.58), step(0.93, hash12(floor(vec2(s, p.y) * 0.8))) * 0.5 * detail);
        float unconf = 1.0 - smoothstep(0.0, aa * 1.5, abs(p.y - baseTop) - 0.8);
        rock = mix(crystal, vec3(0.06, 0.06, 0.07), unconf * 0.9);
    }

    // ---- soil over rock -------------------------------------------------
    if (depth < rockhead && rubble < 0.5) {
        float t = clamp((depth - topsoil) / max(subsoil - topsoil, 1e-3), 0.0, 1.0);
        vec3 sub = mix(vec3(0.60, 0.44, 0.27), vec3(0.74, 0.60, 0.40), t);
        // Pebbles in the subsoil.
        vec2 pc;
        vec3 pv = voronoi(vec2(s, p.y) / (3.2 * uSoil), pc);
        float pebble = step(hash12(pc + 1.3), 0.22) * (1.0 - smoothstep(0.26, 0.26 + aa / (3.2 * uSoil), pv.x));
        sub = mix(sub, vec3(0.55, 0.52, 0.48) * (0.8 + 0.4 * hash12(pc)), pebble * detail);
        sub *= 1.0 + 0.16 * grain * detail;
        sub = mix(sub, ground * 0.8, 0.2);
        // The topsoil is the ground's own colour, a little darker with depth.
        vec3 top = ground * mix(1.0, 0.86, clamp(depth / max(topsoil, 1e-3), 0.0, 1.0))
                 * (1.0 + 0.08 * grain2 * detail);
        float soilEdge = smoothstep(-1.2 * uSoil - aa, 1.2 * uSoil + aa,
                                    depth - topsoil + (vnoise(vec2(s * 0.3, 5.0)) - 0.5) * 3.0 * uSoil);
        col = mix(top, sub, soilEdge);
        // Roots hanging down from the surface.
        float cw = 9.0 * uSoil;
        float ci = floor(s / cw);
        for (int k = -1; k <= 1; ++k) {
            float c = ci + float(k);
            if (hash11(c * 1.7 + 0.3) > 0.6) continue;
            float len = topsoil * (0.8 + 1.8 * hash11(c + 3.1));
            float along = clamp(depth / len, 0.0, 1.0);
            float rx = (c + 0.2 + 0.6 * hash11(c)) * cw
                     + sin(depth * 0.45 / uSoil + c) * 1.4 * uSoil * along
                     + (hash11(c + 5.0) - 0.5) * depth * 0.6;
            float w = 0.55 * uSoil * (1.0 - along) + 0.1;
            float root = lineAA(s - rx, w, aa) * step(depth, len);
            col = mix(col, vec3(0.13, 0.09, 0.06), root * detail);
        }
        // The rock head: a dark line where the soil meets the rock.
        col = mix(col, col * 0.55, (1.0 - smoothstep(0.0, aa * 1.5, abs(depth - rockhead) - 0.25)) * 0.7);
    } else {
        col = rock;
    }
    // The lip is the ground itself, coloured exactly as the terrain is at
    // the rim (terrain.frag's material, run on the rim point).
    float onLip = 1.0 - smoothstep(lip - aa, lip + aa, depth);
    col = mix(col, ground, onLip);
    // A dark foot, so the block reads as a cut.
    col *= mix(0.35, 1.0, smoothstep(uFloor, uFloor + 14.0, p.y));

    // ---- light, as terrain.frag lights the ground -----------------------
    // The top layer is lit as open ground is, so it is the land's colour on
    // screen too; below it the light turns to the face.
    float seam = 1.0 - smoothstep(topsoil, topsoil + 0.6 * (subsoil - topsoil), depth);
    vec3 norm = normalize(mix(normalize(WallNormal), vec3(0.0, 1.0, 0.0), seam));
    // Lit as the ground is (terrain.frag's lighting): as brushes are, by the
    // map's ambient and lights, or by the terrain's fixed sun and sky.
    vec3 result;
    bool fixedLight = uFixedLight > 0;
    vec3 skyColor = vec3(0.6, 0.75, 0.9);
    if (fixedLight) {
        vec3 groundColor = vec3(0.3, 0.25, 0.2);
        float skyFactor = (norm.y + 1.0) * 0.5;
        result = (mix(groundColor, skyColor, skyFactor) * 0.3 + uAmbient) * col;
        vec3 sunDir = normalize(vec3(0.4, 0.7, 0.3));
        float sunDiff = max(dot(norm, sunDir), 0.0);
        float wrappedDiff = (sunDiff + 0.3) / 1.3;
        if (uLightSteps > 0) {
            float steps = float(uLightSteps);
            wrappedDiff = floor(wrappedDiff * steps + 0.5) / steps;
        }
        result += wrappedDiff * vec3(1.0, 0.95, 0.85) * 0.7 * col;
        vec3 fillDir = normalize(vec3(-0.3, 0.2, -0.4));
        result += max(dot(norm, fillDir), 0.0) * 0.2 * skyColor * col;
    } else {
        result = (vec3(0.1) + uAmbient) * col;
    }
    for (int i = 0; i < active_lights && i < """ + str(MAX_LIGHTS_TERRAIN) + """; i++) {
        highp vec3  toLight  = lights[i].position - WallPos;
        highp float lightDist = length(toLight);
        if (lightDist < lights[i].radius) {
            vec3  lightDir    = toLight / lightDist;
            float diff        = max(dot(norm, lightDir), 0.0);
            float attenuation = fixedLight ? 1.0 - smoothstep(0.0, lights[i].radius, lightDist)
                                           : 1.0 - lightDist / lights[i].radius;
            attenuation       = attenuation * attenuation;
            float shadow      = calcPointShadow(lights[i].shadowIndex, toLight, lights[i].radius, diff);
            float level       = diff * attenuation;
            if (!fixedLight && uLightSteps > 0) {
                float steps = float(uLightSteps);
                level = floor(level * steps + 0.5) / steps;
            }
            result += (1.0 - shadow) * level * lights[i].color * lights[i].intensity * col;
        }
    }
    if (fixedLight) {
        float gray = dot(result, vec3(0.299, 0.587, 0.114));
        result = mix(vec3(gray), result, 1.15);
    }
    result = applyFog(result, WallPos);
    if (uDither > 0) {
        float levels = float(uDither);
        result = floor(clamp(result, 0.0, 1.0) * levels + bayer4(gl_FragCoord.xy)) / levels;
    }
    FragColor = vec4(result, 1.0);
"""


def _terrain_skirt_sources():
    """``terrain_skirt.vert`` and ``terrain_skirt.frag``: the terrain's
    shaders with the wall added (see above)."""
    head, marker, _ = DEFAULT_SHADERS['terrain.vert'].partition('void main() {')
    assert marker, 'terrain.vert: main() not found'
    vert = head + _SKIRT_VERT_DECLS + _SKIRT_VERT_MAIN
    fhead, marker, fbody = DEFAULT_SHADERS['terrain.frag'].partition('void main() {')
    assert marker, 'terrain.frag: main() not found'
    material, marker, _ = fbody.partition('    // ---- Lighting')
    assert marker, 'terrain.frag: the lighting section was not found'
    frag = (fhead + _SKIRT_FRAG_DECLS + _SKIRT_STRATA_HELPERS + 'void main() {\n'
            + '    // The ground at the rim: terrain.frag\'s material, unlit.\n'
            + '    vec3 ground;\n    {' + material + '        ground = texColor;\n    }\n'
            + _SKIRT_STRATA_MAIN + '}\n')
    return vert, frag


(DEFAULT_SHADERS['terrain_skirt.vert'],
 DEFAULT_SHADERS['terrain_skirt.frag']) = _terrain_skirt_sources()


# The optional 360-degree panorama is kept in the central shader registry so
# desktop and GLES portability checks compile it with every other shader.
DEFAULT_SHADERS['void_background.vert'] = """#version 330 core
// The sky: a full-screen triangle at the far plane. The view ray is linear
// across the screen, so each vertex works out its world direction and the
// rasteriser interpolates it exactly; a pixel only reads the cube map.
uniform mat4 u_inverse_projection;
uniform mat4 u_inverse_view;
out vec3 v_direction;
void main() {
    vec2 p;
    if (gl_VertexID == 0) {
        p = vec2(-1.0, -1.0);
    } else if (gl_VertexID == 1) {
        p = vec2(3.0, -1.0);
    } else {
        p = vec2(-1.0, 3.0);
    }
    vec4 view_h = u_inverse_projection * vec4(p, 1.0, 1.0);
    v_direction = mat3(u_inverse_view) * (view_h.xyz / view_h.w);
    gl_Position = vec4(p, 1.0, 1.0);
}
"""
DEFAULT_SHADERS['void_background.frag'] = """#version 330 core
in vec3 v_direction;
out vec4 frag_colour;
// The panorama as a cube map (sky_cube.frag made it once, at load): one
// read a pixel, no trigonometry.
uniform samplerCube u_sky;
void main() {
    frag_colour = vec4(texture(u_sky, v_direction).rgb, 1.0);
}
"""
# The sky while a second panorama fades in over it (a map's sky cycle,
# engine/renderer/core/sky_blend.py): both cube maps, one read each.
DEFAULT_SHADERS['void_background_blend.frag'] = """#version 330 core
in vec3 v_direction;
out vec4 frag_colour;
uniform samplerCube u_sky;
uniform samplerCube u_sky_next;
uniform float u_sky_blend;
void main() {
    vec3 sky = texture(u_sky, v_direction).rgb;
    vec3 next = texture(u_sky_next, v_direction).rgb;
    frag_colour = vec4(mix(sky, next, clamp(u_sky_blend, 0.0, 1.0)), 1.0);
}
"""
# Made once when a panorama loads: each face of the sky's cube map drawn
# from the equirectangular image, by the mapping the water reflects it with
# (panoramaUV), so the sky and its reflection agree.
DEFAULT_SHADERS['sky_cube.vert'] = """#version 330 core
out vec2 v_uv;
void main() {
    vec2 p;
    if (gl_VertexID == 0) {
        p = vec2(-1.0, -1.0);
    } else if (gl_VertexID == 1) {
        p = vec2(3.0, -1.0);
    } else {
        p = vec2(-1.0, 3.0);
    }
    v_uv = p * 0.5 + 0.5;
    gl_Position = vec4(p, 0.0, 1.0);
}
"""
# A reflection probe's snapshot (ForwardRenderer._capture_reflection_probe):
# its cube map drawn out as an equirectangular image, the inverse of
# panoramaUV, so water reads it exactly as it reads the sky panorama.
DEFAULT_SHADERS['probe_equirect.frag'] = """#version 330 core
in vec2 v_uv;
out vec4 frag_colour;
uniform samplerCube u_cube;
void main() {
    // Texel row 0 is straight up, as in an uploaded panorama (panoramaUV).
    float yaw = (v_uv.x - 0.5) * 6.28318531;
    float pitch = (0.5 - v_uv.y) * 3.14159265;
    float across = cos(pitch);
    // Mirrored about the horizon: the water reads this, and a reflection
    // looks up -- one a wave tips below the horizon finds the walls just
    // above it, not the floor and the pool itself.
    vec3 d = vec3(across * sin(yaw), abs(sin(pitch)), -across * cos(yaw));
    frag_colour = vec4(texture(u_cube, d).rgb, 1.0);
}
"""
DEFAULT_SHADERS['sky_cube.frag'] = """#version 330 core
in vec2 v_uv;
out vec4 frag_colour;
uniform sampler2D u_panorama;
uniform int u_face;       // GL_TEXTURE_CUBE_MAP_POSITIVE_X + u_face
""" + PANORAMA_GLSL + """
void main() {
    // The face's texel to its direction (the GL cube map convention).
    vec2 st = v_uv * 2.0 - 1.0;
    vec3 d;
    if (u_face == 0)      d = vec3( 1.0, -st.y, -st.x);
    else if (u_face == 1) d = vec3(-1.0, -st.y,  st.x);
    else if (u_face == 2) d = vec3( st.x,  1.0,  st.y);
    else if (u_face == 3) d = vec3( st.x, -1.0, -st.y);
    else if (u_face == 4) d = vec3( st.x, -st.y,  1.0);
    else                  d = vec3(-st.x, -st.y, -1.0);
    frag_colour = vec4(textureLod(u_panorama, panoramaUV(normalize(d)), 0.0).rgb, 1.0);
}
"""

# ==============================================================================
# EXPLOSION (the Effect's one-shot fireball)
#
# One instance row per playing (or previewed) explosion. The row is authored
# data only -- where, how big, when it started -- and the shader works out the
# playback position from the render clock (uTime), so a row is re-uploaded
# only when an explosion starts, stops or moves, not every frame.
#
# EXPLOSION_INSTANCE_LAYOUT is the row's single definition: the attribute
# declarations in effect.vert are generated from it, and the renderer fills
# columns by these names (EXPLOSION_COLUMNS). Column numbers are never
# written out by hand.
# ==============================================================================
from .effect_entity import (                                    # noqa: E402
    EXPLOSION_CELL_UV, EXPLOSION_FRAME_COUNT, EXPLOSION_PREVIEW_T,
    EXPLOSION_SHEET_COLUMNS, EXPLOSION_SHEET_TOP_UV)

#: (attribute, its four components) per vec4 of an explosion instance row,
#: from attribute location 1 (location 0 is the quad corner).
EXPLOSION_INSTANCE_LAYOUT = (
    ('iPosStart', ('x', 'y', 'z', 'start')),
    ('iSize', ('width', 'height', 'intensity', 'lifetime')),
    ('iMeta', ('seed', 'preview', 'skip', 'haze')),
    ('iColor', ('r', 'g', 'b', 'spare_color_w')),
)
#: Column of each component in a row: EXPLOSION_COLUMNS['height'] is 5.
EXPLOSION_COLUMNS = {
    name: 4 * vec + comp
    for vec, (_, names) in enumerate(EXPLOSION_INSTANCE_LAYOUT)
    for comp, name in enumerate(names)
}
EXPLOSION_INSTANCE_FLOATS = 4 * len(EXPLOSION_INSTANCE_LAYOUT)

#: The render clock wraps at this many seconds (as the particles' does), so
#: float32 keeps millisecond precision however long the session runs.
EXPLOSION_TIME_WRAP = 4096.0


def _explosion_attribute_glsl():
    return "\n".join(
        "layout (location = %d) in vec4 %s;   // %s"
        % (vec + 1, attribute, ", ".join(names))
        for vec, (attribute, names) in enumerate(EXPLOSION_INSTANCE_LAYOUT))


DEFAULT_SHADERS['effect.vert'] = """#version 330 core
precision highp float;

layout (location = 0) in vec2 aPos;
""" + _explosion_attribute_glsl() + """

uniform mat4 projection;
uniform mat4 view;
uniform highp float uTime;      // render clock, wrapped like iPosStart.w

out highp vec2 vUV;
out highp vec3 vWorldPos;
out highp float vDepth;         // view depth, for the soft edge
out highp float vSoftRange;
out highp float vT;             // playback position 0..1
out vec3 vColor;
out float vIntensity;

const float TIME_WRAP = %(wrap).1f;
const float PREVIEW_T = %(preview_t).9f;

void main() {
    float width = max(iSize.x, 0.01);
    float height = max(iSize.y, 0.01);
    float lifetime = max(iSize.w, 0.001);
    float t;
    if (iMeta.y > 0.5) {
        // The editor's Preview: one frame, whole and still.
        t = PREVIEW_T;
    } else {
        float elapsed = uTime - iPosStart.w;
        if (elapsed < 0.0) elapsed += TIME_WRAP;
        // Playback may start partway in (iMeta.z, explosion_skip): opening
        // on a fireball already grown and bright, which hides whatever it
        // replaces -- an exploding barrel's model.
        float skip = clamp(iMeta.z, 0.0, 0.9);
        t = skip + (1.0 - skip) * clamp(elapsed / lifetime, 0.0, 1.0);
    }
    float growth = mix(1.0, 3.0, smoothstep(0.0, 0.28, t));
    float w = width * growth;
    float h = height * growth;

    // Faces the camera from every angle (a fireball is round), centred half
    // its height above the origin: from eye level its bottom edge stays on
    // the origin and it rises as it grows, as before; from above it is a
    // full fireball rather than an edge-on card.
    vec3 right = normalize(vec3(view[0][0], view[1][0], view[2][0]));
    vec3 up = normalize(vec3(view[0][1], view[1][1], view[2][1]));
    vec3 centre = iPosStart.xyz + vec3(0.0, 0.5 * h, 0.0);
    vec3 worldPos = centre + right * (aPos.x * w) + up * (aPos.y * h);
    vec4 viewPos = view * vec4(worldPos, 1.0);
    gl_Position = projection * viewPos;

    vUV = aPos + 0.5;
    vWorldPos = worldPos;
    vDepth = -viewPos.z;
    vSoftRange = max(0.25 * min(w, h), 1.0);
    vT = t;
    vColor = iColor.rgb;
    vIntensity = iSize.z;
}
""" % {'wrap': EXPLOSION_TIME_WRAP, 'preview_t': EXPLOSION_PREVIEW_T}

DEFAULT_SHADERS['effect.frag'] = """#version 330 core
precision mediump float;

out vec4 FragColor;

in highp vec2 vUV;
in highp vec3 vWorldPos;
in highp float vDepth;
in highp float vSoftRange;
in highp float vT;
in vec3 vColor;
in float vIntensity;

uniform sampler2D explosion_texture;
uniform highp sampler2D uSceneDepth;
uniform int uSoft;
uniform highp vec4 uViewport;
uniform highp vec2 uDepthParams;   // projection[3][2], projection[2][2]
""" + FOG_GLSL + """
const float SHEET_COLUMNS = %(columns).1f;
const float FRAME_COUNT = %(frames).1f;
const vec2 CELL = vec2(%(cell_u).6f, %(cell_v).6f);   // one frame, in UV
const float SHEET_TOP = %(top).6f;   // sheet top edge to the first row, in UV

vec2 atlasUV(vec2 localUV, float frame) {
    float column = mod(frame, SHEET_COLUMNS);
    float row = floor(frame / SHEET_COLUMNS);            // from the top
    // The image's top edge is v = 1.
    float cellTop = 1.0 - SHEET_TOP - row * CELL.y;
    return vec2((column + localUV.x) * CELL.x,
                cellTop - (1.0 - localUV.y) * CELL.y);
}

void main() {
    if (vIntensity <= 0.0) discard;
    float t = vT;

    // Every frame, each blended into the next: frame n is whole at
    // (n + 0.5) / FRAME_COUNT. Blended premultiplied, so a frame's clear
    // texels add no colour to the other's.
    float p = clamp(t * FRAME_COUNT - 0.5, 0.0, FRAME_COUNT - 1.0);
    float f0 = floor(p);
    float k = p - f0;
    vec4 a = texture(explosion_texture, atlasUV(vUV, f0));
    vec4 b = texture(explosion_texture, atlasUV(vUV, min(f0 + 1.0, FRAME_COUNT - 1.0)));
    float sheetAlpha = mix(a.a, b.a, k);
    if (sheetAlpha < 0.02) discard;
    vec3 sheetRGB = mix(a.rgb * a.a, b.rgb * b.a, k) / sheetAlpha;

    float envelope = 1.0 - smoothstep(0.70, 1.0, t);
    float flash = exp(-t * t * 48.0);
    float burst = 1.0 + flash * 2.2;
    vec3 tint = mix(vec3(1.0), max(vColor, vec3(0.001)), 0.35);
    vec3 rgb = sheetRGB * tint * vIntensity * burst;
    float alpha = sheetAlpha * envelope;

    if (uSoft != 0) {
        // Soft edge: fade where the scene is just behind the fireball, so a
        // floor or wall it passes through leaves no hard line.
        highp vec2 uv = (gl_FragCoord.xy - uViewport.xy) / uViewport.zw;
        highp float d = texture(uSceneDepth, uv).r * 2.0 - 1.0;
        highp float sceneDepth = uDepthParams.x / (d + uDepthParams.y);
        alpha *= clamp((sceneDepth - vDepth) / vSoftRange, 0.0, 1.0);
    }
    if (alpha < 0.01) discard;
    FragColor = vec4(applyFog(rgb, vWorldPos), alpha);
}
""" % {'columns': EXPLOSION_SHEET_COLUMNS, 'frames': EXPLOSION_FRAME_COUNT,
       'cell_u': EXPLOSION_CELL_UV[0], 'cell_v': EXPLOSION_CELL_UV[1],
       'top': EXPLOSION_SHEET_TOP_UV}


# ==============================================================================
# STATELESS GPU PARTICLES (an Effect's emitter)
#
# No particle has CPU state. One instance row per emitter feeds
# PARTICLES_PER_EMITTER instances (glVertexAttribDivisor), and the vertex
# shader derives particle i of emitter e from (seed, i, time) alone:
#
#   t     = elapsed + phase + i / count * life     (looping)
#   cycle = floor(t / life), age = t - cycle * life
#   hash(seed, i, cycle) -> fresh randoms each time the particle respawns
#
# A burst (an EXPLOSION's emitter) does not wrap: age = elapsed - jitter, and
# the particle is gone once age passes its life.
# ==============================================================================
from .effect_entity import EMITTER_MAX_PARTICLES as PARTICLES_PER_EMITTER  # noqa: E402
from .effect_entity import EMITTER_PRESETS as _EMITTER_PRESETS             # noqa: E402

#: The render clock the particle shader runs on wraps at this many seconds, so
#: float32 keeps millisecond precision however long the session runs. A
#: looping emitter reshuffles its particles once per wrap (about 68 minutes).
PARTICLE_TIME_WRAP = 4096.0

#: vec4s per preset in the shader's ``uPresets`` table.
PARTICLE_PRESET_VEC4S = 6

#: Preset parameters, world units and seconds. Per preset:
#:   life, speed, spread (cone half-angle as a fraction of pi), drag (1/s)
#:   gravity (+ rises), turbulence, start size, end size
#:   colour rgb, opacity (1 = alpha blended, 0 = additive)
#:   peak alpha, fade-in (fraction of life), fade-out start, lit (0 emissive)
#:   shape (0 disc, 1 line along the width), spin (rad/s), streak (s), noise
#:   glow from the Effect's light near the base, hardness, -, -
PARTICLE_PRESETS = {
    'SMOKE': ((3.0, 28.0, 0.22, 0.45),
              (14.0, 10.0, 12.0, 48.0),
              (0.42, 0.42, 0.42, 1.0),
              (0.42, 0.12, 0.35, 1.0),
              (0.0, 0.6, 0.0, 1.0),
              (0.55, 0.0, 0.0, 0.0)),
    'STEAM': ((1.2, 95.0, 0.16, 1.6),
              (24.0, 14.0, 6.0, 44.0),
              (0.95, 0.96, 0.98, 1.0),
              (0.32, 0.08, 0.25, 1.0),
              (0.0, 1.0, 0.0, 0.8),
              (0.2, 0.0, 0.0, 0.0)),
    'SPARKS': ((0.8, 180.0, 0.32, 0.7),
               (-420.0, 4.0, 3.2, 1.2),
               (1.0, 0.55, 0.16, 0.0),
               (1.0, 0.02, 0.45, 0.0),
               (0.0, 0.0, 0.035, 0.0),
               (0.0, 0.8, 0.0, 0.0)),
    'SPLASH': ((0.7, 200.0, 0.22, 0.6),
               (-480.0, 6.0, 4.0, 16.0),
               (0.90, 0.94, 1.0, 0.8),
               (0.6, 0.05, 0.4, 1.0),
               (1.0, 1.5, 0.02, 0.2),
               (0.0, 0.6, 0.0, 0.0)),
    'MIST': ((4.0, 6.0, 1.0, 0.3),
             (2.0, 8.0, 40.0, 80.0),
             (0.85, 0.88, 0.92, 1.0),
             (0.16, 0.3, 0.5, 1.0),
             (0.0, 0.15, 0.0, 1.0),
             (0.0, 0.0, 0.0, 0.0)),
}


def particle_preset_table():
    """The ``uPresets`` uniform: PARTICLE_PRESET_VEC4S vec4s per preset id,
    in EMITTER_PRESETS order (NONE's rows are zero)."""
    import numpy as _np
    table = _np.zeros((len(_EMITTER_PRESETS) * PARTICLE_PRESET_VEC4S, 4),
                      dtype=_np.float32)
    for index, name in enumerate(_EMITTER_PRESETS):
        rows = PARTICLE_PRESETS.get(name)
        if rows is not None:
            base = index * PARTICLE_PRESET_VEC4S
            table[base:base + PARTICLE_PRESET_VEC4S] = rows
    return table


def particle_preset_lives():
    """Each preset id's particle life, seconds (0 for NONE)."""
    import numpy as _np
    return _np.asarray([PARTICLE_PRESETS.get(name, ((0.0,),))[0][0]
                        for name in _EMITTER_PRESETS], dtype=_np.float64)


_PARTICLE_CONSTANTS = """
const int PARTICLES_PER_EMITTER = %d;
const int PARTICLE_PRESET_COUNT = %d;
const int PARTICLE_PRESET_VEC4S = %d;
const float PARTICLE_TIME_WRAP = %.1f;
""" % (PARTICLES_PER_EMITTER, len(_EMITTER_PRESETS), PARTICLE_PRESET_VEC4S,
       PARTICLE_TIME_WRAP)

DEFAULT_SHADERS['particle.vert'] = """#version 330 core
precision highp float;
""" + _PARTICLE_CONSTANTS + """
layout (location = 0) in vec2 aPos;
// One row per emitter; glVertexAttribDivisor(loc, PARTICLES_PER_EMITTER).
layout (location = 1) in vec4 iPosSeed;   // position, seed
layout (location = 2) in vec4 iEmit;      // preset id, count, scale, mode
layout (location = 3) in vec4 iExtent;    // width, height, start, host lift
layout (location = 4) in vec4 iTint;      // tint rgb, light glow on/off
layout (location = 5) in vec4 iLight;     // the Effect's light colour, -

uniform mat4 projection;
uniform mat4 view;
uniform float uTime;                       // render clock, wrapped
uniform vec4 uPresets[PARTICLE_PRESET_COUNT * PARTICLE_PRESET_VEC4S];
uniform float uMaxScreen;                  // largest particle, fraction of view height
uniform vec2 uNearFade;                    // view depth: invisible .. full

out vec2 vUV;
out vec4 vColor;      // base rgb, lit amount
out vec4 vGlow;       // additive light rgb, opacity
out vec4 vShape;      // alpha, hardness, noise, soft range
out vec3 vWorldPos;
out float vDepth;
out vec2 vNoiseOffset;

const float TAU = 6.28318530718;
const float PI = 3.14159265359;

uint hashU(uint x) {
    x ^= x >> 16u;
    x *= 0x7feb352du;
    x ^= x >> 15u;
    x *= 0x846ca68bu;
    x ^= x >> 16u;
    return x;
}

vec4 rand4(uint seed, uint index, uint cycle, uint salt) {
    uint h = hashU(seed ^ hashU(index * 0x9E3779B9u
                                ^ hashU(cycle * 0x85EBCA6Bu + salt)));
    uint a = hashU(h);
    uint b = hashU(a ^ 0x68E31DA4u);
    uint c = hashU(b ^ 0xB5297A4Du);
    uint d = hashU(c ^ 0x1B56C4E9u);
    return vec4(uvec4(a, b, c, d)) * (1.0 / 4294967295.0);
}

void collapse() {
    // All four corners at the origin with w = 0: clipped, nothing rasterised.
    gl_Position = vec4(0.0);
    vUV = vec2(0.0);
    vColor = vec4(0.0);
    vGlow = vec4(0.0);
    vShape = vec4(0.0);
    vWorldPos = vec3(0.0);
    vDepth = 0.0;
    vNoiseOffset = vec2(0.0);
}

void main() {
    int i = gl_InstanceID % PARTICLES_PER_EMITTER;
    int preset = int(iEmit.x + 0.5);
    int count = int(iEmit.y + 0.5);
    if (i >= count || preset <= 0 || preset >= PARTICLE_PRESET_COUNT) {
        collapse();
        return;
    }
    int b = preset * PARTICLE_PRESET_VEC4S;
    vec4 p0 = uPresets[b];
    vec4 p1 = uPresets[b + 1];
    vec4 p2 = uPresets[b + 2];
    vec4 p3 = uPresets[b + 3];
    vec4 p4 = uPresets[b + 4];
    vec4 p5 = uPresets[b + 5];

    float scale = iEmit.z;
    float mode = iEmit.w;                 // 0 loop, 1 burst, 2 frozen burst
    float life = max(p0.x, 0.05);
    uint seed = uint(iPosSeed.w);
    uint index = uint(i);

    float elapsed = uTime - iExtent.z;
    if (elapsed < 0.0) elapsed += PARTICLE_TIME_WRAP;

    float age;
    uint cycle;
    if (mode < 0.5) {
        float phase = rand4(seed, 0xFFFFu, 0u, 7u).x * life;
        float t = elapsed + phase + float(i) / float(count) * life;
        float c = floor(t / life);
        age = t - c * life;
        cycle = uint(c);
    } else {
        cycle = 0u;
        age = mode > 1.5 ? life * 0.35 : elapsed;
    }
    vec4 r0 = rand4(seed, index, cycle, 0u);
    vec4 r1 = rand4(seed, index, cycle, 1u);
    vec4 r2 = rand4(seed, index, cycle, 2u);
    if (mode > 0.5) {
        age -= r1.w * life * 0.15;        // a burst is not one frame
    }
    float particleLife = life * (0.7 + 0.3 * r0.w);
    if (age < 0.0 || age > particleLife) {
        collapse();
        return;
    }
    float a = age / particleLife;

    // Spawn across the extent: a disc (or a line along the width) as wide as
    // the Effect and as tall as its height, centred on it -- or, above a
    // flame or explosion (host lift > 0), a smaller patch at its crown.
    float w = iExtent.x;
    float h = iExtent.y;
    vec3 offset;
    if (p4.x > 0.5) {
        offset = vec3((r0.x - 0.5) * w, (r0.y - 0.5) * h,
                      (r0.z - 0.5) * min(w * 0.05, 8.0));
    } else {
        float radius = sqrt(r0.x) * 0.5 * w;
        float angle = r0.y * TAU;
        offset = vec3(cos(angle) * radius, (r0.z - 0.5) * h,
                      sin(angle) * radius);
    }
    if (iExtent.w > 0.0) {
        offset *= vec3(0.45, 0.15, 0.45);
        offset.y += h * iExtent.w;
    }

    // Motion: a cone about +Y, drag in closed form, gravity, turbulence.
    float cosT = 1.0 - r1.x * (1.0 - cos(p0.z * PI));
    float sinT = sqrt(max(0.0, 1.0 - cosT * cosT));
    float phi = r1.y * TAU;
    vec3 dir = vec3(cos(phi) * sinT, cosT, sin(phi) * sinT);
    float speed = p0.y * (0.6 + 0.8 * r1.z) * scale;
    float drag = max(p0.w, 1e-3);
    float decay = exp(-drag * age);
    float gravity = p1.x * scale;
    vec3 pos = iPosSeed.xyz + offset
             + dir * speed * (1.0 - decay) / drag
             + vec3(0.0, 0.5 * gravity * age * age, 0.0);
    vec3 vel = dir * speed * decay + vec3(0.0, gravity * age, 0.0);
    float turbulence = p1.y * scale;
    vec3 ph = r2.xyz * TAU;
    pos += turbulence * age * vec3(sin(age * 1.7 + ph.x),
                                   0.35 * sin(age * 2.3 + ph.y),
                                   cos(age * 1.3 + ph.z));

    float grow = 1.0 - (1.0 - a) * (1.0 - a);
    float size = mix(p1.z, p1.w, grow) * (0.7 + 0.6 * r2.w) * scale;
    float alpha = p3.x * smoothstep(0.0, max(p3.y, 1e-3), a)
                * (1.0 - smoothstep(p3.z, 1.0, a));

    vec4 centre = view * vec4(pos, 1.0);
    float depth = -centre.z;
    // Fade out at the near plane rather than fill the screen with one puff.
    alpha *= smoothstep(uNearFade.x, uNearFade.y, depth);
    if (alpha < 0.002 || depth <= 0.0) {
        collapse();
        return;
    }
    // No particle grows past uMaxScreen of the view's height (overdraw).
    float maxSize = uMaxScreen * 2.0 * depth / max(projection[1][1], 1e-4);

    float rotation = r1.w * TAU + (r2.x - 0.5) * 2.0 * p4.y * age;
    vec2 axisX = vec2(cos(rotation), sin(rotation));
    vec2 axisY = vec2(-axisX.y, axisX.x);
    float sizeX = size;
    float sizeY = size;
    if (p4.z > 0.0) {
        // Streak along the velocity seen on screen (sparks, droplets).
        vec2 v = (mat3(view) * vel).xy;
        float speedOnScreen = length(v);
        if (speedOnScreen > 1e-3) {
            axisY = v / speedOnScreen;
            axisX = vec2(axisY.y, -axisY.x);
            sizeY = size + speedOnScreen * p4.z;
        }
    }
    sizeX = min(sizeX, maxSize);
    sizeY = min(sizeY, maxSize);
    vec2 corner = axisX * aPos.x * sizeX + axisY * aPos.y * sizeY;
    gl_Position = projection * (centre + vec4(corner, 0.0, 0.0));

    vUV = aPos * 2.0;
    vColor = vec4(p2.rgb * iTint.rgb, p3.w);
    float glow = p5.x * iTint.w * (1.0 - a) * (1.0 - a) * (1.0 - a);
    vGlow = vec4(iLight.rgb * glow, p2.w);
    vShape = vec4(alpha, p5.y, p4.w, max(min(sizeX, sizeY) * 0.5, 1.0));
    vWorldPos = pos;
    vDepth = depth;
    vNoiseOffset = r2.yz * 37.0;
}
"""

DEFAULT_SHADERS['particle.frag'] = """#version 330 core
precision mediump float;

out vec4 FragColor;

in highp vec2 vUV;
in vec4 vColor;
in vec4 vGlow;
in highp vec4 vShape;
in highp vec3 vWorldPos;
in highp float vDepth;
in highp vec2 vNoiseOffset;

uniform highp sampler2D uSceneDepth;
uniform int uSoft;
uniform highp vec4 uViewport;
uniform highp vec2 uDepthParams;   // projection[3][2], projection[2][2]
""" + FOG_GLSL + """
// Ambient the particle catches before the map's global ambient is added; the
// world's lit shaders bake 0.1, but a puff of smoke is mostly lit from all
// round, so it starts brighter.
const vec3 PARTICLE_BASE_LIGHT = vec3(0.75);

highp float hash12(highp vec2 p) {
    highp vec3 p3 = fract(vec3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

highp float valueNoise(highp vec2 p) {
    highp vec2 i = floor(p);
    highp vec2 f = fract(p);
    highp vec2 u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash12(i), hash12(i + vec2(1.0, 0.0)), u.x),
               mix(hash12(i + vec2(0.0, 1.0)), hash12(i + vec2(1.0, 1.0)), u.x),
               u.y);
}

void main() {
    highp float r2 = dot(vUV, vUV);
    if (r2 >= 1.0) discard;

    // Procedural sprite: radial falloff times a little value noise.
    float hardness = vShape.y;
    float falloff = pow(1.0 - r2, 1.0 + 2.0 * hardness);
    highp vec2 q = vUV * 1.7 + vNoiseOffset;
    float n = 0.65 * valueNoise(q) + 0.35 * valueNoise(q * 2.3 + 11.0);
    float mask = falloff * mix(1.0, clamp(n * 1.6 - 0.15, 0.0, 1.0), vShape.z);
    float alpha = vShape.x * mask;

    if (uSoft != 0) {
        // Soft particles: fade where the scene is just behind the particle.
        highp vec2 uv = (gl_FragCoord.xy - uViewport.xy) / uViewport.zw;
        highp float d = texture(uSceneDepth, uv).r * 2.0 - 1.0;
        highp float sceneDepth = uDepthParams.x / (d + uDepthParams.y);
        alpha *= clamp((sceneDepth - vDepth) / vShape.w, 0.0, 1.0);
    }
    if (alpha < 0.003) discard;

    vec3 light = mix(vec3(1.0), min(PARTICLE_BASE_LIGHT + uAmbient, vec3(1.5)),
                     vColor.a);
    vec3 rgb = vColor.rgb * light + vGlow.rgb;
    float opacity = vGlow.a;
    // Alpha-blended particles fade into the fog colour; additive ones fade out.
    float fog = fogFactor(vWorldPos);
    rgb = mix(rgb * (1.0 - fog), mix(rgb, uFogColor, fog), opacity);
    // Premultiplied: opacity 1 blends like alpha, 0 adds.
    FragColor = vec4(rgb * alpha, alpha * opacity);
}
"""


# Central Registry: (Shader Name) -> (Vertex Filename, Fragment Filename)
SHADER_MAP = {
    'simple':        ('simple.vert',         'simple.frag'),
    'lit':           ('lit.vert',            'lit.frag'),
    'textured':      ('textured.vert',       'textured.frag'),
    'sprite':        ('sprite.vert',         'sprite.frag'),
    'depth_cube':    ('depth_cube.vert',     'depth_cube.frag'),
    'fog':           ('fog.vert',            'fog.frag'),
    'water':         ('water.vert',          'water.frag'),
    'glass':         ('glass.vert',          'glass.frag'),
    'terrain':       ('terrain_indexed.vert', 'terrain_flat.frag'),
}


# ==============================================================================
# Heat haze where an explosion goes off
# ==============================================================================
# An EXPLOSION with ``heat_haze`` on (its row's ``haze``) leaves the air over
# and around its fireball shimmering, as air over a hot road does: the
# picture behind bends in small rising ripples that drift up and die away as
# the fireball burns out (its ``lifetime``: a row is drawn only while its
# explosion is). No ring and no edge: the bend fades to nothing towards the
# rim. Drawn from the explosion rows already uploaded, as a disc facing the
# camera that samples a copy of the frame (no colour of its own), in the
# same pass as the fires' haze (engine/renderer/core/heat_haze.py).

#: How far it reaches, as a share of the fireball's size.
EXPLOSION_HAZE_SIZE = 1.5
#: How far it rises over its life, as a share of its size.
EXPLOSION_HAZE_RISE = 0.35
#: How far it moves what is behind it, as a share of how tall it looks on
#: the screen.
EXPLOSION_HAZE_BEND = 0.04

DEFAULT_SHADERS['explosion_haze.vert'] = """#version 330 core
precision highp float;

layout (location = 0) in vec2 aPos;
""" + _explosion_attribute_glsl() + """

uniform mat4 projection;
uniform mat4 view;
uniform highp float uTime;

out highp vec2 vDisc;           // -1..1 across the disc
out float vStrength;            // 0..1: rising fast, then dying away
out float vSeed;
out float vBend;                // how far it bends, in screen heights

const float TIME_WRAP = %(wrap).1f;
const float SIZE = %(size).4f;
const float RISE = %(rise).4f;
const float BEND = %(bend).4f;

void main() {
    float elapsed = uTime - iPosStart.w;
    if (elapsed < 0.0) elapsed += TIME_WRAP;
    float s = elapsed / max(iSize.w, 0.05);     // through the fireball's life
    if (iMeta.w <= 0.5 || iMeta.y > 0.5 || s >= 1.0) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);     // no haze: off the screen
        vDisc = vec2(0.0);
        vStrength = 0.0;
        vSeed = 0.0;
        vBend = 0.0;
        return;
    }
    float size = max(max(iSize.x, iSize.y) * SIZE, 1.0);
    vec3 right = normalize(vec3(view[0][0], view[1][0], view[2][0]));
    vec3 up = normalize(vec3(view[0][1], view[1][1], view[2][1]));
    vec3 centre = iPosStart.xyz + vec3(0.0, 0.5 * iSize.y + RISE * size * s, 0.0);
    vec3 worldPos = centre + (right * aPos.x + up * aPos.y) * size;
    vec4 clip = projection * view * vec4(worldPos, 1.0);
    gl_Position = clip;
    vDisc = aPos * 2.0;
    vStrength = smoothstep(0.0, 0.06, s) * pow(1.0 - s, 1.5);
    vSeed = iMeta.x;
    vBend = BEND * clamp(0.5 * projection[1][1] * size / max(clip.w, 1.0), 0.0, 1.0);
}
""" % {'wrap': EXPLOSION_TIME_WRAP,
       'size': EXPLOSION_HAZE_SIZE, 'rise': EXPLOSION_HAZE_RISE,
       'bend': EXPLOSION_HAZE_BEND}

DEFAULT_SHADERS['explosion_haze.frag'] = """#version 330 core
precision highp float;

out vec4 FragColor;

in highp vec2 vDisc;
in float vStrength;
in float vSeed;
in float vBend;

uniform sampler2D sceneColor;      // the frame so far (HD routes its reads)
uniform highp vec4 uViewport;      // x, y, width, height
uniform highp float uTime;

void main() {
    float r2 = dot(vDisc, vDisc);
    if (r2 >= 1.0 || vStrength <= 0.0) discard;
    // Strongest in the middle, nothing at the rim.
    float fall = 1.0 - r2;
    float amount = fall * fall * vStrength;
    if (amount < 0.003) discard;
    // Small ripples that rise and sway.
    float t = uTime + vSeed * 5.17;
    vec2 p = vec2(vDisc.x * 3.0, vDisc.y * 3.0 - t * 2.4);
    vec2 ripple = vec2(sin(p.y * 3.3 + sin(p.x * 2.3 + t * 1.7))
                       + 0.5 * sin(p.y * 6.9 - p.x * 3.7 + t * 1.3),
                       0.6 * sin(p.x * 4.1 + p.y * 5.3 - t * 2.9));
    vec2 bend = ripple * vBend * amount;
    bend.x *= uViewport.w / uViewport.z;       // the same bend across as up
    vec2 uv = (gl_FragCoord.xy - uViewport.xy) / uViewport.zw;
    vec3 colour = texture(sceneColor, clamp(uv + bend, vec2(0.001), vec2(0.999))).rgb;
    FragColor = vec4(colour, smoothstep(0.0, 0.15, amount));
}
"""

# ---- Heat haze over a FIRE Effect ------------------------------------------
# A column of rising, rippling bends over the flame: like an explosion's, a
# lookup into a copy of the frame, a little off from straight through. Every
# fire's column is one instance of one draw (engine/renderer/core/heat_haze.py).

#: Floats a heat-haze instance: x, y, z (the flame's centre), seed, width,
#: height (the flame's).
HEAT_HAZE_FLOATS = 6
#: The column over a flame, in the flame's own size: as wide as this much of
#: it, as tall as this much of it, starting this far above its centre.
HEAT_HAZE_WIDTH = 0.9
HEAT_HAZE_HEIGHT = 1.6
HEAT_HAZE_START = 0.0
#: How far the haze moves what is behind it, as a share of how tall the
#: column looks on the screen.
HEAT_HAZE_BEND = 0.045

DEFAULT_SHADERS['heat_haze.vert'] = """#version 330 core
precision highp float;

layout (location = 0) in vec2 aPos;          // -0.5..0.5
layout (location = 1) in vec4 iPos;          // the flame's centre; w its seed
layout (location = 2) in vec2 iSize;         // the flame's width and height

uniform mat4 projection;
uniform mat4 view;

out highp vec2 vColumn;     // x -1..1 across, y 0..1 up
out float vSeed;
out float vBend;            // how far it bends, in screen heights

const float WIDTH = %(width).4f;
const float HEIGHT = %(height).4f;
const float START = %(start).4f;
const float BEND = %(bend).4f;

void main() {
    float width = iSize.x * WIDTH;
    float height = iSize.y * HEIGHT;
    // Upright whatever the view: heat rises.
    vec3 right = vec3(view[0][0], 0.0, view[2][0]);
    right = dot(right, right) > 1e-8 ? normalize(right) : vec3(1.0, 0.0, 0.0);
    vec3 base = iPos.xyz + vec3(0.0, iSize.y * START, 0.0);
    vec3 world = base + right * (aPos.x * width) + vec3(0.0, (aPos.y + 0.5) * height, 0.0);
    vec4 clip = projection * view * vec4(world, 1.0);
    gl_Position = clip;
    vColumn = vec2(aPos.x * 2.0, aPos.y + 0.5);
    vSeed = iPos.w;
    vBend = BEND * clamp(0.5 * projection[1][1] * height / max(clip.w, 1.0), 0.0, 1.0);
}
""" % {'width': HEAT_HAZE_WIDTH, 'height': HEAT_HAZE_HEIGHT, 'start': HEAT_HAZE_START,
       'bend': HEAT_HAZE_BEND}

DEFAULT_SHADERS['heat_haze.frag'] = """#version 330 core
precision highp float;

out vec4 FragColor;

in highp vec2 vColumn;
in float vSeed;
in float vBend;

uniform sampler2D sceneColor;      // the frame so far (HD routes its reads)
uniform highp vec4 uViewport;      // x, y, width, height
uniform highp float uTime;

void main() {
    // Strongest just over the flame, down the middle; gone at the sides
    // and the top.
    float across = 1.0 - vColumn.x * vColumn.x;
    float amount = across * across * smoothstep(0.0, 0.15, vColumn.y)
                 * pow(1.0 - vColumn.y, 1.4);
    if (amount < 0.003) discard;
    // Ripples that rise and sway.
    float t = uTime + vSeed * 7.31;
    vec2 p = vec2(vColumn.x * 2.4, vColumn.y * 5.0 - t * 2.6);
    vec2 ripple = vec2(sin(p.y * 3.3 + sin(p.x * 2.1 + t * 1.9))
                       + 0.5 * sin(p.y * 7.7 - p.x * 3.1 + t * 1.3),
                       0.45 * sin(p.y * 5.9 + p.x * 4.3 - t * 2.7));
    vec2 bend = ripple * vBend * amount;
    bend.x *= uViewport.w / uViewport.z;       // the same bend across as up
    vec2 uv = (gl_FragCoord.xy - uViewport.xy) / uViewport.zw;
    vec3 colour = texture(sceneColor, clamp(uv + bend, vec2(0.001), vec2(0.999))).rgb;
    FragColor = vec4(colour, smoothstep(0.0, 0.15, amount));
}
"""
