package com.campusguard

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import okhttp3.Cookie
import okhttp3.CookieJar
import okhttp3.Dns
import okhttp3.FormBody
import okhttp3.HttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.net.Inet4Address
import java.net.InetAddress
import java.nio.charset.Charset
import java.util.concurrent.TimeUnit

class GuardEngine(private val ctx: Context) {
    private val cm: ConnectivityManager =
        ctx.getSystemService(ConnectivityManager::class.java)

    private val baseClient: OkHttpClient = OkHttpClient.Builder()
        .connectTimeout(3, TimeUnit.SECONDS)
        .readTimeout(5, TimeUnit.SECONDS)
        .writeTimeout(5, TimeUnit.SECONDS)
        .build()

    private var lastUserIndex = ""

    /** 内存 CookieJar：登录响应的会话 Cookie 要带到下线请求里 */
    private val cookieStore = mutableMapOf<String, MutableList<Cookie>>()
    private val cookieJar = object : CookieJar {
        override fun saveFromResponse(url: HttpUrl, cookies: List<Cookie>) {
            synchronized(cookieStore) {
                val list = cookieStore.getOrPut(url.host) { mutableListOf() }
                for (c in cookies) {
                    list.removeAll { it.name == c.name }
                    if (c.expiresAt > System.currentTimeMillis()) list.add(c)
                }
            }
        }

        override fun loadForRequest(url: HttpUrl): List<Cookie> {
            synchronized(cookieStore) {
                val list = cookieStore[url.host] ?: return emptyList()
                val now = System.currentTimeMillis()
                list.removeAll { it.expiresAt < now }
                return list.toList()
            }
        }
    }

    data class Sniffed(val ac: String, val nas: String, val ssid: String)
    data class LoginResult(val ok: Boolean, val msg: String, val token: String = "")

    /** 只取 WiFi 网络，不受蜂窝/默认路由影响 */
    fun wifiNetwork(): Network? {
        return try {
            cm.allNetworks.firstOrNull { n ->
                val caps = cm.getNetworkCapabilities(n) ?: return@firstOrNull false
                caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) &&
                    caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
            }
        } catch (e: Exception) {
            null
        }
    }

    /** 从 WiFi 网络的 LinkProperties 取 IPv4，同时开流量也准确 */
    fun wifiIp(network: Network): String? {
        return try {
            cm.getLinkProperties(network)?.linkAddresses
                ?.firstOrNull { it.address is Inet4Address }
                ?.address?.hostAddress
        } catch (e: Exception) {
            null
        }
    }

    /** 所有请求强制走指定 WiFi 网络，避免断网时被路由到蜂窝 */
    private fun clientFor(network: Network, timeoutSec: Long = 6): OkHttpClient {
        return baseClient.newBuilder()
            .socketFactory(network.socketFactory)
            .cookieJar(cookieJar)
            .dns(object : Dns {
                override fun lookup(hostname: String): List<InetAddress> =
                    network.getAllByName(hostname).toList()
            })
            .callTimeout(timeoutSec, TimeUnit.SECONDS)
            .build()
    }

    fun checkInternet(network: Network, url: String, timeoutSec: Int): Pair<Boolean, String> {
        return try {
            val c = baseClient.newBuilder()
                .socketFactory(network.socketFactory)
                .cookieJar(cookieJar)
                .dns(object : Dns {
                    override fun lookup(hostname: String): List<InetAddress> =
                        network.getAllByName(hostname).toList()
                })
                .callTimeout(timeoutSec.coerceAtLeast(1).toLong(), TimeUnit.SECONDS)
                .followRedirects(false)
                .followSslRedirects(false)
                .build()
            val req = Request.Builder().url(url).head().build()
            c.newCall(req).execute().use { r ->
                if (r.code in 200..299) true to "HTTP ${r.code}"
                else false to "HTTP ${r.code}"
            }
        } catch (e: Exception) {
            false to (e.message ?: e.javaClass.simpleName)
        }
    }

    fun sniff(): Sniffed? {
        val net = wifiNetwork() ?: return null
        return try {
            val c = clientFor(net, 8)
            val req = Request.Builder().url("http://1.1.1.1/").build()
            c.newCall(req).execute().use { r ->
                val u = r.request.url
                val ac = u.queryParameter("wlanacname")
                val nas = u.queryParameter("nasip")
                val ssid = u.queryParameter("ssid")
                if (!ac.isNullOrEmpty() || !nas.isNullOrEmpty()) {
                    Sniffed(ac ?: "", nas ?: "", ssid ?: "")
                } else null
            }
        } catch (e: Exception) {
            null
        }
    }

    fun login(network: Network, cfg: GuardConfig, ip: String): LoginResult {
        val ac = cfg.ac.ifBlank { "TSXY-HX-18007" }
        val nas = cfg.nas.ifBlank { "10.191.0.1" }
        val qs = "wlanuserip=$ip&wlanacname=$ac&ssid=${cfg.portalSsid}&nasip=$nas" +
            "&mac=000000000000&t=wireless-v2-plain" +
            "&url=http://www.msftconnecttest.com/redirect"
        val form = FormBody.Builder()
            .add("userId", cfg.user)
            .add("password", cfg.pwd)
            .add("service", "internet")
            .add("queryString", qs)
            .add("passwordEncrypt", "false")
            .build()
        val base = cfg.gateway.trim().trimEnd('/')
        return try {
            val c = clientFor(network, 8)
            val req = Request.Builder()
                .url("$base/eportal/InterFace.do?method=login")
                .header("User-Agent", UA)
                .header("Referer", base)
                .post(form)
                .build()
            val text = c.newCall(req).execute().use { r ->
                String(r.body?.bytes() ?: ByteArray(0), Charset.forName("GBK"))
            }
            val obj = JSONObject(text)
            val message = obj.optString("message", "")
            var token = obj.optString("userIndex", "")
            if (token.isEmpty() && text.contains("在线")) {
                token = obj.optString("userIndex", "")
            }
            if (token.isNotEmpty()) {
                lastUserIndex = token
                ConfigStore.setToken(ctx, token)
                val sw = FormBody.Builder()
                    .add("userIndex", token)
                    .add("serviceName", "internet")
                    .build()
                val sreq = Request.Builder()
                    .url("$base/eportal/InterFace.do?method=switchService")
                    .header("User-Agent", UA)
                    .header("Referer", "$base/eportal/success.jsp")
                    .header("Origin", base)
                    .post(sw)
                    .build()
                try {
                    c.newCall(sreq).execute().close()
                } catch (_: Exception) {
                }
                LoginResult(true, "认证成功", token)
            } else {
                LoginResult(false, message.ifBlank { "未知错误" })
            }
        } catch (e: Exception) {
            LoginResult(false, e.message ?: e.javaClass.simpleName)
        }
    }

    /**
     * 下线：POST {gateway}/eportal/InterFace.do?method=logout
     * 表单 userIndex=...；失败再试 logoutByUserIdAndPass。
     * logout.jsp?ms2g= 只是下线后的展示页，单独 GET 不会注销会话。
     */
    fun logout(cfg: GuardConfig): Pair<Boolean, String> {
        val net = wifiNetwork() ?: return false to "未连接 WiFi"
        val base = cfg.gateway.trim().trimEnd('/')
        val token = lastUserIndex.ifBlank { ConfigStore.getToken(ctx) }
        val referer = if (token.isNotBlank()) {
            "$base/eportal/success.jsp?userIndex=$token"
        } else {
            "$base/eportal/success.jsp"
        }
        val c = clientFor(net, 8)
        var lastMsg = ""

        if (token.isNotBlank()) {
            val r = postJson(
                c, "$base/eportal/InterFace.do?method=logout",
                FormBody.Builder().add("userIndex", token).build(), referer
            )
            if (r.first) {
                try {
                    c.newCall(
                        Request.Builder().url("$base/eportal/logout.jsp?ms2g=")
                            .header("User-Agent", UA)
                            .header("Referer", referer)
                            .get().build()
                    ).execute().close()
                } catch (_: Exception) {
                }
                return true to r.second
            }
            lastMsg = r.second
        }

        if (cfg.user.isNotBlank()) {
            val r2 = postJson(
                c, "$base/eportal/InterFace.do?method=logoutByUserIdAndPass",
                FormBody.Builder()
                    .add("userId", cfg.user)
                    .add("pass", cfg.pwd)
                    .build(),
                referer
            )
            if (r2.first) return true to r2.second
            lastMsg = if (lastMsg.isBlank()) r2.second else "$lastMsg / ${r2.second}"
        }
        return false to lastMsg.ifBlank { "没有可用的 userIndex" }
    }

    private fun postJson(
        c: OkHttpClient, url: String, form: FormBody, referer: String
    ): Pair<Boolean, String> {
        return try {
            val req = Request.Builder().url(url)
                .header("User-Agent", UA)
                .header("Referer", referer)
                .header("Content-Type", "application/x-www-form-urlencoded; charset=UTF-8")
                .post(form)
                .build()
            c.newCall(req).execute().use { r ->
                val text = r.body?.string() ?: ""
                val obj = try {
                    JSONObject(text)
                } catch (e: Exception) {
                    null
                }
                val ok = obj?.optString("result") == "success" ||
                    text.contains("成功") || text.contains("下线")
                val msg = obj?.optString("message", "")?.takeIf { it.isNotBlank() }
                    ?: if (text.isBlank()) "HTTP ${r.code}" else text.take(40)
                ok to msg
            }
        } catch (e: Exception) {
            false to (e.message ?: e.javaClass.simpleName)
        }
    }

    companion object {
        private const val UA =
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/120.0.0.0"
    }
}
