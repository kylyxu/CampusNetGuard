# Windows · Python

[返回项目首页](../README.md) · [客户端源码](main.py) · [依赖清单](requirements.txt)

## 使用打包版

1. 解压 `CampusNetGuard-Windows-Python-x64.zip`，运行其中的 `CampusNetGuard.exe`。依赖已包含在单文件 EXE 中。
2. 启动程序，确认网关，点击「获取当前校区参数」。填写账号和密码，点击「刷新本机 IP (Socket)」和网卡 MAC 旁的「获取」。
3. 点击「手动重连」，查看实时日志。确认可上网后选择「定时包刷新」或「断网自重连」，再点击「启动守护」。
4. 关闭窗口后程序会隐藏到系统托盘。右键点击托盘图标可显示窗口或退出。

Windows 两版共用 `%LOCALAPPDATA%\xiaoyuanwang\config.json`，其中含明文密码。切换到 [Rust 版](../windows-rust/README.md) 前先从托盘退出 Python 版。

Python 版与 Rust 版一样会识别 Clash/Mihomo TUN 的 fake-IP，绑定校园网本地 IPv4 后直接向公共 DNS 查询百度的真实 IP，再直连 80 端口发送 HTTP `HEAD`。日志框只显示关键事件并自动保留最近 50 行；详细诊断写入 `%LOCALAPPDATA%\xiaoyuanwang\python-guard.log`，超过 1 MiB 后轮转。

## 从源码运行

准备带 Tkinter 的 Windows x64 Python 3.12，在 `windows-python` 目录打开 PowerShell。

```powershell
py -3.12 -m venv .venv
.\.venv\Scripts\python.exe -m pip install -r requirements.txt
.\.venv\Scripts\python.exe main.py
```

## 使用 PyInstaller 打包

图标 `logo.ico` 提取自原版 EXE。在同一虚拟环境中安装 PyInstaller，按需选择一种输出形式。

```powershell
.\.venv\Scripts\python.exe -m pip install pyinstaller
```

**目录版**适合按原始发布结构打包。分发整个 `dist\CampusNetGuard` 文件夹。遇到缺少 DLL 或运行库的提示时，检查 `_internal` 是否完整解压。

```powershell
.\.venv\Scripts\pyinstaller.exe --noconfirm --onedir --windowed --icon=logo.ico --name CampusNetGuard --collect-all ttkbootstrap main.py
```

**单文件版**沿用原项目的打包选项，输出为 `dist\CampusNetGuard.exe`。

```powershell
.\.venv\Scripts\pyinstaller.exe --noconfirm --onefile --windowed --icon=logo.ico --name CampusNetGuard --collect-all ttkbootstrap main.py
```
