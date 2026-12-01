# ImageVeil 文件格式与算法规范 v2

> 这份文档是**产物格式的唯一事实**：只要按它实现，任何语言写的解码器都能还原 ImageVeil 混淆图。
> Rust 实现（`src/veil.rs`）与独立 Python 实现（`verify/veilpy.py`）都以此为据，两者逐像素一致。

## 1. 加工流程

```
原图（JPG/PNG/WebP/BMP/GIF 首帧）
  → 解码成 RGBA8
  → 按 mode 做可逆像素置换            （让人眼看不到内容）
  → [可选] 用密码派生密钥做流加密      （让别人即使知道算法也看不到）
  → 写回 PNG，参数塞进 tEXt            （产物是合法 PNG）
```

还原是把上面倒过来：读 tEXt → 解密钥流 → 校验 → 逆置换 → 写 PNG。

## 2. 产物格式

产物是**合法 PNG**，尺寸与原图相同：

- 色彩类型：原图完全不透明时写 color type 2（RGB8），含透明度时写 color type 6（RGBA8）；解码方两者都要支持。
- 8-bit、非隔行。
- 参数写在 `tEXt` 块，keyword 固定为 `veil`，值是紧凑 ASCII JSON：

```json
{"v":1,"w":W,"h":H,"mode":"combo","block":16,"seed":"<32hex=16字节>",
 "enc":"sctr","salt":"<32hex>","iters":100000,"nonce":"<16hex=8字节>","chk":"<16hex=8字节>"}
```

| 字段 | 含义 |
|---|---|
| `v` | 格式版本，当前 `1` |
| `w`,`h` | 原图像素尺寸，必须与 IHDR 完全一致，不一致视为文件损坏 |
| `mode` | `hilbert` / `morton` / `block` / `pixel` / `combo` |
| `block` | 方块边长，**存 clamp 后**的值（2..256） |
| `seed` | 16 字节，决定置换结果 |
| `enc` | `none` 或 `sctr` |
| `salt`/`iters`/`nonce` | 仅 `sctr` 有 |
| `chk` | 仅 `sctr` 有，密码校验位 |

只认 `tEXt`，不解析 `zTXt`/`iTXt`。没有 `veil` 元数据的 PNG 一律报「这不是 ImageVeil 混淆图」。

## 3. 像素置换

统一 RGBA8（4 通道，行优先），`n = w*h`，`i = y*w + x`。
置换表示：**加密 `dst[seq[i]] = src[i]`**，解密 `out[i] = in[seq[i]]`。

### 3.1 确定性随机源

- `seed`：16 字节。
- `bytes(k)`：`SHA256(seed || be64(k / 32))` 的第 `k % 32` 字节。
- `next_u64()`：连续取 8 字节组成大端 u64。
- `next_below(n)`：`limit = 2^64 - (2^64 % n)`；反复取 `u` 直到 `u < limit`，返回 `u % n`；`n <= 1` 直接返回 0 且**不消耗字节**。
- 每次 seal 从 `k = 0` 开始。消耗顺序即下述调用顺序。

### 3.2 变换序列

| mode | 依次施加 |
|---|---|
| `pixel` | `pixel` |
| `hilbert` | `hilbert` |
| `morton` | `morton` |
| `block` | `block` |
| `combo` | `block` → `pixel`（共用同一条 PRNG 流） |

解密按相反顺序逐项求逆。

### 3.3 pixel

`seq[i] = i`，再 Fisher-Yates：`for i = n-1 downto 1 { j = next_below(i+1); swap(seq[i], seq[j]) }`。

### 3.4 hilbert / morton

- `S = 2^ceil(log2(max(w,h)))`，至少 1。
- `d` 从 `0..S*S-1` 依次求曲线坐标 `(x,y)`（见附录），保留 `x<w && y<h`，得到列表 `L`（长度必须等于 `n`）。
- `seq[L[k]] = k` —— 曲线第 k 个点接收按行序的第 k 个源像素。

### 3.5 block

- `B = clamp(block,2,256)`；`bx = ceil(w/B)`、`by = ceil(h/B)`；块 `id = r*bx + c`。
- 分组：`key = (bh,bw)`，组按 `(bh,bw)` 升序处理；组内成员按 `id` 升序。
- 每组内依次（**单成员组也要抽**，否则 PRNG 错位）：
  1. Fisher-Yates 打乱成员列表（`perm`）。
  2. 每个成员取 `rot`：`bw == bh` 时 `next_below(4)`，否则 `2 * next_below(2)`。
  3. 每个成员取 `flip = next_below(2)`（1 = 水平翻转）。
- 坐标映射（加密）：源块内 `(u,v)`
  - `flip == 1` → `u = bw-1-u`
  - `rot == 1`（顺时针 90°）→ `(u,v) = (v, bh-1-u)`；`rot == 2` → `(bw-1-u, bh-1-v)`；`rot == 3`（逆时针 90°）→ `(bw-1-v, u)`
  - 目标块 `id' = perm[源块在组内序号]`，写到 `dst[(r'*B+v)*w + (c'*B+u)]`
- 解密：先按 `perm` 逆映射回源块，再逆 `rot`（`1↔3`、`2↔2`）、逆 `flip`。推荐构造 `(u,v) → 目标下标` 的表再求逆，别手写逆公式。

### 3.6 加密层（enc = `sctr`）

- `key = PBKDF2-HMAC-SHA256(password_utf8, salt, 100000, 32字节)`
- `ks_block(i) = SHA256(key || nonce || be64(i))`，串成连续字节流 `ks`
- **只加密 RGB，跳过 alpha**：对整段 RGBA 字节流按下标 `j`，`j % 4 != 3` 时 `c[j] = p[j] XOR ks[j]`，`j % 4 == 3` 保持原值。
  （alpha 也 XOR 会让产物变成半透明噪声，普通看图软件的白底上几乎看不见东西。）
- 施加在**置乱之后**；还原时先解密、再用 `chk` 验密码、最后逆置换。
- `chk` = 置乱后、加密前 RGBA 前 8 字节的 SHA256 前 8 字节。只有 64 bit，仅用于提示「密码不正确」，不构成完整性保护。

## 附录：曲线坐标

```text
rot(n, x, y, rx, ry):
  if ry == 0:
     if rx == 1: x = n-1-x; y = n-1-y
     swap(x, y)

hilbert_d2xy(n, d):
  x = 0; y = 0; t = d; s = 1
  while s < n:
     rx = (t >> 1) & 1; ry = (t ^ rx) & 1
     rot(s, x, y, rx, ry); x += s*rx; y += s*ry
     t >>= 2; s <<= 1
  return (x, y)

morton_d2xy(n, d):
  x = 0; y = 0; i = 0; s = 1
  while s < n:
     if d & (1 << (2*i)):     x |= 1 << i
     if d & (1 << (2*i + 1)): y |= 1 << i
     i += 1; s <<= 1
  return (x, y)
```

## 验证

- `imageveil.exe --selftest <目录>` 跑内置往返测试（5 方式 × 有无密码，逐像素比对）。
- `verify/crosscheck.py` 是**不共享代码**的独立实现，只依据本文档还原 Rust 产物；两边逐字节一致。
