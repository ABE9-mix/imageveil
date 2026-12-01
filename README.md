# ImageVeil

一个 Windows 桌面小工具：**主界面是图片查看器**，顺手能把图片混淆成"看起来是乱码的普通 PNG"，
只有本工具能还原。单文件 exe，不装运行库、不起服务、不开浏览器。

## 界面

**无边框窗口**：没有系统标题栏，顶栏是自绘的（36px）。空白处拖动窗口、双击最大化，右上角 `— □ ✕`。窗口四边和四角都能拖拽缩放。

- **图库（主界面）**：打开文件夹就浏览。左侧缩略图列表（☰ 可折叠，收起后大图占满整屏），右侧大图；
  `←/→` 翻页、**滚轮直接缩放**（指针为锚点）、拖拽平移、双击切 100%/适应。
- **工具（二级页）**：左侧表单 560、右侧实时预览（原图 + 混淆效果两张卡片，改参数 400ms 内刷新）。
  加密 / 解密，支持单个文件和**整个文件夹批量**；顶部有状态徽章（就绪/处理中/已完成/有失败），
  进度条带百分比，完成后有整行结果色条。
- 加密过的图在缩略图里带「加密」标签，点开需要输密码才显示；密码不对会明确提示，不会崩。

视觉按腾讯 TDesign 规范做的（Tencent Blue `#0052d9`、中性灰阶、8px 网格、小圆角），细节见 `docs/DESIGN.md`。

## 用法

**看图和还原**
1. 双击 `imageveil.exe` → 顶栏「打开文件夹」（或把文件夹拖进窗口）。
2. 点缩略图看大图，`←` `→` 翻页，`Ctrl+滚轮` 缩放，双击切 100%/适应。
3. 加密图会显示锁定卡片，输密码解锁；「导出还原图」另存 PNG。

**混淆**
1. 顶栏切到「工具」。
2. 选「加密」或「解密」，选单个文件或整个文件夹，指定输出目录。
3. 加密：选混淆方式（5 种）、块大小、可选密码 → 「开始处理」。
4. 解密：填密码 → 「开始处理」，得到 `<原名>.restored.png`。
5. 有进度条、当前文件名、成功/跳过/失败计数，随时可取消。

## 五种混淆

| 方式 | 打开时的样子 | 做法 |
|---|---|---|
| 希尔伯特曲线 `hilbert` | 连续横向条带 | 沿空间填充曲线折叠像素 |
| 莫顿曲线 (Z 序) `morton` | 细密横向条纹 | 按 Z 字形逐级折叠 |
| 方块重排 `block` | 碎块拼贴 | 切 B×B 块打乱位置、随机旋转翻面（B 可调 2–256） |
| 像素置换 `pixel` | 均匀彩色噪点 | 每个像素独立换位 |
| 组合 `combo`（默认） | 更碎的噪点 | 先方块重排再打散像素 |

产物是**合法 PNG**（尺寸不变，任何看图软件都能打开，只是内容是乱码），参数藏在 PNG 的 `tEXt` 块里。
加密：PBKDF2-SHA256 10 万轮派生 + SHA256-CTR 流加密（只加密 RGB，alpha 保持原值，产物不会变半透明）。

## 命令行

| 参数 | 作用 |
|---|---|
| `--open <目录或文件>` | 启动后直接打开 |
| `--tools` | 启动后直接进工具页 |
| `--collapsed` | 启动时左侧缩略图栏保持折叠 |
| `--tools --open <目录或文件>` | 直接进工具页并预填源 |
| `--selftest <目录> [报告路径]` | 算法回归：5 方式 × 有无密码，逐像素比对 |
| `--batch-seal <源> <输出> [mode] [block] [password]` | 批量加密，最后一行 `sealed N / failed M / skipped K` |
| `--batch-reveal <源> <输出> [password]` | 批量解密导出，最后一行 `restored ...` |
| `--shot <png> [--open <目录>] [--tools]` | 无头截图，用于验收 |

> GUI 程序在 PowerShell 里用 `&` 调用不会被等待，脚本里请用
> `Start-Process -Wait -RedirectStandardOutput out.txt`（`verify\accept.ps1` 就是这么写的）。

```powershell
.\imageveil.exe --selftest .\testdata\photos
.\imageveil.exe --batch-seal .\testdata .\testdata\batch-out combo 16 "pw-123"
.\imageveil.exe --batch-reveal .\testdata\batch-out .\testdata\batch-back "pw-123"
```

## 构建

```powershell
cargo build --release   # → target\release\imageveil.exe
```

Rust 1.80+（MSVC 工具链）。UI 用 egui（纯 Rust + OpenGL），**没有 Node、没有 WebView2**。

## 目录

```
src/main.rs         外壳：顶栏、状态栏、toast、CLI 入口
src/ui_library.rs   图库：缩略图栏 + 大图查看器 + 解锁
src/ui_tools.rs     工具页：加密/解密表单 + 批量进度
src/state.rs        应用状态（唯一数据源）
src/theme.rs        设计令牌与基础组件（TDesign）
src/batch.rs        批量引擎：扫描、队列、进度、取消
src/veil.rs         核心算法：像素置换、流加密、PNG 读写
docs/DESIGN.md      视觉规范
docs/ACCEPTANCE.md  验收标准（ACC 编号）
CONTRACT.md         产物格式与算法规范
verify/             独立 Python 实现 + 截图检查脚本
```
