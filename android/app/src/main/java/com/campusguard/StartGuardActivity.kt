package com.campusguard

import android.app.Activity
import android.os.Build
import android.os.Bundle

class StartGuardActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (Build.VERSION.SDK_INT >= 27) {
            setShowWhenLocked(true)
            setTurnScreenOn(true)
        }
        try {
            GuardService.start(this)
        } catch (_: Exception) {
        }
        finish()
    }
}
