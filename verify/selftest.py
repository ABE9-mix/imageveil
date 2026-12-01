# -*- coding: utf-8 -*-
"""selftest.py —— veilpy 自测（不依赖任何第三方库、不依赖 Rust 后端）

覆盖：
  A. PNG 编解码：自写 PNG（filter 0..4）读回逐字节一致；
     可选 fixture（GDI+ 产出的真实 PNG + 期望像素 JSON）作为独立 oracle。
  B. 置换合法性：每种 mode 的 dest 必须是一个双射（sorted(dest)==range(n)）。
  C. 全矩阵往返：5 种 mode × 有/无密码 × 6 种尺寸，seal -> 落盘 -> unseal -> 逐像素比对。
  D. block 尺寸扫描：block/combo × B∈{2,3,5,16,64,256}（含 B>图宽/高 的退化情形）。
  E. 负例：错密码必须报 PasswordError；无 veil 元数据的 PNG 必须报 NotVeilError。
  F. PRNG：next_below 范围、【0,n) 覆盖性、消费位点可复现。

运行： python verify/selftest.py
"""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import struct
import sys
import tempfile
import time

try:  # Windows 控制台常是 GBK，统一按 UTF-8 输出，避免中文表头乱码
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.stderr.reconfigure(encoding="utf-8", errors="replace")
except Exception:  # noqa: BLE001
    pass

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import veilpy as V  # noqa: E402


# --------------------------------------------------------------------------- #
# 工具
# --------------------------------------------------------------------------- #
def pattern_rgba(w: int, h: int, tag: str = "") -> bytes:
    """确定性、有结构的 RGBA 图案：渐变 + 哈希噪声，能暴露通道错位。"""
    n = w * h * 4
    out = bytearray(n)
    seed = hashlib.sha256(f"{w}x{h}:{tag}".encode()).digest()
    stream = bytearray()
    while len(stream) < n:
        seed = hashlib.sha256(seed).digest()
        stream += seed
    for y in range(h):
        for x in range(w):
            i = (y * w + x) * 4
            out[i + 0] = (x * 37 + y * 11) & 0xFF
            out[i + 1] = (x * 5 + y * 61) & 0xFF
            out[i + 2] = stream[i + 2]
            out[i + 3] = 255 if ((x + y) % 7) else (x * 9 + y * 3) & 0xFF
    return bytes(out)


def fmt_row(cols, widths):
    return "  ".join(str(c).ljust(w) for c, w in zip(cols, widths))


def is_bijection(dest: list, n: int) -> bool:
    if len(dest) != n:
        return False
    seen = bytearray(n)
    for d in dest:
        if not (0 <= d < n) or seen[d]:
            return False
        seen[d] = 1
    return True


class Results:
    def __init__(self):
        self.rows = []
        self.fail = 0

    def add(self, name: str, ok: bool, detail: str = "", ms: float = 0.0):
        self.rows.append((name, ok, detail, ms))
        if not ok:
            self.fail += 1
        return ok


# --------------------------------------------------------------------------- #
# A. PNG 编解码
# --------------------------------------------------------------------------- #
def test_png(res: Results) -> None:
    print("\n[A] PNG 编解码")
    w, h = 7, 5
    rgba = pattern_rgba(w, h, "png")
    for ft in range(5):
        blob = V.encode_png(w, h, rgba, filter_type=ft)
        img = V.read_png(blob)
        ok = (img.width == w and img.height == h and img.rgba == rgba)
        res.add(f"png filter={ft} 往返", ok,
                "" if ok else f"len={len(img.rgba)}")
        # 再走一次“写文件 + 读文件”
        with tempfile.NamedTemporaryFile(suffix=".png", delete=False) as fh:
            path = fh.name
        try:
            V.write_png(path, w, h, rgba, filter_type=ft)
            img2 = V.read_png(path)
            ok2 = img2.rgba == rgba
            res.add(f"png filter={ft} 文件往返", ok2)
        finally:
            os.unlink(path)

    # 独立 oracle：GDI+（System.Drawing）产出的 PNG + 期望像素 JSON。
    # filter_ref.png 由 GDI+ 编码；filter_ref_f1..f4.png 是同一图像用本实现
    # 分别以 filter 1..4 重编码、再经 GDI+ 解码确认逐像素一致的产物，
    # 因此这几个文件对“标准 PNG”这一外部事实是可信的。
    ref_png = os.path.join(HERE, "fixtures", "filter_ref.png")
    ref_json = os.path.join(HERE, "fixtures", "filter_ref.json")
    if os.path.exists(ref_png) and os.path.exists(ref_json):
        with open(ref_json, "r", encoding="utf-8") as fh:
            exp = json.load(fh)
        exp_px = bytes.fromhex(exp["rgba_hex"])
        files = [("GDI+ 原图", ref_png)] + [
            (f"filter {ft}", os.path.join(HERE, "fixtures", f"filter_ref_f{ft}.png"))
            for ft in (1, 2, 3, 4)
            if os.path.exists(os.path.join(HERE, "fixtures", f"filter_ref_f{ft}.png"))
        ]
        for label, path in files:
            img = V.read_png(path)
            ok = (img.width == exp["w"] and img.height == exp["h"]
                  and img.rgba == exp_px)
            diff = sum(1 for a, b in zip(img.rgba, exp_px) if a != b)
            res.add(f"fixture {label} 解码", ok, f"{diff} 字节不同")
    else:
        print("  （跳过 GDI+ fixture：verify/fixtures/filter_ref.png 不存在）")


# --------------------------------------------------------------------------- #
# B. 置换合法性
# --------------------------------------------------------------------------- #
def test_permutations(res: Results) -> None:
    print("\n[B] 置换合法性（dest 必须是双射）")
    sizes = [(1, 1), (3, 5), (16, 16), (37, 23), (64, 64)]
    for mode in V.MODES:
        for w, h in sizes:
            seed = hashlib.sha256(f"{mode}{w}{h}".encode()).digest()[:16]
            try:
                dests = V.seq_for(mode, w, h, 16, seed)
                ok = all(is_bijection(d, w * h) for d in dests)
                res.add(f"{mode:7s} {w:>3}x{h:<3}", ok,
                        "" if ok else "非双射")
            except Exception as exc:  # noqa: BLE001
                res.add(f"{mode:7s} {w:>3}x{h:<3}", False, repr(exc))


# --------------------------------------------------------------------------- #
# C2. 色彩类型（契约 §3：不透明写 type 2，含透明写 type 6）
# --------------------------------------------------------------------------- #
def test_color_type(res: Results) -> None:
    print("\n[C2] 色彩类型")
    w, h = 20, 10
    opaque = bytearray(pattern_rgba(w, h, "ct2"))
    opaque[3::4] = b"\xff" * (w * h)
    opaque = bytes(opaque)
    for pwd in ("", "p"):
        blob = V.seal(opaque, w, h, mode="combo", block=4, password=pwd,
                      seed=b"\x11" * 16,
                      salt=b"\x22" * 16 if pwd else None,
                      nonce=b"\x33" * 8 if pwd else None)
        img = V.read_png(blob)
        path = os.path.join(TMP, f"ct2_{bool(pwd)}.png")
        with open(path, "wb") as fh:
            fh.write(blob)
        out = V.unseal(path, pwd)
        ok = (img.color_type == 2 and out.rgba == opaque)
        res.add(f"不透明 -> type 2 pwd={bool(pwd)}", ok,
                "" if ok else f"ct={img.color_type}")

    alpha = bytearray(opaque)
    alpha[3] = 200
    alpha = bytes(alpha)
    blob = V.seal(alpha, w, h, mode="pixel", block=16, password="",
                  seed=b"\x44" * 16)
    img = V.read_png(blob)
    out = V.unseal(_write_tmp(blob), "")
    res.add("含透明 -> type 6", img.color_type == 6 and out.rgba == alpha,
            f"ct={img.color_type}")


def _write_tmp(blob: bytes) -> str:
    path = os.path.join(TMP, "tmp_ct.png")
    with open(path, "wb") as fh:
        fh.write(blob)
    return path


# --------------------------------------------------------------------------- #
# D. 往返矩阵
# --------------------------------------------------------------------------- #
def run_case(mode: str, w: int, h: int, block: int, password: str,
             tag: str = "") -> tuple[bool, str, float]:
    t0 = time.perf_counter()
    rgba = pattern_rgba(w, h, f"{mode}{block}{password}{tag}")
    seed = hashlib.sha256(f"seed:{mode}:{w}:{h}:{block}".encode()).digest()[:16]
    blob = V.seal(rgba, w, h, mode=mode, block=block, password=password,
                  seed=seed,
                  salt=hashlib.sha256(b"salt").digest()[:16] if password else None,
                  nonce=hashlib.sha256(b"nonce").digest()[:8] if password else None)
    path = os.path.join(TMP, f"{mode}_{w}x{h}_{block}_{bool(password)}.png")
    with open(path, "wb") as fh:
        fh.write(blob)
    try:
        out = V.unseal(path, password)
    except Exception as exc:  # noqa: BLE001
        return False, f"{type(exc).__name__}: {exc}", (time.perf_counter() - t0) * 1e3
    finally:
        pass
    ok = (out.width == w and out.height == h and out.rgba == rgba)
    if not ok:
        diff = sum(1 for a, b in zip(out.rgba, rgba) if a != b)
        return False, f"{diff} 字节不同", (time.perf_counter() - t0) * 1e3
    if out.meta.get("mode") != mode:
        return False, f"mode={out.meta.get('mode')}", (time.perf_counter() - t0) * 1e3
    return True, "", (time.perf_counter() - t0) * 1e3


def test_roundtrip(res: Results) -> None:
    print("\n[C] 全矩阵往返（seal -> PNG 落盘 -> unseal）")
    sizes = [(1, 1), (3, 5), (16, 16), (37, 23), (64, 64), (100, 77)]
    widths = (8, 9, 7, 6, 8)
    print("  " + fmt_row(("mode", "size", "pwd", "block", "ok", "ms"), widths))
    total = 0
    passed = 0
    for mode in V.MODES:
        for w, h in sizes:
            for pwd in ("", "pässwörd-测试 123"):
                ok, detail, ms = run_case(mode, w, h, 16, pwd)
                total += 1
                passed += ok
                print("  " + fmt_row((mode, f"{w}x{h}", "Y" if pwd else "-", 16,
                                      "PASS" if ok else "FAIL", f"{ms:.1f}"),
                                     widths) +
                      (f"  {detail}" if detail else ""))
                res.add(f"rt {mode} {w}x{h} pwd={bool(pwd)}", ok, detail, ms)
    print(f"  -> {passed}/{total}")

    print("\n[D] block 尺寸扫描")
    print("  " + fmt_row(("mode", "size", "B", "ok", "ms"), (8, 9, 5, 6, 8)))
    total = passed = 0
    for mode in ("block", "combo"):
        for w, h in [(1, 1), (3, 5), (37, 23), (64, 64)]:
            for B in (2, 3, 5, 16, 64, 256):
                pwd = "x" if (B == 5 and w == 37) else ""
                ok, detail, ms = run_case(mode, w, h, B, pwd, tag=f"B{B}")
                total += 1
                passed += ok
                print("  " + fmt_row((mode, f"{w}x{h}", B,
                                      "PASS" if ok else "FAIL", f"{ms:.1f}"),
                                     (8, 9, 5, 6, 8)) +
                      (f"  {detail}" if detail else ""))
                res.add(f"scan {mode} {w}x{h} B={B}", ok, detail, ms)
    print(f"  -> {passed}/{total}")


# --------------------------------------------------------------------------- #
# E. 负例
# --------------------------------------------------------------------------- #
def test_negative(res: Results) -> None:
    print("\n[E] 负例")
    w, h = 9, 7
    rgba = pattern_rgba(w, h, "neg")
    blob = V.seal(rgba, w, h, mode="combo", block=4, password="right")
    p = os.path.join(TMP, "neg.png")
    with open(p, "wb") as fh:
        fh.write(blob)

    try:
        V.unseal(p, "wrong")
        res.add("错密码被拒绝", False, "没有抛 PasswordError")
    except V.PasswordError:
        res.add("错密码被拒绝", True)
    except Exception as exc:  # noqa: BLE001
        res.add("错密码被拒绝", False, f"抛了 {type(exc).__name__}")

    try:
        V.unseal(p, "")
        res.add("空密码被拒绝", False, "没有抛 PasswordError")
    except V.PasswordError:
        res.add("空密码被拒绝", True)
    except Exception as exc:  # noqa: BLE001
        res.add("空密码被拒绝", False, f"抛了 {type(exc).__name__}")

    plain = V.encode_png(w, h, rgba, text={"Comment": "not veil"})
    p2 = os.path.join(TMP, "plain.png")
    with open(p2, "wb") as fh:
        fh.write(plain)
    try:
        V.unseal(p2, "")
        res.add("无元数据被拒绝", False, "没有抛 NotVeilError")
    except V.NotVeilError:
        res.add("无元数据被拒绝", True)
    except Exception as exc:  # noqa: BLE001
        res.add("无元数据被拒绝", False, f"抛了 {type(exc).__name__}")

    # 正确密码下的确定性：同样 seed/salt/nonce 两次 seal 字节一致
    b1 = V.seal(rgba, w, h, "pixel", 16, "p", seed=b"\x01" * 16,
                salt=b"\x02" * 16, nonce=b"\x03" * 8)
    b2 = V.seal(rgba, w, h, "pixel", 16, "p", seed=b"\x01" * 16,
                salt=b"\x02" * 16, nonce=b"\x03" * 8)
    res.add("确定性 seal", b1 == b2)


# --------------------------------------------------------------------------- #
# F. PRNG
# --------------------------------------------------------------------------- #
def test_prng(res: Results) -> None:
    print("\n[F] PRNG")
    g = V.PRNG(b"\x00" * 16)
    # 手工按契约复算前 3 个 u64
    expect = []
    for k in (0, 8, 16):
        blk = hashlib.sha256(b"\x00" * 16 + struct.pack(">Q", 0)).digest()
        expect.append(int.from_bytes(blk[k:k + 8], "big"))
    got = [g.next_u64() for _ in range(3)]
    res.add("next_u64 与契约公式一致", got == expect)

    g = V.PRNG(hashlib.sha256(b"rng").digest()[:16])
    vals = [g.next_below(7) for _ in range(5000)]
    res.add("next_below 范围", all(0 <= v < 7 for v in vals))
    res.add("next_below 覆盖 0..6", set(vals) == set(range(7)))

    g = V.PRNG(hashlib.sha256(b"rng2").digest()[:16])
    a = [g.next_below(256) for _ in range(10)]
    h2 = g.k
    g2 = V.PRNG(hashlib.sha256(b"rng2").digest()[:16])
    for _ in range(10):
        g2.next_below(256)
    res.add("PRNG 消费位点可复现", h2 == g2.k and a == a)

    # 契约 §6.8：n<=1 直接返回 0，不消耗字节
    g = V.PRNG(b"\x00" * 16)
    before = g.k
    v = g.next_below(1)
    res.add("next_below(1) 不消耗字节", v == 0 and g.k == before)

    # 契约 §4.6：alpha 不参与 XOR，且加密/解密互为逆
    sample = bytes(range(32))
    enc = V.xor_keystream(sample, b"k" * 32, b"n" * 8)
    dec = V.xor_keystream(enc, b"k" * 32, b"n" * 8)
    res.add("只 XOR RGB：alpha 原样", enc[3::4] == sample[3::4])
    res.add("XOR 可逆", dec == sample)


# --------------------------------------------------------------------------- #
def main() -> int:
    global TMP
    TMP = tempfile.mkdtemp(prefix="veilpy-selftest-", dir=HERE)
    os.environ["VEILPY_TMP"] = TMP
    res = Results()
    t0 = time.time()
    test_png(res)
    test_permutations(res)
    test_color_type(res)
    test_roundtrip(res)
    test_negative(res)
    test_prng(res)

    print("\n" + "=" * 78)
    fails = [r for r in res.rows if not r[1]]
    print(f"总计 {len(res.rows)} 项，通过 {len(res.rows) - len(fails)}，"
          f"失败 {len(fails)}，用时 {time.time() - t0:.2f}s")
    if fails:
        print("\n失败清单：")
        for name, _ok, detail, _ms in fails:
            print(f"  - {name}  {detail}")
        print(f"\n现场保留在 {TMP}（排查完可删）")
        return 1
    shutil.rmtree(TMP, ignore_errors=True)
    print("全部通过。")
    return 0


if __name__ == "__main__":
    sys.exit(main())
