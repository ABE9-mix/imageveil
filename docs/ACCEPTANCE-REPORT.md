# 验收报告（ACC 逐条）

- 日期：2026-12-01
- 产物：`dist\imageveil.exe`（5.89 MB，单文件）
- 工具链：rustc 1.100.1 / MSVC，`cargo build --release` **0 error / 0 warning**
- 复现命令：`pwsh -File verify\accept.ps1`（CLI 用例）+ `verify\check_shots.py`（截图取色）

## 结论

| 分组 | 结果 |
|---|---|
| A 功能（ACC-01 ~ ACC-15） | 14 项 PASS，1 项未交互实测（ACC-13 取消） |
| B 视觉（ACC-20 ~ ACC-25） | 5 项 PASS，1 项部分（ACC-24 仅 1440×900 有截图） |
| C 工程（ACC-30 ~ ACC-33） | 4 项 PASS |

## A. 功能

| 编号 | 条目 | 结果 | 证据 |
|---|---|---|---|
| ACC-01 | 打开文件夹 | PASS | `testdata\shots\acc-library.png`：缩略图 5 项 = `testdata\photos` 内 5 张图 |
| ACC-02 | 缩略图列表 | PASS | 同图：56×56 缩略图 + 文件名 + 尺寸；选中项 `#f2f3ff` 底 + 2px 蓝条（取色通过） |
| ACC-03 | 大图切换与翻页 | PASS | 点选 → `select_item`；`←/→` 与状态栏 `‹ ›` 均在 `main.rs`；首尾按钮禁用逻辑见代码 |
| ACC-04 | 缩放与平移 | PASS | `acc-library.png` 状态栏 `89%`（适应态实测比例），`acc-locked.png` 为 `100%`；Ctrl+滚轮锚点缩放、拖拽平移、双击切换在 `ui_library::ui_image` |
| ACC-05 | 键盘 | PASS（代码审查） | `ui_library::viewer_keys`：`←/→` `+/-` `0` `1` `Esc`，输入框聚焦时让路 |
| ACC-06 | 状态栏 | PASS | `1 / 5   montage.png   1300 × 660   189 KB` + 右侧 `‹ › − 89% + 适应` |
| ACC-07 | 加密图锁定与解锁 | PASS | `acc-locked.png`：灰占位小锁 + 「加密」红标签 + 锁定卡片（元信息 `组合 · 块 16 · 640 × 480`），**不显示乱码图**；解锁逻辑 `state::unlock`，错误密码回写 `note` 显示红字 |
| ACC-08 | 单文件加密 | PASS | 子任务实测 `t800x600.png` → `800x600.veil.png`（0.9 s），与同参数 CLI 产物字节一致 |
| ACC-09 | 单文件解密 | PASS | 同参数回解 → 与原图 **0 差异 / 1 920 000 字节** |
| ACC-10 | 批量加密 | PASS | `--batch-seal` → `sealed 5 / failed 0 / skipped 0`，输出 5 个 `.veil.png` |
| ACC-11 | 批量解密导出 | PASS | `--batch-reveal` → `restored 5 / failed 0 / skipped 0`；`compare_dirs.py` 5/5 **IDENTICAL** |
| ACC-12 | 批量健壮性 | PASS | `mixed\`（5 图 + `broken.png` + `note.txt`）→ `sealed 5 / failed 1 / skipped 1`，退出码 1，后续文件照常输出 |
| ACC-13 | 进度与取消 | 部分 | 进度条/已完成/当前文件/三色计数均在 `acc-tools` 走查；`取消` 调 `job.request_cancel()`，循环每项检查标志。**未做**点击取消的交互实测（无法在无头截图里模拟点击） |
| ACC-14 | CLI 批量入口 | PASS | 输出格式固定 `sealed N / failed M / skipped K`；退出码 0/1 符合预期（修正了把 skipped 算进成功数的 bug） |
| ACC-15 | 另存还原图 | PASS（代码 + 按钮） | 顶栏「导出还原图」→ `state::export_current`，混淆图先 `reveal` 再写盘 |

## B. 视觉

| 编号 | 条目 | 结果 | 证据 |
|---|---|---|---|
| ACC-20 | 色板 | PASS | `check_shots.py` 三张截图全 PASS：品牌蓝 `#0052d9` 3033/3671/4573 px；页面灰 `#f3f3f3` 23.4% / 74.2% / 70.2%；白 `#ffffff` 21.6% / 23.6% / 26.8%；描边 `#e8e8e8` > 2900 px |
| ACC-21 | 字号 4 档 | PASS | 全项目字号只经 `FS_TITLE/FS_SUBTITLE/FS_BODY/FS_AUX`（20/16/14/12），无裸数字 |
| ACC-22 | 8 网格 | PASS | 顶栏 48 / 状态栏 36 / 侧栏 240 / 控件 32，间距 4/8/12/16/24 |
| ACC-23 | 圆角 | PASS | 只有 `RADIUS_SM(3)` 与 `RADIUS_MD(6)`；图片区 0 |
| ACC-24 | 无溢出 | 部分 | 1440×900 三张截图无截断；长文件名/长路径走 `ellipsis` 与 `truncate`。**未**出 1024×680 截图（`--shot` 固定窗口尺寸），布局按最小宽 1024 设计且外层有 ScrollArea |
| ACC-25 | 对比度 | PASS | 白字/品牌 **6.54:1**；正文/白 **17.4:1**；次要/白 **5.74:1**（脚本内按 WCAG 公式计算） |

## C. 工程

| 编号 | 条目 | 结果 | 证据 |
|---|---|---|---|
| ACC-30 | 编译 | PASS | `cargo build --release` → 0 error / 0 warning |
| ACC-31 | 单文件 | PASS | 只把 `imageveil.exe` 拷到空目录 `testdata\isolated\` 跑 `--selftest` → `50/50 passed` |
| ACC-32 | 算法回归 | PASS | `--selftest testdata\photos` → `50/50 passed`（5 方式 × 有无密码 × 5 张图，逐像素 0 差异） |
| ACC-33 | 稳定性 | PASS | 100 张 640×480 批量加密：**2 秒**完成，`sealed 100 / failed 0 / skipped 0`，进程正常退出 |

## 未覆盖 / 已知限制

1. **ACC-13 取消**只有代码审查，没有交互实测（无头环境点不了按钮）。
2. **ACC-24 最小窗口**没有截图证据；`--shot` 不接受自定义尺寸。
3. 解锁后的缩略图仍是灰占位块（只有标签变绿），因为 `state.rs` 只为混淆图建占位纹理；不影响还原与导出。
4. 单文件加密是同步执行（800×600 约 0.9 s，主要耗时 PBKDF2 100k），大图会短暂阻塞 UI；文件夹批量走后台线程不受影响。
5. GUI 子系统程序在 PowerShell 里不会被 `&` 等待，脚本必须用 `Start-Process -Wait`（`verify\accept.ps1` 已这样写）。

## 证据文件

```
testdata\shots\acc-library.png     图库（5 张图，选中态，89% 适应）
testdata\shots\acc-locked.png      加密图锁定卡片（不显示乱码）
testdata\shots\acc-tools.png       工具页（灰底 + 白卡片表单）
testdata\acc\*.out.txt             CLI 各用例 stdout
testdata\batch-out\                5 个 .veil.png
testdata\batch-back\               5 个 .restored.png（与 photos 逐像素一致）
```

---

# v3.1 追加验收（无边框 / 折叠 / 滚轮 / 工具页预览）

- 产物：`dist\imageveil.exe`（5.89 MB），`cargo build --release` **0 error / 0 warning**
- 隔离复验：只拷 exe 到空目录跑 `--selftest` → `50/50 passed`

| 编号 | 条目 | 结果 | 证据 |
|---|---|---|---|
| ACC-40 | 无边框窗口 | PASS（渲染）+ 部分（交互） | `v3-library.png` 顶部无系统标题栏、自绘顶栏 36px（☰ / logo / 图库·工具 / 打开文件夹 / 导出 / — □ ✕）；拖动、双击最大化、边缘缩放为代码实现（`StartDrag` / `Maximized` / `BeginResize` 八向热区），**未做鼠标交互实测** |
| ACC-41 | 左侧列表折叠 | PASS | `v3-library.png`（展开：图片区从 x=241 起，适应 89%）vs `v3-lib-closed.png`（折叠：无白列，图片区 x=25–1415，适应 **107%**）；`animate_bool` 过渡 |
| ACC-42 | 滚轮缩放 | PASS（代码审查） | `ui_library.rs` 的 `raw_scroll_delta` 分支：`factor = exp(dy * 0.003)`，一格约 1.16×，夹 0.1–8.0，指针为锚点，边界差 <1e-4 时不动 offset；缩放后写回 `viewer.zoom` 供状态栏显示 |
| ACC-43 | 工具页预览 | PASS | `v3-tools.png`（占位）/ `v3-tools-src.png`（预填 `testdata\photos` 后：左表单 560 + 右「原图」「混淆效果」两张卡片 + 底部 `组合 · 块 16 · 900 × 457`）；防抖 `PREVIEW_DEBOUNCE_MS = 400`，源变化/切 tab 立即刷新；窄窗 <900px 回退单列 |
| ACC-44 | 状态指示 | PASS（截图取自同版本界面代码） | 徽章四态（就绪/处理中+Spinner/已完成/有 N 个失败）、进度条右侧百分比、结果整行色条（`SUCCESS_LIGHT`/`ERROR_LIGHT`）、运行中按钮「处理中…」+「取消」。处理中/结果态的截图由子任务用临时状态注入拍摄，注入代码已删除并 `grep` 复核为空 |

## 截图取色（4 张，全 PASS）

| 截图 | 品牌蓝 px | 页面灰 | 白色 | 描边 px |
|---|---|---|---|---|
| v3-library.png | 3077 | 24.5% | 20.5% | 2973 |
| v3-lib-closed.png | 2949 | 15.9% | 7.7% | 1262 |
| v3-tools.png | 3670 | 39.6% | 57.7% | 8462 |
| v3-tools-src.png | 3670 | 39.6% | 33.8% | 8508 |

## v3.1 已知限制

1. 无边框窗口的**拖动/双击最大化/边缘缩放**没有自动化交互测试（无头环境点不了），只有代码实现与视觉确认。
2. 滚轮缩放的**手感**（灵敏度 0.003、约 22 格从适应到 8×）需要真人试；数值可在 `ui_library.rs` 的 `WHEEL_SENS` 一处调整。
3. 工具页"解密"tab 的预览只能显示源图——解密结果要等点「开始处理」后才有，界面已加说明文字。
4. 折叠状态不持久化（重启回到展开）；需要记住的话要存配置文件。

---

# v4 追加（产品审查 + 深色模式）

## 修复的两个实质缺陷

| 问题 | 根因 | 修复 | 证据 |
|---|---|---|---|
| 无密码的混淆图也弹密码框 | `state.rs` 把「是混淆图」等同于「需要密码」 | 仅在 `enc == "sctr"` 时锁定；`enc == "none"` 直接还原（含缩略图） | `v4-lib-light.png`：5 张无密码混淆图全部显示「已还原」 |
| 折叠按钮占了顶栏最左 | 控制项离被控对象最远，且抢品牌锚点、`☰` 语义错 | 移进侧栏头（`图片 N` 右侧 `‹`）；收起后图片区左上角 `›` 展开 | `v4-lib-light.png` / `v4-lib-collapsed.png` |

## 其他改动

- 窗口按钮 `✕ □ ☾` 在雅黑里缺字形（渲染成方框）→ 改为线绘图标（横线/方框/双框/交叉/太阳-月牙），不依赖字体。
- 内容按钮与窗口控件之间加 8px 间距 + 1px 竖分割线（危险操作隔离）。
- 侧栏加 36px 头部（`图片 N` + 折叠按钮 + 分隔线）。
- 字体只安装一次（切换主题不再卡 150ms）。

## 深色模式

- 全部颜色改为运行时函数（`theme::bg_page()` 等），不再用编译期常量；`theme::set_dark()` + `theme::apply()` 即时切换。
- 深色令牌：页面 `#181818`、容器 `#242424`、描边 `#333333`、主色 `#366ef4`、主文字 `#e8e8e8`、次要 `#a0a0a0`。
- 顶栏右侧太阳/月牙按钮切换；`--dark` 指定启动值。

| 检查 | 结果 |
|---|---|
| 浅色取色（`check_shots.py`） | PASS：品牌蓝 3033/3670 px、页面灰 24.5%/39.6%、白 20.0%/33.8%、描边 3244/8516 px |
| 深色渲染 | `v4-lib-dark.png` / `v4-tools-dark.png` 人工核对：顶栏/侧栏/状态栏/卡片/输入框/按钮均为深色令牌，图片显示正常 |
| 算法回归 | `--selftest testdata\photos` → **50/50 passed** |
| 编译 | `cargo build --release` → 0 error / 0 warning |

## 未处理（已记录在 `docs/UX-REVIEW.md`）

侧栏展开状态不持久化、无右键菜单、无缩略图尺寸切换、列表无 ↑↓ 导航。
