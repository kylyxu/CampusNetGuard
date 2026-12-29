package com.campusguard

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            GuardTheme { GuardScreen() }
        }
    }
}

@Composable
private fun GuardTheme(content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val ctx = LocalContext.current
    val colors = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
        if (dark) dynamicDarkColorScheme(ctx) else dynamicLightColorScheme(ctx)
    } else {
        if (dark) darkColorScheme(primary = Color(0xFF81C784))
        else lightColorScheme(primary = Color(0xFF2E7D32))
    }
    MaterialTheme(colorScheme = colors, content = content)
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun GuardScreen() {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val engine = remember { GuardEngine(ctx) }
    var cfg by remember { mutableStateOf(ConfigStore.load(ctx)) }
    val running by GuardState.running.collectAsState()
    val logs by GuardState.logs.collectAsState()
    val lastMsg by GuardState.lastMsg.collectAsState()
    var wifiIp by remember { mutableStateOf("—") }
    var tab by rememberSaveable { mutableStateOf(0) }

    fun update(c: GuardConfig) {
        cfg = c
        ConfigStore.save(ctx, c)
    }

    fun refreshNet() {
        scope.launch {
            val ip = withContext(Dispatchers.IO) {
                engine.wifiNetwork()?.let { engine.wifiIp(it) }
            }
            wifiIp = ip ?: "未连接 WiFi"
        }
    }

    val notifPerm = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { }

    fun doSniff() {
        scope.launch {
            GuardState.log("开始识别校区参数...")
            val s = withContext(Dispatchers.IO) { engine.sniff() }
            if (s != null) {
                ConfigStore.updateSniffed(ctx, s.ac, s.nas, s.ssid)
                cfg = ConfigStore.load(ctx)
                GuardState.log("已获取校区参数: ${s.ac}")
            } else {
                GuardState.log("未检测到门户重定向")
            }
        }
    }

    fun toggleRun() {
        if (running) {
            try {
                GuardService.stop(ctx)
            } catch (e: Exception) {
                GuardState.log("停止失败: ${e.message}")
            }
        } else {
            if (cfg.user.isBlank()) {
                GuardState.log("账号不能为空")
                return
            }
            ConfigStore.save(ctx, cfg)
            try {
                GuardService.start(ctx)
            } catch (e: Exception) {
                GuardState.log("启动失败: ${e.message}")
            }
        }
    }

    LaunchedEffect(Unit) {
        refreshNet()
        if (Build.VERSION.SDK_INT >= 33 &&
            ContextCompat.checkSelfPermission(
                ctx, Manifest.permission.POST_NOTIFICATIONS
            ) != PackageManager.PERMISSION_GRANTED
        ) {
            notifPerm.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Text(
                        if (tab == 0) "校园网守护" else "设置",
                        fontWeight = FontWeight.SemiBold
                    )
                }
            )
        },
        bottomBar = {
            NavigationBar {
                NavigationBarItem(
                    selected = tab == 0,
                    onClick = { tab = 0 },
                    icon = { Icon(Icons.Default.Home, contentDescription = "主页") },
                    label = { Text("主页") }
                )
                NavigationBarItem(
                    selected = tab == 1,
                    onClick = { tab = 1 },
                    icon = { Icon(Icons.Default.Settings, contentDescription = "设置") },
                    label = { Text("设置") }
                )
            }
        }
    ) { pad ->
        if (tab == 0) {
            Column(
                Modifier
                    .padding(pad)
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                Card(Modifier.fillMaxWidth()) {
                    Column(
                        Modifier.padding(16.dp),
                        verticalArrangement = Arrangement.spacedBy(10.dp)
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp)
                        ) {
                            Box(
                                Modifier
                                    .size(10.dp)
                                    .background(
                                        if (running) Color(0xFF2E7D32)
                                        else MaterialTheme.colorScheme.outline,
                                        CircleShape
                                    )
                            )
                            Text(
                                if (running) "守护中" else "已停止",
                                style = MaterialTheme.typography.titleMedium
                            )
                            Spacer(Modifier.weight(1f))
                            Text(
                                wifiIp,
                                style = MaterialTheme.typography.bodySmall,
                                fontFamily = FontFamily.Monospace
                            )
                        }
                        if (lastMsg.isNotBlank()) {
                            Text(
                                lastMsg,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Button(
                                onClick = { toggleRun() },
                                modifier = Modifier.weight(1f)
                            ) { Text(if (running) "停止守护" else "启动守护") }
                            OutlinedButton(
                                onClick = {
                                    try {
                                        GuardService.reconnect(ctx)
                                    } catch (e: Exception) {
                                        GuardState.log("重连失败: ${e.message}")
                                    }
                                }
                            ) { Text("手动重连") }
                        }
                    }
                }

                Section("网络") {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(
                                "当前 WiFi IP",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                            Text(
                                wifiIp,
                                style = MaterialTheme.typography.bodyLarge,
                                fontFamily = FontFamily.Monospace
                            )
                        }
                        TextButton(onClick = { refreshNet() }) { Text("刷新") }
                    }
                }

                Section(
                    "日志",
                    action = {
                        TextButton(onClick = { GuardState.clearLogs() }) { Text("清空") }
                    }
                ) {
                    val logScroll = rememberScrollState()
                    LaunchedEffect(logs.size) {
                        logScroll.animateScrollTo(logScroll.maxValue)
                    }
                    Box(
                        Modifier
                            .fillMaxWidth()
                            .height(340.dp)
                            .verticalScroll(logScroll)
                    ) {
                        Text(
                            text = logs.joinToString("\n").ifBlank { "暂无日志" },
                            fontFamily = FontFamily.Monospace,
                            fontSize = 11.sp,
                            lineHeight = 15.sp,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                }
                Spacer(Modifier.height(8.dp))
            }
        } else {
            Column(
                Modifier
                    .padding(pad)
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                Section("认证环境") {
                    Field("网关地址", cfg.gateway) { update(cfg.copy(gateway = it)) }
                    OutlinedButton(
                        onClick = { doSniff() },
                        modifier = Modifier.fillMaxWidth()
                    ) { Text("获取校区参数") }
                    Text(
                        text = if (cfg.ac.isBlank()) "门户参数: 默认（自动嗅探）"
                        else "门户参数: ${cfg.ac} / ${cfg.nas}",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }

                Section("账号") {
                    Field("账号/学号", cfg.user) { update(cfg.copy(user = it)) }
                    Field("登录密码", cfg.pwd, password = true) {
                        update(cfg.copy(pwd = it))
                    }
                }

                Section("守护模式") {
                    SwitchRow("定时续命", cfg.timerOn) {
                        update(cfg.copy(timerOn = it))
                    }
                    Field("刷新秒数", cfg.interval, number = true) {
                        update(cfg.copy(interval = it.filter { ch -> ch.isDigit() }))
                    }
                    SwitchRow("续命后检测", cfg.doubleCheck) {
                        update(cfg.copy(doubleCheck = it))
                    }
                    SwitchRow("断网自重连", cfg.detectOn) {
                        update(cfg.copy(detectOn = it))
                    }
                    Field("监测目标", cfg.target) {
                        update(cfg.copy(target = it))
                    }
                    Field("检测频率（秒）", cfg.detectGap, number = true) {
                        update(cfg.copy(detectGap = it.filter { ch -> ch.isDigit() }))
                    }
                    Field("超时限制（秒）", cfg.timeout, number = true) {
                        update(cfg.copy(timeout = it.filter { ch -> ch.isDigit() }))
                    }
                }
                Spacer(Modifier.height(8.dp))
            }
        }
    }
}

@Composable
private fun Section(
    title: String,
    action: (@Composable () -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit
) {
    Card(Modifier.fillMaxWidth()) {
        Column(
            Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    title,
                    style = MaterialTheme.typography.titleSmall,
                    color = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.weight(1f)
                )
                if (action != null) action()
            }
            content()
        }
    }
}

@Composable
private fun Field(
    label: String,
    value: String,
    password: Boolean = false,
    number: Boolean = false,
    onChange: (String) -> Unit
) {
    OutlinedTextField(
        value = value,
        onValueChange = onChange,
        label = { Text(label) },
        modifier = Modifier.fillMaxWidth(),
        singleLine = true,
        visualTransformation = if (password) PasswordVisualTransformation()
        else VisualTransformation.None,
        keyboardOptions = if (number) KeyboardOptions(keyboardType = KeyboardType.Number)
        else KeyboardOptions.Default
    )
}

@Composable
private fun SwitchRow(label: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.fillMaxWidth()
    ) {
        Text(
            label,
            style = MaterialTheme.typography.bodyLarge,
            modifier = Modifier.weight(1f)
        )
        Switch(checked = checked, onCheckedChange = onChange)
    }
}
