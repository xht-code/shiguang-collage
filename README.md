# 拾光拼贴 · Collage Studio

「拾光拼贴」的 Rust 桌面版：基于 [GPUI](https://github.com/zed-industries/gpui) 与 GPUI Kit（`gpui-kit` / `gpui-component`），保留原网页版的相框拼贴、自由变换、自动排版与 PNG/JPG 导出能力。

## 运行

```bash
cargo run            # 调试运行
cargo run --release  # 发布运行
cargo test           # 单元测试（排版、吸附、命名、相框、合成与导出、ZIP）
```

首次编译会拉取并编译 GPUI 相关依赖，耗时数分钟。

## 功能

- **拼贴模式**：添加照片 / 选择文件夹（递归收集图片，最多 36 张）、导出时按相框内框裁切并由相框装饰自然遮挡；照片库支持点选、拖拽调整顺序（按新顺序重新排版并进入历史记录）、移除、清空。
- **相框**：可选无相框、内置相框或自定义相框；新建自定义相框支持自动探测透明内框，无透明区域时可在画布上手动拖出插入范围，并支持移动、八向缩放、重命名、调整、删除与持久化。画布方向与宽高比会跟随当前相框（内置相框为竖版 1181×1748，横版相框会自动切换为横版画布，如 1085×734 的相框对应 1748×1183）；关闭“相框遮挡”后照片显示在相框上层。
- **自动排版**：整齐网格 / 主次排版 / 错落拼贴，带缓动动画；排版随插入区域方向自适应，横版画布自动按横向多列排布（网格 2 列起、主次排版主图居左、错落拼贴多列并排），竖版画布保持纵向排布；四周留白（上限 120，并随相框插入区域自动收缩）与照片间距（0–40）实时预览。
- **画布交互**：拖动移动（含安全框、其他照片的智能吸附参考线，按住 macOS Option / 其他平台 Alt 临时关闭）、四角等比缩放、顶部圆点旋转（15° 吸附）；双击照片（或属性面板「调整画面」）进入画面调整：拖动移动照片在裁剪框内的位置、拖角放大缩小画面（100%–400%，锚定居中），双击 / Esc / 点击空白处完成；空格 / 中键 / 放大后拖动空白处平移，触控板捏合、⌘/Ctrl + 滚轮或底部缩放条缩放。
- **属性面板**：大小、旋转、左/右转 90°、水平/垂直翻转、位置 X/Y、居中、画面缩放 / 调整画面 / 重置画面、圆角、相纸边框、柔和投影、图层顺序（置底/下移/上移/置顶）、移除。
- **批量处理模式**：一次导入最多 200 张，统一设置留白、圆角、白边、旋转、投影与相框遮挡，左侧缩略图支持点选、拖拽调整顺序（同时决定批量导出的顺序）与预览。
- **导入 / 导出**：原生文件与文件夹选择框，支持拖入文件/文件夹；撤销重做（历史最多保留 60 个快照，包含相框选择与相框库增删改）；导出 PNG（无损）或 JPG（质量 100）、1×（画布原始尺寸，竖版内置相框为 1181×1748）或 2×（长边 3496，如 2362×3496 / 3496×2366），横版相框按横版尺寸导出；批量导出多张成品时自动打包为 store 模式 ZIP。
- 导出目录取 `$HOME/Downloads`，该目录不存在时取 `$HOME`；未设置 `HOME` 时（常见于原生 Windows 环境）以当前工作目录代替。文件名冲突时自动追加 `-2`、`-3`…。

## 应用图标

图标延续应用本身的暖纸 + 陶土色视觉：奶油色超椭圆底、虚化纸点、叠放的陶土色照片与带爱心的拍立得相框。所有产物在 `assets/logo/`：

| 文件 | 用途 |
| --- | --- |
| `AppIcon.icns` | macOS 应用图标（16 / 32 / 64 / 128 / 256 / 512 / 1024 px 全档，含 @2x） |
| `icon.ico` | Windows 图标（16 / 20 / 24 / 32 / 40 / 48 / 64 / 128 / 256 px；小尺寸为 BMP 条目，128/256 为 PNG 条目） |
| `png/icon-*.png` | 16–1024 px PNG（Linux、Windows 商店、文档等） |
| `png/icon-macos-1024.png` | macOS 1024 母版（824 主体 + 100 安全留白） |
| `png/icon-macos-256.png` | 简化版 256px，运行时写入 Dock 图标 |
| `preview.png` | 图标预览板 |
| `src/` | 矢量源文件 `artwork*.svg`、`macos*.svg` 与 1024px 母版 PNG |

**规格说明**
- macOS：1024×1024 画布，图标主体 824×824 居中（四周 100px 透明留白），主体为连续曲率超椭圆（squircle），自带轻微投影，符合 Big Sur 之后的图标网格；`AppIcon.icns` 由 `iconutil` 打包。
- Windows：满幅 1024×1024 超椭圆圆角（透明角），ICO 内含 9 档尺寸；≤64px 使用简化母版（单张加粗拍立得 + 更大爱心，去掉纸点、星光与阴影），保证小图标清晰可辨。
- 图标透明背景，在浅色 / 深色任务栏、Dock、资源管理器中均正常显示。

**重新生成**
```bash
python3 scripts/gen_icons.py      # 由 src/ 下 1024px 母版生成 icns / ico / png / preview
```
母版来自 SVG 源文件：用 Chrome 无头模式以 1024×1024、透明背景渲染 `src/macos.svg`、`src/macos-small.svg`、`src/artwork.svg`、`src/artwork-small.svg` 即可。

**`cargo run` 直接运行时的图标**
- macOS：裸可执行文件没有 `.app` 包，`main.rs` 启动时通过 `NSApplication.setApplicationIconImage` 把内嵌的 `icon-macos-256.png`（简化版，Dock 小尺寸下更清晰）设为应用图标，Dock 与 ⌘Tab 立即显示
- Windows：`build.rs` 用 `tauri-winres` 把 `icon.ico` 编进 exe 资源，资源管理器与任务栏显示应用图标
- Linux/X11：`WindowOptions.icon` 传入内嵌的 256px PNG 作为窗口图标

## 打包安装包

### 本地打包

使用 [cargo-packager](https://github.com/crabnebula-dev/cargo-packager) 生成安装包，在对应系统上运行：

- macOS（当前机器架构）：`python3 scripts/package.py dmg`
- macOS Intel：`python3 scripts/package.py dmg --arch x64`
- Windows：`py -3 scripts/package.py exe`

脚本首次运行会把固定版本的 `cargo-packager 0.11.8` 安装到 `target/package-tools/`，随后自动执行 release 构建并生成安装包。如果已将同版本打包器加入 `PATH`，也可以直接运行 `cargo package-dmg` 或 `cargo package-exe`。

在 Apple Silicon 上交叉打包 Intel 版本前，需要先安装 x86_64 的 Rust 标准库：`rustup target add x86_64-apple-darwin`。Intel Mac 直接运行 `python3 scripts/package.py dmg` 即可。

产物位于 `target/package/`：

- macOS Apple Silicon：`拾光拼贴_<版本>_aarch64.dmg`，例如 `拾光拼贴_0.1.5_aarch64.dmg`。
- macOS Intel：`拾光拼贴_<版本>_x64.dmg`，例如 `拾光拼贴_0.1.5_x64.dmg`。
- Windows：`shiguang-collage_<版本>_<架构>-setup.exe`，例如 `shiguang-collage_0.1.5_x64-setup.exe`。

DMG 需在 macOS 上打包，EXE 需在 Windows 上打包；打包配置、应用图标和安装器图标见 `Cargo.toml` 的 `[package.metadata.packager]`。命令默认生成未签名安装包，正式分发前请配置对应的代码签名与公证。

### GitHub Actions

推送到 `v*` 标签或手动运行 **Package installers** 工作流，会在 `macos-15`（Apple Silicon）上分别原生构建 Apple Silicon DMG、交叉编译 Intel DMG，并在 Windows runner 上打包 NSIS 安装程序，上传为构建产物。工作流不运行测试，并缓存 Rust 构建、`cargo-packager` 本体及打包器下载的 NSIS/DMG 工具。

```bash
git tag v0.1.5
git push origin v0.1.5
```

也可在 GitHub 的 Actions 页面手动触发 `workflow_dispatch`，从该次运行的 Artifacts 下载 `shiguang-collage-macos-arm64-dmg`、`shiguang-collage-macos-intel-dmg` 和 `shiguang-collage-windows-exe`。

## 快捷键

下表以 macOS 键位书写；Windows / Linux 上 `⌘` 对应 `Ctrl`，`Option` 对应 `Alt`。

| 操作 | 快捷键 |
| --- | --- |
| 撤销 / 重做 | ⌘Z / ⇧⌘Z（或 ⌘Y） |
| 适应窗口 | ⌘0 |
| 导出 | ⌘S |
| 删除选中（拼贴模式） | Delete / Backspace |
| 微调位置（拼贴模式） | 方向键（⇧ 每次 10 px） |
| 取消选择 / 取消相框编辑 | Esc |
| 平移画布 | 空格拖动 / 中键拖动 / 放大后拖动空白处 |
| 缩放画布 | 触控板双指捏合 / ⌘（或 Ctrl）+ 滚轮 / 底部缩放条 |

## 目录结构

```
.cargo/config.toml            Cargo 打包别名（package-dmg / package-exe）
.github/workflows/package.yml GitHub Actions 多平台安装包工作流
assets/frame-bg.png           内置相框底图（1181×1748，内框透明）
scripts/gen_icons.py          应用图标生成脚本
scripts/package.py            本地 DMG / EXE 打包入口
src/main.rs                   应用入口、窗口与主题配色
src/app.rs                    应用状态：导入解码、历史、指针交互、滑杆、相框编辑、导出任务
src/frames.rs                 自定义相框加载、保存、删除、插入范围识别与库同步
src/ui.rs                     GPUI + GPUI Kit 界面（顶栏、左右面板、舞台、导出弹窗、Toast）
src/model.rs                  数据模型、自动排版、吸附、命名与排序工具
src/paint.rs                  tiny-skia 合成渲染（圆角/边框/投影/旋转/相框遮挡/选中叠加层）与编码
src/zip.rs                    批量导出的 store 模式 ZIP 写入
```

## 实现说明

- 画布预览与导出共用同一套 tiny-skia 合成代码：预览按窗口 DPR 渲染成 `RenderImage` 交给 GPUI 显示（平移不降档，其它交互/动画期间降至 1.5×，连续缩放复用位图由 GPU 拉伸，结束后补清晰帧），导出直接按目标倍率用原图渲染。
- 自定义相框保存在用户配置目录下的 `frames/<id>/`（macOS / Windows 为 `ShiguangCollage/frames/<id>`，Linux 为 `shiguang-collage/frames/<id>`，内含 `frame.png` 与 `meta.txt`），支持透明镂空相框与手动指定内框遮挡区域；相框库的保存、修改、删除会进入历史记录并同步到磁盘。
- 界面按网页版 1:1 对齐：暖纸配色、三栏栅格顶栏、衬线标题、圆点小标题、药丸数值、卡片式开关、导出弹窗尺寸/圆角/字号均取自原 `styles.css`；输入框与开关使用 GPUI Kit 组件（`Input` / `Switch` / `Icon`），按钮、细轨滑杆、布局缩略图、选中框手柄、吸附线与数值气泡为自绘。
- 导入时保留原图与 1400px 预览代理；批量模式仅保存缩略图，预览与导出时按需从磁盘读取原图。
- 暂不支持按 EXIF 方向自动旋转照片。
