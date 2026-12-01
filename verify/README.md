# verify/ —— ImageVeil 独立验证

不共享 Rust 代码，只按 `../CONTRACT.md` 第 3、4 节重写的 Python 参考实现 + 交叉验证。
纯标准库，无需 `pip install`。

## 跑什么

```bash
# 1) 自测：157 项，约 3–11 秒
python verify/selftest.py

# 2) 金标向量（给 Rust 侧做 conformance test）
python verify/golden.py            # -> verify/golden_vectors.json

# 3) 对 Rust 真样本做交叉验证
python verify/crosscheck.py        # 默认扫 verify/samples/
python verify/crosscheck.py --dir 某目录 -v
```

`crosscheck.py` 在 FAIL 时会自动做变体诊断（把契约里的歧义读法逐种试一遍），
直接告诉你 Rust 那边用的是哪种读法，例如：

```
269 个像素不同（1076 字节）；变体命中：{'curve_reading': 'k_indexed'}
```

## 样本三件套

放到 `verify/samples/`：

```
<stem>.veil.png       Rust /api/seal 的产物
<stem>.veil.json      {"mode":"combo","block":16,"password":""}
<stem>.veil.src.png   原图（8-bit PNG，RGBA/RGB/灰度都可）
```

也接受不带 `.veil` 中缀的命名（`<stem>.json` / `<stem>.src.png`）。

## 文件

| 文件 | 说明 |
|---|---|
| `veilpy.py` | 独立实现（PNG 读写、PRNG、5 种 mode、PBKDF2+XOR、seal/unseal） |
| `selftest.py` | 自测矩阵 + PNG filter + GDI+ 独立 oracle |
| `crosscheck.py` | 真样本比对 + 歧义变体诊断 |
| `golden.py` / `golden_vectors.json` | 逐步 digest 金标向量 |
| `fixtures/` | GDI+ 生成的 PNG 解码 oracle |
| `samples_demo/` | crosscheck 管线自证样本（Python 自己生成的，不是互操作证据，可删） |
| `REPORT.md` | 规范歧义审查报告（**先看这个**） |

## veilpy 的默认读法（歧义开关）

```python
V.with_variants(curve_reading="L_indexed",   # 4.4: dst[k]=src[L[k]]
                group_sort="bh_bw",          # 4.5: 组按 (bh,bw) 升序
                rot_index="sorted",          # 4.5: rot/flip 属于源块
                prng_scope="shared",         # 4.6: combo 共用一条 PRNG
                singleton_draws="always")    # 4.5: 单成员组也抽 rot/flip
```

每一项的另一种读法、实测发散量、以及是否会导致还原失败，见 `REPORT.md`。
