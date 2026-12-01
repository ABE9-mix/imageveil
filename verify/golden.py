# -*- coding: utf-8 -*-
"""golden.py —— 生成逐位一致性的金标向量（给 Rust 侧做 conformance test）

不写 PNG、不写加密，只覆盖“像素置乱”这一层，所以不受 PNG 编码器 / KDF 差异干扰。
每个 case 给出：
    step_digests : 每个变换步骤之后 RGBA 字节流的 SHA256（按契约 4.2 的 T 顺序）
    final_digest : 全部置乱完成后（加密前）的 SHA256
    dest_head    : 每个变换 dest 数组的前 16 项（便于定位是哪个变换先错）

用法： python verify/golden.py [--out verify/golden_vectors.json]
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys

try:
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
except Exception:  # noqa: BLE001
    pass

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import veilpy as V  # noqa: E402


def pixel_bytes(w: int, h: int) -> bytes:
    """确定性图案：第 i 个像素的 RGBA = (i, i>>8, 255-i, 255)。"""
    out = bytearray(w * h * 4)
    for i in range(w * h):
        out[4 * i + 0] = i & 0xFF
        out[4 * i + 1] = (i >> 8) & 0xFF
        out[4 * i + 2] = 255 - (i & 0xFF)
        out[4 * i + 3] = 255
    return bytes(out)


CASES = [
    (4, 4, "pixel", 16),
    (4, 4, "hilbert", 16),
    (4, 4, "morton", 16),
    (4, 4, "block", 2),
    (8, 8, "block", 3),
    (5, 3, "block", 2),
    (6, 5, "combo", 2),
    (7, 6, "combo", 4),
]

SEEDS = {
    # 固定 seed，方便任何一方复算
    "default": bytes(range(16)),
}


def build(out_path: str) -> dict:
    vec = {"format": "imageveil-golden-v1",
           "note": "由 verify/veilpy.py 生成；用于与 Rust 实现逐位比对，本身不是规范",
           "curve_vectors": {}, "cases": []}

    # 曲线坐标：d -> (x,y)，S=4
    for kind in ("hilbert", "morton"):
        d2 = V._hilbert_d2xy if kind == "hilbert" else V._morton_d2xy
        vec["curve_vectors"][kind] = [[d, *d2(4, d)] for d in range(16)]

    for (w, h, mode, block) in CASES:
        seed = SEEDS["default"]
        raw = pixel_bytes(w, h)
        dests = V.build_dest(mode, w, h, block, seed)
        buf = raw
        steps = []
        for name, dest in zip(V.T_ORDER[mode], dests):
            buf = V._apply_dest(buf, dest)
            steps.append({"step": name,
                          "digest": hashlib.sha256(buf).hexdigest(),
                          "dest_head": dest[:16]})
        vec["cases"].append({
            "w": w, "h": h, "mode": mode, "block": block,
            "seed_hex": seed.hex(),
            "pattern": "i -> (i&255, i>>8, 255-(i&255), 255)",
            "steps": steps,
            "final_digest": hashlib.sha256(buf).hexdigest(),
            "first_row_pixels": [buf[4 * i:4 * i + 4].hex() for i in range(min(w, 8))],
        })

    with open(out_path, "w", encoding="utf-8") as fh:
        json.dump(vec, fh, ensure_ascii=False, indent=1)
    return vec


def main(argv=None) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=os.path.join(HERE, "golden_vectors.json"))
    args = ap.parse_args(argv)
    vec = build(args.out)
    print(f"曲线向量：hilbert/morton S=4 各 16 点")
    for kind, rows in vec["curve_vectors"].items():
        print(f"  {kind}: " + " ".join(f"{d}:({x},{y})" for d, x, y in rows))
    print(f"\n{len(vec['cases'])} 个 case：")
    for c in vec["cases"]:
        print(f"  {c['mode']:7s} {c['w']}x{c['h']} B={c['block']:<3} "
              f"final={c['final_digest'][:16]}…")
    print(f"\n已写入 {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
