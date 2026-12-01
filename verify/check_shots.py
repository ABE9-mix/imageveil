#!/usr/bin/env python3
"""截图验收：对照 docs/DESIGN.md 检查配色（ACC-20）与基本完整性（ACC-24）。

用法： python check_shots.py <截图1.png> [截图2.png ...]
退出码：0 全部通过，1 有问题。
"""
import sys
import zlib
import struct


def read_png(path):
    data = open(path, "rb").read()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", "not png"
    pos, idat, w, h, ctype, bit, interlace = 8, b"", 0, 0, 0, 0, 0
    while pos < len(data):
        (ln,) = struct.unpack(">I", data[pos:pos + 4])
        typ = data[pos + 4:pos + 8]
        body = data[pos + 8:pos + 8 + ln]
        pos += 12 + ln
        if typ == b"IHDR":
            w, h, bit, ctype, _c, _f, interlace = struct.unpack(">IIBBBBB", body)
        elif typ == b"IDAT":
            idat += body
        elif typ == b"IEND":
            break
    raw = zlib.decompress(idat)
    ch = {0: 1, 2: 3, 4: 2, 6: 4}[ctype]
    stride = w * ch
    prev = bytearray(stride)
    out = bytearray()
    p = 0
    for _y in range(h):
        ft = raw[p]
        p += 1
        line = bytearray(raw[p:p + stride])
        p += stride
        if ft == 1:
            for i in range(ch, stride):
                line[i] = (line[i] + line[i - ch]) & 0xFF
        elif ft == 2:
            for i in range(stride):
                line[i] = (line[i] + prev[i]) & 0xFF
        elif ft == 3:
            for i in range(stride):
                left = line[i - ch] if i >= ch else 0
                line[i] = (line[i] + ((left + prev[i]) >> 1)) & 0xFF
        elif ft == 4:
            for i in range(stride):
                a = line[i - ch] if i >= ch else 0
                b = prev[i]
                c = prev[i - ch] if i >= ch else 0
                pa, pb, pc = abs(b - c), abs(a - c), abs(a + b - 2 * c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                line[i] = (line[i] + pr) & 0xFF
        prev = line
        if ch == 4:
            out += line
        else:
            for x in range(w):
                px = line[x * ch:(x + 1) * ch]
                if ch == 3:
                    out += px + b"\xff"
                elif ch == 1:
                    out += bytes([px[0]] * 3) + b"\xff"
    return w, h, bytes(out)


def near(px, target, tol=6):
    return all(abs(px[i] - target[i]) <= tol for i in range(3))


BRAND = (0x00, 0x52, 0xd9)
BG_PAGE = (0xf3, 0xf3, 0xf3)
WHITE = (0xff, 0xff, 0xff)
BORDER = (0xe8, 0xe8, 0xe8)

# 白字 on 品牌蓝 ≈ 6.5:1；正文 #1a1a1a on 白 ≈ 15:1；次要 #666 on 白 ≈ 5.7:1
def luminance(c):
    def f(x):
        x = x / 255
        return x / 12.92 if x <= 0.03928 else ((x + 0.055) / 1.055) ** 2.4
    return 0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])


def contrast(a, b):
    la, lb = luminance(a), luminance(b)
    hi, lo = max(la, lb), min(la, lb)
    return (hi + 0.05) / (lo + 0.05)


def check(path):
    w, h, px = read_png(path)
    total = w * h
    counts = {"brand": 0, "page": 0, "white": 0, "border": 0}
    step = 1
    for i in range(0, total * 4, 4 * step):
        p = px[i:i + 3]
        if near(p, BRAND):
            counts["brand"] += 1
        elif near(p, BG_PAGE):
            counts["page"] += 1
        elif near(p, WHITE):
            counts["white"] += 1
        elif near(p, BORDER):
            counts["border"] += 1

    print(f"\n== {path}  ({w}x{h}) ==")
    ok = True

    def expect(name, cond, detail):
        nonlocal ok
        mark = "PASS" if cond else "FAIL"
        if not cond:
            ok = False
        print(f"  [{mark}] {name}: {detail}")

    expect("品牌蓝出现", counts["brand"] > 150, f"#0052d9 像素 {counts['brand']}")
    expect("页面底灰占比", counts["page"] / total > 0.05, f"#f3f3f3 {counts['page'] / total:.1%}")
    expect("白色容器占比", counts["white"] / total > 0.03, f"#ffffff {counts['white'] / total:.1%}")
    expect("分割线颜色出现", counts["border"] > 50, f"#e8e8e8 像素 {counts['border']}")
    print(f"  对比度：白字/品牌 {contrast((255,255,255), BRAND):.2f}:1  "
          f"正文/白 {contrast((0x1a,0x1a,0x1a),(255,255,255)):.1f}:1  "
          f"次要/白 {contrast((0x66,0x66,0x66),(255,255,255)):.2f}:1")
    return ok


if __name__ == "__main__":
    paths = sys.argv[1:]
    if not paths:
        print("用法: python check_shots.py <png> [...]")
        sys.exit(2)
    all_ok = all([check(p) for p in paths])
    print("\n" + ("全部通过" if all_ok else "存在问题"))
    sys.exit(0 if all_ok else 1)
