import tkinter as tk
from tkinter import messagebox
import ttkbootstrap as ttk
from ttkbootstrap.constants import *
import requests, threading, time, sys, socket, subprocess, re, winreg, json, os, ctypes, uuid
from datetime import datetime
from urllib.parse import urlparse, parse_qs
from PIL import Image, ImageDraw, ImageTk
import pystray
from pystray import MenuItem as item

MAX_UI_LOG_LINES = 50
UI_LOG_PREFIXES = (
    "[系统]", "[IP]", "[MAC]", "[识别]", "[暂停]", "[错误]",
    "[警告] 触发重连:", "[成功]", "[失败] 断网检测", "[失败] 定时续命",
    "[重试]", "[修正]", "[自动修复]",
)


def should_show_in_ui(message):
    return message.startswith(UI_LOG_PREFIXES)


# 检查管理员权限
def is_admin():
    try: return ctypes.windll.shell32.IsUserAnAdmin()
    except: return False

class NetworkCore:
    def __init__(self, logger=None):
        self.headers = {"User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/120.0.0.0"}
        self.session = requests.Session()
        self.running = False
        self.last_token = "未获取"
        self.custom_params = {} 
        self.log_func = logger if logger else print

    def log(self, msg):
        self.log_func(msg)

    def get_current_ssid(self):
        try:
            # SSID 获取仍需依赖命令行，这是Windows获取SSID最简单的方法
            cmd = subprocess.check_output("netsh wlan show interfaces", shell=True).decode('gbk', errors='ignore')
            res = re.search(r"SSID\s*:\s*(.*)", cmd)
            if res: return res.group(1).strip()
        except: pass
        return None

    def get_local_ip(self, target_ip="10.224.1.2"):
        """使用 Socket UDP 方式获取本机出口 IP"""
        try:
            # 尝试连接网关或公共DNS来确定出口IP（不会真的发送数据）
            # 默认尝试连接校园网网关IP，如果解析不出则尝试常见DNS
            host_match = re.search(r"//([^:/]+)", target_ip)
            host = host_match.group(1) if host_match else "8.8.8.8"
            
            s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
            s.connect((host, 80))
            ip = s.getsockname()[0]
            s.close()
            return ip
        except Exception as e:
            self.log(f"[警告] IP获取失败: {e}")
            return None

    def get_local_mac(self):
        """使用 UUID 获取本机 MAC 地址"""
        try:
            node = uuid.getnode()
            # 格式化为12位小写十六进制，例如: aabbccddeeff
            mac = ("%012x" % node)
            return mac
        except Exception as e:
            self.log(f"[警告] MAC获取失败: {e}")
            return None

    # === 仅微调：增加 timeout 参数以便 UI 控制，逻辑保持 requests.get 不变 ===
    @staticmethod
    def _is_clash_fake_ip(ip):
        try:
            parts = [int(item) for item in ip.split(".")]
            return len(parts) == 4 and parts[0] == 198 and parts[1] in (18, 19)
        except Exception:
            return False

    @staticmethod
    def _direct_dns_a(host, local_ip, timeout):
        query = b"\x43\x4e\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00"
        for label in host.rstrip(".").split("."):
            raw = label.encode("ascii")
            query += bytes([len(raw)]) + raw
        query += b"\x00\x00\x01\x00\x01"
        sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        try:
            sock.settimeout(timeout)
            sock.bind((local_ip, 0))
            failures = []
            for server in ("223.5.5.5", "119.29.29.29"):
                try:
                    sock.sendto(query, (server, 53))
                    packet, _ = sock.recvfrom(2048)
                    if len(packet) < 12 or packet[:2] != b"\x43\x4e":
                        failures.append(f"{server}: 事务ID不匹配")
                        continue
                    if packet[3] & 0x0F:
                        failures.append(f"{server}: DNS错误码 {packet[3] & 0x0F}")
                        continue
                    questions = int.from_bytes(packet[4:6], "big")
                    answers = int.from_bytes(packet[6:8], "big")
                    pos = 12

                    def skip_name(cursor):
                        while True:
                            length = packet[cursor]
                            if length == 0:
                                return cursor + 1
                            if length & 0xC0 == 0xC0:
                                return cursor + 2
                            cursor += 1 + length

                    for _ in range(questions):
                        pos = skip_name(pos) + 4
                    found = []
                    for _ in range(answers):
                        pos = skip_name(pos)
                        record_type = int.from_bytes(packet[pos:pos + 2], "big")
                        length = int.from_bytes(packet[pos + 8:pos + 10], "big")
                        pos += 10
                        if record_type == 1 and length == 4:
                            found.append(socket.inet_ntoa(packet[pos:pos + 4]))
                        pos += length
                    if found:
                        return found
                    failures.append(f"{server}: 没有A记录")
                except Exception as error:
                    failures.append(f"{server}: {type(error).__name__}: {error}")
            raise RuntimeError(" | ".join(failures))
        finally:
            sock.close()

    def _direct_probe(self, target_url, local_ip, timeout):
        parsed = urlparse(target_url)
        host = parsed.hostname
        if not host:
            raise ValueError(f"检测URL缺少主机: {target_url}")
        https = parsed.scheme.lower() == "https"
        port = parsed.port or (443 if https else 80)
        path = parsed.path or "/"
        if parsed.query:
            path += "?" + parsed.query
        real_ips = [host] if re.fullmatch(r"\d+\.\d+\.\d+\.\d+", host) else self._direct_dns_a(host, local_ip, timeout)
        failures = []
        for remote_ip in real_ips:
            sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
            try:
                sock.settimeout(timeout)
                sock.bind((local_ip, 0))
                sock.connect((remote_ip, port))
                if https:
                    self.log(
                        f"[检测] Python直连结果: HTTPS端口TCP握手成功 | 本地IP={local_ip} | 远端IP={remote_ip}"
                    )
                    return True, "直连TCP成功"
                host_header = host if port == (443 if https else 80) else f"{host}:{port}"
                request = (
                    f"HEAD {path} HTTP/1.1\r\nHost: {host_header}\r\n"
                    "User-Agent: python-requests/2.34.2\r\n"
                    "Accept-Encoding: gzip, deflate\r\nAccept: */*\r\n"
                    "Connection: close\r\n\r\n"
                ).encode("ascii")
                sock.sendall(request)
                response = b""
                while len(response) < 16384 and b"\r\n\r\n" not in response:
                    chunk = sock.recv(2048)
                    if not chunk:
                        break
                    response += chunk
                if not response:
                    failures.append(f"{remote_ip}:{port}: 空响应")
                    continue
                text = response.decode("latin1", errors="replace")
                headers = text.split("\r\n\r\n", 1)[0]
                first = headers.splitlines()[0].split()
                status = int(first[1])
                lower = headers.lower()
                baidu = host.lower() == "www.baidu.com" or host.lower().endswith(".baidu.com")
                if not 200 <= status < 300:
                    online, reason = False, f"直连HTTP {status}"
                elif "\r\nlocation:" in lower:
                    online, reason = False, f"直连HTTP {status} 带跳转"
                elif baidu and "\r\nserver: bfe" not in lower:
                    online, reason = False, f"直连HTTP {status} 缺少百度BFE响应头"
                else:
                    online, reason = True, f"直连HTTP {status}"
                self.log(
                    f"[检测] Python直连结果: {reason} | 本地IP={local_ip} | "
                    f"远端IP={remote_ip} | 响应头={headers.replace(chr(13), '').replace(chr(10), ' | ')[:1400]}"
                )
                return online, reason
            except Exception as error:
                failures.append(f"{remote_ip}:{port}: {type(error).__name__}: {error}")
            finally:
                sock.close()
        raise RuntimeError(" | ".join(failures))

    def check_internet(self, target_url, timeout=3, gateway=None):
        started = time.monotonic()
        selected_proxy = None
        try:
            selected_proxy = requests.utils.select_proxy(
                target_url, requests.utils.get_environ_proxies(target_url)
            )
        except Exception as error:
            selected_proxy = f"<读取代理失败: {error}>"
        self.log(
            f"[检测] 开始: HEAD {target_url} | timeout={timeout} | "
            f"代理={selected_proxy or 'DIRECT'} | requests={requests.__version__}"
        )
        try:
            parsed = urlparse(target_url)
            port = parsed.port or (443 if parsed.scheme == "https" else 80)
            system_ips = sorted({item[4][0] for item in socket.getaddrinfo(parsed.hostname, port, type=socket.SOCK_STREAM)})
            fake_ip = next((ip for ip in system_ips if self._is_clash_fake_ip(ip)), None)
        except Exception:
            system_ips, fake_ip = [], None
        if fake_ip:
            self.log(
                f"[检测] 路由: 发现 Clash/Mihomo TUN fake-IP {fake_ip} | 系统解析={','.join(system_ips)} | 本次检测绕过 TUN"
            )
            local_ip = self.get_local_ip(gateway or "http://10.224.1.2")
            if not local_ip:
                self.log("[检测] 获取校园网本地IP失败，按断网处理")
                return False, "ConnectionError"
            self.log(
                f"[检测] Python直连探测: HEAD {target_url} | 绑定校园网IP={local_ip} | "
                "真实DNS=223.5.5.5/119.29.29.29"
            )
            direct_started = time.monotonic()
            try:
                online, reason = self._direct_probe(target_url, local_ip, timeout)
                self.log(
                    f"[检测] Python直连判定: {'在线' if online else '离线'} | 原因={reason} | "
                    f"耗时={round((time.monotonic() - direct_started) * 1000)}ms"
                )
                return online, reason
            except Exception as error:
                self.log(
                    f"[检测] Python直连失败: {type(error).__name__}: {error} | "
                    f"本地IP={local_ip} | 耗时={round((time.monotonic() - direct_started) * 1000)}ms"
                )
                return False, "ConnectionError"
        try:
            # 使用传入的 timeout 参数
            r = requests.head(target_url, timeout=timeout)
            elapsed_ms = round((time.monotonic() - started) * 1000)
            headers = " | ".join(f"{key}: {value}" for key, value in r.headers.items())
            parsed = urlparse(r.url or target_url)
            try:
                port = parsed.port or (443 if parsed.scheme == "https" else 80)
                addresses = sorted(
                    {
                        item[4][0]
                        for item in socket.getaddrinfo(parsed.hostname, port, type=socket.SOCK_STREAM)
                    }
                )
                address_text = ",".join(addresses)
            except Exception as error:
                address_text = f"<解析失败: {error}>"
            self.log(
                f"[检测] 响应: status={r.status_code} | url={r.url} | "
                f"耗时={elapsed_ms}ms | 系统解析={address_text} | 响应头={headers[:1600]}"
            )
            if r.status_code < 400:
                self.log(f"[检测] 判定: 在线 (仅按 status_code < 400)")
                return True, f"HTTP {r.status_code}"
            else:
                self.log(f"[失败] 连接异常 (HTTP {r.status_code})")
                self.log(f"[检测] 判定: 离线 (status_code >= 400)")
                return False, f"HTTP {r.status_code}"
        except requests.exceptions.Timeout as error:
            self.log(f"[检测] 异常: Timeout | {error!r}")
            self.log(f"[失败] 连接超时: {target_url}")
            return False, "Timeout"
        except requests.exceptions.ConnectionError as error:
            self.log(f"[检测] 异常: ConnectionError | {error!r}")
            self.log(f"[失败] 连接被拒绝/无法解析")
            return False, "ConnectionError"
        except Exception as e: 
            self.log(f"[检测] 异常: {type(e).__name__} | {e!r}")
            self.log(f"[失败] 检测错误: {str(e)}")
            return False, str(e)

    def sniff_params(self):
        try:
            target = "http://1.1.1.1/" 
            resp = requests.get(target, allow_redirects=True, timeout=5)
            if "wlanacname" in resp.url or "nasip" in resp.url:
                parsed = urlparse(resp.url)
                qs = parse_qs(parsed.query)
                self.custom_params = {
                    "wlanacname": qs.get("wlanacname", [""])[0],
                    "nasip": qs.get("nasip", [""])[0],
                    "ssid": qs.get("ssid", [""])[0]
                }
                return True, f"成功获取: {self.custom_params['wlanacname']}"
            return False, "未检测到特定重定向"
        except Exception as e:
            return False, f"嗅探失败: {str(e)}"

    def login(self, user, pwd, ip, mac, base_url):
        try:
            ac = self.custom_params.get("wlanacname") or "TSXY-HX-18007"
            nas = self.custom_params.get("nasip") or "10.191.0.1"
            ssid = self.custom_params.get("ssid") or ""
            
            qs = f"wlanuserip={ip}&wlanacname={ac}&ssid={ssid}&nasip={nas}&mac={mac}&t=wireless-v2-plain&url=http://www.msftconnecttest.com/redirect"
            data = {"userId": user, "password": pwd, "service": "internet", "queryString": qs, "passwordEncrypt": "false"}
            
            url = f"{base_url}/eportal/InterFace.do?method=login"
            self.log(f"[请求] 发送认证 -> IP:{ip} MAC:{mac}")
            
            login_started = time.monotonic()
            resp = self.session.post(url, headers=self.headers, data=data, timeout=5)
            response_headers = " | ".join(f"{key}: {value}" for key, value in resp.headers.items())
            self.log(
                f"[登录] 响应: status={resp.status_code} | 耗时={round((time.monotonic() - login_started) * 1000)}ms | "
                f"响应头={response_headers[:1200]}"
            )
            try:
                text = resp.content.decode('gbk')
            except UnicodeDecodeError:
                text = resp.content.decode('utf-8', errors='replace')
            res = json.loads(text)
            self.log(f"[响应] 服务器消息: {res.get('message', '无消息')}")

            token = res.get("userIndex") or (res.get("userIndex") if "在线" in str(res) else None)
            if token:
                self.last_token = token
                h = self.headers.copy(); h.update({"Referer": f"{base_url}/eportal/success.jsp", "Origin": base_url})
                switch_started = time.monotonic()
                switch_response = self.session.post(f"{base_url}/eportal/InterFace.do?method=switchService", headers=h, data={"userIndex": token, "serviceName": "internet"}, timeout=5)
                self.log(
                    f"[登录] switchService: status={switch_response.status_code} | "
                    f"耗时={round((time.monotonic() - switch_started) * 1000)}ms"
                )
                return True, "认证成功"
            return False, f"失败: {res.get('message')}"
        except Exception as e:
            self.log(f"[登录] 异常: {type(e).__name__} | {e!r}")
            return False, f"网络错误: {str(e)}"

class App:
    def __init__(self, root):
        self.root = root
        self.style = ttk.Style(theme="cosmo") 
        self.root.title("校园网守护")
        self.root.update_idletasks()
        sw = self.root.winfo_screenwidth()
        x = (sw - 580) // 2
        self.root.geometry(f"580x1300+{x}+50")
        self.root.protocol('WM_DELETE_WINDOW', self.hide_window)
        
        self.init_paths()
        
        self.tray_icon = None
        self.icon_image = None
        
        self.setup_ui()
        self.core = NetworkCore(logger=self.log)
        self.load_config() 
        
        self.set_window_icon("gray")
        self.init_tray()

    def init_paths(self):
        app_data = os.getenv('LOCALAPPDATA')
        self.work_dir = os.path.join(app_data, "xiaoyuanwang")
        if not os.path.exists(self.work_dir): os.makedirs(self.work_dir)
        self.cfg_file = os.path.join(self.work_dir, "config.json")
        self.diag_log_file = os.path.join(self.work_dir, "python-guard.log")

    def create_circle_icon(self, color):
        img = Image.new('RGBA', (64, 64), (0, 0, 0, 0))
        d = ImageDraw.Draw(img)
        d.ellipse((4, 4, 60, 60), fill=color)
        return img

    def set_window_icon(self, color_name):
        color_map = {"gray": "#9E9E9E", "green": "#4CAF50", "red": "#F44336", "yellow": "#FFC107"}
        hex_color = color_map.get(color_name, "#9E9E9E")
        img = self.create_circle_icon(hex_color)
        self.icon_image = img
        try:
            photo = ImageTk.PhotoImage(img)
            self.root.iconphoto(False, photo)
        except: pass
        if self.tray_icon: self.tray_icon.icon = img

    def setup_ui(self):
        self.container = ttk.Frame(self.root, padding=20)
        self.container.pack(fill=BOTH, expand=YES)

        row = 0
        ttk.Label(self.container, text="网络守护 Pro", font=("Segoe UI", 16, "bold"), bootstyle=PRIMARY).grid(row=row, column=0, pady=(0, 15), sticky=W)
        row += 1

        # 环境
        env_lf = ttk.Labelframe(self.container, text="认证环境", padding=10)
        env_lf.grid(row=row, column=0, sticky=EW, pady=5)
        self.ent_gw = self.create_row(env_lf, "网关地址", 0)
        self.ent_gw.insert(0, "http://10.224.1.2")
        self.ent_ssid = self.create_row(env_lf, "指定WiFi", 1)
        ttk.Label(env_lf, text="(选填，留空则不限制)", font=("微软雅黑", 8), foreground="gray").grid(row=2, column=1, sticky=W, padx=10)
        self.btn_sniff = ttk.Button(env_lf, text="获取当前校区参数", bootstyle=(WARNING, OUTLINE), command=self.do_sniff)
        self.btn_sniff.grid(row=3, column=0, columnspan=2, sticky=EW, pady=(10,0))
        self.lbl_sniff_res = ttk.Label(env_lf, text="当前参数: 默认配置", font=("微软雅黑", 8), foreground="gray")
        self.lbl_sniff_res.grid(row=4, column=0, columnspan=2, sticky=W, pady=(2,0))
        row += 1

        # 身份
        user_lf = ttk.Labelframe(self.container, text="身份认证", padding=10)
        user_lf.grid(row=row, column=0, sticky=EW, pady=5)
        self.ent_user = self.create_row(user_lf, "账号/学号", 0)
        self.ent_pwd = self.create_row(user_lf, "登录密码", 1, show="*")
        
        # IP 行
        self.ent_ip = self.create_row(user_lf, "本机 IP", 2)
        
        # MAC 行 (自定义布局：Label + Entry(短) + Button)
        ttk.Label(user_lf, text="网卡 MAC").grid(row=3, column=0, sticky=W, pady=2)
        mac_frame = ttk.Frame(user_lf)
        mac_frame.grid(row=3, column=1, sticky=EW, padx=(10,0), pady=2)
        
        self.ent_mac = ttk.Entry(mac_frame)
        self.ent_mac.pack(side=LEFT, fill=X, expand=YES)
        ttk.Button(mac_frame, text="获取", bootstyle=(INFO, OUTLINE), width=6, command=self.fetch_mac_to_ui).pack(side=RIGHT, padx=(5,0))
        ttk.Button(user_lf, text="刷新本机 IP (Socket)", bootstyle=(INFO, OUTLINE), command=self.fetch_ip_to_ui).grid(row=4, column=0, columnspan=2, pady=10, sticky=EW)
        
        row += 1

        # 模式
        mode_lf = ttk.Labelframe(self.container, text="守护模式", padding=10)
        mode_lf.grid(row=row, column=0, sticky=EW, pady=5)
        
        self.var_timer = tk.BooleanVar(value=True)
        ttk.Checkbutton(mode_lf, text="定时包刷新", variable=self.var_timer, bootstyle="info-round-toggle").grid(row=0, column=0, sticky=W)
        self.ent_gap = self.create_row(mode_lf, "刷新秒数", 1); self.ent_gap.insert(0, "30")
        
        # === 新增：续命后检测开关 ===
        self.var_double_check = tk.BooleanVar(value=True)
        ttk.Checkbutton(mode_lf, text="续命后检测", variable=self.var_double_check, bootstyle="info-round-toggle").grid(row=2, column=0, sticky=W)

        self.var_detect = tk.BooleanVar(value=True)
        ttk.Checkbutton(mode_lf, text="断网自重连", variable=self.var_detect, bootstyle="info-round-toggle").grid(row=3, column=0, sticky=W, pady=(5,0))
        self.ent_target = self.create_row(mode_lf, "监测目标", 4); self.ent_target.insert(0, "http://www.baidu.com")
        self.ent_detect_gap = self.create_row(mode_lf, "检测频率", 5); self.ent_detect_gap.insert(0, "5") 
        
        # === 新增：超时限制输入框 ===
        self.ent_timeout = self.create_row(mode_lf, "超时限制", 6)
        self.ent_timeout.insert(0, "3")

        row += 1

        # 状态
        status_lf = ttk.Labelframe(self.container, text="实时日志", padding=10)
        status_lf.grid(row=row, column=0, sticky=NSEW, pady=5)
        self.container.rowconfigure(row, weight=1)
        self.container.columnconfigure(0, weight=1)
        
        ttk.Label(status_lf, text="Session Token:", font=("微软雅黑", 9)).grid(row=0, column=0, sticky=W)
        self.lbl_session = ttk.Entry(status_lf, bootstyle=SECONDARY, font=("Consolas", 10))
        self.lbl_session.insert(0, "未获取")
        self.lbl_session.config(state="readonly")
        self.lbl_session.grid(row=1, column=0, sticky=EW, pady=(2, 8))
        
        self.txt_log = tk.Text(status_lf, height=8, font=("Consolas", 9), bg="#fdfdfd", bd=1, relief="flat")
        
        scroll_y = ttk.Scrollbar(status_lf, orient=VERTICAL, command=self.txt_log.yview)
        self.txt_log.configure(yscrollcommand=scroll_y.set)
        scroll_y.grid(row=2, column=1, sticky=NS)
        
        self.txt_log.grid(row=2, column=0, sticky=NSEW)
        status_lf.rowconfigure(2, weight=1)
        status_lf.columnconfigure(0, weight=1)
        row += 1

        # 底部
        btn_frame = ttk.Frame(self.container)
        btn_frame.grid(row=row, column=0, sticky=EW, pady=(15, 0))
        self.var_auto = tk.BooleanVar()
        ttk.Checkbutton(btn_frame, text="自启", variable=self.var_auto, command=self.set_autostart).grid(row=0, column=0, sticky=W)
        self.btn_run = ttk.Button(btn_frame, text="启动守护", bootstyle=SUCCESS, width=12, command=self.toggle_run)
        self.btn_run.grid(row=0, column=2, sticky=E, padx=5)
        ttk.Button(btn_frame, text="手动重连", bootstyle=INFO, command=self.manual_reconnect).grid(row=0, column=1, sticky=E)
        btn_frame.columnconfigure(1, weight=1)

    def create_row(self, parent, label, row, show=None):
        ttk.Label(parent, text=label).grid(row=row, column=0, sticky=W, pady=2)
        entry = ttk.Entry(parent, show=show)
        entry.grid(row=row, column=1, sticky=EW, padx=(10,0), pady=2)
        parent.grid_columnconfigure(1, weight=1)
        return entry

    def update_session_display(self, token):
        self.lbl_session.config(state="normal")
        self.lbl_session.delete(0, END)
        self.lbl_session.insert(0, token or "未获取")
        self.lbl_session.config(state="readonly")

    def log(self, msg):
        now = datetime.now().strftime("%H:%M:%S")
        try:
            log_file = getattr(self, "diag_log_file", None)
            if log_file:
                if os.path.exists(log_file) and os.path.getsize(log_file) > 1024 * 1024:
                    backup = log_file + ".1"
                    try:
                        if os.path.exists(backup):
                            os.remove(backup)
                        os.replace(log_file, backup)
                    except OSError:
                        pass
                stamp = datetime.now().strftime("%Y-%m-%d %H:%M:%S.%f")[:-3]
                with open(log_file, "a", encoding="utf-8") as output:
                    output.write(f"[{stamp}] {msg}\n")
        except Exception:
            pass
        if not should_show_in_ui(msg):
            return
        self.txt_log.config(state="normal")
        self.txt_log.insert("end", f"[{now}] {msg}\n")
        line_count = int(self.txt_log.index("end-1c").split(".")[0]) - 1
        if line_count > MAX_UI_LOG_LINES:
            self.txt_log.delete("1.0", f"{line_count - MAX_UI_LOG_LINES + 1}.0")
        self.txt_log.see("end")
        self.txt_log.config(state="disabled")

    def do_sniff(self):
        def _task():
            self.log("[识别] 开始手动识别参数...")
            self.set_window_icon("yellow") 
            ok, msg = self.core.sniff_params()
            if ok:
                self.log(f"[成功] {msg}")
                ac_name = self.core.custom_params.get("wlanacname")
                self.root.after(0, lambda: self.lbl_sniff_res.config(text=f"当前参数: 已手动适配 ({ac_name})", foreground="green"))
                self.save_config() 
                self.set_window_icon("gray")
            else:
                self.log(f"[警告] {msg}")
                self.root.after(0, lambda: self.lbl_sniff_res.config(text="获取失败 (未检测到重定向)", foreground="red"))
                self.set_window_icon("gray")
        threading.Thread(target=_task, daemon=True).start()

    def fetch_ip_to_ui(self):
        ip = self.core.get_local_ip(self.ent_gw.get())
        if ip:
            self.ent_ip.delete(0, END)
            self.ent_ip.insert(0, ip)
            self.log(f"[IP] 获取成功: {ip}")
            self.save_config() 
        else:
            self.log("[IP] 获取失败，请检查网络连接")

    def fetch_mac_to_ui(self):
        mac = self.core.get_local_mac()
        if mac:
            self.ent_mac.delete(0, END)
            self.ent_mac.insert(0, mac)
            self.log(f"[MAC] 获取成功: {mac}")
            self.save_config()
        else:
            self.log("[MAC] 获取失败")

    def thread_monitor(self):
        fixed_ip = self.ent_ip.get().strip()
        fixed_mac = self.ent_mac.get().strip()
        target_gw = self.ent_gw.get().strip()
        
        self.log(f"[系统] 锁定守护IP: {fixed_ip}")
        self.log(f"[系统] 锁定守护MAC: {fixed_mac}")
        self.log(
            f"[守护] 线程启动 | 网关={target_gw} | 检测={'开' if self.var_detect.get() else '关'} | "
            f"定时={'开' if self.var_timer.get() else '关'} | URL={self.ent_target.get()} | "
            f"超时={self.ent_timeout.get()} | 检测间隔={self.ent_detect_gap.get()} | "
            f"定时间隔={self.ent_gap.get()} | 续命复检={'开' if self.var_double_check.get() else '关'}"
        )

        last_refresh = 0
        cycle = 0
        
        while self.core.running:
            try:
                cycle += 1
                # 获取用户自定义超时，默认为3秒
                try: timeout_val = float(self.ent_timeout.get())
                except: timeout_val = 3.0
                self.log(
                    f"[守护 #{cycle}] 本轮参数 | 检测={'开' if self.var_detect.get() else '关'} | "
                    f"定时={'开' if self.var_timer.get() else '关'} | URL={self.ent_target.get().strip()} | "
                    f"超时输入={self.ent_timeout.get()!r}(实际={timeout_val}s) | "
                    f"间隔输入={self.ent_detect_gap.get()!r} | 定时间隔输入={self.ent_gap.get()!r} | "
                    f"距上次成功={time.time() - last_refresh:.3f}s"
                )

                target_ssid = self.ent_ssid.get().strip()
                if target_ssid:
                    current_ssid = self.core.get_current_ssid()
                    if current_ssid and target_ssid not in current_ssid:
                        self.log(
                            f"[暂停] WiFi不匹配 | 目标SSID={target_ssid!r} | 当前SSID={current_ssid!r} | 等待10s"
                        )
                        self.set_window_icon("gray")
                        time.sleep(10)
                        continue
                    self.log(
                        f"[WiFi] 匹配 | 目标SSID={target_ssid!r} | 当前SSID={current_ssid!r}"
                    )

                trigger = False
                reason = ""
                is_detect_on = self.var_detect.get()
                is_timer_trigger = False # 标记是否为定时器触发

                # 检测网络 (使用自定义超时)
                if is_detect_on:
                    check_ok, check_msg = self.core.check_internet(
                        self.ent_target.get().strip(), timeout=timeout_val, gateway=target_gw
                    )
                    if not check_ok:
                        trigger = True; reason = f"断网检测({check_msg})"
                        self.log(f"[警告] 触发重连: {reason}")
                    else:
                        self.log(f"[守护 #{cycle}] 检测结论: 在线，无需因断网重连")
                else:
                    self.log(f"[守护 #{cycle}] 断网检测关闭，本轮跳过 HEAD")
                
                # 定时刷新
                if not trigger and self.var_timer.get():
                    try: g = int(self.ent_gap.get())
                    except: g = 30
                    elapsed = time.time() - last_refresh
                    self.log(
                        f"[定时 #{cycle}] 判断续命 | 已过={elapsed:.3f}s | 阈值={g}s"
                    )
                    if (time.time() - last_refresh) >= g:
                        trigger = True; reason = "定时续命"
                        is_timer_trigger = True # 标记为定时触发
                        self.log(f"[定时 #{cycle}] 达到阈值，触发定时续命")
                    else:
                        self.log(f"[定时 #{cycle}] 未达到阈值")
                elif trigger and self.var_timer.get():
                    self.log(f"[定时 #{cycle}] 断网检测已触发，按原版逻辑跳过定时判断")
                else:
                    self.log(f"[定时 #{cycle}] 定时续命关闭")

                # 执行重连
                if trigger:
                    self.log(
                        f"[重连 #{cycle}] 开始 | 原因={reason} | 固定IP={fixed_ip} | "
                        f"固定MAC={fixed_mac} | 网关={target_gw}"
                    )
                    self.set_window_icon("yellow")
                    u, p = self.ent_user.get(), self.ent_pwd.get()
                    
                    if fixed_ip and fixed_mac:
                        ok, m = self.core.login(u, p, fixed_ip, fixed_mac, target_gw)
                        
                        # === 修改点：应用续命后检测逻辑 ===
                        # 仅当：1.登录成功 2.是定时续命触发 3.开启了二次检测开关
                        if ok and is_timer_trigger and self.var_double_check.get():
                            time.sleep(2) # 必要的生效等待
                            # 再次检测网络
                            real_ok, _ = self.core.check_internet(
                                self.ent_target.get().strip(), timeout=timeout_val, gateway=target_gw
                            )
                            
                            if not real_ok:
                                self.log(f"[自动修复] 续命后网络未通，执行二次补发...")
                                ok, m = self.core.login(u, p, fixed_ip, fixed_mac, target_gw)

                        if not ok:
                            self.log(f"[重试] 固定IP失败({m})，尝试动态探测IP...")
                            dynamic_ip = self.core.get_local_ip(target_gw)
                            
                            if dynamic_ip:
                                if dynamic_ip != fixed_ip:
                                    self.log(f"[重试] 检测到新IP: {dynamic_ip}，正在重试...")
                                    ok, m = self.core.login(u, p, dynamic_ip, fixed_mac, target_gw)
                                    
                                    if ok:
                                        self.log(f"[修正] IP已自动更新: {fixed_ip} -> {dynamic_ip}")
                                        fixed_ip = dynamic_ip 
                                        self.root.after(0, lambda: self.ent_ip.delete(0, END) or self.ent_ip.insert(0, fixed_ip))
                                        self.save_config()
                                else:
                                    self.log(f"[重试] IP未变 ({dynamic_ip})，跳过")
                            else:
                                self.log("[重试] 动态IP获取失败")

                        if ok: 
                            last_refresh = time.time()
                            self.log(f"[成功] {reason}成功")
                            self.log(f"[重连 #{cycle}] 完成 | 结果=成功 | 已重置定时续命计时")
                            self.root.after(0, lambda: self.update_session_display(self.core.last_token))
                            self.set_window_icon("green")
                        else: 
                            self.log(f"[失败] {reason}失败: {m}")
                            self.log(f"[重连 #{cycle}] 完成 | 结果=失败 | 错误={m}")
                            self.set_window_icon("red")
                    else:
                        self.log(
                            f"[错误] IP或MAC为空，无法重连 | IP={fixed_ip!r} | MAC={fixed_mac!r}"
                        )
                        self.set_window_icon("red")
                else:
                    if is_detect_on and check_ok:
                        self.set_window_icon("green")
                    self.log(f"[守护 #{cycle}] 本轮不重连")

                try: d_gap = float(self.ent_detect_gap.get())
                except: d_gap = 5
                self.log(f"[守护 #{cycle}] 本轮结束，等待 {d_gap}s 后进入下一轮")
                time.sleep(d_gap)
            except Exception as e:
                self.log(f"[异常] 核心错误: {e}"); time.sleep(5)

    def toggle_run(self):
        if self.core.running:
            self.core.running = False
            self.btn_run.config(text="启动守护", bootstyle=SUCCESS)
            self.log("[系统] 服务已终止")
            self.set_window_icon("gray")
            self.ent_ip.config(state="normal")
            self.ent_mac.config(state="normal")
        else:
            if not self.ent_user.get(): return messagebox.showwarning("提示", "账号不能为空")
            if not self.ent_ip.get(): 
                self.fetch_ip_to_ui()
                if not self.ent_ip.get():
                     return messagebox.showwarning("提示", "请先获取本机IP")
            
            self.save_config()
            self.core.running = True
            self.btn_run.config(text="停止守护", bootstyle=DANGER)
            threading.Thread(target=self.thread_monitor, daemon=True).start()
            self.log("[系统] 守护启动，锁定当前IP监测...")
            self.set_window_icon("green")

    def manual_reconnect(self):
        def _task():
            self.log("[系统] 手动认证中...")
            self.set_window_icon("yellow")
            ok, m = self.core.login(self.ent_user.get(), self.ent_pwd.get(), self.ent_ip.get(), self.ent_mac.get(), self.ent_gw.get())
            if ok: 
                self.log("[成功] 手动认证完成")
                self.root.after(0, lambda: self.update_session_display(self.core.last_token))
                self.set_window_icon("green")
            else: 
                self.log(f"[失败] 认证失败: {m}")
                self.set_window_icon("red")
        threading.Thread(target=_task, daemon=True).start()

    def save_config(self):
        cfg = {"u": self.ent_user.get(), "p": self.ent_pwd.get(), "gw": self.ent_gw.get(),
               "t_val": self.ent_gap.get(), "t_on": self.var_timer.get(), 
               "d_url": self.ent_target.get(), "d_on": self.var_detect.get(), "d_gap": self.ent_detect_gap.get(), 
               "d_timeout": self.ent_timeout.get(), # 保存超时
               "d_double": self.var_double_check.get(), # 保存二次检测开关
               "auto": self.var_auto.get(),
               "sniffed": self.core.custom_params,
               "ssid": self.ent_ssid.get(),
               "mac": self.ent_mac.get(),
               }
        with open(self.cfg_file, "w") as f: json.dump(cfg, f)

    def load_config(self):
        if not os.path.exists(self.cfg_file): return
        try:
            with open(self.cfg_file, "r") as f: cfg = json.load(f)
            self.ent_user.insert(0, cfg.get("u","")); self.ent_pwd.insert(0, cfg.get("p",""))
            self.ent_gw.delete(0, END); self.ent_gw.insert(0, cfg.get("gw","http://10.224.1.2"))
            self.ent_gap.delete(0, END); self.ent_gap.insert(0, cfg.get("t_val","30"))
            self.var_timer.set(cfg.get("t_on", True))
            self.ent_target.delete(0, END); self.ent_target.insert(0, cfg.get("d_url","http://www.baidu.com"))
            self.ent_detect_gap.delete(0, END); self.ent_detect_gap.insert(0, cfg.get("d_gap", "5"))
            
            # 加载新配置
            self.ent_timeout.delete(0, END); self.ent_timeout.insert(0, cfg.get("d_timeout", "3"))
            self.var_double_check.set(cfg.get("d_double", True))

            self.var_detect.set(cfg.get("d_on", True))
            self.var_auto.set(cfg.get("auto", False))
            self.ent_ssid.insert(0, cfg.get("ssid", ""))
            if cfg.get("mac"): self.ent_mac.insert(0, cfg.get("mac"))
            self.core.custom_params = cfg.get("sniffed", {})
            if self.core.custom_params:
                ac = self.core.custom_params.get("wlanacname")
                self.lbl_sniff_res.config(text=f"当前参数: 已手动适配 ({ac})", foreground="green")
            self.log("[系统] 配置已加载")
        except: pass

    def set_autostart(self):
        if not is_admin(): self.var_auto.set(False); return messagebox.showwarning("权限", "修改自启需要管理员权限")
        try:
            k = winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Run", 0, winreg.KEY_ALL_ACCESS)
            if self.var_auto.get(): winreg.SetValueEx(k, "CampusNetGuard", 0, winreg.REG_SZ, sys.executable)
            else: winreg.DeleteValue(k, "CampusNetGuard")
        except: pass

    def init_tray(self):
        img = self.create_circle_icon("#9E9E9E")
        self.icon_image = img
        m = (item('显示', self.show_window, default=True), item('退出', self.quit_app))
        self.tray_icon = pystray.Icon("NetGuard", img, "校园网守护", m)
        threading.Thread(target=self.tray_icon.run, daemon=True).start()

    def hide_window(self): self.root.withdraw()
    def show_window(self): self.root.deiconify()
    def quit_app(self): self.core.running=False; self.tray_icon.stop(); self.root.quit(); sys.exit()

if __name__ == "__main__":
    root = ttk.Window(themename="cosmo") 
    app = App(root)
    root.mainloop()
