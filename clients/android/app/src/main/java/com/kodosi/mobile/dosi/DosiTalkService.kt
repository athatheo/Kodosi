package com.kodosi.mobile.dosi

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.os.IBinder
import android.util.Log
import androidx.compose.ui.graphics.toArgb
import androidx.core.app.NotificationCompat
import androidx.core.app.Person
import androidx.core.graphics.drawable.IconCompat
import com.kodosi.mobile.KodosiApplication
import com.kodosi.mobile.MainActivity
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.DarkColors
import com.kodosi.mobile.ui.LightColors

class DosiTalkService : Service() {
    private var since = 0L

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        running = this
    }

    override fun onDestroy() {
        running = null
        super.onDestroy()
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        (application as KodosiApplication).model.dosiTalk.end()
        super.onTaskRemoved(rootIntent)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == STOP) {
            (application as KodosiApplication).model.dosiTalk.end()
            stopSelf()
            return START_NOT_STICKY
        }
        ensureChannel(this)
        since = System.currentTimeMillis()
        try {
            startForeground(NOTIFICATION, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
        } catch (error: RuntimeException) {
            Log.w(TAG, "A talk with Dosi cannot go on off the screen.", error)
            talks = false
        }
        // Android ends an app whose service stops before it showed its notification.
        if (!talks) stopSelf()
        return START_NOT_STICKY
    }

    private fun notification(): Notification {
        val open = Intent(this, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        val stop = Intent(this, DosiTalkService::class.java).setAction(STOP)
        val accent = if (resources.configuration.isNightModeActive) DarkColors.accent else LightColors.accent
        val dosi = Person.Builder()
            .setName(getString(R.string.dosi))
            .setIcon(IconCompat.createWithResource(this, R.drawable.ic_dosi).setTint(accent.toArgb()))
            .setImportant(true)
            .build()
        return NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_dosi)
            .setContentTitle(getString(R.string.dosi))
            .setStyle(
                NotificationCompat.CallStyle.forOngoingCall(
                    dosi,
                    PendingIntent.getService(this, 0, stop, PendingIntent.FLAG_IMMUTABLE)
                )
            )
            .setContentText(
                getString(
                    when (turn) {
                        null -> R.string.talk_getting_ready
                        DosiTalk.Turn.LISTENING -> R.string.talk_listening
                        DosiTalk.Turn.THINKING -> R.string.thinking
                        DosiTalk.Turn.SPEAKING -> R.string.talk_speaking
                    }
                )
            )
            .setContentIntent(PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_IMMUTABLE))
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setWhen(since)
            .setUsesChronometer(true)
            .setRequestPromotedOngoing(true)
            .build()
    }

    companion object {
        private const val TAG = "Kodosi"
        private const val CHANNEL = "dosi-talk"
        private const val STOP = "com.kodosi.mobile.dosi.STOP_TALK"
        private const val NOTIFICATION = 0x444F5349

        var talks = false
            private set
        private var turn: DosiTalk.Turn? = null
        private var running: DosiTalkService? = null

        fun ensureChannel(context: Context) {
            // Android shows a notification on a locked screen only from a channel that is not silent by its importance.
            val channel = NotificationChannel(
                CHANNEL,
                context.getString(R.string.dosi_talk_notification),
                NotificationManager.IMPORTANCE_DEFAULT
            )
            channel.setSound(null, null)
            channel.enableVibration(false)
            channel.setShowBadge(false)
            context.getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        }

        // Android lets an app start a microphone service only while the app is on the screen.
        fun start(context: Context) {
            if (context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
                talks = false
                return
            }
            talks = true
            turn = null
            try {
                // Starting via startService avoids a ForegroundServiceDidNotStartInTime crash if startForeground throws.
                context.startService(Intent(context, DosiTalkService::class.java))
            } catch (error: RuntimeException) {
                Log.w(TAG, "A talk with Dosi cannot go on off the screen.", error)
                talks = false
            }
        }

        internal fun show(turn: DosiTalk.Turn?) {
            if (this.turn == turn) return
            this.turn = turn
            refresh()
        }

        internal fun refresh() {
            running?.run { getSystemService(NotificationManager::class.java).notify(NOTIFICATION, notification()) }
        }

        fun stop() {
            talks = false
            running?.stopSelf()
        }
    }
}
