# -*- coding: utf-8 -*-
"""veilpy.py —— ImageVeil 的独立 Python 参考实现（互操作性验证用）

本文件**只依据** `CONTRACT.md` 第 3 节（文件格式）与第 4 节（像素变换）重写，
没有参考 `src/veil.rs`。只使用 Python 标准库（zlib / hashlib / struct / json /
array / os），无需安装任何第三方包。

对外接口
--------
    read_veil_png(path) -> PngImage         解析 PNG（8-bit、非隔行）+ veil 元数据
    prng(seed) -> PRNG                      契约 4.1 的确定性随机源
    seq_for(mode,w,h,block,seed) -> [dest]  契约 4.2-4.5，返回 T 每一步的置换数组
    seal(rgba,w,h,...) -> bytes             正向：置乱 -> 加密 -> 打包 PNG
    unseal(path,password) -> Unsealed       逆向：解密 -> 逆置换 -> RGBA
    encode_png(...) / write_png(...)        PNG 写出（RGBA8）

置换数组的语义（全文统一，来自契约 4.0）
----------------------------------------
    dest[i] = j   表示   dst[j] = src[i]
加密：out[dest[i]] = in[i]
解密：out[i] = in[dest[i]]
（注意：解密用的仍是同一个 dest 数组，不是它的逆；这正是契约 `out[i]=in[seq[i]]` 的含义。）

歧义处理
--------
契约里几处存在多种读法的地方，本实现把读法做成 `Variants` 开关，默认取
「最贴近字面 + 与 4.0 通用公式自洽」的那一种，详见 verify/REPORT.md。
"""

from __future__ import annotations

import hashlib
import json
import os
import struct
import zlib
from dataclasses import dataclass, field, replace

__all__ = [
    "VeilError", "NotVeilError", "PasswordError",
    "PRNG", "prng",
    "PngImage", "Unsealed",
    "read_veil_png", "read_png", "encode_png", "write_png",
    "seq_for", "build_dest", "seal", "unseal",
    "derive_key", "xor_keystream", "Variants", "MODES",
]

MODES = ("pixel", "hilbert", "morton", "block", "combo")

# 契约 4.2：T（加密按顺序应用，解密逆序逆应用）
T_ORDER = {
    "pixel": ("pixel",),
    "hilbert": ("hilbert",),
    "morton": ("morton",),
    "block": ("block",),
    "combo": ("block", "pixel"),
}


# --------------------------------------------------------------------------- #
# 错误类型
# --------------------------------------------------------------------------- #
class VeilError(Exception):
    """格式 / 参数错误。"""


class NotVeilError(VeilError):
    """PNG 里没有 keyword=veil 的 tEXt 元数据。"""


class PasswordError(VeilError):
    """密码校验位不匹配（契约 2：'密码不正确'）。"""


# --------------------------------------------------------------------------- #
# 歧义开关（默认值 = 本实现的选择；crosscheck 会用它们做差异诊断）
# --------------------------------------------------------------------------- #
@dataclass(frozen=True)
class Variants:
    # 4.4 同一句里 `seq[L[k]] = k` 与 `dst[idx(L[k])] = src[k]` 互相矛盾：
    #   "L_indexed" -> dest[L[k]] = k   （默认；加密 dst[k] = src[L[k]]）
    #   "k_indexed" -> dest[k]   = L[k] （加密 dst[L[k]] = src[k]）
    curve_reading: str = "L_indexed"
    # 4.5 `key=(bw,bh)` 与「组按 (bh,bw) 升序处理」矛盾：
    #   "bh_bw" -> 先 bh 后 bw（默认，按“升序处理”那句）
    #   "bw_bh" -> 先 bw 后 bh（按 key 的字段顺序）
    group_sort: str = "bh_bw"
    # 4.5 rot/flip 在“列表顺序”取，但“列表”可指乱序后的 perm，也可指排序成员顺序：
    #   "sorted"   -> rot[s]/flip[s] 属于排序成员 s（默认；与映射式里同一个“序号”）
    #   "permuted" -> rot/flip 跟着 perm[j] 走（属性挂在目标块上）
    rot_index: str = "sorted"
    # 4.1 每个 seal 一个 PRNG（默认，combo 中 block 先消耗、pixel 接着用），
    # 还是每个变换各起一个 k=0 的 PRNG。
    prng_scope: str = "shared"
    # 4.5 没有明说单成员组是否仍要抽 rot/flip。默认按“每组内依次”照抽；
    # "skip" 是另一种很自然的实现（组里只有 1 块就跳过），会让 PRNG 流错位。
    singleton_draws: str = "always"


# --------------------------------------------------------------------------- #
# PNG 解析 / 写出
# --------------------------------------------------------------------------- #
PNG_SIG = b"\x89PNG\r\n\x1a\n"
_CHANNELS = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}   # color type -> 通道数


def _paeth(a: int, b: int, c: int) -> int:
    """PNG 规范 Paeth 预测器。"""
    p = a + b - c
    pa = abs(p - a)
    pb = abs(p - b)
    pc = abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    if pb <= pc:
        return b
    return c


def _unfilter(raw: bytes, width: int, height: int, bpp: int) -> bytes:
    """按行反滤波（filter 0..4），返回去掉 filter 字节后的扫描行数据。"""
    stride = width * bpp
    need = height * (stride + 1)
    if len(raw) < need:
        raise VeilError(f"IDAT 解压后长度不足：{len(raw)} < {need}")
    out = bytearray(height * stride)
    prev = bytearray(stride)
    pos = 0
    for y in range(height):
        ft = raw[pos]
        pos += 1
        line = bytearray(raw[pos:pos + stride])
        pos += stride
        if ft == 0:
            pass
        elif ft == 1:  # Sub
            for i in range(bpp, stride):
                line[i] = (line[i] + line[i - bpp]) & 0xFF
        elif ft == 2:  # Up
            for i in range(stride):
                line[i] = (line[i] + prev[i]) & 0xFF
        elif ft == 3:  # Average
            for i in range(stride):
                a = line[i - bpp] if i >= bpp else 0
                line[i] = (line[i] + ((a + prev[i]) >> 1)) & 0xFF
        elif ft == 4:  # Paeth
            for i in range(stride):
                a = line[i - bpp] if i >= bpp else 0
                c = prev[i - bpp] if i >= bpp else 0
                line[i] = (line[i] + _paeth(a, prev[i], c)) & 0xFF
        else:
            raise VeilError(f"第 {y} 行 filter 类型非法：{ft}")
        out[y * stride:(y + 1) * stride] = line
        prev = line
    return bytes(out)


@dataclass
class PngImage:
    width: int
    height: int
    rgba: bytes
    color_type: int = 6
    bit_depth: int = 8
    texts: dict = field(default_factory=dict)

    @property
    def veil(self):
        """keyword == 'veil' 的元数据 dict（已 JSON 解析），没有则 None。"""
        raw = self.texts.get("veil")
        if raw is None:
            return None
        if isinstance(raw, dict):
            return raw
        try:
            return json.loads(raw)
        except Exception as exc:  # noqa: BLE001
            raise VeilError(f"veil 元数据不是合法 JSON：{exc!r}") from exc


def read_png(path_or_bytes):
    """解析 PNG，返回 PngImage（统一转 RGBA8）。

    支持：bit depth 8、非隔行、color type 0/2/3/4/6。
    """
    if isinstance(path_or_bytes, (bytes, bytearray, memoryview)):
        data = bytes(path_or_bytes)
    else:
        with open(os.fspath(path_or_bytes), "rb") as fh:
            data = fh.read()

    if len(data) < 8 or data[:8] != PNG_SIG:
        raise VeilError("不是 PNG 文件（签名不匹配）")

    pos = 8
    w = h = bd = ct = None
    idat = bytearray()
    texts = {}
    plte = None
    trns = None

    while True:
        if pos + 8 > len(data):
            raise VeilError("PNG 提前结束（缺 IEND）")
        (ln,) = struct.unpack(">I", data[pos:pos + 4])
        typ = data[pos + 4:pos + 8]
        body = data[pos + 8:pos + 8 + ln]
        if len(body) != ln or pos + 12 + ln > len(data):
            raise VeilError(f"chunk {typ!r} 长度越界")
        (crc,) = struct.unpack(">I", data[pos + 8 + ln:pos + 12 + ln])
        calc = zlib.crc32(typ + body) & 0xFFFFFFFF
        if crc != calc:
            raise VeilError(f"chunk {typ.decode('latin-1')} CRC 错误：{crc:08x}!={calc:08x}")
        pos += 12 + ln

        if typ == b"IHDR":
            if ln != 13:
                raise VeilError("IHDR 长度错误")
            w, h, bd, ct, comp, filt, inter = struct.unpack(">IIBBBBB", body)
            if bd != 8:
                raise VeilError(f"只支持 8-bit，当前 bit depth={bd}")
            if inter != 0:
                raise VeilError("不支持隔行 PNG")
            if comp != 0 or filt != 0:
                raise VeilError("不支持的压缩/滤波方法")
            if ct not in _CHANNELS:
                raise VeilError(f"不支持的 color type={ct}")
        elif typ == b"tEXt":
            k, _, v = body.partition(b"\x00")
            texts[k.decode("latin-1")] = v.decode("latin-1")
        elif typ == b"PLTE":
            plte = body
        elif typ == b"tRNS":
            trns = body
        elif typ == b"IDAT":
            idat += body
        elif typ == b"IEND":
            break
        # 其它辅助 chunk 一律跳过

    if w is None:
        raise VeilError("缺 IHDR")

    raw = zlib.decompress(bytes(idat))
    bpp = _CHANNELS[ct]
    planes = _unfilter(raw, w, h, bpp)

    # 统一转 RGBA8
    n = w * h
    if ct == 6:
        rgba = planes
    elif ct == 2:
        rgba = bytearray(n * 4)
        rgba[0::4] = planes[0::3]
        rgba[1::4] = planes[1::3]
        rgba[2::4] = planes[2::3]
        rgba[3::4] = b"\xff" * n
        rgba = bytes(rgba)
    elif ct == 0:
        rgba = bytearray(n * 4)
        rgba[0::4] = planes
        rgba[1::4] = planes
        rgba[2::4] = planes
        rgba[3::4] = b"\xff" * n
        rgba = bytes(rgba)
    elif ct == 4:
        rgba = bytearray(n * 4)
        rgba[0::4] = planes[0::2]
        rgba[1::4] = planes[0::2]
        rgba[2::4] = planes[0::2]
        rgba[3::4] = planes[1::2]
        rgba = bytes(rgba)
    else:  # ct == 3
        if plte is None:
            raise VeilError("调色板 PNG 缺 PLTE")
        pal = [(plte[i], plte[i + 1], plte[i + 2]) for i in range(0, len(plte), 3)]
        alpha = trns if trns else b""
        rgba = bytearray(n * 4)
        for i, idx in enumerate(planes):
            if idx >= len(pal):
                raise VeilError(f"调色板索引越界：{idx}")
            r, g, b = pal[idx]
            rgba[4 * i] = r
            rgba[4 * i + 1] = g
            rgba[4 * i + 2] = b
            rgba[4 * i + 3] = alpha[idx] if idx < len(alpha) else 255
        rgba = bytes(rgba)

    return PngImage(w, h, rgba, ct, bd, texts)


def read_veil_png(path):
    """读 PNG + veil 元数据。没有元数据时 .veil 为 None。"""
    return read_png(path)


def _chunk(typ: bytes, body: bytes) -> bytes:
    return (struct.pack(">I", len(body)) + typ + body +
            struct.pack(">I", zlib.crc32(typ + body) & 0xFFFFFFFF))


def _filter_rows(data: bytes, width: int, height: int, ftype: int, bpp: int = 4) -> bytes:
    """正向滤波（0..4），bpp = 每像素字节数（RGBA=4，RGB=3）。"""
    stride = width * bpp
    out = bytearray()
    prev = bytearray(stride)
    for y in range(height):
        line = data[y * stride:(y + 1) * stride]
        f = bytearray(stride)
        for i in range(stride):
            a = line[i - bpp] if i >= bpp else 0
            b = prev[i]
            c = prev[i - bpp] if i >= bpp else 0
            if ftype == 0:
                pred = 0
            elif ftype == 1:
                pred = a
            elif ftype == 2:
                pred = b
            elif ftype == 3:
                pred = (a + b) >> 1
            elif ftype == 4:
                pred = _paeth(a, b, c)
            else:
                raise VeilError(f"filter type 非法：{ftype}")
            f[i] = (line[i] - pred) & 0xFF
        out.append(ftype)
        out += f
        prev = line
    return bytes(out)


def encode_png(width: int, height: int, rgba: bytes, text: dict | None = None,
               filter_type: int = 0, color_type: int = 6) -> bytes:
    """把 RGBA8 打成 PNG。

    color_type=6 -> RGBA8（原样）
    color_type=2 -> RGB8（要求 alpha 全 255，写出去丢掉 alpha）
    契约 §3：完全不透明写 type 2，含透明度写 type 6。
    """
    if len(rgba) != width * height * 4:
        raise VeilError(f"像素长度不符：{len(rgba)} != {width*height*4}")
    if not (0 <= filter_type <= 4):
        raise VeilError("filter_type 只能是 0..4")
    n = width * height
    if color_type == 2:
        if rgba[3::4].count(255) != n:
            raise VeilError("color_type=2 要求 alpha 全 255")
        planes = bytearray(n * 3)
        planes[0::3] = rgba[0::4]
        planes[1::3] = rgba[1::4]
        planes[2::3] = rgba[2::4]
        planes = bytes(planes)
        bpp = 3
    elif color_type == 6:
        planes = rgba
        bpp = 4
    else:
        raise VeilError("只支持 color_type 2 / 6")

    ihdr = struct.pack(">IIBBBBB", width, height, 8, color_type, 0, 0, 0)
    out = bytearray(PNG_SIG)
    out += _chunk(b"IHDR", ihdr)
    if text:
        for k, v in text.items():
            kb = k.encode("latin-1")
            vb = v.encode("latin-1")
            out += _chunk(b"tEXt", kb + b"\x00" + vb)
    out += _chunk(b"IDAT", zlib.compress(
        _filter_rows(planes, width, height, filter_type, bpp), 9))
    out += _chunk(b"IEND", b"")
    return bytes(out)


def write_png(path, width: int, height: int, rgba: bytes,
              text: dict | None = None, filter_type: int = 0,
              color_type: int = 6) -> int:
    blob = encode_png(width, height, rgba, text=text, filter_type=filter_type,
                      color_type=color_type)
    with open(os.fspath(path), "wb") as fh:
        fh.write(blob)
    return len(blob)


# --------------------------------------------------------------------------- #
# 4.1 PRNG
# --------------------------------------------------------------------------- #
class PRNG:
    """bytes(k) = SHA256(seed || be64(k//32))[k%32]；next_u64 取连续 8 字节大端。"""

    __slots__ = ("seed", "k", "_idx", "_blk")

    def __init__(self, seed: bytes):
        seed = bytes(seed)
        if len(seed) != 16:
            raise VeilError(f"seed 必须是 16 字节，当前 {len(seed)}")
        self.seed = seed
        self.k = 0
        self._idx = -1
        self._blk = b""

    def _block(self) -> bytes:
        idx = self.k // 32
        if idx != self._idx:
            self._blk = hashlib.sha256(self.seed + struct.pack(">Q", idx)).digest()
            self._idx = idx
        return self._blk

    def byte(self) -> int:
        b = self._block()[self.k % 32]
        self.k += 1
        return b

    def next_u64(self) -> int:
        b = self._block()
        off = self.k % 32
        u = int.from_bytes(b[off:off + 8], "big")
        self.k += 8
        return u

    def next_below(self, n: int) -> int:
        # 契约 §6.8：n <= 1 直接返回 0，**不消耗**字节。
        if n <= 1:
            return 0
        # 契约 4.1：limit = 2^64 - (2^64 % n)，反复取直到 u < limit。
        limit = (1 << 64) - ((1 << 64) % n)
        while True:
            u = self.next_u64()
            if u < limit:
                return u % n


def prng(seed: bytes) -> PRNG:
    """契约 4.1 的 PRNG 工厂。"""
    return PRNG(seed)


# --------------------------------------------------------------------------- #
# 4.3 pixel
# --------------------------------------------------------------------------- #
def _shuffle(gen: PRNG, arr: list) -> None:
    """Fisher-Yates：for i = n-1 downto 1 { j = next_below(i+1); swap }。"""
    for i in range(len(arr) - 1, 0, -1):
        j = gen.next_below(i + 1)
        arr[i], arr[j] = arr[j], arr[i]


def _pixel_dest(n: int, gen: PRNG) -> list:
    dest = list(range(n))
    _shuffle(gen, dest)
    return dest


# --------------------------------------------------------------------------- #
# 4.4 hilbert / morton
# --------------------------------------------------------------------------- #
def _hilbert_d2xy(side: int, d: int):
    """附录 A 的 Hilbert d2xy（rot 用当前尺度 s，与伪代码一致）。"""
    x = y = 0
    t = d
    s = 1
    while s < side:
        rx = (t >> 1) & 1
        ry = (t ^ rx) & 1
        if ry == 0:
            if rx == 1:
                x = s - 1 - x
                y = s - 1 - y
            x, y = y, x
        x += s * rx
        y += s * ry
        t >>= 2
        s <<= 1
    return x, y


def _morton_d2xy(side: int, d: int):
    """附录 A 的 Z 序 d2xy。"""
    x = y = 0
    i = 0
    s = 1
    while s < side:
        if d & (1 << (2 * i)):
            x |= 1 << i
        if d & (1 << (2 * i + 1)):
            y |= 1 << i
        i += 1
        s <<= 1
    return x, y


def curve_order(kind: str, w: int, h: int) -> list:
    """返回 L：曲线上落入图内的点，按出现顺序的线性下标（长度 = n）。"""
    side = 1
    m = max(w, h)
    while side < m:
        side <<= 1
    if side < 1:
        side = 1
    d2xy = _hilbert_d2xy if kind == "hilbert" else _morton_d2xy
    out = []
    total = side * side
    for d in range(total):
        x, y = d2xy(side, d)
        if x < w and y < h:
            out.append(y * w + x)
    if len(out) != w * h:
        raise VeilError(f"{kind}: 过滤后长度 {len(out)} != n={w*h}（S={side}）")
    return out


def _curve_dest(kind: str, w: int, h: int, variants: Variants) -> list:
    n = w * h
    L = curve_order(kind, w, h)
    dest = [0] * n
    if variants.curve_reading == "L_indexed":
        # 契约 4.4 第一句：seq[L[k]] = k  =>  dst[k] = src[L[k]]
        for k, idx in enumerate(L):
            dest[idx] = k
    elif variants.curve_reading == "k_indexed":
        # 同句后半：dst[L[k]] = src[k]  =>  dest[k] = L[k]
        for k, idx in enumerate(L):
            dest[k] = idx
    else:
        raise VeilError(f"未知 curve_reading={variants.curve_reading}")
    return dest


# --------------------------------------------------------------------------- #
# 4.5 block
# --------------------------------------------------------------------------- #
def _clamp(v, lo, hi):
    return max(lo, min(hi, int(v)))


def _block_dest(w: int, h: int, block: int, gen: PRNG, variants: Variants) -> list:
    B = _clamp(block, 2, 256)
    bx = (w + B - 1) // B
    by = (h + B - 1) // B

    groups = {}
    for r in range(by):
        for c in range(bx):
            bw = min(B, w - c * B)
            bh = min(B, h - r * B)
            groups.setdefault((bw, bh), []).append((r, c, r * bx + c))

    if variants.group_sort == "bh_bw":
        keys = sorted(groups, key=lambda k: (k[1], k[0]))
    elif variants.group_sort == "bw_bh":
        keys = sorted(groups, key=lambda k: (k[0], k[1]))
    else:
        raise VeilError(f"未知 group_sort={variants.group_sort}")

    dest = [0] * (w * h)
    for key in keys:
        bw, bh = key
        members = sorted(groups[key], key=lambda t: t[2])   # 成员按 id 升序
        ids = [m[2] for m in members]
        perm = ids[:]
        _shuffle(gen, perm)                                  # 1) Fisher-Yates
        cnt = len(members)
        square = (bw == bh)
        skip_single = (variants.singleton_draws == "skip" and cnt == 1)
        if skip_single:
            rots, flips = [0], [0]
        else:
            # 2) rot
            rots = [gen.next_below(4) if square else 2 * gen.next_below(2)
                    for _ in range(cnt)]
            # 3) flip
            flips = [gen.next_below(2) for _ in range(cnt)]
        if variants.rot_index == "permuted":
            where = {bid: j for j, bid in enumerate(perm)}
            rots = [rots[where[bid]] for bid in ids]
            flips = [flips[where[bid]] for bid in ids]
        elif variants.rot_index != "sorted":
            raise VeilError(f"未知 rot_index={variants.rot_index}")

        for s, (r, c, _bid) in enumerate(members):
            dr, dc = divmod(perm[s], bx)
            rot = rots[s]
            flip = flips[s]
            if rot in (1, 3) and not square:
                raise VeilError("非方形块出现 90/270 度旋转，规范不允许")
            for lv in range(bh):
                base_src = (r * B + lv) * w + c * B
                for lu in range(bw):
                    u, v = lu, lv
                    if flip == 1:
                        u = bw - 1 - u
                    if rot == 1:
                        u, v = v, bh - 1 - u
                    elif rot == 2:
                        u, v = bw - 1 - u, bh - 1 - v
                    elif rot == 3:
                        u, v = bw - 1 - v, u
                    dest[base_src + lu] = (dr * B + v) * w + (dc * B + u)
    return dest


# --------------------------------------------------------------------------- #
# 4.2 / 4.6 组合
# --------------------------------------------------------------------------- #
def build_dest(mode: str, w: int, h: int, block: int, seed: bytes,
               variants: Variants | None = None) -> list:
    """返回 T 中每一步的 dest 数组（顺序 = 加密应用顺序）。"""
    v = variants or Variants()
    if mode not in T_ORDER:
        raise VeilError(f"未知 mode={mode!r}，应为 {MODES}")
    gen = PRNG(seed)
    out = []
    for step in T_ORDER[mode]:
        if v.prng_scope == "per_transform":
            gen = PRNG(seed)
        if step == "pixel":
            out.append(_pixel_dest(w * h, gen))
        elif step in ("hilbert", "morton"):
            out.append(_curve_dest(step, w, h, v))
        else:
            out.append(_block_dest(w, h, block, gen, v))
    return out


def seq_for(mode: str, w: int, h: int, block: int = 16,
            seed: bytes = b"\x00" * 16, variants: Variants | None = None) -> list:
    """契约 4.2-4.5 的置换序列。

    返回列表，长度 = len(T[mode])：pixel/hilbert/morton 只有一个元素（完整 seq），
    block 一个，combo 两个（[block, pixel]）。
    """
    return build_dest(mode, w, h, block, seed, variants)


def _apply_dest(buf: bytes, dest: list) -> bytes:
    """加密一步：out[dest[i]] = in[i]。"""
    out = bytearray(len(buf))
    for i, j in enumerate(dest):
        out[4 * j:4 * j + 4] = buf[4 * i:4 * i + 4]
    return bytes(out)


def _unapply_dest(buf: bytes, dest: list) -> bytes:
    """解密一步：out[i] = in[dest[i]]。"""
    out = bytearray(len(buf))
    for i, j in enumerate(dest):
        out[4 * i:4 * i + 4] = buf[4 * j:4 * j + 4]
    return bytes(out)


def derive_key(password: str, salt: bytes, iters: int = 100000) -> bytes:
    """契约 4.6：PBKDF2-HMAC-SHA256(password_utf8, salt, iters, 32)。"""
    return hashlib.pbkdf2_hmac("sha256", password.encode("utf-8"), salt,
                               int(iters), 32)


# alpha 不参与 XOR（契约 §4.6）：32 字节块（=8 像素）内每 4 字节的第 4 个保持原值。
_ALPHA_MASK = bytes(0 if i % 4 == 3 else 0xFF for i in range(32))


def xor_keystream(data: bytes, key: bytes, nonce: bytes,
                  skip_alpha: bool = True) -> bytes:
    """契约 4.6：c[j] = p[j] XOR ks[j]；j % 4 == 3（alpha）不改。

    ks 是全长的连续字节流，索引一律按 RGBA 的 j 计算；alpha 位置照样占用
    ks 的下标，只是不与明文异或。
    """
    if len(nonce) != 8:
        raise VeilError(f"nonce 必须是 8 字节，当前 {len(nonce)}")
    out = bytearray(len(data))
    for off in range(0, len(data), 32):
        blk = hashlib.sha256(key + nonce + struct.pack(">Q", off // 32)).digest()
        chunk = data[off:off + 32]
        m = len(chunk)
        ks = int.from_bytes(blk[:m], "big")
        if skip_alpha:
            ks &= int.from_bytes(_ALPHA_MASK[:m], "big")
        out[off:off + m] = (int.from_bytes(chunk, "big") ^ ks).to_bytes(m, "big")
    return bytes(out)


def _meta_json(meta: dict) -> str:
    # 契约 3 的字段顺序；紧凑 ASCII。
    keys = ["v", "w", "h", "mode", "block", "seed", "enc", "salt", "iters", "nonce", "chk"]
    ordered = {k: meta[k] for k in keys if k in meta}
    for k, val in meta.items():
        if k not in ordered:
            ordered[k] = val
    return json.dumps(ordered, separators=(",", ":"), ensure_ascii=True)


def seal(rgba: bytes, w: int, h: int, mode: str = "combo", block: int = 16,
         password: str = "", *, seed: bytes | None = None,
         salt: bytes | None = None, nonce: bytes | None = None,
         iters: int = 100000, variants: Variants | None = None,
         filter_type: int = 0) -> bytes:
    """正向：置乱 -> (可选) 加密 -> 打包成 PNG 字节。"""
    if len(rgba) != w * h * 4:
        raise VeilError(f"像素长度不符：{len(rgba)} != {w*h*4}")
    if mode not in T_ORDER:
        raise VeilError(f"未知 mode={mode!r}")
    B = _clamp(block, 2, 256)
    seed = seed if seed is not None else os.urandom(16)
    if len(seed) != 16:
        raise VeilError("seed 必须 16 字节")

    dests = build_dest(mode, w, h, B, seed, variants)
    buf = bytes(rgba)
    for dest in dests:
        buf = _apply_dest(buf, dest)

    meta = {"v": 1, "w": w, "h": h, "mode": mode, "block": B,
            "seed": seed.hex()}
    if password:
        salt = salt if salt is not None else os.urandom(16)
        nonce = nonce if nonce is not None else os.urandom(8)
        if len(salt) != 16 or len(nonce) != 8:
            raise VeilError("salt 16 字节 / nonce 8 字节")
        key = derive_key(password, salt, iters)
        meta.update({"enc": "sctr", "salt": salt.hex(), "iters": int(iters),
                     "nonce": nonce.hex(),
                     "chk": hashlib.sha256(buf[:8]).digest()[:8].hex()})
        buf = xor_keystream(buf, key, nonce, skip_alpha=True)
    else:
        meta["enc"] = "none"

    # 契约 §3：完全不透明写 color type 2，含透明度写 color type 6。
    opaque = (w * h > 0) and (buf[3::4].count(255) == w * h)
    ct = 2 if opaque else 6
    return encode_png(w, h, buf, text={"veil": _meta_json(meta)},
                      filter_type=filter_type, color_type=ct)


# --------------------------------------------------------------------------- #
# 解密 / 逆向
# --------------------------------------------------------------------------- #
@dataclass
class Unsealed:
    width: int
    height: int
    rgba: bytes
    meta: dict

    def __bytes__(self):
        return self.rgba

    def __len__(self):
        return len(self.rgba)

    def __iter__(self):
        # 允许 `rgba, meta = unseal(...)`
        yield self.rgba
        yield self.meta

    def save(self, path, filter_type: int = 0) -> int:
        return write_png(path, self.width, self.height, self.rgba,
                         filter_type=filter_type)


def _check_meta(meta: dict) -> None:
    if meta.get("v") != 1:
        raise VeilError(f"不支持的元数据版本 v={meta.get('v')!r}")
    for k in ("w", "h", "mode", "seed"):
        if k not in meta:
            raise VeilError(f"元数据缺字段 {k}")


def unseal(png_path, password: str = "",
           variants: Variants | None = None) -> Unsealed:
    """解密 + 逆置换，返回还原后的 RGBA。"""
    img = read_veil_png(png_path)
    meta = img.veil
    if meta is None:
        raise NotVeilError("这不是 ImageVeil 混淆图")
    _check_meta(meta)

    w, h = img.width, img.height
    if int(meta["w"]) != w or int(meta["h"]) != h:
        # 契约 §6.10：不一致视为文件损坏，不以任一为准继续解。
        raise VeilError(
            f"元数据 w/h 与 IHDR 不一致：{meta['w']}x{meta['h']} vs {w}x{h}")

    buf = img.rgba
    if meta.get("enc") == "sctr":
        try:
            salt = bytes.fromhex(meta["salt"])
            nonce = bytes.fromhex(meta["nonce"])
            chk = bytes.fromhex(meta["chk"])
        except (KeyError, ValueError) as exc:
            raise VeilError(f"加密元数据不完整：{exc!r}") from exc
        iters = int(meta.get("iters", 100000))
        key = derive_key(password, salt, iters)
        plain = xor_keystream(buf, key, nonce, skip_alpha=True)
        # 契约 §3：chk = 置乱后、加密前 RGBA 前 8 字节的 SHA256 前 8 字节。
        # 兼容旧格式（4 字节 chk）：按 chk 长度决定校验宽度。
        if len(chk) == 8:
            ok = hashlib.sha256(plain[:8]).digest()[:8] == chk
        elif len(chk) == 4:
            ok = hashlib.sha256(plain[:4]).digest()[:4] == chk
        else:
            raise VeilError(f"chk 长度非法：{len(chk)} 字节")
        if not ok:
            raise PasswordError("密码不正确")
        buf = plain
    elif meta.get("enc") not in (None, "none"):
        raise VeilError(f"未知 enc={meta.get('enc')!r}")

    dests = build_dest(meta["mode"], w, h, int(meta.get("block", 16)),
                       bytes.fromhex(meta["seed"]), variants)
    for dest in reversed(dests):
        buf = _unapply_dest(buf, dest)

    return Unsealed(w, h, buf, meta)


# --------------------------------------------------------------------------- #
# 便利函数
# --------------------------------------------------------------------------- #
def with_variants(**kw) -> Variants:
    return replace(Variants(), **kw)
