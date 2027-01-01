#!/usr/bin/env python3
"""vulkan-tables.py <vk.xml> <folder> [<folder for calls.h>]: writes what the Vulkan driver of lin-compat and the other side in
Hollow Star VM both know about Vulkan, from the description of Khronos (Apache-2.0 or MIT; Homebrew has it
in share/vulkan/registry of vulkan-headers).

  vk.h      the types
  shapes.h  where structures have pointers and handles, and the arguments of each function as a structure
  stubs.h   the functions of the driver
  calls.h   calls a function with such arguments, only for Hollow Star VM
"""
import re
import sys
import zlib
import xml.etree.ElementTree as ET

# Extensions that are not part of Vulkan 1.3, but which the driver can hand on.
MORE = """VK_EXT_robustness2 VK_KHR_robustness2 VK_EXT_vertex_attribute_divisor VK_KHR_vertex_attribute_divisor
VK_EXT_index_type_uint8 VK_KHR_index_type_uint8 VK_EXT_extended_dynamic_state3 VK_EXT_line_rasterization
VK_KHR_line_rasterization VK_KHR_portability_subset VK_EXT_memory_budget VK_EXT_shader_stencil_export
VK_EXT_fragment_shader_interlock VK_EXT_shader_viewport_index_layer VK_EXT_post_depth_coverage
VK_KHR_fragment_shader_barycentric VK_EXT_shader_atomic_float VK_EXT_depth_clip_control
VK_EXT_image_2d_view_of_3d VK_EXT_load_store_op_none VK_KHR_load_store_op_none VK_EXT_sample_locations
VK_KHR_shader_subgroup_uniform_control_flow VK_KHR_shader_maximal_reconvergence
VK_KHR_shader_subgroup_rotate VK_KHR_shader_expect_assume VK_KHR_shader_float_controls2
VK_KHR_shader_relaxed_extended_instruction VK_EXT_external_memory_host""".split()
# Only their types: the driver has windows itself.
TYPES = ["VK_KHR_surface", "VK_KHR_swapchain", "VK_KHR_get_surface_capabilities2"]
# Written by hand in driver.c.
MANUAL = """vkCreateInstance vkDestroyInstance vkEnumeratePhysicalDevices vkEnumerateInstanceVersion
vkEnumerateInstanceExtensionProperties vkEnumerateInstanceLayerProperties vkEnumerateDeviceLayerProperties
vkEnumerateDeviceExtensionProperties vkGetInstanceProcAddr vkGetDeviceProcAddr vkCreateDevice vkDestroyDevice
vkEnumeratePhysicalDeviceGroups vkGetDeviceQueue vkGetDeviceQueue2 vkAllocateMemory vkFreeMemory vkMapMemory
vkUnmapMemory vkFlushMappedMemoryRanges vkInvalidateMappedMemoryRanges vkQueueSubmit vkQueueSubmit2
vkQueueWaitIdle vkDeviceWaitIdle vkWaitForFences vkGetFenceStatus vkWaitSemaphores vkGetSemaphoreCounterValue
vkAllocateCommandBuffers vkFreeCommandBuffers vkDestroyCommandPool vkBeginCommandBuffer
vkAllocateDescriptorSets vkFreeDescriptorSets vkDestroyDescriptorPool vkResetDescriptorPool
vkCreateDescriptorUpdateTemplate vkDestroyDescriptorUpdateTemplate vkUpdateDescriptorSetWithTemplate
vkGetPhysicalDeviceProperties vkGetPhysicalDeviceProperties2 vkGetPhysicalDeviceToolProperties
vkGetPhysicalDeviceMemoryProperties vkGetPhysicalDeviceMemoryProperties2
vkGetPhysicalDeviceExternalBufferProperties vkGetPhysicalDeviceExternalFenceProperties
vkGetPhysicalDeviceExternalSemaphoreProperties vkGetEventStatus vkCreateBuffer vkBindBufferMemory
vkBindBufferMemory2 vkBindImageMemory vkBindImageMemory2 vkSetEvent vkSignalSemaphore""".split()
# These give only VK_SUCCESS or an error that a program cannot do much about, so nobody waits for them.
SILENT = """vkEndCommandBuffer vkResetCommandBuffer vkResetCommandPool vkResetFences vkResetEvent vkSetEvent
vkBeginCommandBuffer vkResetDescriptorPool vkFreeDescriptorSets vkBindBufferMemory vkBindImageMemory
vkBindBufferMemory2 vkBindImageMemory2 vkSetPrivateData vkQueueSubmit vkQueueSubmit2 vkSignalSemaphore
vkCreateFence vkCreateSemaphore vkCreateEvent vkCreateImageView vkCreateBufferView vkCreateSampler
vkCreateDescriptorSetLayout vkCreatePipelineLayout vkCreateDescriptorPool vkCreateCommandPool
vkCreateRenderPass vkCreateRenderPass2 vkCreateFramebuffer vkCreateShaderModule vkCreateBuffer
vkCreateQueryPool vkAllocateCommandBuffers vkGetDeviceQueue vkGetDeviceQueue2""".split()
# Pointers that Vulkan does not look at in some cases, so programs may leave anything there.
WHEN = {
    ("VkWriteDescriptorSet", "pImageInfo"): "WHEN_IMAGE",
    ("VkWriteDescriptorSet", "pBufferInfo"): "WHEN_BUFFER",
    ("VkWriteDescriptorSet", "pTexelBufferView"): "WHEN_TEXEL",
    ("VkDescriptorSetLayoutBinding", "pImmutableSamplers"): "WHEN_SAMPLER",
    ("VkBufferCreateInfo", "pQueueFamilyIndices"): "WHEN_SHARED_BUFFER",
    ("VkImageCreateInfo", "pQueueFamilyIndices"): "WHEN_SHARED_IMAGE",
    ("VkGraphicsPipelineCreateInfo", "pTessellationState"): "WHEN_TESSELLATION",
    ("VkGraphicsPipelineCreateInfo", "pViewportState"): "WHEN_PIXELS",
    ("VkGraphicsPipelineCreateInfo", "pMultisampleState"): "WHEN_PIXELS",
    ("VkGraphicsPipelineCreateInfo", "pDepthStencilState"): "WHEN_PIXELS",
    ("VkGraphicsPipelineCreateInfo", "pColorBlendState"): "WHEN_PIXELS",
}
HEAD = "/* Written by tools/vulkan-tables.py from vk.xml of Khronos. Do not change it here.\n" \
       " * Copyright 2015-2026 The Khronos Group Inc. SPDX-License-Identifier: Apache-2.0 OR MIT */\n"


def ours(e):
    return "vulkan" in e.get("api", "vulkan").split(",")


class Member:
    """A member of a structure, or an argument."""

    def __init__(self, e):
        self.name = e.find("name").text
        self.type = e.find("type").text
        text = "".join(e.itertext()) if e.find("comment") is None else self.without_comment(e)
        self.text = " ".join(text.split())
        self.array = self.text.split(self.name, 1)[1] if "[" in self.text else ""
        self.stars = self.text.count("*")
        self.const = self.text.startswith("const")
        self.len = (e.get("altlen") or e.get("len") or "").split(",")[0]
        self.texts = "null-terminated" in (e.get("len") or "")
        self.value = e.get("values")

    @staticmethod
    def without_comment(e):
        out = e.text or ""
        for part in e:
            if part.tag != "comment":
                out += "".join(part.itertext())
            out += part.tail or ""
        return out


def read(path):
    root = ET.parse(path).getroot()
    types, commands, aliases, enums, features, extensions = {}, {}, {}, {}, [], {}
    for t in root.find("types"):
        if ours(t):
            name = t.get("name") or (t.find("name").text if t.find("name") is not None else None)
            if name is None and t.find("proto/name") is not None:
                name = t.find("proto/name").text
            types.setdefault(name, t)
    for c in root.find("commands"):
        if not ours(c):
            continue
        if c.get("alias"):
            aliases[c.get("name")] = c.get("alias")
        else:
            commands.setdefault(c.find("proto/name").text, c)
    for group in root.findall("enums"):
        enums[group.get("name")] = {e.get("name"): e for e in group.findall("enum") if ours(e)}
    for f in root.findall("feature"):
        if "vulkan" in f.get("api").split(","):
            features.append(f)
    for x in root.find("extensions"):
        extensions[x.get("name")] = x
    return types, commands, aliases, enums, features, extensions


def main():
    types, commands, aliases, enums, features, extensions = read(sys.argv[1])
    folder = sys.argv[2]
    chosen, wanted, values, promoted = [], set(), {}, []

    def value(e, number):
        if e.get("value"):
            return e.get("value")
        if e.get("bitpos"):
            return f"1{'ull' if int(e.get('bitpos')) > 30 else ''} << {e.get('bitpos')}"
        offset = 1000000000 + (int(e.get("extnumber", number)) - 1) * 1000 + int(e.get("offset"))
        return ("-" if e.get("dir") else "") + str(offset)

    def require(part, number, only_types=False):
        nonlocal wanted
        for q in part.findall("require"):
            if not ours(q):
                continue
            # What an extension adds to another one that is not here.
            if q.get("depends") and part.tag == "extension" and not known(q.get("depends")):
                continue
            for e in q:
                name = e.get("name")
                if e.tag == "command" and not only_types and name in commands and name not in chosen:
                    chosen.append(name)
                elif e.tag == "type":
                    wanted.add(name)
                elif e.tag == "enum" and e.get("extends") and ours(e) and not e.get("alias"):
                    values.setdefault(e.get("extends"), {})[name] = value(e, number)

    def known(depends):
        """`A+B,C` means A and B, or C. What depends on a feature of a structure is left out."""
        text = re.sub(r"\w+::\w+", "0", depends)
        text = re.sub(r"VK_\w+", lambda m: str(int(m.group() in have or m.group().startswith("VK_VERSION_"))), text)
        while "(" in text:
            text = re.sub(r"\(([^()]*)\)", lambda m: str(int(either(m.group(1)))), text)
        return either(text)

    def either(text):
        return any(all(part == "1" for part in way.split("+")) for way in text.split(","))

    for name, x in extensions.items():
        by = x.get("promotedto") or ""
        if re.fullmatch(r"VK_VERSION_1_[123]", by) and "vulkan" in x.get("supported").split(","):
            promoted.append(name)
    have = set(MORE + TYPES + promoted)
    for f in features:
        if float(f.get("number")) <= 1.3:
            require(f, 0)
    # Later versions have the numbers of what was taken over from an extension.
    chosen_now, wanted_now = list(chosen), set(wanted)
    for part in features + [extensions["VK_KHR_swapchain_mutable_format"]]:
        require(part, part.get("number"))
    chosen[:], wanted = chosen_now, wanted_now
    for name in TYPES:
        require(extensions[name], extensions[name].get("number"), only_types=True)
    for name in MORE:
        require(extensions[name], extensions[name].get("number"))

    members = lambda name: [Member(m) for m in types[name].findall("member") if ours(m)]
    params = {c: [Member(p) for p in commands[c].findall("param") if ours(p)] for c in chosen}
    category = lambda name: types[name].get("category") if name in types else None
    real = lambda name: types[name].get("alias") or name if name in types else name

    # Everything that the functions and their structures need.
    order, seen = [], set()

    def need(name):
        name = real(name)
        if name in seen or category(name) is None:
            return
        seen.add(name)
        kind = category(name)
        if kind in ("struct", "union"):
            for m in members(name):
                need(m.type)
                for constant in re.findall(r"VK_\w+", m.array):
                    need(constant)
        elif kind == "bitmask":
            need(types[name].get("requires") or types[name].get("bitvalues") or "")
        order.append(name)

    for c in chosen:
        need(commands[c].find("proto/type").text)
        for p in params[c]:
            need(p.type)
    for name in sorted(wanted):
        if category(name) in ("struct", "union", "handle", "enum", "bitmask") and name not in ("VkAllocationCallbacks",):
            need(name)
    order = [n for n in order if n not in ("VkAllocationCallbacks",)]
    structs = [n for n in order if category(n) in ("struct", "union")]
    handles = [n for n in order if category(n) == "handle"]
    points = lambda n: types[n].find("type").text == "VK_DEFINE_HANDLE"

    # ------------------------------------------------------------------ vk.h
    out = [HEAD, "#ifndef DELTA_VK_H\n#define DELTA_VK_H\n#include <stddef.h>\n#include <stdint.h>\n"]
    for name, e in enums["API Constants"].items():
        if e.get("value"):
            text = e.get("value").replace("F", "f") if "F" in e.get("value") and "." in e.get("value") else e.get("value")
            out.append(f"#define {name} {text}")
    out.append("typedef uint32_t VkBool32, VkFlags, VkSampleMask;\ntypedef uint64_t VkDeviceSize, VkDeviceAddress, VkFlags64;")
    out.append("typedef struct VkAllocationCallbacks VkAllocationCallbacks;\ntypedef void (*PFN_vkVoidFunction)(void);")
    for name in handles:
        out.append(f"typedef struct {name}_T *{name};" if points(name) else f"typedef uint64_t {name};")
    for name in order:
        if category(name) == "enum":
            wide = any(g.get("name") == name and g.get("bitwidth") == "64" for g in ET.parse(sys.argv[1]).getroot().findall("enums")) \
                if name.endswith("2") and "FlagBits" in name else False
            out.append(f"typedef {'uint64_t' if wide else 'int32_t'} {name};")
            group = {k: value(e, 0) for k, e in enums.get(name, {}).items() if not e.get("alias")}
            group.update(values.get(name, {}))
            if group and not wide:
                out.append("enum { " + ", ".join(f"{k} = {v}" for k, v in group.items()) + " };")
            out += [f"#define {k} ({v.replace('1 <<', '1ull <<')})" for k, v in group.items()] if wide else []
        elif category(name) == "bitmask":
            out.append(f"typedef {types[name].find('type').text} {name};")
    for name in structs:
        out.append(f"typedef {category(name)} {name} {name};")
    used = [m.type for n in structs for m in members(n)] + [p.type for c in chosen for p in params[c]]
    out += [f"typedef {real(t)} {t};" for t in sorted(set(used)) if real(t) != t]
    for name in structs:
        out.append(f"{category(name)} {name} {{")
        out += [f"    {m.text};" for m in members(name)]
        out.append("};")
    out.append("#endif\n")
    open(f"{folder}/vk.h", "w").write("\n".join(out))

    # ------------------------------------------------------------------ shapes.h
    lines, shapes, fields, number = [], [], [], {}
    complete = {}

    def has_inside(name):
        """Whether a structure has something besides plain bytes."""
        if name not in complete:
            complete[name] = False
            complete[name] = category(name) == "struct" and any(
                m.stars or category(real(m.type)) == "handle" or
                (category(real(m.type)) == "struct" and has_inside(real(m.type))) for m in members(name))
        return complete[name]

    shaped = [n for n in structs if has_inside(n)]
    for i, name in enumerate(shaped):
        number[name] = i
    handle_number = {name: i for i, name in enumerate(handles)}

    def count(owner, all_, m):
        """How many elements a pointer has: kind, the member that tells it, and a member behind that."""
        l = m.len
        if l in ("", "1", "null-terminated"):
            return "ONE", "0", "0"
        if l.endswith(" + 31) / 32"):
            return "MASKS", f"offsetof({owner}, {l[1:].split(' ')[0]})", "0"
        l = l.split(" ")[0]  # codeSize / 4
        first, _, then = l.partition("->")
        by = next((x for x in all_ if x.name == first), None)
        if by is None:
            sys.exit(f"{owner}.{m.name}: cannot count {m.len}")
        if then:
            return "VIA", f"offsetof({owner}, {first})", f"offsetof({by.type}, {then})"
        long = by.type in ("size_t", "VkDeviceSize", "uint64_t")
        return ("LONG" if long else "WORD") + ("_AT" if by.stars else ""), f"offsetof({owner}, {first})", "0"

    def describe(owner, all_):
        """The fields of a structure that are not plain."""
        made = []
        for m in all_:
            at, type_ = f"offsetof({owner}, {m.name})", real(m.type)
            kind, when = category(type_), WHEN.get((owner, m.name), "ALWAYS")
            pointer = m.stars or (owner.startswith("args_") and m.array)
            given = pointer and not m.const
            if m.name == "pNext":
                made.append(f"{{{at}, CHAIN, 0, ONE, ALWAYS, 0, 0, 0, 0}}")
                continue
            if not pointer:
                many = f"sizeof((({owner} *)0)->{m.name})"
                if kind == "handle":
                    made.append(f"{{{at}, HANDLE, 0, ONE, ALWAYS, {handle_number[type_]}, {many} / 8, 0, 0}}")
                elif kind == "struct" and has_inside(type_):
                    made.append(f"{{{at}, INSIDE, 0, ONE, ALWAYS, {number[type_]}, {many} / sizeof({type_}), 0, 0}}")
                elif kind == "union" and any(x.stars for x in members(type_)):
                    sys.exit(f"{owner}.{m.name}: a union with pointers")
                continue
            how, by, then = count(owner, all_, m)
            if m.array:
                how, by, size = "ONE", "0", f"sizeof({m.type}{m.array.replace(' ', '')})"
            elif m.type == "void" or (m.type == "uint32_t" and m.name == "pCode"):
                size = "1"
            else:
                size = f"sizeof({m.type})"
            what, type_number = "PLAIN", "0"
            if m.type == "VkAllocationCallbacks" or (m.type == "void" and not m.len) or kind == "funcpointer":
                what, how, by, then, size = "DROP", "ONE", "0", "0", "0"
            elif m.type == "char":
                what, how, by, then = ("TEXTS", how, by, then) if m.stars == 2 else ("TEXT", "ONE", "0", "0")
            elif m.stars > 1:
                sys.exit(f"{owner}.{m.name}: {m.text}")
            elif kind == "handle":
                what, type_number = "HANDLES", str(handle_number[type_])
            elif kind == "struct" and has_inside(type_):
                what, type_number = "SHAPES", str(number[type_])
            made.append(f"{{{at}, {what}, {int(given)}, {how}, {when}, {type_number}, {size}, {by}, {then}}}")
        return made

    for c in chosen:
        lines.append(f"struct args_{c} {{ " + " ".join(
            (f"const {p.type} *{p.name};" if p.array else f"{p.text};") for p in params[c]) + " };")
        lines.append(f"typedef struct args_{c} args_{c};")
    lines.append("enum {\n" + "\n".join(f"    C_{c}," for c in chosen) + "\n    COMMAND_COUNT\n};")
    lines.append("enum {\n" + "\n".join(f"    H_{h} = {i}," for h, i in handle_number.items()) + "\n    HANDLE_COUNT\n};")

    def shape(name, all_):
        made = describe(name, all_)
        stype = next((m.value for m in all_ if m.name == "sType" and m.value), None)
        shapes.append(f"    {{{stype or -1}, {len(fields)}, {len(made)}, sizeof({name})}}, /* {name} */")
        fields.extend("    " + f + "," for f in made)

    for name in shaped:
        shape(name, members(name))
    lines.append(f"enum {{ SHAPE_COUNT = {len(shaped)} }};")
    for c in chosen:
        shape(f"args_{c}", params[c])
    text = [HEAD, "/* What the numbers mean is in pack.h. */", "#ifndef DELTA_SHAPES_H\n#define DELTA_SHAPES_H"] + lines
    text += ["static const struct field fields[] = {"] + fields + ["};",
             "/* First the structures, then the arguments of each function. */",
             "static const struct shape shapes[] = {"] + shapes + ["};",
             "static const uint8_t handle_points[] = {" + ", ".join(str(int(points(h))) for h in handles) + "};", "#endif\n"]
    text.insert(3, f"#define PACK_SUM 0x{zlib.crc32(chr(10).join(text).encode()):08X}ll")
    open(f"{folder}/shapes.h", "w").write("\n".join(text))

    # ------------------------------------------------------------------ stubs.h
    text, names = [HEAD, "#define STUB __attribute__((unused)) static"], []
    for c in chosen:
        back = commands[c].find("proto/type").text
        gives = back != "void" and c not in SILENT or any(
            p.stars and not p.const and p.type != "VkAllocationCallbacks" and category(p.type) != "handle"
            for p in params[c])
        listed = ", ".join(p.text for p in params[c])
        text.append(f"STUB {back} auto_{c}({listed}) {{")
        text.append(f"    args_{c} args = {{" + ", ".join(p.name for p in params[c]) + "};")
        call = f"ask(C_{c}, &args, {int(gives)})"
        text.append(f"    {call};" if back == "void" else f"    return ({back}){call};")
        if c.startswith("vkDestroy"):
            text.insert(-1, f"    struct object *old = (struct object *){params[c][1 if len(params[c]) > 2 else 0].name};")
            text.append("    drop(old);")
        text.append("}")
    manual = set(MANUAL)
    for c in list(chosen) + [a for a in aliases if aliases[a] in chosen]:
        target = aliases.get(c, c)
        first = params[target][0].type if target in params else ""
        level = {"VkInstance": 1, "VkPhysicalDevice": 2}.get(first, 3 if first in ("VkDevice", "VkQueue", "VkCommandBuffer") else 0)
        names.append((c, ("" if target in manual else "auto_") + target, level))
    names = [n for n in names if n[0] != "vkGetInstanceProcAddr" and n[0] != "vkGetDeviceProcAddr"]
    text.append("#define STUB_NAMES(X) \\")
    text += [f"    X(\"{a}\", {b}, {l}) \\" for a, b, l in names] + [""]
    text.append("#define KNOWN_EXTENSIONS \\")
    text += [f"    \"{n}\", \\" for n in promoted + MORE if n != "VK_EXT_external_memory_host"] + [""]
    open(f"{folder}/stubs.h", "w").write("\n".join(text))

    # ------------------------------------------------------------------ calls.h
    text = [HEAD]
    text.append("static const char *const command_names[] = {\n" + "\n".join(f"    \"{c}\"," for c in chosen) + "\n};")
    text.append("/* Which handle among the arguments a function destroys, or -1. */\nstatic const int8_t command_ends[] = {\n" + "\n".join(
        f"    {(1 if len(params[c]) > 2 else 0) if c.startswith('vkDestroy') or c == 'vkFreeMemory' else -1}," for c in chosen) + "\n};")
    text.append("static int64_t call(PFN_vkVoidFunction f, uint32_t command, const void *from) {\n    switch (command) {")
    for c in chosen:
        back = commands[c].find("proto/type").text
        listed = ", ".join(p.text for p in params[c])
        passed = ", ".join(f"a->{p.name}" for p in params[c])
        run = f"(({back} (*)({listed}))f)({passed})"
        text.append(f"    case C_{c}: {{ const args_{c} *a = from; " +
                    (f"{run}; return 0; }}" if back == "void" else f"return (int64_t){run}; }}"))
    text.append("    default: return VK_ERROR_UNKNOWN;\n    }\n}\n")
    if len(sys.argv) > 3:
        open(f"{sys.argv[3]}/calls.h", "w").write("\n".join(text))
    print(f"{len(chosen)} functions, {len(structs)} structures, {len(shaped)} of them with pointers or handles,"
          f" {len(promoted) + len(MORE)} extensions")


main()
