# Windows 轻量版 · Rust（逻辑与 UI 复刻 Python 原版）

[返回项目首页](../README.md) · [内存测试](#内存测试) · [构建与复测](#构建与复测)

Windows x64 版使用 Win32 原生控件和 WinHTTP 编写。工作逻辑与界面按原版 Python `main.py` 逐项对齐。解压 `CampusNetGuard-Windows-Rust-x64.zip`，双击其中的 `CampusNetGuard.exe` 即可运行。

## 界面与图标

界面复刻原版 `ttkbootstrap` 的 `cosmo` 主题：

- 竖版 580×1300 布局，四个分组「认证环境」「身份认证」「守护模式」「实时日志」，文案、控件位置和字体与原版一致。
- 紫色圆形开关（`#9954bb`）、橙色描边按钮「获取当前校区参数」（`#ff7518`）、紫色描边按钮「刷新本机 IP (Socket)」和「获取」、紫色实心「手动重连」与绿色「启动守护」（`#3fb618`，运行时变红）。
- 按最新要求，窗口客户区左上角不放置图标。
- 窗口标题栏左上角、任务栏和系统托盘显示与原版相同的彩色状态圆点（空闲灰 `#9E9E9E`、运行绿 `#4CAF50`、处理中黄 `#FFC107`、失败红 `#F44336`）。EXE 文件资源图标保持原版路由器图标不变。

## 详细运行日志

- 界面日志只显示关键事件，并固定保留最近 50 行；超过 50 行后自动删除最旧一行，避免长时间守护导致日志控件持续占用内存。
- 同时写入 `%LOCALAPPDATA%\xiaoyuanwang\guard.log`。文件超过 1 MiB 后轮转为 `guard.log.1`。
- 每轮记录检测开关、定时开关、实际监测 URL、超时、间隔、距上次成功时间、Wi-Fi 匹配结果、`HEAD` 开始与结果、HTTP 状态码、`Location`、`Content-Type`、耗时、代理或直连、重连原因、固定 IP/MAC、网关、登录结果及下一轮等待时间。
- 日志不写入账号密码，也不写入登录表单字段 `password`。

## Clash / Mihomo TUN 直连检测

Clash TUN 会把 `www.baidu.com` 解析为 `198.18.0.0/15` 内的 fake-IP，并由 Clash 返回代理侧响应。校园网认证失效时，这种响应仍可能是 `HTTP 200`，因此只判断状态码会把“Clash 可以访问”误判成“校园网已认证”。

检测到目标域名解析到 fake-IP 时，程序改为：

1. 根据网关路由获取校园 Wi-Fi 当前的本地 IPv4 地址。
2. 绑定该本地地址，直接向 `223.5.5.5`、`119.29.29.29` 查询目标的真实 IPv4。
3. 继续绑定该本地地址建立 TCP 连接并发送 `HEAD`，绕过 Clash TUN。
4. 只接受 `2xx`，拒绝 `Location` 跳转；监测百度时还要求响应头包含 `Server: bfe`，用于拒绝校园门户的 HTML 劫持页。

没有发现 Clash fake-IP 时，仍使用原来的 WinHTTP 检测路径。详细日志会记录 fake-IP、绑定的校园网 IP、真实 DNS 服务器、解析出的远端 IP、完整响应头、耗时和最终判定。

## 与 Python `main.py` 对齐的工作逻辑

| 模块 | 与原版一致的行为 |
| --- | --- |
| MAC 获取 | 使用 `UuidCreateSequential`（等价于 `uuid.getnode()`），取末 6 字节输出 12 位小写十六进制 |
| 本机 IP | 用正则从网关字符串提取主机（如 `//10.224.1.2`），失败回退 `8.8.8.8`，UDP connect 后读取出口 IP |
| 联网检测 | 没有 Clash fake-IP 时使用模块级 `HEAD`，不跟随重定向，`status < 400` 判为在线；发现 fake-IP 时绑定校园网 IP 直连，避免 Clash 的 200 响应掩盖校园网断线 |
| 登录参数 | `userId`、`password` 原样提交，不转义查询串内的 IP/MAC；`base_url` 原样拼接 `/eportal/...` |
| 登录响应 | 先按 GBK 严格解码，失败再 UTF-8 替换解码；`userIndex` 非空即视为登录成功 |
| `switchService` | 与 Python 一样只看请求是否成功发出，不检查 HTTP 状态码（503 也算成功），携带同一 Session Cookie |
| 会话复用 | 手动认证与守护共用同一个 HTTP 会话（Cookie 共享），开启 Gzip/Deflate 自动解压 |
| 联网失败与重试 | 与原版 `requests` 的默认 `HTTPAdapter(max_retries=0)` 一致：`HEAD` 和登录请求都不自动重试；第一次连接失败立即返回检测失败并触发重连，避免后续重试拿到校园网关的 200/302 页面后漏掉断网 |
| 手动重连 | 每次点击独立启动线程，先刷新当前校园网 IP 并回填输入框，再使用新 IP 认证；刷新失败且已有 IP 时回退到已有值 |
| 启动守护条件 | 只检查账号非空和 IP 非空（IP 为空会自动获取一次）。定时与断网两个开关全关时也允许启动守护 |
| 守护锁定值 | 启动时锁定输入框的 IP、MAC、网关（去除首尾空格），之后修改 IP/MAC/网关输入框不影响正在运行的守护；账号、密码、超时、监测目标、间隔、开关实时读取 |
| 定时刷新与复检 | 定时刷新成功后若开启「续命后检测」，等待 2 秒再测一次 HEAD，仍失败则补发一次登录 |
| 动态 IP 回退 | 固定 IP 登录失败后调用 Socket 探测出口 IP；新 IP 与固定 IP 不同则重试，成功后更新输入框 IP 并保存配置 |
| 配置兼容 | 与 Python 共用 `%LOCALAPPDATA%\xiaoyuanwang\config.json`，键完全一致，不保存也不读取 `ip` 字段 |
| 开机自启 | 非管理员点击「自启」时弹窗提示「修改自启需要管理员权限」并取消勾选；管理员写入当前用户 Run 键 |

## 内存测试

在 Windows x64（150% 缩放）上运行 Rust 发布 EXE 和 PyInstaller 单文件 Python EXE。Python 单文件版包含启动器与界面两个进程，内存按进程树合计；Rust 为单进程。RSS 为进程工作集，USS 为进程独占驻留内存，单位均为 MiB，取各阶段中位数。

| 场景 | Python RSS | Rust RSS | RSS 降幅 | Python USS | Rust USS |
| --- | ---: | ---: | ---: | ---: | ---: |
| 窗口空闲 | 77.49 | 20.81 | 73.1% | 45.68 | 4.78 |
| 前台守护 | 77.86 | 22.87 | 70.6% | 45.96 | 5.76 |
| 托盘守护 | 77.98 | 23.23 | 70.2% | 46.07 | 6.03 |

测试使用临时配置、模拟网关和 `NO_PROXY=127.0.0.1,localhost`，仅统计客户端进程。

## 构建与复测

准备 Rust stable MSVC x64 工具链、Visual Studio C++ 构建工具和 Windows SDK。在 `windows-rust` 目录运行：

```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
```

验收脚本使用 Python 3.12（需安装 `psutil` 和 `windows-python/requirements.txt`），打开测试窗口并只使用临时配置目录：

```powershell
python acceptance.py .\target\release\CampusNetGuard.exe ..\windows-python\main.py test
python acceptance.py .\target\release\CampusNetGuard.exe ..\windows-python\main.py stress
python acceptance.py .\target\release\CampusNetGuard.exe ..\windows-python\main.py bench
```

- `test`：验证原版布局尺寸、默认勾选状态、手动登录表单与 Cookie、GBK 解码、`switchService` 503 按成功处理、动态 IP 回退、托盘隐藏恢复和配置键。
- `stress`：在托盘中连续执行 300 次手动认证，检查完成计数、句柄数和内存稳定。
- `bench`：测量 Python 与 Rust 在空闲、前台守护、托盘守护三个阶段的 RSS/USS。
