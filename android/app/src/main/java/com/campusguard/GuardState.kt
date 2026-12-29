package com.campusguard

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

object GuardState {
    val running = MutableStateFlow(false)
    val logs = MutableStateFlow<List<String>>(emptyList())
    val lastMsg = MutableStateFlow("")

    fun init(c: Context) {
        running.value = ConfigStore.isRunning(c)
    }

    fun log(msg: String) {
        val t = SimpleDateFormat("HH:mm:ss", Locale.getDefault()).format(Date())
        logs.value = (logs.value + "[$t] $msg").takeLast(200)
    }

    fun setLast(msg: String) {
        lastMsg.value = msg
    }

    fun clearLogs() {
        logs.value = emptyList()
    }

    fun setRunning(c: Context, v: Boolean) {
        running.value = v
        ConfigStore.setRunning(c, v)
    }
}
