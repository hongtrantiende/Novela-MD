package dev.hongtrantiende.novelamd

import android.app.Application

class NovelaApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        CrashLog.install(this)
    }
}
