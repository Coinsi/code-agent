"""Create the desktop fallback once. The ordinary build reads the checked-in font.

Input from https://github.com/google/fonts/tree/97b86ff6f36da243cc5de16185f9e82eebec2970/ofl/notosanssc
NotoSansSC[wght].ttf, upstream Git blob fb0637bafbcd804fe32152370a1225990745b4bc.
Use fonttools==4.65.0. The full character set is kept. A single static instance
also works on renderers without variable-weight support.
"""
import argparse
import hashlib
from io import BytesIO
from pathlib import Path


def main():
    from fontTools import __version__
    from fontTools.ttLib import TTFont
    from fontTools.varLib.instancer import instantiateVariableFont

    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("source", type=Path)
    args.add_argument("out", type=Path)
    p = args.parse_args()
    data = p.source.read_bytes()
    if __version__ != "4.65.0" or hashlib.sha256(data).hexdigest() != (
        "a3041811a78c361b1de50f953c805e0244951c21c5bd412f7232ef0d899af0da"
    ):
        raise ValueError("Use the pinned Noto Sans SC input and FontTools version")
    font = TTFont(BytesIO(data), recalcTimestamp=False)
    chars = set(font.getBestCmap())
    instantiateVariableFont(font, {"wght": 400}, inplace=True)
    font["OS/2"].usWeightClass = 400
    names = font["name"]
    # Name the modified instance separately and preserve the copyright,
    # authorship, version, and license metadata.
    for key, value in {1: "CodeAgent CJK", 2: "Regular", 3: "2.004;CodeAgentCJK-Regular",
                       4: "CodeAgent CJK Regular", 6: "CodeAgentCJK-Regular",
                       16: "CodeAgent CJK", 17: "Regular"}.items():
        names.removeNames(nameID=key)
        names.setName(value, key, 3, 1, 0x409)
    names.removeNames(nameID=25)
    names.setName("Modified from Noto Sans SC, static regular instance.", 10, 3, 1, 0x409)
    buf = BytesIO()
    font.save(buf)
    out = buf.getvalue()
    checked = TTFont(BytesIO(out))
    if set(checked.getBestCmap()) != chars or len(chars) != 30890 or "fvar" in checked:
        raise ValueError("Incomplete glyph coverage or instancing")
    with p.out.open("xb") as f:
        f.write(out)
    print(len(out), hashlib.sha256(out).hexdigest())


if __name__ == "__main__":
    main()
