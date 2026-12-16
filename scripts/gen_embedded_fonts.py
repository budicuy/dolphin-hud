#!/usr/bin/env python3
import os
import sys

out_path = sys.argv[1] if len(sys.argv) > 1 else "src/ui/embedded_fonts.hpp"
repo_root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
fonts_dir = os.path.join(repo_root, "assets", "fonts")

FONTS = [
    ("kEmbeddedOpenSansBoldTTF", "OpenSans-Bold.ttf"),
    ("kEmbeddedJetBrainsMonoBoldTTF", "JetBrainsMono-Bold.ttf"),
    ("kEmbeddedFiraCodeBoldTTF", "FiraCode-Bold.ttf"),
    ("kEmbeddedPoppinsBoldTTF", "Poppins-Bold.ttf"),
    ("kEmbeddedQuicksandBoldTTF", "Quicksand-Bold.ttf"),
]

# If already generated with all 5 symbols and up-to-date, keep it
if os.path.exists(out_path) and os.path.getsize(out_path) > 1000:
    with open(out_path, "r", encoding="utf-8", errors="ignore") as f:
        head = f.read()
    if all(sym in head for sym, _ in FONTS):
        sys.exit(0)


def read_font(filename):
    candidates = [
        os.path.join(fonts_dir, filename),
        os.path.expanduser(f"~/.local/share/dolphin-hud/fonts/{filename}"),
    ]
    for p in candidates:
        if os.path.isfile(p):
            with open(p, "rb") as f:
                return f.read()
    return b""


def to_c_array(name, data):
    if not data:
        return (
            f"alignas(4) constexpr unsigned char {name}[] = {{ 0x00 }};\n"
            f"constexpr bool {name}_valid = false;"
        )
    lines = [f"alignas(4) constexpr unsigned char {name}[] = {{"]
    for i in range(0, len(data), 16):
        chunk = ", ".join(f"0x{b:02x}" for b in data[i : i + 16])
        lines.append(f"    {chunk},")
    lines.append("};")
    lines.append(f"constexpr bool {name}_valid = true;")
    return "\n".join(lines)


os.makedirs(os.path.dirname(os.path.abspath(out_path)), exist_ok=True)
sections = [to_c_array(sym, read_font(fname)) for sym, fname in FONTS]
content = (
    "#pragma once\n\nnamespace dolphin_hud {\n\n"
    + "\n\n".join(sections)
    + "\n\n} // namespace dolphin_hud\n"
)
with open(out_path, "w", encoding="utf-8") as f:
    f.write(content)
print(f"[*] Generated {out_path} ({len(content)} bytes, {len(FONTS)} embedded fonts)")
