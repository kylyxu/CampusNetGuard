package com.campusguard

import android.app.Application
import android.app.NotificationChannel
import android.app.NotificationManager

class GuardApp : Application() {
    override fun onCreate() {
        super.onCreate()
        GuardState.init(this)
        val nm = getSystemService(NotificationManager::class.java)
        if (nm.getNotificationChannel("guard") == null) {
            val ch = NotificationChannel(
                "guard", "守护服务", NotificationManager.IMPORTANCE_LOW
            )
            ch.setShowBadge(false)
            nm.createNotificationChannel(ch)
        }
    }
}
