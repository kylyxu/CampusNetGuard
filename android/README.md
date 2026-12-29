# Android · 校园网守护

[返回项目首页](../README.md) · [应用界面](app/src/main/java/com/campusguard/MainActivity.kt) · [前台服务](app/src/main/java/com/campusguard/GuardService.kt) · [网络请求](app/src/main/java/com/campusguard/GuardEngine.kt)

> **泰山学院实测**　泰山学院校园网通常需要付费。项目作者实测发现，使用本客户端完成门户认证后，测试期间可通过校园网**免费上网**。
>
> 目前仅在泰山学院测试通过。实际费用以学校或运营商的计费规则和账号账单为准，其他账号及学校的情况尚未验证。使用前请阅读[免责声明](../README.md#免责声明)。

Android 版使用 Kotlin、Jetpack Compose Material 3 和 OkHttp。当前发布的是已构建的 **1.0 Debug 版**，应用 ID 为 `com.campusguard`，支持 Android 8.0（API 26）及以上系统，目标 API 35。

## 安装与首次认证

1. 从 Releases 下载并安装 `CampusNetGuard-Android-1.0-debug.apk`。此包使用 Android 调试签名，已通过 APK v2 签名验证。覆盖安装时需要与已安装版本的签名一致。
2. 连接校园 Wi-Fi，打开「设置」，填写网关地址、账号和密码。在需要门户登录时点击「获取校区参数」。
3. 回到「主页」，在「网络」区域点击「刷新」，确认已获取 Wi-Fi IPv4 地址。
4. 允许应用显示通知，点击「启动守护」。程序会先认证一次，再按设置检测网络。主页日志显示认证结果和重连原因。

运行时可在主页点击「手动重连」，也可在通知栏选择「立即重连」。点击「停止守护」或通知中的「停止」后，应用会尝试向门户发送下线请求，再结束前台服务。下线结果以日志为准。

## 网络与后台行为

- 应用通过 `ConnectivityManager` 获取 Wi-Fi 网络及 IPv4 地址。认证、监测和 DNS 查询均绑定该 Wi-Fi，即使开启移动数据也会使用校园 Wi-Fi。断开 Wi-Fi 后，守护服务等待重新连接。
- 认证表单中的 MAC 固定为 `000000000000`。若校区要求绑定实际网卡地址，请先确认该门户是否接受此值。
- 缺少校区参数时，程序会尝试从门户跳转地址读取 `wlanacname`、`nasip` 和 `ssid`。网关默认值为 `http://10.224.1.2`。
- 「断网自重连」通过 `HEAD` 请求检查监测目标，仅将 HTTP 2xx 视为成功。若目标固定跳转到其他地址，在「设置」中改用最终可直接访问的网址。
- 「定时续命」默认每 30 秒触发，最短间隔为 5 秒。「续命后检测」会在定时认证成功 2 秒后复检，失败时再尝试一次。
- 前台服务使用 `START_STICKY`、`PARTIAL_WAKE_LOCK` 和 `WifiLock`。配置保存在应用私有的 `SharedPreferences` 中。

## 从源码构建

在 Android Studio 中打开 `android` 目录。命令行构建需安装 JDK 17、Gradle 8.9、Android SDK Platform 35 和 Build Tools 35.0.0。通过 `ANDROID_HOME` 或本机 `local.properties` 的 `sdk.dir` 指定 SDK 路径。

在 `android` 目录执行以下命令。

```sh
gradle :app:assembleDebug
```

构建产物为 `app/build/outputs/apk/debug/app-debug.apk`。[构建配置](app/build.gradle) 中的 `release` 变体也引用了调试签名。正式分发前需配置独立发布签名。
