package com.campusguard

import android.content.Context
import android.content.SharedPreferences

data class GuardConfig(
    val user: String = "",
    val pwd: String = "",
    val gateway: String = "http://10.224.1.2",
    val target: String = "http://www.baidu.com",
    val interval: String = "30",
    val detectGap: String = "5",
    val timeout: String = "3",
    val timerOn: Boolean = true,
    val detectOn: Boolean = true,
    val doubleCheck: Boolean = true,
    val ac: String = "",
    val nas: String = "",
    val portalSsid: String = ""
)

object ConfigStore {
    private const val NAME = "guard_cfg"

    private fun sp(c: Context): SharedPreferences =
        c.getSharedPreferences(NAME, Context.MODE_PRIVATE)

    fun load(c: Context): GuardConfig {
        val p = sp(c)
        return GuardConfig(
            user = p.getString("user", "") ?: "",
            pwd = p.getString("pwd", "") ?: "",
            gateway = p.getString("gateway", "http://10.224.1.2") ?: "http://10.224.1.2",
            target = p.getString("target", "http://www.baidu.com") ?: "http://www.baidu.com",
            interval = p.getString("interval", "30") ?: "30",
            detectGap = p.getString("detectGap", "5") ?: "5",
            timeout = p.getString("timeout", "3") ?: "3",
            timerOn = p.getBoolean("timerOn", true),
            detectOn = p.getBoolean("detectOn", true),
            doubleCheck = p.getBoolean("doubleCheck", true),
            ac = p.getString("ac", "") ?: "",
            nas = p.getString("nas", "") ?: "",
            portalSsid = p.getString("portalSsid", "") ?: ""
        )
    }

    fun save(c: Context, cfg: GuardConfig) {
        sp(c).edit()
            .putString("user", cfg.user)
            .putString("pwd", cfg.pwd)
            .putString("gateway", cfg.gateway)
            .putString("target", cfg.target)
            .putString("interval", cfg.interval)
            .putString("detectGap", cfg.detectGap)
            .putString("timeout", cfg.timeout)
            .putBoolean("timerOn", cfg.timerOn)
            .putBoolean("detectOn", cfg.detectOn)
            .putBoolean("doubleCheck", cfg.doubleCheck)
            .putString("ac", cfg.ac)
            .putString("nas", cfg.nas)
            .putString("portalSsid", cfg.portalSsid)
            .apply()
    }

    fun updateSniffed(c: Context, ac: String, nas: String, ssid: String) {
        sp(c).edit()
            .putString("ac", ac)
            .putString("nas", nas)
            .putString("portalSsid", ssid)
            .apply()
    }

    fun isRunning(c: Context): Boolean = sp(c).getBoolean("running", false)

    fun setRunning(c: Context, v: Boolean) {
        sp(c).edit().putBoolean("running", v).apply()
    }

    fun getToken(c: Context): String = sp(c).getString("token", "") ?: ""

    fun setToken(c: Context, t: String) {
        sp(c).edit().putString("token", t).apply()
    }
}
