package com.campusguard

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlin.coroutines.coroutineContext

class GuardService : Service() {

    companion object {
        const val ACTION_START = "com.campusguard.START"
        const val ACTION_STOP = "com.campusguard.STOP"
        const val ACTION_RECONNECT = "com.campusguard.RECONNECT"
        private const val CHANNEL = "guard"
        private const val NOTIF_ID = 1001

        fun start(c: Context) {
            ContextCompat.startForegroundService(
                c, Intent(c, GuardService::class.java).setAction(ACTION_START)
            )
        }

        fun stop(c: Context) {
            ContextCompat.startForegroundService(
                c, Intent(c, GuardService::class.java).setAction(ACTION_STOP)
            )
        }

        fun reconnect(c: Context) {
            ContextCompat.startForegroundService(
                c, Intent(c, GuardService::class.java).setAction(ACTION_RECONNECT)
            )
        }
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var job: Job? = null
    private lateinit var engine: GuardEngine
    private var wakeLock: PowerManager.WakeLock? = null
    private var wifiLock: WifiManager.WifiLock? = null
    private var notifyText = "守护中"

    override fun onCreate() {
        super.onCreate()
        engine = GuardEngine(this)
        ensureChannel()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_STOP -> {
                startForegroundCompat(buildNotification("校园网守护", "正在下线..."))
                job?.cancel()
                job = null
                scope.launch { finishStop() }
                return START_NOT_STICKY
            }
            ACTION_RECONNECT -> {
                startForegroundCompat(buildNotification("校园网守护", notifyText))
                if (job?.isActive == true) {
                    scope.launch { doManual() }
                } else {
                    startGuard()
                }
                return START_STICKY
            }
            else -> {
                if (intent == null && !ConfigStore.isRunning(this)) {
                    stopSelf()
                    return START_NOT_STICKY
                }
                startGuard()
                return START_STICKY
            }
        }
    }

    private fun startGuard() {
        GuardState.setRunning(this, true)
        startForegroundCompat(buildNotification("校园网守护", "守护中"))
        acquireLocks()
        if (job?.isActive != true) {
            job = scope.launch {
                val ok = doManual("启动认证")
                loop(if (ok) System.currentTimeMillis() else 0L)
            }
        }
    }

    private suspend fun finishStop() {
        val cfg = ConfigStore.load(this)
        GuardState.log("停止守护，正在下线...")
        val (ok, msg) = engine.logout(cfg)
        if (ok) {
            GuardState.log("已下线($msg)")
            GuardState.setLast("已下线")
            ConfigStore.setToken(this, "")
        } else {
            GuardState.log("下线失败: $msg")
            GuardState.setLast("下线失败: $msg")
        }
        releaseLocks()
        GuardState.setRunning(this, false)
        GuardState.log("服务已停止")
        stopForeground(STOP_FOREGROUND_REMOVE)
        NotificationManagerCompat.from(this).cancel(NOTIF_ID)
        stopSelf()
    }

    override fun onDestroy() {
        job?.cancel()
        job = null
        releaseLocks()
        if (ConfigStore.isRunning(this)) GuardState.setRunning(this, false)
        scope.cancel()
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private fun acquireLocks() {
        try {
            if (wakeLock == null) {
                val pm = getSystemService(PowerManager::class.java)
                wakeLock = pm.newWakeLock(
                    PowerManager.PARTIAL_WAKE_LOCK, "CampusGuard:guard"
                ).apply {
                    setReferenceCounted(false)
                    acquire()
                }
            }
            if (wifiLock == null) {
                val wm = applicationContext.getSystemService(WifiManager::class.java)
                @Suppress("DEPRECATION")
                wifiLock = wm.createWifiLock(
                    WifiManager.WIFI_MODE_FULL, "CampusGuard:wifi"
                ).apply {
                    setReferenceCounted(false)
                    acquire()
                }
            }
        } catch (e: Exception) {
            GuardState.log("获取锁失败: ${e.message}")
        }
    }

    private fun releaseLocks() {
        try {
            wakeLock?.takeIf { it.isHeld }?.release()
        } catch (_: Exception) {
        }
        wakeLock = null
        try {
            wifiLock?.takeIf { it.isHeld }?.release()
        } catch (_: Exception) {
        }
        wifiLock = null
    }

    private suspend fun loop(initialLastRefresh: Long = 0L) {
        var lastRefresh = initialLastRefresh
        var lastNoWifiLog = 0L
        var lastErrLog = 0L
        while (coroutineContext.isActive) {
            val cfg = ConfigStore.load(this)
            try {
                val net = engine.wifiNetwork()
                if (net == null) {
                    val now = System.currentTimeMillis()
                    if (now - lastNoWifiLog > 30_000) {
                        GuardState.log("未连接 WiFi，等待中")
                        lastNoWifiLog = now
                    }
                    delay(2000)
                    continue
                }
                val ip = engine.wifiIp(net)
                if (ip == null) {
                    GuardState.log("获取 WiFi IP 失败")
                    delay(2000)
                    continue
                }

                if (cfg.ac.isBlank()) {
                    val s = engine.sniff()
                    if (s != null) {
                        ConfigStore.updateSniffed(this, s.ac, s.nas, s.ssid)
                        GuardState.log("已获取校区参数: ${s.ac}")
                        delay(200)
                        continue
                    }
                }

                val now = System.currentTimeMillis()
                var trigger = false
                var reason = ""
                var timerTrigger = false

                if (cfg.detectOn) {
                    val (ok, msg) = engine.checkInternet(
                        net, cfg.target, cfg.timeout.toIntOrNull() ?: 3
                    )
                    if (!ok) {
                        trigger = true
                        reason = "断网检测($msg)"
                    }
                }
                if (!trigger && cfg.timerOn) {
                    val gap = (cfg.interval.toIntOrNull() ?: 30)
                        .coerceAtLeast(5) * 1000L
                    if (now - lastRefresh >= gap) {
                        trigger = true
                        reason = "定时续命"
                        timerTrigger = true
                    }
                }

                if (trigger) {
                    if (cfg.user.isBlank()) {
                        GuardState.log("账号为空，无法重连")
                    } else {
                        GuardState.log("$reason → 登录 IP $ip")
                        var r = engine.login(net, cfg, ip)
                        if (r.ok && timerTrigger && cfg.doubleCheck) {
                            delay(2000)
                            val (ok2, _) = engine.checkInternet(
                                net, cfg.target, cfg.timeout.toIntOrNull() ?: 3
                            )
                            if (!ok2) {
                                GuardState.log("续命后未通，补发一次")
                                r = engine.login(net, cfg, ip)
                            }
                        }
                        if (r.ok) {
                            lastRefresh = System.currentTimeMillis()
                            GuardState.log("$reason 成功")
                            GuardState.setLast("$reason 成功 · ${r.token.take(12)}")
                            notifyText = "守护中 · $ip"
                            updateNotification("守护中", "IP $ip · 上次: 成功")
                        } else {
                            GuardState.log("$reason 失败: ${r.msg}")
                            GuardState.setLast("$reason 失败: ${r.msg}")
                            updateNotification("守护中", "IP $ip · 上次失败: ${r.msg}")
                        }
                    }
                }
                delay((cfg.detectGap.toIntOrNull() ?: 5).coerceAtLeast(1) * 1000L)
            } catch (ce: CancellationException) {
                throw ce
            } catch (e: Exception) {
                val now = System.currentTimeMillis()
                if (now - lastErrLog > 5000) {
                    GuardState.log("异常: ${e.message}")
                    lastErrLog = now
                }
                delay(3000)
            }
        }
    }

    private suspend fun doManual(label: String = "手动重连"): Boolean {
        val cfg = ConfigStore.load(this)
        val net = engine.wifiNetwork()
        if (net == null) {
            GuardState.log("$label: 未连接 WiFi")
            return false
        }
        val ip = engine.wifiIp(net)
        if (ip == null) {
            GuardState.log("$label: 获取 WiFi IP 失败")
            return false
        }
        if (cfg.ac.isBlank()) {
            val s = engine.sniff()
            if (s != null) ConfigStore.updateSniffed(this, s.ac, s.nas, s.ssid)
        }
        val cfg2 = ConfigStore.load(this)
        GuardState.log("$label IP $ip")
        val r = engine.login(net, cfg2, ip)
        if (r.ok) {
            GuardState.log("$label 成功")
            GuardState.setLast("$label 成功")
            updateNotification("守护中", "$label 成功")
        } else {
            GuardState.log("$label 失败: ${r.msg}")
            GuardState.setLast("$label 失败: ${r.msg}")
        }
        return r.ok
    }

    private fun ensureChannel() {
        val nm = getSystemService(NotificationManager::class.java)
        if (nm.getNotificationChannel(CHANNEL) == null) {
            nm.createNotificationChannel(
                NotificationChannel(
                    CHANNEL, "守护服务", NotificationManager.IMPORTANCE_LOW
                ).apply { setShowBadge(false) }
            )
        }
    }

    private fun startForegroundCompat(n: Notification) {
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(
                NOTIF_ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
            )
        } else {
            startForeground(NOTIF_ID, n)
        }
    }

    private fun updateNotification(title: String, text: String) {
        try {
            NotificationManagerCompat.from(this).notify(
                NOTIF_ID, buildNotification(title, text)
            )
        } catch (_: Exception) {
        }
    }

    private fun buildNotification(title: String, text: String): Notification {
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val stop = PendingIntent.getService(
            this, 1,
            Intent(this, GuardService::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val re = PendingIntent.getService(
            this, 2,
            Intent(this, GuardService::class.java).setAction(ACTION_RECONNECT),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        return NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat)
            .setContentTitle(title)
            .setContentText(text)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setContentIntent(open)
            .addAction(0, "立即重连", re)
            .addAction(0, "停止", stop)
            .setForegroundServiceBehavior(
                NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE
            )
            .build()
    }
}
