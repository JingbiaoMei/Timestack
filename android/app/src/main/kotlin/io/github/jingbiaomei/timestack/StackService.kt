package io.github.jingbiaomei.timestack

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.os.SystemClock
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

/**
 * Runs [StackJob] as a foreground service, so stacking carries on with the screen off or another
 * app in front. It shows a notification with the progress and a Cancel button.
 */
class StackService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var job: Job? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private var lastNotified = 0L

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_CANCEL) {
            StackJob.cancel()
            if (job?.isActive != true) stopSelf()
            return START_NOT_STICKY
        }
        createChannel()
        val type = if (Build.VERSION.SDK_INT >= 35) {
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROCESSING
        } else {
            ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
        }
        startForeground(PROGRESS_ID, progressNotification(0, 0), type)
        if (job?.isActive == true) return START_NOT_STICKY

        // Keep the processor running with the screen off; released when the job ends.
        wakeLock = (getSystemService(POWER_SERVICE) as PowerManager)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "Timestack:stacking")
            .apply { acquire(6 * 60 * 60 * 1000L) }
        job = scope.launch {
            try {
                StackJob.run(applicationContext) { done, total -> showProgress(done, total) }
            } finally {
                showOutcome()
                stopForeground(STOP_FOREGROUND_REMOVE)
                stopSelf()
            }
        }.also(StackJob::attach)
        return START_NOT_STICKY
    }

    /** Android 15+ limits how long this kind of service may run; keep a checkpoint and stop. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        job?.cancel()
    }

    override fun onDestroy() {
        scope.cancel()
        wakeLock?.takeIf { it.isHeld }?.release()
        super.onDestroy()
    }

    private fun createChannel() {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL, "Stacking", NotificationManager.IMPORTANCE_LOW).apply {
                description = "Progress and results of stacking photos"
            },
        )
    }

    private fun openApp(): PendingIntent = PendingIntent.getActivity(
        this,
        0,
        Intent(this, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
            .putExtra(MainActivity.EXTRA_SHOW, MainActivity.SHOW_JOB),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    private fun progressNotification(done: Int, total: Int): Notification {
        val cancel = PendingIntent.getService(
            this,
            1,
            Intent(this, StackService::class.java).setAction(ACTION_CANCEL),
            PendingIntent.FLAG_IMMUTABLE,
        )
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(
                when ((StackJob.state.value as? StackState.Running)?.make) {
                    Make.TimeLapse -> "Making a time lapse"
                    Make.Both -> "Making a stack and a time lapse"
                    else -> "Stacking photos"
                },
            )
            .setContentText(if (total > 0) "$done of $total" else "Starting")
            .setProgress(total, done, total == 0)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(openApp())
            .addAction(Notification.Action.Builder(Icon.createWithResource(this, R.drawable.ic_notification), "Cancel", cancel).build())
            .setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
            .build()
    }

    private fun showProgress(done: Int, total: Int) {
        val now = SystemClock.elapsedRealtime()
        if (now - lastNotified < 1000 && done < total) return
        lastNotified = now
        getSystemService(NotificationManager::class.java).notify(PROGRESS_ID, progressNotification(done, total))
    }

    private fun showOutcome() {
        val (title, text) = when (val s = StackJob.state.value) {
            is StackState.Finished -> s.entry.let { e ->
                val also = e.video?.takeIf { it != e.main }?.let { ". Video: ${it.location}" } ?: ""
                "Saved: ${e.main?.location}" to "${e.title}, ${photos(e.frames)}$also"
            }
            is StackState.Failed -> "Not finished" to s.message
            else -> return
        }
        val notification = Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(title)
            .setContentText(text)
            .setContentIntent(openApp())
            .setAutoCancel(true)
            .build()
        getSystemService(NotificationManager::class.java).notify(OUTCOME_ID, notification)
    }

    companion object {
        private const val CHANNEL = "stacking"
        private const val PROGRESS_ID = 1
        private const val OUTCOME_ID = 2
        private const val ACTION_CANCEL = "io.github.jingbiaomei.timestack.CANCEL"

        fun start(context: Context) {
            try {
                context.startForegroundService(Intent(context, StackService::class.java))
            } catch (e: Exception) {
                StackJob.startFailed("Android would not start stacking in the background: ${e.message}")
            }
        }
    }
}
