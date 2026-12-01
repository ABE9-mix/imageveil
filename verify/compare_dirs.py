#!/usr/bin/env python3
"""逐像素比对两个目录里的 PNG（按文件名配对）。

用法： python compare_dirs.py <目录A> <目录B> [后缀A] [后缀B]
例：   python compare_dirs.py ..\\testdata\\photos ..\\testdata\\batch-back .png .restored.png
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from check_shots import read_png  # noqa: E402


def main():
    a_dir, b_dir = sys.argv[1], sys.argv[2]
    suf_a = sys.argv[3] if len(sys.argv) > 3 else ".png"
    suf_b = sys.argv[4] if len(sys.argv) > 4 else suf_a

    a_files = {}
    for name in os.listdir(a_dir):
        if name.endswith(suf_a):
            a_files[name[: -len(suf_a)]] = os.path.join(a_dir, name)

    ok = 0
    bad = 0
    missing = 0
    for stem, a_path in sorted(a_files.items()):
        b_path = os.path.join(b_dir, stem + suf_b)
        if not os.path.exists(b_path):
            print(f"MISSING  {stem}{suf_b}")
            missing += 1
            continue
        try:
            aw, ah, apx = read_png(a_path)
            bw, bh, bpx = read_png(b_path)
        except Exception as e:  # noqa: BLE001
            print(f"ERROR    {stem}: {e}")
            bad += 1
            continue
        if (aw, ah) != (bw, bh):
            print(f"DIFF     {stem}: 尺寸 {aw}x{ah} != {bw}x{bh}")
            bad += 1
            continue
        if apx == bpx:
            print(f"IDENTICAL {stem}  ({aw}x{ah})")
            ok += 1
        else:
            diff = sum(1 for x, y in zip(apx, bpx) if x != y)
            print(f"DIFF     {stem}: {diff} / {len(apx)} 字节不同")
            bad += 1

    print(f"\n一致 {ok} · 不同 {bad} · 缺失 {missing}")
    sys.exit(0 if bad == 0 and missing == 0 else 1)


if __name__ == "__main__":
    main()
