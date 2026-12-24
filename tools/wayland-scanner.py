#!/usr/bin/env python3
"""Writes the C files that programs need for a Wayland protocol, like wayland-scanner.

  tools/wayland-scanner.py client-header|private-code|public-code <protocol.xml> <output>

The programs of the ports call the functions in these files; libwayland-client sends what they ask
for. It needs nothing besides Python, so a port builds the same way on every computer. The
documentation in the XML files is left out.
"""

import sys
import xml.etree.ElementTree as ElementTree

SIGNS = {"int": "i", "uint": "u", "fixed": "f", "string": "s", "object": "o", "new_id": "n",
         "array": "a", "fd": "h"}
PLAIN = {"int": "int32_t", "uint": "uint32_t", "fixed": "wl_fixed_t", "string": "const char *",
         "array": "struct wl_array *", "fd": "int32_t"}


class Message:
    def __init__(self, node):
        self.name = node.get("name")
        self.since = int(node.get("since", 1))
        self.destroys = node.get("type") == "destructor"
        self.args = node.findall("arg")

    def new_id(self):
        return next((a for a in self.args if a.get("type") == "new_id"), None)

    def signature(self):
        text = str(self.since) if self.since > 1 else ""
        for arg in self.args:
            if arg.get("type") == "new_id" and not arg.get("interface"):
                text += "su"  # The name and the version of the interface go first.
            text += "?" if arg.get("allow-null") == "true" else ""
            text += SIGNS[arg.get("type")]
        return text

    def interfaces(self):
        """Interface of each value that is sent, or None."""
        found = []
        for arg in self.args:
            if arg.get("type") == "new_id" and not arg.get("interface"):
                found += [None, None]
            found.append(arg.get("interface") if arg.get("type") in ("new_id", "object") else None)
        return found


def typed(kind, name):
    return f"{kind}{name}" if kind.endswith("*") else f"{kind} {name}"


def arg_type(arg):
    kind = arg.get("type")
    if kind not in ("object", "new_id"):
        return PLAIN[kind]
    return f"struct {arg.get('interface')} *" if arg.get("interface") else "void *"


def enums(interface, out):
    name = interface.get("name")
    for enum in interface.findall("enum"):
        label = f"{name}_{enum.get('name')}"
        out += [f"#ifndef {label.upper()}_ENUM", f"#define {label.upper()}_ENUM", f"enum {label} {{"]
        entries = enum.findall("entry")
        out += [f"\t{label.upper()}_{e.get('name').upper()} = {e.get('value')}," for e in entries]
        out.append("};")
        for entry in entries:
            if int(entry.get("since", 1)) > 1:
                full = f"{label}_{entry.get('name')}".upper()
                out.append(f"#define {full}_SINCE_VERSION {entry.get('since')}")
        out += [f"#endif /* {label.upper()}_ENUM */", ""]


def request(name, message, out):
    proxy = f"(struct wl_proxy *) {name}"
    new = message.new_id()
    params, values = [f"struct {name} *{name}"], []
    result = "void"
    for arg in message.args:
        if arg is new:
            if new.get("interface"):
                result = f"struct {new.get('interface')} *"
                values.append("NULL")
            else:
                result = "void *"
                params += ["const struct wl_interface *interface", "uint32_t version"]
                values += ["interface->name", "version", "NULL"]
        else:
            params.append(typed(arg_type(arg), arg.get("name")))
            values.append(arg.get("name"))
    out.append(f"static inline {result}")
    out.append(f"{name}_{message.name}({', '.join(params)})\n{{")
    kind, version = "NULL", f"wl_proxy_get_version({proxy})"
    if new is not None:
        kind = f"&{new.get('interface')}_interface" if new.get("interface") else "interface"
        version = version if new.get("interface") else "version"
        out.append("\tstruct wl_proxy *made;\n")
    flags = "WL_MARSHAL_FLAG_DESTROY" if message.destroys else "0"
    call = [proxy, f"{name}_{message.name}".upper(), kind, version, flags, *values]
    made = "made = " if new is not None else ""
    out.append(f"\t{made}wl_proxy_marshal_flags({', '.join(call)});")
    if new is not None:
        cast = result if new.get("interface") else "void *"
        out.append(f"\n\treturn ({cast}) made;")
    out.append("}\n")


def header(protocol, out):
    interfaces = protocol.findall("interface")
    guard = f"{protocol.get('name')}_CLIENT_PROTOCOL_H".upper()
    out += [f"#ifndef {guard}", f"#define {guard}", "", "#include <stdint.h>", "#include <stddef.h>",
            '#include "wayland-client.h"', "", "#ifdef __cplusplus", 'extern "C" {', "#endif", ""]
    names = {i.get("name") for i in interfaces}
    names |= {a.get("interface") for a in protocol.iter("arg") if a.get("interface")}
    out += [f"struct {name};" for name in sorted(names)] + [""]
    for name in (i.get("name") for i in interfaces):
        # Programs ask for these macros to learn what the headers know.
        out += [f"#ifndef {name.upper()}_INTERFACE", f"#define {name.upper()}_INTERFACE {name.upper()}_INTERFACE",
                f"extern const struct wl_interface {name}_interface;", "#endif"]
    out.append("")
    for interface in interfaces:
        enums(interface, out)
    for interface in interfaces:
        name = interface.get("name")
        requests = [Message(node) for node in interface.findall("request")]
        events = [Message(node) for node in interface.findall("event")]
        if events:
            out.append(f"struct {name}_listener {{")
            for event in events:
                args = [f"struct {name} *{name}"]
                for arg in event.args:
                    # A new object without a known interface arrives as its number.
                    kind = arg_type(arg)
                    args.append(typed(kind, arg.get("name")))
                out.append(f"\tvoid (*{event.name})(void *data, {', '.join(args)});")
            out += ["};", "", "static inline int",
                    f"{name}_add_listener(struct {name} *{name}, const struct {name}_listener *listener, "
                    "void *data)\n{",
                    f"\treturn wl_proxy_add_listener((struct wl_proxy *) {name}, "
                    "(void (**)(void)) listener, data);\n}\n"]
        out += [f"#define {f'{name}_{r.name}'.upper()} {n}" for n, r in enumerate(requests)] + [""]
        out += [f"#define {f'{name}_{m.name}'.upper()}_SINCE_VERSION {m.since}"
                for m in events + requests] + [""]
        out += [f"static inline void\n{name}_set_user_data(struct {name} *{name}, void *user_data)\n{{",
                f"\twl_proxy_set_user_data((struct wl_proxy *) {name}, user_data);\n}}\n",
                f"static inline void *\n{name}_get_user_data(struct {name} *{name})\n{{",
                f"\treturn wl_proxy_get_user_data((struct wl_proxy *) {name});\n}}\n",
                f"static inline uint32_t\n{name}_get_version(struct {name} *{name})\n{{",
                f"\treturn wl_proxy_get_version((struct wl_proxy *) {name});\n}}\n"]
        if not any(r.name == "destroy" for r in requests) and name != "wl_display":
            out += [f"static inline void\n{name}_destroy(struct {name} *{name})\n{{",
                    f"\twl_proxy_destroy((struct wl_proxy *) {name});\n}}\n"]
        for message in requests:
            request(name, message, out)
    out += ["#ifdef __cplusplus", "}", "#endif", "", "#endif"]


def code(protocol, out, private):
    interfaces = protocol.findall("interface")
    short = protocol.get("name")
    out += ["#include <stdlib.h>", "#include <stdint.h>", '#include "wayland-util.h"', ""]
    if private:
        out += ["#if defined(__GNUC__) || defined(__clang__)",
                '#define WL_PRIVATE __attribute__ ((visibility("hidden")))', "#else",
                "#define WL_PRIVATE", "#endif", ""]
    messages = [Message(node) for i in interfaces for node in i.iter() if node.tag in ("request", "event")]
    used = sorted({name for m in messages for name in m.interfaces() if name})
    out += [f"extern const struct wl_interface {name}_interface;" for name in used] + [""]
    # Messages without objects share the empty places at the start.
    nulls = max((len(m.interfaces()) for m in messages if not any(m.interfaces())), default=0)
    types, places = ["NULL"] * nulls, {}

    def lines(interface, tag):
        nodes = interface.findall(tag)
        if not nodes:
            return
        out.append(f"static const struct wl_message {interface.get('name')}_{tag}s[] = {{")
        for node in nodes:
            message = Message(node)
            out.append(f'\t{{ "{message.name}", "{message.signature()}", '
                       f"{short}_types + {places[node]} }},")
        out.append("};\n")

    for interface in interfaces:
        for tag in ("request", "event"):
            for node in interface.findall(tag):
                needs = Message(node).interfaces()
                places[node] = len(types) if any(needs) else 0
                if any(needs):
                    types += [f"&{name}_interface" if name else "NULL" for name in needs]
    out.append(f"static const struct wl_interface *{short}_types[] = {{")
    out += [f"\t{entry}," for entry in types or ["NULL"]] + ["};", ""]
    for interface in interfaces:
        name = interface.get("name")
        lines(interface, "request")
        lines(interface, "event")
        counts = [len(interface.findall(tag)) for tag in ("request", "event")]
        parts = [f"{count}, {f'{name}_{tag}s' if count else 'NULL'}"
                 for count, tag in zip(counts, ("request", "event"))]
        out.append(f"{'WL_PRIVATE' if private else 'WL_EXPORT'} const struct wl_interface "
                   f'{name}_interface = {{\n\t"{name}", {interface.get("version")},')
        out += [f"\t{part}," for part in parts] + ["};", ""]


def main(args):
    if len(args) != 3 or args[0] not in ("client-header", "private-code", "public-code"):
        sys.exit(__doc__)
    protocol = ElementTree.parse(args[1]).getroot()
    out = ["/* Made by tools/wayland-scanner.py */", ""]
    copyright_text = protocol.findtext("copyright")
    if copyright_text:
        rows = [line.strip() for line in copyright_text.strip().splitlines()]
        out += ["/*", *[f" * {row}".rstrip() for row in rows], " */", ""]
    if args[0] == "client-header":
        header(protocol, out)
    else:
        code(protocol, out, args[0] == "private-code")
    with open(args[2], "w", encoding="utf-8") as file:
        file.write("\n".join(out) + "\n")


main(sys.argv[1:])
