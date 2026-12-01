# -*- coding: utf-8 -*-
"""crosscheck.py —— 用独立实现验证 Rust 后端产出的真实样本

默认扫描 `testdata/out/*.veil.png`，文件名规则：

    <原图名>.<mode>.<pw|nopw>.veil.png

    mode ∈ pixel / hilbert / morton / block / combo
    pw   → 密码是 pw-'混淆'
    nopw → 无密码

原图在 `testdata/<原图名>.png`（默认取 out 的上一级）。

每张样本：
    1. 独立解析 PNG（自己解 IHDR/tEXt/IDAT、反滤波）
    2. 独立重建 PRNG + 置换 + 解密，还原 RGBA
    3. 与原图逐像素比对，记录差异像素数、还原耗时
    4. FAIL 时自动归因：与 Rust 自己的 .restored.png 对照、变体诊断、
       空间分布（边缘块 / 内部块 / 首个差异坐标）

用法：
    python verify/crosscheck.py                       # 扫 testdata/out
    python verify/crosscheck.py --dir 某目录 --src-dir 某目录
    python verify/crosscheck.py --impact              # 追加“歧义影响面”实测
    python verify/crosscheck.py --pw "别的密码"
"""

from __future__ import annotations

import argparse
import glob
import json
import os
import sys
import time

try:
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.stderr.reconfigure(encoding="utf-8", errors="replace")
except Exception:  # noqa: BLE001
    pass

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, HERE)

import veilpy as V  # noqa: E402

DEFAULT_DIR = os.path.join(ROOT, "testdata", "out")
DEFAULT_PW = "pw-'混淆'"
SUFFIX = ".veil.png"


# --------------------------------------------------------------------------- #
# 样本发现 / 命名解析
# --------------------------------------------------------------------------- #
def parse_name(path: str):
    """<orig>.<mode>.<pw|nopw>.veil.png -> (orig, mode, tag) 或 None。"""
    base = os.path.basename(path)
    if not base.endswith(SUFFIX):
        return None
    stem = base[:-len(SUFFIX)]
    parts = stem.split(".")
    if len(parts) < 3:
        return None
    orig, mode, tag = ".".join(parts[:-2]), parts[-2], parts[-1]
    if mode not in V.MODES or tag not in ("pw", "nopw"):
        return None
    return orig, mode, tag


def discover(sample_dir: str, src_dir: str, pw: str):
    out = []
    for p in sorted(glob.glob(os.path.join(sample_dir, "*" + SUFFIX))):
        parsed = parse_name(p)
        if not parsed:
            continue
        orig, mode, tag = parsed
        src = os.path.join(src_dir, orig + ".png")
        out.append({
            "path": p,
            "name": os.path.basename(p),
            "orig": orig,
            "mode": mode,
            "tag": tag,
            "password": pw if tag == "pw" else "",
            "src": src,
        })
    return out


# --------------------------------------------------------------------------- #
# 比对
# --------------------------------------------------------------------------- #
def diff_stats(mine: bytes, ref: bytes, w: int, h: int,
               block: int | None = None, max_coords: int = 8):
    n = min(len(mine), len(ref)) // 4
    diff = 0
    coords = []
    bbox = [w, h, -1, -1]
    cells = {}
    bx = (w + block - 1) // block if block else 0
    by = (h + block - 1) // block if block else 0
    for i in range(n):
        j = i * 4
        if mine[j:j + 4] != ref[j:j + 4]:
            diff += 1
            x, y = i % w, i // w
            if len(coords) < max_coords:
                coords.append((x, y))
            if x < bbox[0]:
                bbox[0] = x
            if y < bbox[1]:
                bbox[1] = y
            if x > bbox[2]:
                bbox[2] = x
            if y > bbox[3]:
                bbox[3] = y
            if block:
                key = (y // block, x // block)
                cells[key] = cells.get(key, 0) + 1
    return {"diff": diff, "coords": coords, "bbox": bbox,
            "cells": cells, "bx": bx, "by": by}


def edge_cells(w: int, h: int, block: int):
    """返回边缘块（宽或高不足 B）的 (r,c) 集合。"""
    bx = (w + block - 1) // block
    by = (h + block - 1) // block
    edge = set()
    for r in range(by):
        for c in range(bx):
            if min(block, w - c * block) != block or min(block, h - r * block) != block:
                edge.add((r, c))
    return edge


# --------------------------------------------------------------------------- #
# 变体诊断
# --------------------------------------------------------------------------- #
def variant_candidates(mode: str):
    axes = []
    if mode in ("hilbert", "morton"):
        axes.append(("curve_reading", ["L_indexed", "k_indexed"]))
    if mode in ("block", "combo"):
        axes.append(("group_sort", ["bh_bw", "bw_bh"]))
        axes.append(("rot_index", ["sorted", "permuted"]))
        axes.append(("singleton_draws", ["always", "skip"]))
    if mode == "combo":
        axes.append(("prng_scope", ["shared", "per_transform"]))
    combos = [{}]
    for name, values in axes:
        combos = [dict(c, **{name: v}) for c in combos for v in values]
    return combos


def diagnose(path: str, pwd: str, src_rgba: bytes, mode: str):
    hits = []
    for spec in variant_candidates(mode):
        if not spec:
            continue
        try:
            out = V.unseal(path, pwd, V.with_variants(**spec))
        except Exception:  # noqa: BLE001
            continue
        if out.rgba == src_rgba:
            hits.append(spec)
    return hits


# --------------------------------------------------------------------------- #
# 单张检查
# --------------------------------------------------------------------------- #
def check(sample: dict) -> dict:
    rec = {
        "sample": sample["name"], "orig": sample["orig"], "mode": sample["mode"],
        "tag": sample["tag"], "pwd": sample["tag"] == "pw", "ok": False,
        "ms": 0.0, "diff": None, "reason": "", "note": "", "size": None,
        "analysis": [],
    }
    t0 = time.perf_counter()
    try:
        src = V.read_png(sample["src"])
    except Exception as exc:  # noqa: BLE001
        rec["reason"] = f"原图读不了：{type(exc).__name__}: {exc}"
        return rec
    rec["size"] = [src.width, src.height]

    try:
        img = V.read_png(sample["path"])
    except Exception as exc:  # noqa: BLE001
        rec["reason"] = f"样本 PNG 解析失败：{type(exc).__name__}: {exc}"
        return rec
    meta = img.veil
    if meta is None:
        rec["reason"] = "样本里没有 keyword=veil 的 tEXt"
        return rec

    # 文件名 / 元数据 / 原图三方一致性
    if meta.get("mode") != sample["mode"]:
        rec["reason"] = f"文件名 mode={sample['mode']} 与元数据 {meta.get('mode')} 不一致"
        return rec
    if [img.width, img.height] != [src.width, src.height]:
        rec["reason"] = (f"尺寸不一致：样本 {img.width}x{img.height} vs 原图 "
                         f"{src.width}x{src.height}")
        return rec
    if meta.get("enc") == "sctr" and not sample["password"]:
        rec["reason"] = "样本加密但文件名标 nopw"
        return rec

    try:
        out = V.unseal(sample["path"], sample["password"])
    except V.PasswordError:
        rec["ms"] = (time.perf_counter() - t0) * 1e3
        rec["reason"] = "密码不正确（chk 校验失败）——先怀疑密码字面量/编码"
        return rec
    except Exception as exc:  # noqa: BLE001
        rec["ms"] = (time.perf_counter() - t0) * 1e3
        rec["reason"] = f"还原失败：{type(exc).__name__}: {exc}"
        return rec
    rec["ms"] = (time.perf_counter() - t0) * 1e3

    st = diff_stats(out.rgba, src.rgba, src.width, src.height,
                    block=int(meta.get("block", 16)) if sample["mode"] in ("block", "combo") else None)
    rec["diff"] = st["diff"]
    rec["ok"] = st["diff"] == 0 and len(out.rgba) == len(src.rgba)

    if not rec["ok"]:
        rec["analysis"] = analyze(sample, meta, src, out, st)
        rec["reason"] = f"{st['diff']}/{src.width * src.height} 像素不同"
    return rec


def analyze(sample: dict, meta: dict, src, out, st: dict):
    lines = []
    w, h = src.width, src.height
    lines.append(f"差异 {st['diff']} 像素，bbox={tuple(st['bbox'])}，"
                 f"前几个坐标={st['coords'][:4]}")

    # 1) 与 Rust 自己的 .restored.png 对照：区分“两边读法不同”与“原图解码不同”
    restored = sample["path"][:-len(SUFFIX)] + ".restored.png"
    if os.path.exists(restored):
        try:
            rob = V.read_png(restored)
            if rob.rgba == out.rgba and rob.rgba != src.rgba:
                lines.append(f"我的还原 == Rust 的 .restored.png（都 != 原图）："
                             f"说明两边算法一致，问题在“进入置换前的 RGBA”或原图解码"
                             f"（{rob.width}x{rob.height} vs {w}x{h}）")
            elif rob.rgba == src.rgba:
                lines.append("Rust 的 .restored.png == 原图：Rust 自洽，我的还原与它不同")
            elif rob.rgba == out.rgba == src.rgba:
                pass
            else:
                lines.append("我的还原、Rust restored、原图三者互不相同")
        except Exception as exc:  # noqa: BLE001
            lines.append(f"读 .restored.png 失败：{exc}")
    else:
        lines.append("没有 .restored.png，无法做三方对照")

    # 2) 变体诊断
    try:
        hits = diagnose(sample["path"], sample["password"], src.rgba, sample["mode"])
    except Exception as exc:  # noqa: BLE001
        hits = []
        lines.append(f"变体诊断异常：{exc}")
    if hits:
        lines.append("变体命中（说明是读法差异，不是实现错）：" +
                     "; ".join(str(x) for x in hits))
    else:
        lines.append("所有变体都不匹配：不是 4.4/4.5 的读法问题")

    # 3) 空间分布：边缘块 / 内部块
    if sample["mode"] in ("block", "combo") and st["cells"]:
        B = int(meta.get("block", 16))
        edge = edge_cells(w, h, B)
        in_edge = sum(v for k, v in st["cells"].items() if k in edge)
        inside = st["diff"] - in_edge
        n_edge_cells = len(edge)
        n_cells = st["bx"] * st["by"]
        lines.append(f"块分布：{len(st['cells'])}/{n_cells} 个块有差异；"
                     f"边缘块 {in_edge} px / 内部块 {inside} px "
                     f"（全图共 {n_edge_cells} 个边缘块）")
        if inside == 0:
            lines.append("差异 100% 落在边缘块 ⇒ 指向 4.5 的边缘块分组/尺寸处理")
        elif in_edge == 0:
            lines.append("差异全在内部块 ⇒ 指向 4.5 的 perm/rot/flip 主流程")
        worst = sorted(st["cells"].items(), key=lambda kv: -kv[1])[:3]
        lines.append(f"差异最多的块 (r,c,px)：{worst}")

    # 4) 1×1 特判
    if w == 1 and h == 1:
        lines.append("1×1：置换必然恒等，任何差异都只能来自加密层/元数据/字节序")
    return lines


# --------------------------------------------------------------------------- #
# 歧义影响面：把每个歧义的另一种读法都跑一遍，数真实样本会坏几张
# --------------------------------------------------------------------------- #
def impact(samples):
    alts = {
        "hilbert/morton: curve_reading=k_indexed": ("curve_reading", "k_indexed",
                                                    ("hilbert", "morton")),
        "block/combo: group_sort=bw_bh": ("group_sort", "bw_bh", ("block", "combo")),
        "block/combo: rot_index=permuted": ("rot_index", "permuted", ("block", "combo")),
        "block/combo: singleton_draws=skip": ("singleton_draws", "skip", ("block", "combo")),
        "combo: prng_scope=per_transform": ("prng_scope", "per_transform", ("combo",)),
    }
    rows = []
    for label, (key, value, modes) in alts.items():
        sub = [s for s in samples if s["mode"] in modes]
        bad = 0
        err = 0
        for s in sub:
            src = V.read_png(s["src"])
            try:
                out = V.unseal(s["path"], s["password"], V.with_variants(**{key: value}))
                if out.rgba != src.rgba:
                    bad += 1
            except Exception:  # noqa: BLE001
                err += 1
        rows.append((label, len(sub), bad, err))
    return rows


def seal_side(sample: dict):
    """用样本元数据里的 seed/salt/nonce/password 重新 seal，比密文字节。

    通过 = 两边不只是“互为逆运算”，而是同一个算法（含 chk、XOR、alpha 规则）。
    """
    smp = V.read_png(sample["path"])
    meta = smp.veil
    src = V.read_png(sample["src"])
    pwd = sample["password"]
    blob = V.seal(src.rgba, src.width, src.height, mode=sample["mode"],
                  block=int(meta.get("block", 16)), password=pwd,
                  seed=bytes.fromhex(meta["seed"]),
                  salt=bytes.fromhex(meta["salt"]) if pwd else None,
                  nonce=bytes.fromhex(meta["nonce"]) if pwd else None,
                  iters=int(meta.get("iters", 100000)))
    mine = V.read_png(blob)
    return (mine.rgba == smp.rgba, (mine.veil or {}) == (meta or {}))


# --------------------------------------------------------------------------- #
def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description="ImageVeil 交叉验证")
    ap.add_argument("--dir", default=DEFAULT_DIR, help="样本目录（默认 testdata/out）")
    ap.add_argument("--src-dir", default=None, help="原图目录（默认样本目录的上一级）")
    ap.add_argument("--pw", default=DEFAULT_PW, help="pw 样本的密码")
    ap.add_argument("--impact", action="store_true", help="追加歧义影响面实测")
    ap.add_argument("--seal-side", action="store_true",
                    help="追加 seal 侧验证：用元数据参数复算密文并逐字节比对（较慢）")
    ap.add_argument("--only", default=None, help="只跑名字含该子串的样本")
    ap.add_argument("--verbose", action="store_true")
    ap.add_argument("--report", default=os.path.join(HERE, "crosscheck_report.json"))
    args = ap.parse_args(argv)

    src_dir = args.src_dir or os.path.dirname(os.path.abspath(args.dir))
    samples = discover(args.dir, src_dir, args.pw)
    if args.only:
        samples = [s for s in samples if args.only in s["name"]]
    if not samples:
        print(f"样本目录：{args.dir}")
        print("没有匹配 <orig>.<mode>.<pw|nopw>.veil.png 的样本。")
        return 0

    print(f"样本目录：{args.dir}")
    print(f"原图目录：{src_dir}")
    print(f"样本数  ：{len(samples)}\n")

    head = ("sample", "mode", "size", "pwd", "diff_px", "ms", "result")
    widths = (40, 7, 9, 3, 8, 7, 6)
    print("  " + "  ".join(h.ljust(w) for h, w in zip(head, widths)))
    print("  " + "-" * (sum(widths) + 2 * (len(widths) - 1)))

    records = []
    seal_rows = []
    failed = 0
    total_ms = 0.0
    slowest = ("", 0.0)
    for s in samples:
        rec = check(s)
        records.append(rec)
        failed += (not rec["ok"])
        total_ms += rec["ms"]
        if rec["ms"] > slowest[1]:
            slowest = (rec["sample"], rec["ms"])
        row = (rec["sample"][:40], rec["mode"],
               f"{rec['size'][0]}x{rec['size'][1]}" if rec["size"] else "?",
               "Y" if rec["pwd"] else "-",
               "-" if rec["diff"] is None else rec["diff"],
               f"{rec['ms']:.0f}",
               "PASS" if rec["ok"] else "FAIL")
        print("  " + "  ".join(str(c).ljust(w) for c, w in zip(row, widths)))
        if rec["reason"]:
            print(f"      {rec['reason']}")
        if rec["note"]:
            print(f"      注意: {rec['note']}")
        if rec["analysis"]:
            for line in rec["analysis"]:
                print(f"      · {line}")
        if args.seal_side and rec["ok"]:
            try:
                same_px, same_meta = seal_side(s)
            except Exception as exc:  # noqa: BLE001
                same_px, same_meta = False, False
                print(f"      seal 侧异常：{type(exc).__name__}: {exc}")
            seal_rows.append((rec["sample"], same_px, same_meta))
            if not (same_px and same_meta):
                print(f"      seal 侧: 密文{'一致' if same_px else '不一致'} / "
                      f"元数据{'一致' if same_meta else '不一致'}")

    print("\n" + "=" * 78)
    print(f"总计 {len(records)} 张：PASS {len(records) - failed} / FAIL {failed}；"
          f"总还原耗时 {total_ms / 1000:.2f} s（平均 {total_ms / max(len(records), 1):.0f} ms，"
          f"最慢 {slowest[0]} {slowest[1]:.0f} ms）")

    if seal_rows:
        ok_px = sum(1 for _, p, _ in seal_rows if p)
        ok_meta = sum(1 for _, _, m in seal_rows if m)
        print(f"seal 侧（用元数据参数复算密文）：密文逐字节一致 {ok_px}/{len(seal_rows)}，"
              f"元数据一致 {ok_meta}/{len(seal_rows)}")
        for name, p, m in seal_rows:
            if not (p and m):
                print(f"  - {name}: 密文{'一致' if p else '不一致'} / "
                      f"元数据{'一致' if m else '不一致'}")

    if args.impact:
        print("\n歧义影响面（把另一种读法跑一遍，看真实样本会坏几张）")
        print("  " + "影响项".ljust(44) + "样本数  会坏  异常")
        for label, n, bad, err in impact(samples):
            print("  " + label.ljust(44) + f"{n:>5}  {bad:>4}  {err:>3}")

    try:
        with open(args.report, "w", encoding="utf-8") as fh:
            json.dump({"dir": os.path.abspath(args.dir),
                       "samples": records,
                       "total": len(records),
                       "passed": len(records) - failed,
                       "failed": failed,
                       "seal_side": [{"sample": n, "payload_same": p, "meta_same": m}
                                     for n, p, m in seal_rows]}, fh,
                      ensure_ascii=False, indent=2)
        print(f"\n结果已写入 {args.report}")
    except OSError as exc:
        print(f"（报告没写出去：{exc}）")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
